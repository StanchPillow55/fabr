use fabr_agent::approval_allows_execute;
use fabr_agent::lifecycle::advance;
use fabr_agent::link::open_reminder;
use fabr_agent::model::{self, AdvertisedTool, DefineDraft, Model, PlanDraft, ToolCall};
use fabr_agent::tools_contract::{self, GrantClass};
use fabr_core::taskrec::{self, Approval, Check, Grant, PlanMeta, State, Step, TaskRecord};
use fabr_core::{FabrError, NodeRef, Workspace};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

struct SpyModel {
    executed: AtomicBool,
}

impl Model for SpyModel {
    fn define(&self, _: &str, _: &str) -> Result<DefineDraft, FabrError> {
        Err(FabrError::BadRequest("define is not used".into()))
    }

    fn plan(&self, _: &str, _: &str, _: &str, _: Option<&str>, _: &str) -> Result<PlanDraft, FabrError> {
        Ok(PlanDraft {
            spec: "Write greet.txt containing hi".into(),
            success: "greet.txt contains hi".into(),
            plan: "1. Write greet.txt".into(),
            assertions: Vec::new(),
            reversibility: "reversible".into(),
            tools: vec!["write_file".into()],
            checks: vec![model::DraftCheck { cmd: "test".into(), args: vec!["-f".into(), "greet.txt".into()] }],
        })
    }

    fn execute(&self, _: &str, _: &str, _: &str) -> Result<Vec<ToolCall>, FabrError> {
        self.executed.store(true, Ordering::SeqCst);
        Ok(vec![ToolCall { name: "write_file".into(), path: "greet.txt".into(), content: Some("hi".into()), params: None }])
    }
}

struct ListModel {
    calls: std::sync::Mutex<Vec<ToolCall>>,
}

impl Model for ListModel {
    fn define(&self, _: &str, _: &str) -> Result<DefineDraft, FabrError> {
        Err(FabrError::BadRequest("define is not used".into()))
    }

    fn plan(&self, _: &str, _: &str, _: &str, _: Option<&str>, _: &str) -> Result<PlanDraft, FabrError> {
        Err(FabrError::BadRequest("plan is not used".into()))
    }

    fn execute(&self, _: &str, _: &str, _: &str) -> Result<Vec<ToolCall>, FabrError> {
        Ok(self.calls.lock().unwrap().clone())
    }
}

fn workspace(root: &Path) -> Workspace {
    let cfg = root.join("cfg");
    let cache = root.join("cache");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    Workspace::from_config(&cfg, &cache, Some(root.to_path_buf())).unwrap()
}

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let ws = workspace(&root);
    ws.init_node(NodeRef { source: "local".into(), path: String::new() }).unwrap();
    let fabric = tmp.path().join("fabric-space");
    std::fs::create_dir_all(&fabric).unwrap();
    let path = open_reminder(&root, "bind").unwrap();
    (tmp, fabric, path)
}

fn load(path: &Path) -> TaskRecord {
    taskrec::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn save(path: &Path, rec: &TaskRecord) {
    let expected = load(path).updated_at;
    taskrec::write_record(path, rec, Some(&expected)).unwrap();
}

fn meta(tools: &[&str], checks: Vec<Check>, bound: Vec<taskrec::BoundAction>) -> PlanMeta {
    PlanMeta {
        reversibility: Some("reversible".into()),
        tools: tools.iter().map(|t| (*t).to_string()).collect(),
        assumptions: Vec::new(),
        checks,
        bound_actions: bound,
    }
}

fn check_file() -> Check {
    Check { cmd: "test".into(), args: vec!["-f".into(), "greet.txt".into()] }
}

fn approve(rec: &mut TaskRecord) {
    let digest = taskrec::approval_digest(rec);
    rec.approval = Some(Approval {
        status: "approved".into(),
        by: Some("gui".into()),
        at: Some("2026-10-24T00:00:00Z".into()),
        note: None,
        digest: Some(digest),
    });
}

fn memory_call(name: &str, params: serde_json::Value) -> ToolCall {
    ToolCall { name: name.into(), path: String::new(), content: None, params: Some(params) }
}

#[test]
fn changed_parameters_invalidate_the_approval() {
    let (_tmp, _fabric, path) = setup();
    let params = serde_json::json!({"path": "greet.txt", "content": "hi"});
    let mut plan = meta(&["write_file"], vec![check_file()], Vec::new());
    tools_contract::bind_action(&mut plan, "write_file", &params).unwrap();
    let mut rec = load(&path);
    rec.plan_meta = Some(plan);
    rec.spec = "Write greet.txt containing hi".into();
    rec.success = "greet.txt contains hi".into();
    rec.plan = "1. Write greet.txt".into();
    approve(&mut rec);
    approval_allows_execute(&rec).unwrap();
    rec.plan_meta.as_mut().unwrap().bound_actions[0].params = "{\"content\":\"no\",\"path\":\"greet.txt\"}".into();
    let err = approval_allows_execute(&rec).unwrap_err();
    assert!(err.message().contains("digest"), "{err}");
}

#[test]
fn cancelled_action_does_not_run() {
    let (_tmp, fabric, path) = setup();
    let root = path.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    let mut rec = load(&path);
    rec.state = State::InProgress;
    rec.step = Some(Step::Execute);
    rec.requests.cancel = true;
    rec.plan_meta = Some(meta(&["write_file"], vec![check_file()], Vec::new()));
    approve(&mut rec);
    save(&path, &rec);
    let model = SpyModel { executed: AtomicBool::new(false) };
    advance(&root, &path, &fabric, 10, &model).unwrap();
    assert!(!model.executed.load(Ordering::SeqCst));
    assert!(!root.join("greet.txt").exists());
    assert_eq!(load(&path).state, State::Failed);
}

#[test]
fn refused_approval_does_not_write() {
    let (_tmp, fabric, path) = setup();
    let root = path.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    let mut rec = load(&path);
    rec.state = State::Defined;
    rec.step = Some(Step::Approve);
    rec.spec = "Write greet.txt containing hi".into();
    rec.success = "greet.txt contains hi".into();
    rec.plan = "1. Write greet.txt".into();
    rec.plan_meta = Some(meta(&["write_file"], vec![check_file()], Vec::new()));
    approve(&mut rec);
    rec.approval.as_mut().unwrap().status = "refused".into();
    save(&path, &rec);
    let model = SpyModel { executed: AtomicBool::new(false) };
    advance(&root, &path, &fabric, 10, &model).unwrap();
    assert!(!model.executed.load(Ordering::SeqCst));
    assert!(!root.join("greet.txt").exists());
    assert_eq!(load(&path).approval.as_ref().unwrap().status, "pending");
}

#[test]
fn timed_out_external_effect_records_unknown_and_does_not_replay() {
    let (_tmp, fabric, path) = setup();
    let root = path.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    let mut rec = load(&path);
    rec.state = State::InProgress;
    rec.step = Some(Step::Execute);
    rec.log = "- 2026-10-24T00:00:00Z execute: started\n- 2026-10-24T00:00:00Z execute: external inv_abc fo_action intent\n".into();
    rec.plan_meta = Some(meta(&["write_file"], vec![check_file()], Vec::new()));
    approve(&mut rec);
    save(&path, &rec);
    let model = SpyModel { executed: AtomicBool::new(false) };
    advance(&root, &path, &fabric, 10, &model).unwrap();
    assert!(!model.executed.load(Ordering::SeqCst));
    assert!(!root.join("greet.txt").exists());
    let after = load(&path);
    assert!(after.log.contains("UNKNOWN"), "{}", after.log);
    assert!(after.log.contains("reconciliation required"), "{}", after.log);
    assert_eq!(after.step, Some(Step::Evaluate));
    assert!(after.verdict.is_none());
    assert!(tools_contract::unresolved_external_message(&after.log).is_none());
    assert_eq!(
        tools_contract::external_replay(&after.log, "inv_abc", tools_contract::Idempotency::Never),
        tools_contract::ExternalReplay::DoNotReplay
    );
}

#[test]
fn timed_out_external_effect_does_not_pass() {
    let (_tmp, fabric, path) = setup();
    let root = path.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    std::fs::write(root.join("greet.txt"), "hi").unwrap();
    let mut rec = load(&path);
    rec.state = State::InProgress;
    rec.step = Some(Step::Execute);
    rec.log = "- 2026-10-24T00:00:00Z execute: external inv_abc fo_action intent\n".into();
    rec.plan_meta = Some(meta(&["write_file"], vec![check_file()], Vec::new()));
    approve(&mut rec);
    save(&path, &rec);
    let model = SpyModel { executed: AtomicBool::new(false) };
    advance(&root, &path, &fabric, 10, &model).unwrap();
    advance(&root, &path, &fabric, 10, &model).unwrap();
    let after = load(&path);
    assert!(!model.executed.load(Ordering::SeqCst));
    assert_ne!(after.state, State::Succeeded);
    assert_ne!(after.verdict.as_ref().unwrap().result, "pass");
    assert!(after.log.contains("UNKNOWN"), "{}", after.log);
    assert!(after.log.contains("reconciliation"), "{}", after.log);
}

#[test]
fn legacy_approval_does_not_run_a_sponsor_action() {
    let (_tmp, fabric, path) = setup();
    let root = path.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    std::fs::write(fabric.join("secrets.toml"), "brightdata_api_token = \"test-token-value\"\n").unwrap();
    let mut rec = load(&path);
    rec.state = State::InProgress;
    rec.step = Some(Step::Execute);
    rec.spec = "Find public docs".into();
    rec.plan = "1. Search".into();
    rec.plan_meta = Some(meta(&["bright_data_search"], vec![check_file()], Vec::new()));
    rec.grants.granted.push(Grant { field: "external_action".into(), scope: "task".into() });
    approve(&mut rec);
    approval_allows_execute(&rec).unwrap();
    save(&path, &rec);
    let model = ListModel {
        calls: std::sync::Mutex::new(vec![memory_call("bright_data_search", serde_json::json!({"query": "Rust ureq documentation"}))]),
    };
    let err = advance(&root, &path, &fabric, 10, &model).unwrap_err();
    assert!(err.message().contains("does not cover"), "{err}");
    assert!(!root.join("research.md").exists());
    assert!(!load(&path).log.contains("test-token-value"));
}

#[test]
fn approved_extract_url_does_not_allow_another() {
    let (_tmp, fabric, path) = setup();
    let root = path.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    std::fs::write(fabric.join("secrets.toml"), "brightdata_api_token = \"test-token-value\"\n").unwrap();
    let approved_url = serde_json::json!({"url": "https://docs.rs/ureq"});
    let mut plan = meta(&["bright_data_extract"], vec![check_file()], Vec::new());
    tools_contract::bind_action(&mut plan, "bright_data_extract", &approved_url).unwrap();
    let mut rec = load(&path);
    rec.state = State::InProgress;
    rec.step = Some(Step::Execute);
    rec.plan_meta = Some(plan);
    rec.grants.granted.push(Grant { field: "external_action".into(), scope: "task".into() });
    approve(&mut rec);
    approval_allows_execute(&rec).unwrap();
    save(&path, &rec);
    let model = ListModel {
        calls: std::sync::Mutex::new(vec![memory_call("bright_data_extract", serde_json::json!({"url": "https://example.com/other"}))]),
    };
    let err = advance(&root, &path, &fabric, 10, &model).unwrap_err();
    assert!(err.message().contains("does not cover"), "{err}");
    assert!(!root.join("research.md").exists());
    assert!(!load(&path).log.contains("test-token-value"));
}

#[test]
fn execute_body_omits_unapproved_tools() {
    let approved = vec!["read_file".to_string()];
    let callable = tools_contract::model_callable(&tools_contract::SponsorKeys::empty(), &[], &approved);
    let advertised: Vec<AdvertisedTool> = tools_contract::to_advertised(&callable);
    let body = model::execute_body("claude-sonnet-5-5", "plan", &advertised);
    let names: Vec<_> = body["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["read_file"]);
    assert!(!tools_contract::grant_authorizes(GrantClass::LocalRead, GrantClass::ExternalUpload));
}

#[test]
fn saved_budget_changes_a_later_task() {
    let (_tmp, fabric, path_a) = setup();
    let root = path_a.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    let budget = "Stay under $100 for internship supplies";
    let id = fabr_agent::connectors::memory::memory_id(budget);
    let mut rec = load(&path_a);
    rec.state = State::InProgress;
    rec.step = Some(Step::Execute);
    rec.spec = "Remember the internship supply cap".into();
    rec.plan = "1. Propose and confirm the cap".into();
    rec.plan_meta = Some(meta(&["propose_memory", "confirm_memory"], vec![check_file()], Vec::new()));
    save(&path_a, &rec);
    let model_a = ListModel {
        calls: std::sync::Mutex::new(vec![
            memory_call("propose_memory", serde_json::json!({"text": budget, "source": "explicit"})),
            memory_call("confirm_memory", serde_json::json!({"id": id})),
        ]),
    };
    advance(&root, &path_a, &fabric, 10, &model_a).unwrap();
    let task_a = load(&path_a);
    assert!(task_a.log.contains("propose_memory"), "{}", task_a.log);
    assert!(task_a.log.contains("confirm_memory"), "{}", task_a.log);

    let path_b = open_reminder(&root, "task b desk").unwrap();
    let mut rec_b = load(&path_b);
    rec_b.state = State::InProgress;
    rec_b.step = Some(Step::Execute);
    rec_b.spec = "Find a desk setup".into();
    rec_b.plan = "1. Recall the supply preference".into();
    rec_b.plan_meta = Some(meta(&["recall_preferences"], Vec::new(), Vec::new()));
    save(&path_b, &rec_b);
    let query = "internship";
    assert!(!query.contains("$100"));
    let model_b = ListModel { calls: std::sync::Mutex::new(vec![memory_call("recall_preferences", serde_json::json!({"query": query}))]) };
    advance(&root, &path_b, &fabric, 10, &model_b).unwrap();
    let task_b = load(&path_b);
    assert!(task_b.log.contains("source=local"), "{}", task_b.log);
    assert!(task_b.log.contains("$100"), "{}", task_b.log);
    assert!(!task_b.spec.contains("$100"));
    assert!(tools_contract::configured_tools(&tools_contract::SponsorKeys::empty()).iter().all(|tool| tool.name != "moss_upload"));
}
