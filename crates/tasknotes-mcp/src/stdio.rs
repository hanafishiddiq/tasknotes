//! `tasknotes-mcp` over stdio (batch 6, ADR 0018): each JSON-RPC message
//! read on stdin is sent to the Account's `/mcp`, which answers it with the
//! same tools, schemas and envelopes, and each answer is written on stdout.
//! The process keeps no data and no session of its own: since Ticket 03 an
//! Agent Key is the only way in.

use std::io::{BufRead, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tasknotes_cli::remote::{Account, Reply};

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";

/// Sends one message to `/mcp` with these headers; the Account's reply.
pub type Post<'a> = dyn FnMut(&[u8], &[(&str, &str)]) -> Result<Reply, String> + 'a;

/// One client's conversation: it remembers the protocol version that
/// `initialize` settled on, sent with every later request.
#[derive(Debug, Default)]
pub struct Bridge {
    version: Option<String>,
}

impl Bridge {
    /// The JSON-RPC messages answering one line from the client.
    pub fn answer(&mut self, line: &str, post: &mut Post<'_>) -> Vec<Value> {
        let message: Value = serde_json::from_str(line).unwrap_or(Value::Null);
        let headers = headers(&message, self.version.as_deref());
        let borrowed: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let answers = match post(line.as_bytes(), &borrowed) {
            Ok(reply) => answers(&reply, &message),
            Err(said) => refusal(&message, &said).into_iter().collect(),
        };
        for answer in &answers {
            if message["method"] == "initialize"
                && let Some(settled) = answer["result"]["protocolVersion"].as_str()
            {
                self.version = Some(settled.to_owned());
            }
        }
        answers
    }
}

/// Serve the client on `input` and `output` until `input` ends.
pub fn serve(input: impl BufRead, mut output: impl Write, post: &mut Post<'_>) {
    let mut bridge = Bridge::default();
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        for answer in bridge.answer(&line, post) {
            if writeln!(output, "{answer}")
                .and_then(|()| output.flush())
                .is_err()
            {
                return;
            }
        }
    }
}

/// Serve stdin and stdout on the person's Account.
pub fn serve_account(account: &Account) {
    serve(
        std::io::stdin().lock(),
        std::io::stdout(),
        &mut |body, headers| {
            account
                .post("/mcp", body, headers)
                .map_err(|error| error.message)
        },
    );
}

/// The headers Streamable HTTP asks for: the protocol version, and from
/// 2026-07-28 the method and the tool's name, matching the body.
fn headers(message: &Value, settled: Option<&str>) -> Vec<(&'static str, String)> {
    let mut headers = vec![("Accept", "application/json, text/event-stream".to_owned())];
    let method = message["method"].as_str();
    let version = message["params"]["_meta"][META_VERSION]
        .as_str()
        .or_else(|| {
            (method == Some("initialize"))
                .then(|| message["params"]["protocolVersion"].as_str())
                .flatten()
        })
        .or(settled);
    if let Some(version) = version {
        headers.push(("MCP-Protocol-Version", version.to_owned()));
    }
    if let Some(method) = method {
        headers.push(("Mcp-Method", header_text(method)));
        if method == "tools/call"
            && let Some(name) = message["params"]["name"].as_str()
        {
            headers.push(("Mcp-Name", header_text(name)));
        }
    }
    headers
}

/// A header value as the protocol writes one: as it is when it is plain
/// ASCII, otherwise `=?base64?…?=`.
fn header_text(text: &str) -> String {
    if text.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        text.to_owned()
    } else {
        format!("=?base64?{}?=", STANDARD.encode(text))
    }
}

/// The JSON-RPC messages in the Account's answer. Its own refusals (no
/// key, too many requests, a full quota) become a JSON-RPC error for the
/// request that met them.
fn answers(reply: &Reply, message: &Value) -> Vec<Value> {
    if reply.body.is_empty() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&reply.body);
    let messages: Vec<Value> = if reply.content_type.starts_with("text/event-stream") {
        events(&text)
    } else {
        serde_json::from_str(&text).ok().into_iter().collect()
    };
    if messages.iter().any(|m| m.get("jsonrpc").is_some()) {
        return messages;
    }
    let said = messages
        .first()
        .and_then(|m| m["error"]["message"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Tasknotes answered HTTP {}", reply.status));
    refusal(message, &said).into_iter().collect()
}

/// The `data:` of each server-sent event.
fn events(text: &str) -> Vec<Value> {
    text.split("\n\n")
        .filter_map(|event| {
            let data: Vec<&str> = event
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|data| data.strip_prefix(' ').unwrap_or(data))
                .collect();
            (!data.is_empty())
                .then(|| serde_json::from_str(&data.join("\n")).ok())
                .flatten()
        })
        .collect()
}

/// A JSON-RPC error answering `message`, when it is a request (it has an
/// `id`); a notification gets nothing back.
fn refusal(message: &Value, said: &str) -> Option<Value> {
    let id = message
        .get("id")
        .filter(|_| message.get("method").is_some())?;
    Some(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": -32000, "message": format!("Tasknotes: {said}")},
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_follow_the_body() {
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18"}});
        let h = headers(&init, None);
        assert!(h.contains(&("MCP-Protocol-Version", "2025-06-18".to_owned())));
        let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "task_list"}});
        let h = headers(&call, Some("2025-06-18"));
        assert!(h.contains(&("MCP-Protocol-Version", "2025-06-18".to_owned())));
        assert!(h.contains(&("Mcp-Method", "tools/call".to_owned())));
        assert!(h.contains(&("Mcp-Name", "task_list".to_owned())));
        assert_eq!(header_text("é"), "=?base64?w6k=?=");
    }

    #[test]
    fn a_refused_request_gets_an_error_and_a_notification_nothing() {
        let reply = Reply {
            status: 429,
            content_type: "application/json".into(),
            body: br#"{"ok":false,"error":{"code":"rate_limited","message":"Too many requests"}}"#
                .to_vec(),
        };
        let request = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/list"});
        let answer = answers(&reply, &request);
        assert_eq!(answer[0]["id"], 7);
        assert_eq!(
            answer[0]["error"]["message"],
            "Tasknotes: Too many requests"
        );
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(answers(&reply, &note).is_empty());
        let stream = Reply {
            status: 200,
            content_type: "text/event-stream".into(),
            body: b"event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n\n"
                .to_vec(),
        };
        assert_eq!(answers(&stream, &request)[0]["id"], 1);
    }
}
