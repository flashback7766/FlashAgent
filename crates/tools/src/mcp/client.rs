//! MCP client over stdio JSON-RPC 2.0.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;

use super::protocol::{
    CallToolParams, CallToolResult, InitializeParams, InitializeResult, JsonRpcError,
    JsonRpcRequest, JsonRpcResponse, McpServerInfo, McpTool, ToolsListResult,
};

const STDERR_RING_BUFFER_SIZE: usize = 100;
const STDERR_LINE_BYTES: usize = 4096;

type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, JsonRpcError>>>>>;

/// Drain the whole line, but never grow a protocol/log buffer past its cap.
async fn read_line_capped(
    reader: &mut (impl AsyncBufReadExt + Unpin),
    raw: &mut Vec<u8>,
    cap: usize,
    mut on_truncated: impl FnMut(),
) -> std::io::Result<(usize, bool)> {
    let mut total = 0usize;
    let mut notified = false;
    loop {
        let bytes = reader.fill_buf().await?;
        if bytes.is_empty() {
            return Ok((total, total > raw.len()));
        }
        let end = bytes.iter().position(|b| *b == b'\n').map(|at| at + 1);
        let used = end.unwrap_or(bytes.len());
        let keep = used.min(cap.saturating_sub(raw.len()));
        raw.extend_from_slice(&bytes[..keep]);
        if keep < used && !notified {
            on_truncated();
            notified = true;
        }
        total = total.saturating_add(used);
        reader.consume(used);
        if end.is_some() {
            return Ok((total, total > raw.len()));
        }
    }
}

fn oversized_frame(pending: &PendingMap) {
    let error = JsonRpcError {
        code: -32000,
        message: format!("MCP stdout frame exceeded {} bytes and was truncated; the server may have done it anyway, so check before calling it again", crate::MAX_LINE_BYTES),
        data: None,
    };
    for tx in pending.lock().drain().map(|(_, tx)| tx) {
        let _ = tx.send(Err(error.clone()));
    }
}

fn record_stderr(ring: &Mutex<VecDeque<String>>, raw: &[u8], truncated: bool) {
    let mut line = String::from_utf8_lossy(raw).trim_end_matches(['\r', '\n']).to_string();
    if truncated {
        line.push_str("...[truncated stderr line]");
    }
    let mut ring = ring.lock();
    let mut bytes: usize = ring.iter().map(String::len).sum();
    while ring.len() >= STDERR_RING_BUFFER_SIZE || bytes + line.len() > crate::MAX_OUTPUT_BYTES {
        let Some(old) = ring.pop_front() else { break };
        bytes -= old.len();
    }
    ring.push_back(line);
}

pub struct McpClient {
    name: String,
    command: String,
    server_info: RwLock<Option<McpServerInfo>>,
    tools: RwLock<Vec<McpTool>>,
    next_id: AtomicU64,
    pending: PendingMap,
    stdin_tx: tokio::sync::mpsc::UnboundedSender<String>,
    stderr_lines: Arc<Mutex<VecDeque<String>>>,
    child: Arc<tokio::sync::Mutex<Option<Child>>>,
    /// Child PID while running (0 once killed/reaped), used for process-group cleanup.
    pid: AtomicU32,
    /// Background I/O pump tasks (stdin writer, stdout reader, stderr reader).
    io_tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl Drop for McpClient {
    fn drop(&mut self) {
        self.kill_process_group();
        self.abort_io_tasks();
        if let Ok(mut guard) = self.child.try_lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.start_kill();
            }
        }
        self.pending.lock().clear();
    }
}

struct Outstanding<'a> {
    client: &'a McpClient,
    id: u64,
    answered: bool,
}

impl Drop for Outstanding<'_> {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        self.client.pending.lock().remove(&self.id);
        let _ = self.client.notify(
            "notifications/cancelled",
            Some(serde_json::json!({ "requestId": self.id, "reason": "cancelled by client" })),
        );
    }
}

impl McpClient {
    pub fn spawn(
        name: impl Into<String>,
        command: impl Into<String>,
        args: &[String],
        env: &HashMap<String, String>,
        cwd: &Path,
    ) -> Result<Arc<Self>, String> {
        let name_str = name.into();
        let cmd_str = command.into();

        let mut cmd = Command::new(crate::shell::find_program(&cmd_str));
        cmd.args(args);
        cmd.envs(env);
        cmd.current_dir(cwd);
        cmd.stdin(Stdio::piped());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        cmd.kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn MCP server '{}' ({cmd_str}): {e}", name_str))?;
        let pid = child.id().unwrap_or(0);

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| format!("Failed to capture stdin for MCP server '{}'", name_str))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| format!("Failed to capture stdout for MCP server '{}'", name_str))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| format!("Failed to capture stderr for MCP server '{}'", name_str))?;

        let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let stderr_lines = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_RING_BUFFER_SIZE)));

        let stdin_task = tokio::spawn(async move {
            let mut writer = tokio::io::BufWriter::new(stdin);
            while let Some(line) = stdin_rx.recv().await {
                if writer.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if writer.write_all(b"\n").await.is_err() {
                    break;
                }
                if writer.flush().await.is_err() {
                    break;
                }
            }
        });

        let pending_clone = pending.clone();
        let reply_tx = stdin_tx.clone();
        let stdout_task = tokio::spawn(async move {
            // Bytes, not `lines()`: one line that is not UTF-8 ended the loop for
            // good and every later reply timed out.
            let mut reader = BufReader::new(stdout);
            let mut raw = Vec::new();
            loop {
                raw.clear();
                let truncated = match read_line_capped(&mut reader, &mut raw, crate::MAX_LINE_BYTES, || oversized_frame(&pending_clone)).await {
                    Ok((0, _)) | Err(_) => break,
                    Ok((_, truncated)) => truncated,
                };
                if truncated {
                    continue;
                }
                let line = String::from_utf8_lossy(&raw);
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                // Server-to-client traffic carries `method`. Its ids are in the server's id
                // space and must never match our pending requests.
                if let Some(method) = msg.get("method").and_then(Value::as_str) {
                    if let Some(id) = msg.get("id").cloned() {
                        let reply = if method == "ping" {
                            serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                        } else {
                            serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": { "code": -32601, "message": format!("method not supported by client: {method}") }
                            })
                        };
                        let _ = reply_tx.send(reply.to_string());
                    }
                    continue;
                }

                if let Ok(resp) = serde_json::from_value::<JsonRpcResponse>(msg) {
                    if let Some(id_val) = resp.id {
                        let id_opt = id_val
                            .as_u64()
                            .or_else(|| id_val.as_i64().and_then(|i| u64::try_from(i).ok()));
                        if let Some(id) = id_opt {
                            if let Some(tx) = pending_clone.lock().remove(&id) {
                                if let Some(err) = resp.error {
                                    let _ = tx.send(Err(err));
                                } else {
                                    let res = resp.result.unwrap_or(Value::Null);
                                    let _ = tx.send(Ok(res));
                                }
                            }
                        }
                    }
                }
            }
            // The server is gone: nothing will answer, so no call waits out its timeout.
            pending_clone.lock().clear();
        });

        let stderr_ring = stderr_lines.clone();
        let stderr_task = tokio::spawn(async move {
            // Kept reading past a line in another code page, or the server's
            // later writes would hit a closed pipe.
            let mut reader = BufReader::new(stderr);
            let mut raw = Vec::new();
            loop {
                raw.clear();
                let truncated = match read_line_capped(&mut reader, &mut raw, STDERR_LINE_BYTES, || {}).await {
                    Ok((0, _)) | Err(_) => break,
                    Ok((_, truncated)) => truncated,
                };
                record_stderr(&stderr_ring, &raw, truncated);
            }
        });

        Ok(Arc::new(Self {
            name: name_str,
            command: cmd_str,
            server_info: RwLock::new(None),
            tools: RwLock::new(Vec::new()),
            next_id: AtomicU64::new(1),
            pending,
            stdin_tx,
            stderr_lines,
            child: Arc::new(tokio::sync::Mutex::new(Some(child))),
            pid: AtomicU32::new(pid),
            io_tasks: Mutex::new(vec![stdin_task, stdout_task, stderr_task]),
        }))
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn tools(&self) -> Vec<McpTool> {
        self.tools.read().clone()
    }

    pub(super) fn tool_names(&self) -> Vec<String> {
        self.tools.read().iter().map(|tool| tool.name.clone()).collect()
    }

    pub fn server_info(&self) -> Option<McpServerInfo> {
        self.server_info.read().clone()
    }

    pub fn recent_stderr(&self) -> Vec<String> {
        self.stderr_lines.lock().iter().cloned().collect()
    }

    async fn request(&self, method: &str, params: Option<Value>, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let req = JsonRpcRequest::new_request(id, method, params);
        let json_str = serde_json::to_string(&req).map_err(|e| format!("Serialization error: {e}"))?;

        let (tx, rx) = oneshot::channel();
        self.pending.lock().insert(id, tx);
        // Dropping this before a response (timeout, cancelled turn) forgets the
        // request and tells the server.
        let mut outstanding = Outstanding { client: self, id, answered: false };

        self.stdin_tx
            .send(json_str)
            .map_err(|_| format!("MCP server '{}' stdin channel closed", self.name))?;

        let result = match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(val))) => Ok(val),
            Ok(Ok(Err(err))) => Err(crate::truncate_output(format!("MCP error (code {}): {}", err.code, err.message))),
            Ok(Err(_)) => Err(format!("MCP server '{}' closed response channel", self.name)),
            Err(_) => {
                // A call that timed out may have happened on the server anyway.
                let after = if method == "tools/call" { "; the server may have done it anyway, so check before calling it again" } else { "" };
                return Err(format!("MCP request '{method}' to '{}' timed out after {:?}{after}", self.name, timeout));
            }
        };
        outstanding.answered = true;
        result
    }

    fn notify(&self, method: &str, params: Option<Value>) -> Result<(), String> {
        let req = JsonRpcRequest::new_notification(method, params);
        let json_str = serde_json::to_string(&req).map_err(|e| format!("Serialization error: {e}"))?;
        self.stdin_tx
            .send(json_str)
            .map_err(|_| format!("MCP server '{}' stdin channel closed", self.name))
    }

    /// `initialize`, `notifications/initialized`, then `tools/list`.
    /// On failure, tears down the child process group and I/O tasks so a failed
    /// startup never leaks processes or tasks (while keeping captured stderr).
    pub async fn initialize(&self, timeout: Duration) -> Result<InitializeResult, String> {
        let res = self.initialize_inner(timeout).await;
        if res.is_err() {
            self.kill().await;
        }
        res
    }

    async fn initialize_inner(&self, timeout: Duration) -> Result<InitializeResult, String> {
        let params = serde_json::to_value(InitializeParams::default())
            .map_err(|e| format!("Invalid init params: {e}"))?;

        let res_val = self.request("initialize", Some(params), timeout).await?;
        let init_result: InitializeResult = serde_json::from_value(res_val)
            .map_err(|e| format!("Invalid initialize response: {e}"))?;

        *self.server_info.write() = Some(init_result.server_info.clone());

        let _ = self.notify("notifications/initialized", None);

        if let Err(why) = self.refresh_tools(timeout).await {
            // A server that answered initialize but cannot list its tools is not
            // up: saying so beats an "Active" server with no tools and no reason.
            return Err(format!("tools/list failed: {why}"));
        }

        Ok(init_result)
    }

    /// Follows pagination.
    pub async fn refresh_tools(&self, timeout: Duration) -> Result<Vec<McpTool>, String> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        // Bounded: a server that keeps returning cursors must not spin us.
        for _ in 0..32 {
            let params = match &cursor {
                Some(c) => serde_json::json!({ "cursor": c }),
                None => serde_json::json!({}),
            };
            let res_val = self.request("tools/list", Some(params), timeout).await?;
            let page: ToolsListResult = serde_json::from_value(res_val)
                .map_err(|e| format!("Invalid tools/list response: {e}"))?;
            tools.extend(page.tools);
            match page.next_cursor {
                Some(next) if !next.is_empty() => cursor = Some(next),
                _ => break,
            }
        }
        *self.tools.write() = tools.clone();
        Ok(tools)
    }

    pub async fn call_tool(
        &self,
        tool_name: &str,
        arguments: Option<Value>,
        timeout: Duration,
    ) -> Result<CallToolResult, String> {
        let params = CallToolParams {
            name: tool_name.to_string(),
            arguments,
        };
        let p_val = serde_json::to_value(params).map_err(|e| format!("Failed to serialize tool params: {e}"))?;

        let res_val = self.request("tools/call", Some(p_val), timeout).await?;
        let call_res: CallToolResult = serde_json::from_value(res_val)
            .map_err(|e| format!("Invalid tools/call response: {e}"))?;

        Ok(call_res)
    }

    /// Also measures round-trip latency.
    pub async fn ping(&self, timeout: Duration) -> Result<Duration, String> {
        let start = std::time::Instant::now();
        self.request("ping", None, timeout).await?;
        Ok(start.elapsed())
    }

    fn kill_process_group(&self) {
        let pid = self.pid.swap(0, Ordering::SeqCst);
        if pid != 0 {
            crate::shell::kill_pid_tree(pid);
        }
    }

    fn abort_io_tasks(&self) {
        for handle in self.io_tasks.lock().drain(..) {
            handle.abort();
        }
    }

    pub async fn is_alive(&self) -> bool {
        let mut guard = self.child.lock().await;
        if let Some(child) = guard.as_mut() {
            matches!(child.try_wait(), Ok(None))
        } else {
            false
        }
    }

    pub async fn kill(&self) {
        self.kill_process_group();
        self.abort_io_tasks();
        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            let _ = child.kill().await;
        }
        self.pending.lock().clear();
    }
}



// The mock servers are bash scripts.
#[cfg(all(test, unix))]
mod tests {
    use super::*;


    #[tokio::test]
    async fn capped_mcp_lines_are_drained_and_the_next_frame_is_preserved() {
        let input = b"a very long stdout frame\nnext\n";
        let mut reader = BufReader::with_capacity(3, &input[..]);
        let mut raw = Vec::new();
        let (_, truncated) = read_line_capped(&mut reader, &mut raw, 5, || {}).await.unwrap();
        assert!(truncated);
        assert_eq!(raw, b"a ver");
        raw.clear();
        assert_eq!(read_line_capped(&mut reader, &mut raw, 5, || {}).await.unwrap(), (5, false));
        assert_eq!(raw, b"next\n");
    }

    #[tokio::test]
    async fn an_oversized_mcp_stdout_frame_fails_pending_requests_with_a_note() {
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = oneshot::channel();
        pending.lock().insert(1, tx);
        oversized_frame(&pending);
        let error = rx.await.unwrap().unwrap_err();
        assert!(error.message.contains("truncated") && error.message.contains("may have done it anyway"));
        assert!(pending.lock().is_empty());
    }

    #[test]
    fn stderr_is_bounded_by_bytes_as_well_as_lines() {
        let ring = Mutex::new(VecDeque::new());
        let raw = vec![b'x'; STDERR_LINE_BYTES];
        for _ in 0..STDERR_RING_BUFFER_SIZE + 10 {
            record_stderr(&ring, &raw, true);
        }
        let ring = ring.lock();
        assert!(ring.len() <= STDERR_RING_BUFFER_SIZE);
        assert!(ring.iter().map(String::len).sum::<usize>() <= crate::MAX_OUTPUT_BYTES);
        assert!(ring.iter().all(|line| line.contains("truncated stderr")));
    }

    #[tokio::test]
    async fn server_initiated_request_is_answered_and_never_resolves_ours() {
        // The server sends its own request with id 1, the same as our `initialize`.
        // It must get an error reply, and our request must wait for the real response.
        let mock_script = r#"
read -r line
echo '{"jsonrpc":"2.0","id":1,"method":"roots/list"}'
read -r reply
case "$reply" in *'"error"'*) ;; *) exit 3;; esac
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"strict","version":"2"}}}'
while IFS= read -r line; do
  case "$line" in *tools/list*) echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"q","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]}}';; esac
done
"#;
        let client = McpClient::spawn(
            "strict",
            "bash",
            &["-c".to_string(), mock_script.to_string()],
            &HashMap::new(),
            Path::new("."),
        )
        .expect("spawn mock");
        let init = client.initialize(Duration::from_secs(5)).await.expect("initialize");
        assert_eq!(init.server_info.name, "strict");
        let tools = client.tools();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].annotations.as_ref().and_then(|a| a.read_only), Some(true), "readOnlyHint must be parsed");
        client.kill().await;
    }

    #[tokio::test]
    async fn test_mcp_client_spawn_and_communication() {
        let mock_script = r#"
while IFS= read -r line; do
    if [[ "$line" =~ "initialize" ]]; then
        echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"mock-server","version":"1.0.0"}}}'
    elif [[ "$line" =~ "tools/list" ]]; then
        echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"test_tool","description":"A test tool","inputSchema":{"type":"object"}}]}}'
    elif [[ "$line" =~ "tools/call" ]]; then
        echo '{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"hello from mock"}],"isError":false}}'
    fi
done
"#;

        let client = McpClient::spawn(
            "mock",
            "bash",
            &["-c".to_string(), mock_script.to_string()],
            &HashMap::new(),
            Path::new("."),
        )
        .expect("spawn mock");

        let init = client.initialize(Duration::from_secs(30)).await.expect("initialize");
        assert_eq!(init.server_info.name, "mock-server");

        let tools = client.tools();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "test_tool");

        let result = client.call_tool("test_tool", None, Duration::from_secs(30)).await.expect("call_tool");
        assert_eq!(result.plain_text(), "hello from mock");

        client.kill().await;
    }

    #[tokio::test]
    async fn a_call_that_times_out_is_said_to_maybe_have_happened() {
        // Answers the handshake, then never answers a call.
        let mock_script = r#"
while IFS= read -r line; do
    if [[ "$line" =~ "initialize" ]]; then
        echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"slow","version":"1"}}}'
    elif [[ "$line" =~ "tools/list" ]]; then
        echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"deploy","inputSchema":{"type":"object"}}]}}'
    fi
done
"#;
        let client = McpClient::spawn("slow", "bash", &["-c".to_string(), mock_script.to_string()], &HashMap::new(), Path::new("."))
            .expect("spawn mock");
        client.initialize(Duration::from_secs(30)).await.expect("initialize");
        let err = client.call_tool("deploy", None, Duration::from_millis(200)).await.unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        assert!(err.contains("may have done it anyway"), "{err}");
        client.kill().await;
    }
}
