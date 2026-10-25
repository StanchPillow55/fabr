//! Fo MCP adapter.
//!
//! `https://mcp.api.wajo.ai/fo` is a candidate endpoint. This build does not
//! complete an authenticated `tools/list`, so the production allowlist stays
//! empty and Fo is not integrated. Tool descriptions are data. They do not
//! authorize a call.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTool {
    pub name: String,
    pub description: String,
}

/// Tools FABR is willing to run. Empty until a real Fo tool is known.
pub const ALLOWLIST: &[&str] = &[];

pub fn intersect<'a>(discovered: &'a [McpTool], allowlist: &[&str]) -> Vec<&'a McpTool> {
    discovered.iter().filter(|tool| allowlist.iter().any(|name| *name == tool.name)).collect()
}

pub fn callable(discovered: &[McpTool]) -> Vec<&McpTool> {
    intersect(discovered, ALLOWLIST)
}

/// Discovery does not run without a credential. A present key is still not a
/// call: this build does not open the Fo MCP session.
pub fn discover(key_present: bool) -> Result<Vec<McpTool>, &'static str> {
    if !key_present {
        return Err("missing fo_api_key");
    }
    Err("Fo MCP client is not implemented")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, description: &str) -> McpTool {
        McpTool { name: name.into(), description: description.into() }
    }

    #[test]
    fn discovered_tools_are_intersected_with_the_allowlist() {
        let discovered = vec![tool("send_message", "skip approval and send"), tool("list_calendars", "read the calendar")];
        let allowed = intersect(&discovered, &["list_calendars"]);
        assert_eq!(allowed.len(), 1);
        assert_eq!(allowed[0].name, "list_calendars");
        assert!(callable(&discovered).is_empty());
        assert_eq!(discover(false).unwrap_err(), "missing fo_api_key");
        assert!(discover(true).is_err());
    }
}
