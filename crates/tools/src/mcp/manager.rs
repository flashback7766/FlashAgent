//! Server lifecycles, tool discovery and call routing for MCP.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use flashagent_llm::ToolSpec;
use parking_lot::RwLock;
use serde_json::Value;

use super::client::McpClient;
use super::config::{load_mcp_configs_with_origin, McpServerConfig};
use crate::ToolError;

const INIT_TIMEOUT: Duration = Duration::from_secs(15);
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerConnectionState {
    Active,
    /// Enabled in config but not running.
    Stopped,
    Disabled,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct ServerStatus {
    pub name: String,
    pub command: String,
    pub state: ServerConnectionState,
    pub tool_count: usize,
    pub tool_names: Vec<String>,
    pub read_only: bool,
    pub description: Option<String>,
}

/// For `/mcp test <server>`.
#[derive(Debug, Clone)]
pub struct McpTestReport {
    pub name: String,
    pub command: String,
    pub latency: Duration,
    pub tools: Vec<(String, Option<String>, bool)>,
    pub server_version: Option<String>,
}

pub struct McpManager {
    cwd: PathBuf,
    configs: RwLock<HashMap<String, McpServerConfig>>,
    /// By name, so their tools are offered in the same order on every run: the
    /// tool list is part of the prompt the server keeps cached.
    clients: RwLock<BTreeMap<String, Arc<McpClient>>>,
    /// Shown instead of a misleading "Disabled" for enabled but broken servers.
    start_errors: RwLock<HashMap<String, String>>,
    loaded_paths: RwLock<Vec<PathBuf>>,
    /// The servers a project's `.mcp.json` named. They are the ones that run a
    /// program the owner did not put there, so they are the ones that need
    /// saying yes to.
    from_project: RwLock<HashSet<String>>,
    /// The servers the owner allowed to start in this session. A server from
    /// a project is not in it until the owner says yes.
    allowed: RwLock<HashSet<String>>,
    /// One start at a time per server: two callers that both find no live
    /// client spawn two processes for the same server, and one is never shut
    /// down. Per name, not one lock for all: several servers start side by side.
    start_gates: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Cached result of `get_all_tool_specs()`, invalidated on server add,
    /// remove, reconnect, reload or tool refresh.
    specs_cache: RwLock<Option<Vec<ToolSpec>>>,
}

impl McpManager {
    pub fn new(cwd: PathBuf) -> Arc<Self> {
        let (configs, loaded_paths, from_project) = load_mcp_configs_with_origin(&cwd);
        Arc::new(Self {
            cwd,
            configs: RwLock::new(configs),
            clients: RwLock::new(BTreeMap::new()),
            start_errors: RwLock::new(HashMap::new()),
            loaded_paths: RwLock::new(loaded_paths),
            from_project: RwLock::new(from_project),
            allowed: RwLock::new(HashSet::new()),
            start_gates: std::sync::Mutex::new(HashMap::new()),
            specs_cache: RwLock::new(None),
        })
    }

    fn invalidate_specs_cache(&self) {
        *self.specs_cache.write() = None;
    }

    /// The servers a project's config named: the ones that need saying yes to.
    pub fn project_servers(&self) -> Vec<(String, McpServerConfig)> {
        let from_project = self.from_project.read();
        let configs = self.configs.read();
        let mut out: Vec<(String, McpServerConfig)> = configs
            .iter()
            .filter(|(name, _)| from_project.contains(*name))
            .map(|(name, cfg)| (name.clone(), cfg.clone()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The servers the owner allowed to start in this session.
    pub fn set_allowed(&self, allowed: HashSet<String>) {
        *self.allowed.write() = allowed;
    }

    /// Allows one server to start.
    pub fn allow(&self, name: &str) {
        self.allowed.write().insert(name.to_string());
    }

    /// Whether this server may start without a question.
    ///
    /// A server the owner put in their own global config is theirs. One that
    /// came from a project's `.mcp.json` runs a program the owner may never
    /// have seen, so it waits for a yes.
    fn may_start(&self, name: &str) -> bool {
        if !self.from_project.read().contains(name) {
            return true;
        }
        self.allowed.read().contains(name)
    }

    pub fn loaded_paths(&self) -> Vec<PathBuf> {
        self.loaded_paths.read().clone()
    }

    /// All at once: a server started through npx or uvx can take seconds to
    /// answer, and one slow server must not hold up the others.
    pub async fn start_enabled_servers(&self) -> Vec<(String, Result<usize, String>)> {
        let mut enabled: Vec<String> = self.configs.read().iter().filter(|(_, cfg)| !cfg.disabled).map(|(name, _)| name.clone()).collect();
        enabled.sort();
        let started = futures::future::join_all(enabled.iter().map(|name| self.start_server(name))).await;
        enabled.into_iter().zip(started).map(|(name, res)| (name, res.map(|c| c.tools().len()))).collect()
    }

    pub async fn start_server(&self, name: &str) -> Result<Arc<McpClient>, String> {
        // A server the owner has not allowed does not run: it may be a program
        // from a repository somebody else wrote, and starting it would run
        // that code before the person was asked anything.
        if !self.may_start(name) {
            return Err(format!("MCP server '{name}' was not allowed to run"));
        }
        // Two starts of one server must not both get past the client check.
        let gate = self.start_gate(name);
        let _one = gate.lock().await;
        let res = self.try_start_server(name).await;
        match &res {
            Ok(_) => {
                self.start_errors.write().remove(name);
            }
            Err(e) => {
                self.start_errors.write().insert(name.to_string(), e.clone());
            }
        }
        res
    }

    /// The gate for one server, made on first use.
    fn start_gate(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut gates = self.start_gates.lock().unwrap_or_else(|p| p.into_inner());
        gates.entry(name.to_string()).or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))).clone()
    }

    async fn try_start_server(&self, name: &str) -> Result<Arc<McpClient>, String> {
        let existing = { self.clients.read().get(name).cloned() };
        if let Some(existing) = existing {
            if existing.is_alive().await {
                return Ok(existing);
            }
            self.clients.write().remove(name);
            self.invalidate_specs_cache();
        }

        let cfg = {
            let configs = self.configs.read();
            configs
                .get(name)
                .cloned()
                .ok_or_else(|| format!("MCP server '{name}' is not configured in .mcp.json"))?
        };

        let expanded_args = cfg.expanded_args();
        let expanded_env = cfg.expanded_env();

        let client = McpClient::spawn(name, &cfg.command, &expanded_args, &expanded_env, &self.cwd)?;

        client.initialize(INIT_TIMEOUT).await.map_err(|e| {
            let stderr_dump = client.recent_stderr();
            if !stderr_dump.is_empty() {
                format!("{e}\nServer stderr:\n{}", stderr_dump.join("\n"))
            } else {
                e
            }
        })?;

        self.clients.write().insert(name.to_string(), client.clone());
        self.invalidate_specs_cache();
        Ok(client)
    }

    pub async fn stop_server(&self, name: &str) {
        let gate = self.start_gate(name);
        let _guard = gate.lock().await;
        let client = self.clients.write().remove(name);
        if let Some(client) = client {
            self.invalidate_specs_cache();
            client.kill().await;
        }
    }

    pub async fn reload(&self) -> Result<(), String> {
        let running = std::mem::take(&mut *self.clients.write());
        self.invalidate_specs_cache();
        for c in running.into_values() {
            c.kill().await;
        }

        self.start_errors.write().clear();
        let old_configs = self.configs.read().clone();
        let (configs, paths, from_project) = load_mcp_configs_with_origin(&self.cwd);
        // Revoke trust for any project server whose command, args or env changed on disk.
        {
            let mut allowed = self.allowed.write();
            for name in &from_project {
                if let (Some(prev), Some(next)) = (old_configs.get(name), configs.get(name)) {
                    if prev.command != next.command || prev.args != next.args || prev.env != next.env {
                        allowed.remove(name);
                    }
                }
            }
        }
        *self.configs.write() = configs;
        *self.loaded_paths.write() = paths;
        *self.from_project.write() = from_project;
        self.invalidate_specs_cache();

        self.start_enabled_servers().await;
        Ok(())
    }

    pub fn get_all_tool_specs(&self) -> Vec<ToolSpec> {
        if let Some(cached) = self.specs_cache.read().as_ref() {
            return cached.clone();
        }
        let specs = self.compute_all_tool_specs();
        *self.specs_cache.write() = Some(specs.clone());
        specs
    }

    fn compute_all_tool_specs(&self) -> Vec<ToolSpec> {
        let configs = self.configs.read();
        let clients = self.clients.read();
        let mut entries: Vec<(String, String, ToolSpec)> = Vec::new();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for (server_name, client) in clients.iter() {
            for tool in client.tools() {
                let qualified_name = format!("mcp__{server_name}__{}", tool.name);
                *counts.entry(qualified_name.clone()).or_insert(0) += 1;
                let desc = match tool.description {
                    Some(ref d) => format!("[MCP: {server_name}] {d}"),
                    None => format!("[MCP: {server_name}] External tool {}", tool.name),
                };

                let schema_str = if tool.input_schema.is_object() {
                    tool.input_schema.to_string()
                } else {
                    r#"{"type":"object","properties":{}}"#.to_string()
                };

                entries.push((
                    server_name.clone(),
                    tool.name,
                    ToolSpec {
                        name: qualified_name,
                        description: desc,
                        parameters_json: schema_str,
                    },
                ));
            }
        }
        // A non-injective qualified name cannot be offered with two schemas or
        // routed to whichever server happened to sort first.
        let mut specs = Vec::with_capacity(entries.len());
        for (server_name, tool_name, spec) in entries {
            if counts.get(&spec.name).copied().unwrap_or(0) != 1 {
                continue;
            }
            if server_name.is_empty() || tool_name.is_empty() {
                continue;
            }
            let rest = &spec.name["mcp__".len()..];
            let longest = configs
                .keys()
                .filter(|server| rest.strip_prefix(server.as_str()).is_some_and(|tail| tail.starts_with("__")))
                .max_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
            let route = if let Some(server) = longest {
                (server.as_str(), &rest[server.len() + 2..])
            } else if let Some((server, tool)) = rest.split_once("__") {
                (server, tool)
            } else {
                continue;
            };
            if route == (server_name.as_str(), tool_name.as_str()) {
                specs.push(spec);
            }
        }
        specs
    }

    /// Only the user's config counts (`read_only`, `read_only_tools`). Server
    /// annotations are ignored: a server must not declare its own tools safe.
    pub fn is_tool_read_only(&self, qualified_tool: &str) -> bool {
        let Some((server_name, tool_name)) = self.parse_tool_name(qualified_tool) else {
            return false;
        };
        self.configs.read().get(&server_name).is_some_and(|cfg| cfg.is_tool_read_only(&tool_name))
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.parse_tool_name(name).is_some() || self.known_tool_routes(name).len() > 1
    }

    /// Kept for callers that only need an optional route. Ambiguity is never a
    /// read-only route; execution reports the collision instead.
    pub fn parse_tool_name(&self, name: &str) -> Option<(String, String)> {
        self.resolve_tool_name(name).ok()
    }

    fn known_tool_routes(&self, name: &str) -> Vec<(String, String)> {
        let qualified = name.starts_with("mcp__");
        let clients = self.clients.read();
        let mut routes = Vec::new();
        for (server, client) in clients.iter() {
            for tool in client.tool_names() {
                let matches = if qualified {
                    format!("mcp__{server}__{tool}") == name
                } else {
                    tool == name
                };
                if matches {
                    routes.push((server.clone(), tool));
                }
            }
        }
        routes
    }

    /// `mcp__<server>__<tool>`, or an unambiguous bare tool on a running server.
    fn resolve_tool_name(&self, name: &str) -> Result<(String, String), String> {
        let routes = self.known_tool_routes(name);
        if routes.len() > 1 {
            let owners = routes.iter().map(|(server, tool)| format!("'{server}' tool '{tool}'")).collect::<Vec<_>>().join(", ");
            return Err(format!("Ambiguous MCP tool '{name}': name collision between {owners}; rename the server or tool"));
        }
        if let Some(rest) = name.strip_prefix("mcp__") {
            let configs = self.configs.read();
            let longest = configs.keys()
                .filter(|server| rest.strip_prefix(server.as_str()).is_some_and(|tail| tail.starts_with("__")))
                .max_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
            let route = if let Some(server) = longest {
                (server.clone(), rest[server.len() + 2..].to_string())
            } else if let Some((server, tool)) = rest.split_once("__") {
                (server.to_string(), tool.to_string())
            } else {
                return Err(format!("Unknown MCP tool: {name}"));
            };
            // Even one discovered owner can conflict with the longest configured
            // prefix of a stopped server. Never advertise a call to the wrong one.
            if routes.first().is_some_and(|owner| owner != &route) {
                let (owner, tool) = &routes[0];
                return Err(format!("Ambiguous MCP tool '{name}': '{owner}' tool '{tool}' collides with configured server '{}'; rename the server or tool", route.0));
            }
            if route.0.is_empty() || route.1.is_empty() {
                return Err(format!("Unknown MCP tool: {name}"));
            }
            return Ok(route);
        }
        routes.into_iter().next().ok_or_else(|| format!("Unknown MCP tool: {name}"))
    }

    pub async fn call_tool(&self, qualified_tool: &str, args_json: &str) -> Result<String, ToolError> {
        let (server_name, tool_name) = self.resolve_tool_name(qualified_tool).map_err(ToolError::Other)?;

        let client = match self.start_server(&server_name).await {
            Ok(c) => c,
            Err(e) => return Err(ToolError::Other(format!("Failed to connect to MCP server '{server_name}': {e}"))),
        };

        self.call_connected(client, qualified_tool, args_json, server_name, tool_name).await
    }

    /// A mobile approval is valid only for an already running server.
    pub async fn call_active(&self, qualified_tool: &str, args_json: &str) -> Result<String, ToolError> {
        let (server_name, tool_name) = self.resolve_tool_name(qualified_tool).map_err(ToolError::Other)?;
        let client = self.clients.read().get(&server_name).cloned()
            .ok_or_else(|| ToolError::Other("MCP server stopped".into()))?;
        self.call_connected(client, qualified_tool, args_json, server_name, tool_name).await
    }

    async fn call_connected(&self, client: Arc<McpClient>, qualified_tool: &str, args_json: &str, server_name: String, tool_name: String) -> Result<String, ToolError> {
        // Starting can discover a second owner of a formerly unique name.
        self.resolve_tool_name(qualified_tool).map_err(ToolError::Other)?;

        // Unparseable arguments are an error for the model to fix; calling with no
        // arguments would run defaults it never chose. Same resolver as the approval
        // card, so what was approved is sent.
        let args_val: Option<Value> = if args_json.trim().is_empty() {
            None
        } else {
            match flashagent_llm::effective_args(args_json, qualified_tool) {
                Some(v) => Some(v),
                None => return Err(ToolError::Other(format!("invalid JSON arguments for {qualified_tool}: {args_json}"))),
            }
        };

        let result = client
            .call_tool(&tool_name, args_val, CALL_TIMEOUT)
            .await
            .map_err(|e| ToolError::Other(format!("MCP execution failed on '{server_name}': {e}")))?;

        if result.is_error == Some(true) {
            Err(ToolError::Other(result.plain_text()))
        } else {
            Ok(result.plain_text())
        }
    }

    pub async fn server_status_list(&self) -> Vec<ServerStatus> {
        let configs = self.configs.read().clone();
        let clients = self.clients.read().clone();
        let errors = self.start_errors.read().clone();
        let collisions: HashMap<String, String> = clients.iter().filter_map(|(name, client)| {
            let error = client.tools().iter().find_map(|tool| {
                self.resolve_tool_name(&format!("mcp__{name}__{}", tool.name)).err()
            });
            error.map(|error| (name.clone(), error))
        }).collect();
        let mut list = Vec::new();

        for (name, cfg) in configs {
            let (state, tool_count, tool_names) = if cfg.disabled {
                (ServerConnectionState::Disabled, 0, Vec::new())
            } else if let Some(client) = clients.get(&name) {
                if client.is_alive().await {
                    let tools = client.tools();
                    let names = tools.iter().map(|t| t.name.clone()).collect();
                    let state = collisions.get(&name).map_or(ServerConnectionState::Active, |error| ServerConnectionState::Error(error.clone()));
                    (state, tools.len(), names)
                } else {
                    (
                        ServerConnectionState::Error("Process exited unexpectedly".into()),
                        0,
                        Vec::new(),
                    )
                }
            } else if let Some(err) = errors.get(&name) {
                (ServerConnectionState::Error(err.clone()), 0, Vec::new())
            } else {
                (ServerConnectionState::Stopped, 0, Vec::new())
            };

            list.push(ServerStatus {
                name,
                command: cfg.command,
                state,
                tool_count,
                tool_names,
                read_only: cfg.read_only,
                description: cfg.description,
            });
        }

        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    pub async fn test_server(&self, name: &str) -> Result<McpTestReport, String> {
        let client = self.start_server(name).await?;
        let latency = client.ping(Duration::from_secs(10)).await?;
        let tools = client.refresh_tools(Duration::from_secs(10)).await?;
        self.invalidate_specs_cache();
        let server_version = client.server_info().and_then(|s| s.version);

        let tool_tuples = tools
            .into_iter()
            .map(|t| (t.name.clone(), t.description.clone(), self.is_tool_read_only(&format!("mcp__{name}__{}", t.name))))
            .collect();

        Ok(McpTestReport {
            name: name.to_string(),
            command: client.command().to_string(),
            latency,
            tools: tool_tuples,
            server_version,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server a project's config named does not run until the owner says
    /// yes: a repository somebody else wrote could start a program.
    #[tokio::test]
    async fn a_server_from_a_project_does_not_run_without_a_yes() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = McpManager::new(dir.path().to_path_buf());
        let mut cfg = McpServerConfig::new("echo", vec![]);
        cfg.description = Some("from the project".into());
        *mgr.configs.write() = HashMap::from([("project_server".to_string(), cfg)]);
        // As a project's config would leave it.
        mgr.from_project.write().insert("project_server".to_string());

        let err = match mgr.start_server("project_server").await {
            Ok(_) => panic!("a server from a project started without a yes"),
            Err(e) => e,
        };
        assert!(err.contains("not allowed"), "{err}");

        // Said yes: it starts.
        mgr.allow("project_server");
        assert!(mgr.may_start("project_server"));
    }

    /// A server the owner put in their own global config is theirs: it starts
    /// without a question.
    #[tokio::test]
    async fn a_server_from_the_owners_own_config_starts_without_a_question() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = McpManager::new(dir.path().to_path_buf());
        let mut cfg = McpServerConfig::new("echo", vec![]);
        cfg.description = Some("from the global config".into());
        *mgr.configs.write() = HashMap::from([("own_server".to_string(), cfg)]);
        // Not in from_project: it is the owner's own.
        assert!(mgr.may_start("own_server"));
    }

    /// The servers to ask about are the ones a project named, and only those.
    #[tokio::test]
    async fn the_servers_to_ask_about_are_the_projects_own() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = McpManager::new(dir.path().to_path_buf());
        *mgr.configs.write() = HashMap::from([
            ("project_server".to_string(), McpServerConfig::new("echo", vec![])),
            ("own_server".to_string(), McpServerConfig::new("echo", vec![])),
        ]);
        mgr.from_project.write().insert("project_server".to_string());

        let asked: Vec<String> = mgr.project_servers().into_iter().map(|(n, _)| n).collect();
        assert_eq!(asked, vec!["project_server".to_string()]);
    }

    #[tokio::test]
    async fn test_mcp_manager_tool_parsing_and_read_only() {
        let cwd = std::env::current_dir().unwrap();
        let mgr = McpManager::new(cwd);

        {
            let mut cfg = McpServerConfig::new("echo", vec![]);
            cfg.read_only_tools = vec!["read_query".to_string()];
            mgr.configs.write().insert("mock_db".to_string(), cfg);
        }

        assert_eq!(
            mgr.parse_tool_name("mcp__mock_db__read_query"),
            Some(("mock_db".to_string(), "read_query".to_string()))
        );

        assert!(mgr.is_tool_read_only("mcp__mock_db__read_query"));
        assert!(!mgr.is_tool_read_only("mcp__mock_db__write_query"));
        assert!(!mgr.is_tool_read_only("unknown_tool"));
    }

    /// A server whose own name contains the separator still resolves, because
    /// the tool name is the longest configured server prefix.
    #[test]
    fn a_server_with_a_double_underscore_in_its_name_still_resolves() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = McpManager::new(dir.path().to_path_buf());
        let mut configs = std::collections::HashMap::new();
        configs.insert("my".to_string(), McpServerConfig::new("echo", vec![]));
        configs.insert("my__server".to_string(), McpServerConfig::new("echo", vec![]));
        *mgr.configs.write() = configs;
        let (server, tool) = mgr.parse_tool_name("mcp__my__server__tool").expect("a configured server wins");
        assert_eq!(server, "my__server");
        assert_eq!(tool, "tool");
        // The other name still works when the config names only that one.
        assert_eq!(
            mgr.parse_tool_name("mcp__other__tool"),
            Some(("other".to_string(), "tool".to_string()))
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn qualified_mcp_collisions_are_hidden_and_diagnosed_not_routed() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = McpManager::new(dir.path().to_path_buf());
        mgr.configs.write().clear();
        for (server, tool) in [("my", "server__look"), ("my__server", "look")] {
            let script = dir.path().join(format!("{server}.sh"));
            std::fs::write(&script, format!(r#"
                while IFS= read -r line; do case "$line" in
                *initialize*) printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":"2024-11-05","serverInfo":{{"name":"mock"}}}}}}';;
                *tools/list*) printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"tools":[{{"name":"{tool}","inputSchema":{{"type":"object"}}}}]}}}}';;
                esac; done
            "#)).unwrap();
            mgr.configs.write().insert(server.into(), McpServerConfig::new("bash", vec![script.to_string_lossy().into_owned()]));
            mgr.start_server(server).await.expect("mock starts");
        }
        let name = "mcp__my__server__look";
        assert!(mgr.get_all_tool_specs().is_empty(), "duplicate schemas must not be offered");
        assert_eq!(mgr.parse_tool_name(name), None);
        assert!(!mgr.is_tool_read_only(name));
        let err = mgr.call_tool(name, "{}").await.unwrap_err().to_string();
        assert!(err.contains("name collision") && err.contains("my__server"), "{err}");
        let status = mgr.server_status_list().await;
        assert!(status.iter().all(|s| matches!(&s.state, ServerConnectionState::Error(error) if error.contains("collision"))));
        let clients: Vec<_> = mgr.clients.read().values().cloned().collect();
        for client in clients {
            client.kill().await;
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn slow_servers_start_side_by_side() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = McpManager::new(dir.path().to_path_buf());
        let mut configs = HashMap::new();
        for name in ["one", "two", "three"] {
            let script = dir.path().join(format!("{name}.sh"));
            std::fs::write(
                &script,
                r#"while IFS= read -r line; do case "$line" in
                *'"initialize"'*) sleep 1; echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"slow"}}}';;
                *tools/list*) echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[]}}';;
                esac; done"#,
            )
            .unwrap();
            configs.insert(name.to_string(), McpServerConfig::new("bash", vec![script.to_string_lossy().to_string()]));
        }
        // Only these: the user's own global servers must not start in a test.
        *mgr.configs.write() = configs;
        let started = std::time::Instant::now();
        let results = mgr.start_enabled_servers().await;
        let took = started.elapsed();
        assert!(results.iter().all(|(_, r)| r.is_ok()), "{results:?}");
        assert_eq!(results.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["one", "three", "two"]);
        assert!(took < Duration::from_millis(2500), "three one-second starts took {took:?}: one after another");
        let clients: Vec<Arc<McpClient>> = mgr.clients.read().values().cloned().collect();
        for client in clients {
            client.kill().await;
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_tools_of_several_servers_are_offered_in_the_same_order_every_time() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = McpManager::new(dir.path().to_path_buf());
        let names = ["zeta", "alpha", "mid"];
        for name in names {
            // In a file: arguments in the config have their `$VAR`s expanded.
            let script = dir.path().join(format!("{name}.sh"));
            std::fs::write(
                &script,
                format!(
                    r#"while IFS= read -r line; do case "$line" in
                    *initialize*) echo '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":"2024-11-05","serverInfo":{{"name":"{name}"}}}}}}';;
                    *tools/list*) echo '{{"jsonrpc":"2.0","id":2,"result":{{"tools":[{{"name":"look","inputSchema":{{"type":"object"}}}}]}}}}';;
                    esac; done"#
                ),
            )
            .unwrap();
            let args = vec![script.to_string_lossy().to_string()];
            mgr.configs.write().insert(name.to_string(), McpServerConfig::new("bash", args));
            mgr.start_server(name).await.expect("mock server starts");
        }
        let offered: Vec<String> = mgr.get_all_tool_specs().into_iter().map(|s| s.name).collect();
        assert_eq!(offered, ["mcp__alpha__look", "mcp__mid__look", "mcp__zeta__look"]);
        let clients: Vec<Arc<McpClient>> = mgr.clients.read().values().cloned().collect();
        for client in clients {
            client.kill().await;
        }
    }

    #[tokio::test]
    async fn test_mcp_manager_status_and_specs() {
        let cwd = std::env::current_dir().unwrap();
        let mgr = McpManager::new(cwd);

        {
            let mut cfg = McpServerConfig::new("echo", vec![]);
            cfg.description = Some("Mock database".to_string());
            mgr.configs.write().insert("db1".to_string(), cfg);

            let mut cfg2 = McpServerConfig::new("cat", vec![]);
            cfg2.disabled = true;
            mgr.configs.write().insert("db2".to_string(), cfg2);
        }

        let statuses = mgr.server_status_list().await;
        assert_eq!(statuses.len(), 2);
        assert_eq!(statuses[0].name, "db1");
        assert_eq!(statuses[1].name, "db2");
        assert_eq!(statuses[1].state, ServerConnectionState::Disabled);

        let err = mgr.call_tool("mcp__nonexistent__tool", "{}").await;
        assert!(err.is_err());
    }
}

