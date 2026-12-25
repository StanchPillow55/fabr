//! The Anthropic Messages API client, used when `provider = "anthropic"`.
//! Prompts, parsing and limits are shared with the local client in `model.rs`.

use super::*;

pub struct AnthropicModel {
    api_key: Secret,
    model: String,
    base_url: String,
    observer: Option<CallObserver>,
    http: ureq::Agent,
    retry_base: std::time::Duration,
    bounds: Mutex<Vec<BoundDraft>>,
}

impl std::fmt::Debug for AnthropicModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicModel").field("model", &self.model).finish_non_exhaustive()
    }
}

impl AnthropicModel {
    pub fn new(api_key: Secret, model: impl Into<String>) -> Self {
        Self {
            api_key,
            model: model.into(),
            base_url: "https://api.anthropic.com".into(),
            observer: None,
            http: ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(60)).build(),
            retry_base: std::time::Duration::from_secs(1),
            bounds: Mutex::new(Vec::new()),
        }
    }

    pub fn with_retry_base(mut self, base: std::time::Duration) -> Self {
        self.retry_base = base;
        self
    }

    pub fn with_base_url(mut self, url: &str) -> Self {
        self.base_url = url.trim_end_matches('/').to_string();
        self
    }

    pub fn with_observer(mut self, observer: CallObserver) -> Self {
        self.observer = Some(observer);
        self
    }

    fn send_once(&self, body: &serde_json::Value) -> Result<String, (FabrError, bool, Option<std::time::Duration>)> {
        let sent = self
            .http
            .post(&format!("{}/v1/messages", self.base_url))
            .set("x-api-key", self.api_key.expose())
            .set("anthropic-version", "2023-06-01")
            .set("content-type", "application/json")
            .send_json(body);
        match sent {
            Ok(r) => r.into_string().map_err(|e| (FabrError::Remote(e.to_string()), true, None)),
            Err(ureq::Error::Status(code, r)) => {
                let wait = r.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()).map(std::time::Duration::from_secs);
                let text = r.into_string().map_err(|e| (FabrError::Remote(e.to_string()), false, None))?;
                let retry = code == 429 || code >= 500;
                Err((FabrError::Remote(format!("anthropic {code}: {text}")), retry, wait))
            }
            Err(e) => Err((FabrError::Remote(e.to_string()), true, None)),
        }
    }

    fn delay(&self, attempt: u32, hint: Option<std::time::Duration>) -> std::time::Duration {
        let backoff = self.retry_base.saturating_mul(1 << (attempt - 1)).min(RETRY_CAP);
        hint.map_or(backoff, |h| h.min(RETRY_AFTER_CAP))
    }

    fn post(&self, step: &'static str, body: serde_json::Value) -> Result<serde_json::Value, FabrError> {
        let mut attempt = 1;
        let text = loop {
            match self.send_once(&body) {
                Ok(text) => break text,
                Err((err, retry, hint)) if retry && attempt < TRIES => {
                    log::warn!("anthropic {step} attempt {attempt} failed: {}; retrying", fabr_core::redact::redact(&err.message()));
                    std::thread::sleep(self.delay(attempt, hint));
                    attempt += 1;
                }
                Err((err, _, _)) => return Err(err),
            }
        };
        let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| FabrError::Remote(format!("anthropic response: {e}")))?;
        if let Some(observer) = &self.observer {
            let usage = |k: &str| value.get("usage").and_then(|u| u.get(k)).and_then(|n| n.as_u64());
            observer(&ModelCall {
                step,
                model: self.model.clone(),
                input_tokens: usage("input_tokens"),
                output_tokens: usage("output_tokens"),
            });
        }
        if value.get("stop_reason").and_then(|r| r.as_str()) == Some("max_tokens") {
            return Err(FabrError::Remote(format!("anthropic {step} response was cut off at max_tokens ({MAX_TOKENS})")));
        }
        Ok(value)
    }
}

impl Model for AnthropicModel {
    fn planned_bounds(&self) -> Vec<BoundDraft> {
        self.bounds.lock().map(|guard| guard.clone()).unwrap_or_default()
    }

    fn define(&self, title: &str, context: &str) -> Result<DefineDraft, FabrError> {
        let body = serde_json::json!({
            "model": self.model,
            "max_tokens": MAX_TOKENS,
            "system": JSON_SYSTEM,
            "messages": [{"role": "user", "content": define_prompt(title, context)}]
        });
        let value = self.post("define", body)?;
        let text = text_of(&value)?;
        parse_define(&text)
    }

    fn plan(&self, input: &PlanInput) -> Result<PlanDraft, FabrError> {
        let body = serde_json::json!({
            "model": self.model,
            "max_tokens": MAX_TOKENS,
            "system": JSON_SYSTEM,
            "messages": [{"role": "user", "content": plan_prompt(input)}]
        });
        let value = self.post("plan", body)?;
        let text = text_of(&value)?;
        if let Ok(mut guard) = self.bounds.lock() {
            *guard = bounds_from_plan(&text);
        }
        parse_plan(&text)
    }

    fn execute_turn(&self, input: &ExecuteInput, messages: &mut Vec<Message>) -> Result<ExecuteTurn, FabrError> {
        let mut tool_defs = api_tools(input.tools);
        tool_defs.push(serde_json::json!({
            "name": "ask_user",
            "description": ASK_USER_DESC,
            "input_schema": {"type": "object", "properties": {"question": {"type": "string"}}, "required": ["question"]}
        }));
        let body = serde_json::json!({
            "model": self.model,
            "max_tokens": MAX_TOKENS,
            "system": input.system,
            "tools": tool_defs,
            "messages": messages.iter().map(message_json).collect::<Vec<_>>()
        });
        let value = self.post("execute", body)?;
        let blocks = blocks_of(&value)?;
        let stop_reason = value.get("stop_reason").and_then(|r| r.as_str()).unwrap_or("end_turn").to_string();
        messages.push(Message::assistant(blocks.clone()));
        let mut uses = Vec::new();
        let mut text = String::new();
        for block in &blocks {
            match block {
                Block::Text(t) => text.push_str(t),
                Block::ToolUse { id, name, input } if name == "ask_user" => {
                    let q = input.get("question").and_then(|q| q.as_str()).unwrap_or("").trim().to_string();
                    if !q.is_empty() {
                        return Ok(ExecuteTurn { outcome: TurnOutcome::Ask(q), stop_reason });
                    }
                    uses.push(ToolUse {
                        id: id.clone(),
                        call: ToolCall { name: name.clone(), path: String::new(), content: None, params: Some(input.clone()) },
                    });
                }
                Block::ToolUse { id, name, input } => {
                    let path = input.get("path").and_then(|p| p.as_str()).unwrap_or("").to_string();
                    let content = input.get("content").and_then(|c| c.as_str()).map(str::to_string);
                    let params = input.as_object().is_some().then(|| input.clone());
                    uses.push(ToolUse { id: id.clone(), call: ToolCall { name: name.clone(), path, content, params } });
                }
                Block::ToolResult { .. } => {}
            }
        }
        let outcome = if uses.is_empty() { TurnOutcome::Done(text) } else { TurnOutcome::Tools(uses) };
        Ok(ExecuteTurn { outcome, stop_reason })
    }

    fn evaluate(&self, input: &EvaluateInput) -> Result<EvalVerdict, FabrError> {
        let system = EVALUATE_SYSTEM;
        let tool_defs = api_tools(input.tools);
        let mut messages = vec![Message::user(vec![Block::Text(evaluate_user_prompt(input))])];
        let mut reads = 0usize;
        for _ in 0..=input.max_reads + 2 {
            let body = serde_json::json!({
                "model": self.model,
                "max_tokens": MAX_TOKENS,
                "system": system,
                "tools": tool_defs,
                "messages": messages.iter().map(message_json).collect::<Vec<_>>()
            });
            let value = self.post("evaluate", body)?;
            let blocks = blocks_of(&value)?;
            messages.push(Message::assistant(blocks.clone()));
            let uses: Vec<&Block> = blocks.iter().filter(|b| matches!(b, Block::ToolUse { .. })).collect();
            if uses.is_empty() {
                return parse_verdict(&text_of(&value)?, input.assertions);
            }
            let mut results = Vec::new();
            for block in uses {
                let Block::ToolUse { id, name, input: args } = block else { continue };
                let (content, is_error) = if reads >= input.max_reads {
                    ("read budget used up; give your verdict now".to_string(), true)
                } else if !input.tools.names().contains(name) {
                    (format!("tool {name} is not available"), true)
                } else {
                    reads += 1;
                    let path = args.get("path").and_then(|p| p.as_str()).unwrap_or("").to_string();
                    match input.tools.call(input.node_dir, &ToolCall { name: name.clone(), path, content: None, params: None }) {
                        Ok(result) => (result, false),
                        Err(e) => (e, true),
                    }
                };
                results.push(Block::ToolResult { id: id.clone(), content, is_error });
            }
            messages.push(Message::user(results));
        }
        Err(FabrError::Remote("evaluator did not give a verdict".into()))
    }
}

fn message_json(message: &Message) -> serde_json::Value {
    let blocks: Vec<serde_json::Value> = message
        .content
        .iter()
        .map(|b| match b {
            Block::Text(text) => serde_json::json!({"type": "text", "text": text}),
            Block::ToolUse { id, name, input } => serde_json::json!({"type": "tool_use", "id": id, "name": name, "input": input}),
            Block::ToolResult { id, content, is_error } => {
                serde_json::json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error})
            }
        })
        .collect();
    serde_json::json!({"role": message.role, "content": blocks})
}

fn api_tools(tools: &dyn ToolSet) -> Vec<serde_json::Value> {
    tools.specs().iter().map(api_tool).collect()
}

fn api_tool(spec: &ToolSpec) -> serde_json::Value {
    serde_json::json!({"name": spec.name, "description": spec.description, "input_schema": spec.input_schema})
}

fn blocks_of(value: &serde_json::Value) -> Result<Vec<Block>, FabrError> {
    let raw =
        value.get("content").and_then(|c| c.as_array()).ok_or_else(|| FabrError::Remote("anthropic response has no content".into()))?;
    let mut out = Vec::new();
    for block in raw {
        match block.get("type").and_then(|t| t.as_str()) {
            Some("text") => {
                if let Some(t) = block.get("text").and_then(|t| t.as_str()) {
                    out.push(Block::Text(t.to_string()));
                }
            }
            Some("tool_use") => out.push(Block::ToolUse {
                id: block.get("id").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                name: block.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                input: block.get("input").cloned().unwrap_or(serde_json::Value::Null),
            }),
            _ => {}
        }
    }
    Ok(out)
}

fn text_of(value: &serde_json::Value) -> Result<String, FabrError> {
    let mut out = String::new();
    for block in
        value.get("content").and_then(|c| c.as_array()).ok_or_else(|| FabrError::Remote("anthropic response has no content".into()))?
    {
        if block.get("type").and_then(|t| t.as_str()) == Some("text")
            && let Some(text) = block.get("text").and_then(|t| t.as_str())
        {
            out.push_str(text);
        }
    }
    if out.is_empty() { Err(FabrError::Remote("anthropic returned no text".into())) } else { Ok(out) }
}

#[cfg(test)]
mod live {
    use super::*;

    #[test]
    #[ignore = "reads ANTHROPIC_API_KEY from the environment"]
    fn live_anthropic_smoke() {
        let key = std::env::var("ANTHROPIC_API_KEY").expect("ANTHROPIC_API_KEY");
        let model = std::env::var("FABR_ANTHROPIC_MODEL").unwrap_or_else(|_| "claude-sonnet-5-5".into());
        let client = AnthropicModel::new(Secret::new(key), model);
        let defined = client.define("add greet.txt that contains hi", "").expect("live define");
        assert!(defined.question.is_some() || !defined.spec.trim().is_empty());
    }
}
