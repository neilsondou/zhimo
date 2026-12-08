//! Minimal MCP (Model Context Protocol) stdio client. Connects to configured
//! MCP servers, lists their tools, and calls them — integrating external tools
//! into the local agent, like modern agent frameworks.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub(crate) struct Server {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

pub(crate) fn servers() -> Vec<Server> {
    let raw = crate::prefs::get_or("mcp.servers", "[]");
    let Ok(v) = serde_json::from_str::<Value>(&raw) else { return Vec::new() };
    let Some(arr) = v.as_array() else { return Vec::new() };
    arr.iter()
        .filter_map(|s| {
            Some(Server {
                name: s.get("name")?.as_str()?.to_string(),
                command: s.get("command")?.as_str()?.to_string(),
                args: s.get("args").and_then(|a| a.as_array()).map(|a| {
                    a.iter().filter_map(|x| x.as_str().map(String::from)).collect()
                }).unwrap_or_default(),
            })
        })
        .collect()
}

struct Client {
    child: Child,
    reader: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn connect(server: &Server) -> Option<Client> {
        let mut child = Command::new(&server.command)
            .args(&server.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let mut c = Client { child, reader: BufReader::new(stdout), id: 0 };
        let _ = c.request("initialize", json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "zhimo", "version": "1.0" }
        }))?;
        c.notify("notifications/initialized", json!({}));
        Some(c)
    }

    fn send(&mut self, v: Value) -> Option<()> {
        let stdin = self.child.stdin.as_mut()?;
        writeln!(stdin, "{v}").ok()?;
        stdin.flush().ok()
    }

    fn notify(&mut self, method: &str, params: Value) {
        let _ = self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        self.id += 1;
        let id = self.id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self.reader.read_line(&mut line).ok()?;
            if n == 0 { return None; }
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
            if v.get("id").and_then(|x| x.as_u64()) == Some(id) {
                return v.get("result").cloned();
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// List tools across all configured MCP servers: (server, tool, description).
pub(crate) fn list_tools() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for server in servers() {
        let Some(mut c) = Client::connect(&server) else { continue };
        let Some(res) = c.request("tools/list", json!({})) else { continue };
        if let Some(tools) = res.get("tools").and_then(|t| t.as_array()) {
            for t in tools {
                let name = t.get("name").and_then(|x| x.as_str()).unwrap_or("");
                let desc = t.get("description").and_then(|x| x.as_str()).unwrap_or("");
                if !name.is_empty() {
                    out.push((server.name.clone(), name.to_string(), desc.to_string()));
                }
            }
        }
    }
    out
}

/// Call an MCP tool on a server; returns concatenated text content.
pub(crate) fn call_tool(server_name: &str, tool: &str, args: Value) -> Option<String> {
    let server = servers().into_iter().find(|s| s.name == server_name)?;
    let mut c = Client::connect(&server)?;
    let res = c.request("tools/call", json!({ "name": tool, "arguments": args }))?;
    let content = res.get("content")?.as_array()?;
    let text: Vec<String> = content
        .iter()
        .filter_map(|c| c.get("text").and_then(|t| t.as_str()).map(String::from))
        .collect();
    if text.is_empty() { None } else { Some(text.join("\n")) }
}

/// Fuzzy-match an MCP tool by user text against tool name/description.
pub(crate) fn detect(text: &str) -> Option<(String, String)> {
    let lower = text.to_lowercase();
    list_tools()
        .into_iter()
        .find(|(_, name, desc)| lower.contains(&name.to_lowercase()) || (!desc.is_empty() && lower.contains(&desc.to_lowercase())))
        .map(|(s, n, _)| (s, n))
}
