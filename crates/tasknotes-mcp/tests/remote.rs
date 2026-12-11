//! The remote MCP's protocol (batch 6, Ticket 02, ADR 0018): stateless
//! Streamable HTTP as the Account's `/mcp` speaks it, checked here without a
//! network. The tools, their schemas and their envelopes are the local stdio
//! server's own. Synthetic data only.

mod common;

use std::collections::HashMap;

use common::Data;
use serde_json::{Value, json};
use tasknotes_core::audit::Interface;
use tasknotes_core::tasks::TaskStore;
use tasknotes_mcp::remote::{Answer, answer};
use tasknotes_mcp::tools::{self, ToolDef};

const NEW: &str = "2026-07-28";
const ACCEPT: &str = "application/json, text/event-stream";

struct Account {
    data: Data,
    tools: Vec<ToolDef>,
}

impl Account {
    fn new() -> Self {
        Self {
            data: Data::trusted(),
            tools: tools::all(),
        }
    }

    /// POSTs `message` with these headers (and the usual Accept and
    /// Content-Type unless given).
    fn post(&self, headers: &[(&str, &str)], message: &Value) -> Answer {
        self.post_raw(headers, message.to_string().as_bytes())
    }

    fn post_raw(&self, headers: &[(&str, &str)], body: &[u8]) -> Answer {
        let mut sent: HashMap<String, String> = HashMap::from([
            ("accept".into(), ACCEPT.into()),
            ("content-type".into(), "application/json".into()),
        ]);
        for (name, value) in headers {
            sent.insert(name.to_lowercase(), (*value).into());
        }
        let store = TaskStore::open_as(&self.data.db(), Interface::Mcp).unwrap();
        answer(
            |name| sent.get(name).cloned(),
            body,
            &self.tools,
            |tool, arguments| tasknotes_mcp::envelope(&store, tool, arguments),
        )
    }

    /// A request as a client from before 2026-07-28 sends it.
    fn legacy(&self, method: &str, params: Value) -> Value {
        let answer = self.post(
            &[("MCP-Protocol-Version", "2025-06-18")],
            &json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}),
        );
        assert_eq!(answer.status, 200, "{}", answer.body);
        assert_eq!(answer.content_type, "application/json");
        serde_json::from_str(&answer.body).unwrap()
    }

    /// A request as a 2026-07-28 client sends it: `_meta` and the standard
    /// headers.
    fn modern(&self, method: &str, mut params: Value) -> (u16, Value) {
        params["_meta"] = meta(NEW);
        let mut headers = vec![("MCP-Protocol-Version", NEW), ("Mcp-Method", method)];
        let name = params["name"].as_str().map(str::to_owned);
        if let Some(name) = &name {
            headers.push(("Mcp-Name", name));
        }
        let answer = self.post(
            &headers,
            &json!({"jsonrpc": "2.0", "id": "r1", "method": method, "params": params}),
        );
        (answer.status, serde_json::from_str(&answer.body).unwrap())
    }
}

fn meta(version: &str) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "synthetic-test-client", "version": "0.0.1"},
    })
}

fn error_code(body: &Value) -> i64 {
    body["error"]["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("no error: {body}"))
}

#[test]
fn a_client_with_the_handshake_sees_the_local_servers_tools_and_envelopes() {
    let account = Account::new();
    let hello = account.legacy(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {},
               "clientInfo": {"name": "synthetic", "version": "1"}}),
    );
    let result = &hello["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(result["serverInfo"]["name"], "tasknotes");
    assert_eq!(result["instructions"], tasknotes_mcp::INSTRUCTIONS);
    assert!(result["capabilities"]["tools"].is_object());

    // The very list the local server sends, byte for byte.
    let listed = account.legacy("tools/list", json!({}));
    assert!(listed["result"].get("resultType").is_none(), "{listed}");
    let mut local = account.data.server();
    assert_eq!(
        listed["result"]["tools"].as_array().unwrap(),
        &local.tools(),
        "the same names, schemas and annotations"
    );

    // A change, through the core as MCP.
    let made = account.legacy(
        "tools/call",
        json!({"name": "task_create", "arguments": {"title": "Synthetic remote"}}),
    );
    let result = &made["result"];
    assert_eq!(result["isError"], false, "{made}");
    assert!(result.get("resultType").is_none());
    let envelope = &result["structuredContent"];
    assert_eq!(envelope["ok"], true);
    assert_eq!(envelope["item"]["title"], "Synthetic remote");
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&text, envelope);
    let entry = account
        .data
        .desktop()
        .list_audit_entries(None, 1, None)
        .unwrap()
        .items
        .remove(0);
    assert_eq!(entry.interface, Interface::Mcp);

    // A refusal is the local server's envelope, flagged as an error.
    let refused = account.legacy(
        "tools/call",
        json!({"name": "task_get", "arguments": {"id": "00000000-0000-4000-8000-000000000000"}}),
    );
    assert_eq!(refused["result"]["isError"], true);
    let local_refusal = local.call(
        "task_get",
        json!({"id": "00000000-0000-4000-8000-000000000000"}),
    );
    assert_eq!(refused["result"]["structuredContent"], local_refusal);

    // A client asking for a version without the handshake gets the newest
    // one that has it.
    let older = account.post(
        &[],
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2026-07-28", "capabilities": {}}}),
    );
    let older: Value = serde_json::from_str(&older.body).unwrap();
    assert_eq!(older["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(
        account.legacy("ping", json!({}))["result"],
        json!({}),
        "ping"
    );
}

#[test]
fn a_2026_client_names_its_version_on_every_request() {
    let account = Account::new();
    let (status, discovered) = account.modern("server/discover", json!({}));
    assert_eq!(status, 200, "{discovered}");
    let result = &discovered["result"];
    assert_eq!(result["resultType"], "complete");
    assert!(
        result["supportedVersions"]
            .as_array()
            .unwrap()
            .contains(&json!(NEW))
    );
    assert_eq!(result["instructions"], tasknotes_mcp::INSTRUCTIONS);
    assert_eq!(
        result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "tasknotes"
    );

    let (status, listed) = account.modern("tools/list", json!({}));
    assert_eq!(status, 200);
    assert_eq!(listed["id"], "r1");
    assert_eq!(listed["result"]["resultType"], "complete");
    assert_eq!(listed["result"]["ttlMs"], 0);
    assert_eq!(listed["result"]["cacheScope"], "private");
    assert_eq!(
        listed["result"]["tools"].as_array().unwrap().len(),
        account.tools.len()
    );

    let (status, made) = account.modern(
        "tools/call",
        json!({"name": "task_create", "arguments": {"title": "Synthetic 2026"}}),
    );
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["result"]["resultType"], "complete");
    assert_eq!(made["result"]["structuredContent"]["ok"], true);

    // A name that cannot travel as is comes base64-wrapped.
    let answer = account.post(
        &[
            ("MCP-Protocol-Version", NEW),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "=?base64?dGFza19saXN0?="),
        ],
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": "task_list", "arguments": {}, "_meta": meta(NEW)}}),
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
}

#[test]
fn a_2026_request_whose_headers_or_meta_disagree_is_refused_with_400() {
    let account = Account::new();
    let call = |headers: &[(&str, &str)], params: Value| {
        let answer = account.post(
            headers,
            &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": params}),
        );
        let body: Value = serde_json::from_str(&answer.body).unwrap_or(Value::Null);
        (answer.status, body)
    };
    let params = || json!({"name": "task_list", "arguments": {}, "_meta": meta(NEW)});
    let full = [
        ("MCP-Protocol-Version", NEW),
        ("Mcp-Method", "tools/call"),
        ("Mcp-Name", "task_list"),
    ];

    // Header mismatch: -32020.
    for headers in [
        vec![("MCP-Protocol-Version", NEW), ("Mcp-Name", "task_list")],
        vec![
            ("MCP-Protocol-Version", NEW),
            ("Mcp-Method", "tools/list"),
            ("Mcp-Name", "task_list"),
        ],
        vec![("MCP-Protocol-Version", NEW), ("Mcp-Method", "tools/call")],
        vec![
            ("MCP-Protocol-Version", NEW),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "note_list"),
        ],
        vec![("Mcp-Method", "tools/call"), ("Mcp-Name", "task_list")],
        vec![
            ("MCP-Protocol-Version", "2025-11-25"),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "task_list"),
        ],
    ] {
        let (status, body) = call(&headers, params());
        assert_eq!(
            (status, error_code(&body)),
            (400, -32020),
            "{headers:?}: {body}"
        );
    }

    // An unknown version: -32022, naming what is supported.
    let mut future = params();
    future["_meta"] = meta("2099-01-01");
    let (status, body) = call(
        &[
            ("MCP-Protocol-Version", "2099-01-01"),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "task_list"),
        ],
        future,
    );
    assert_eq!((status, error_code(&body)), (400, -32022), "{body}");
    assert!(
        body["error"]["data"]["supported"]
            .as_array()
            .unwrap()
            .contains(&json!(NEW))
    );

    // `_meta` missing what 2026-07-28 requires: -32602.
    let mut no_capabilities = params();
    no_capabilities["_meta"]
        .as_object_mut()
        .unwrap()
        .remove("io.modelcontextprotocol/clientCapabilities");
    let (status, body) = call(&full, no_capabilities);
    assert_eq!((status, error_code(&body)), (400, -32602), "{body}");
    let (status, body) = call(&full, json!({"name": "task_list", "arguments": {}}));
    assert_eq!((status, error_code(&body)), (400, -32602), "{body}");

    // An unknown method: 404 for a 2026 client, 200 for an older one.
    let (status, body) = account.modern("prompts/list", json!({}));
    assert_eq!((status, error_code(&body)), (404, -32601));
    assert_eq!(
        error_code(&account.legacy("prompts/list", json!({}))),
        -32601
    );

    // An unknown tool is a protocol error, as in the local server.
    let (status, body) = account.modern("tools/call", json!({"name": "task_delete"}));
    assert_eq!((status, error_code(&body)), (200, -32602));
}

#[test]
fn what_is_not_one_json_rpc_request_is_answered_without_running_anything() {
    let account = Account::new();
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    assert_eq!(
        account
            .post(&[("Accept", "application/json")], &request)
            .status,
        406
    );
    assert_eq!(
        account
            .post(&[("Content-Type", "text/plain")], &request)
            .status,
        415
    );
    assert_eq!(
        account
            .post(&[("MCP-Protocol-Version", "1999-01-01")], &request)
            .status,
        400
    );
    let broken = account.post_raw(&[], b"{not json");
    assert_eq!(broken.status, 400);
    assert_eq!(
        error_code(&serde_json::from_str(&broken.body).unwrap()),
        -32700
    );
    let batch = account.post(&[], &json!([request]));
    assert_eq!(
        (
            batch.status,
            error_code(&serde_json::from_str(&batch.body).unwrap())
        ),
        (400, -32600)
    );
    // Not JSON-RPC 2.0, as the local server refuses it.
    let not_2_0 = account.post(&[], &json!({"id": 99, "method": "tools/list"}));
    assert_eq!(
        (
            not_2_0.status,
            error_code(&serde_json::from_str(&not_2_0.body).unwrap())
        ),
        (400, -32600)
    );
    let bad_id = account.post(
        &[],
        &json!({"jsonrpc": "2.0", "id": {"x": 1}, "method": "tools/list"}),
    );
    assert_eq!(bad_id.status, 400);

    // Notifications and the client's own responses: accepted, no body.
    for message in [
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 4, "result": {}}),
    ] {
        let answer = account.post(&[], &message);
        assert_eq!((answer.status, answer.body.as_str()), (202, ""));
    }
    // Nothing reached the database.
    assert!(
        account
            .data
            .desktop()
            .list_audit_entries(None, 10, None)
            .unwrap()
            .items
            .is_empty()
    );
}
