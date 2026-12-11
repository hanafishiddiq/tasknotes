//! MCP over stateless Streamable HTTP, for the Account's `/mcp` (batch 6,
//! ADR 0018): one POST, one JSON answer, no session and no stream.
//!
//! It follows `rmcp`'s own stateless server (the SDK the local server uses)
//! and the 2026-07-28 revision of the protocol:
//! - Clients from 2024-11-05 to 2025-11-25 send `initialize` first; the
//!   answer names their version when it has the handshake, otherwise
//!   2025-11-25. Their errors travel as JSON-RPC errors with HTTP 200, and
//!   results carry no `resultType`.
//! - From 2026-07-28 every request carries its version in
//!   `params._meta["io.modelcontextprotocol/protocolVersion"]`, with the
//!   `MCP-Protocol-Version`, `Mcp-Method` and (for `tools/call`) `Mcp-Name`
//!   headers matching the body. A mismatch answers 400 with -32020, an
//!   unknown version 400 with -32022, missing `_meta` fields 400 with
//!   -32602, an unknown method 404 with -32601. Results carry `resultType`,
//!   and `tools/list` its cache hints.
//! - Notifications and responses from the client are accepted with 202.
//!
//! The Worker checks the Agent Key, the origin and the method (only POST)
//! before this; the caller runs a tool on the Account's store.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rmcp::model::{
    CallToolResult, DiscoverResult, ErrorCode, ErrorData, ListToolsResult, ProtocolVersion,
    ServerResult,
};
use serde_json::{Map, Value, json};

use crate::tools::ToolDef;

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const BASE64_PREFIX: &str = "=?base64?";
const BASE64_SUFFIX: &str = "?=";

/// The HTTP answer: a status, and a body of `content_type` (empty for 202).
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
}

impl Answer {
    fn plain(status: u16, text: impl Into<String>) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: text.into(),
        }
    }

    fn accepted() -> Self {
        Self {
            status: 202,
            content_type: "text/plain; charset=utf-8",
            body: String::new(),
        }
    }

    fn json(status: u16, message: &Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: message.to_string(),
        }
    }
}

/// Answers one POST to `/mcp`. `header` reads a request header by its
/// lower-case name; `call` runs a known tool on the Account to its envelope.
pub fn answer(
    header: impl Fn(&str) -> Option<String>,
    body: &[u8],
    tools: &[ToolDef],
    call: impl FnOnce(&ToolDef, Value) -> Value,
) -> Answer {
    let accept = header("accept").unwrap_or_default();
    if !(accept.contains("application/json") && accept.contains("text/event-stream")) {
        return Answer::plain(
            406,
            "Not Acceptable: Client must accept both application/json and text/event-stream",
        );
    }
    if !header("content-type").is_some_and(|value| value.starts_with("application/json")) {
        return Answer::plain(
            415,
            "Unsupported Media Type: Content-Type must be application/json",
        );
    }
    let message: Value = match serde_json::from_slice(body) {
        Ok(message) => message,
        Err(error) => {
            return error_answer(
                400,
                Value::Null,
                ErrorData::new(
                    ErrorCode::PARSE_ERROR,
                    format!("Parse error: {error}"),
                    None,
                ),
            );
        }
    };
    let Value::Object(message) = message else {
        return error_answer(
            400,
            Value::Null,
            ErrorData::invalid_request("Invalid Request: send one JSON-RPC message", None),
        );
    };
    // As the local server: only JSON-RPC 2.0 is answered.
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return error_answer(
            400,
            Value::Null,
            ErrorData::invalid_request("Invalid Request: jsonrpc must be \"2.0\"", None),
        );
    }
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response or an error from the client: nothing waits for it.
        return Answer::accepted();
    };
    let Some(id) = message.get("id").cloned() else {
        // A notification.
        return Answer::accepted();
    };
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return error_answer(
            400,
            Value::Null,
            ErrorData::invalid_request("Invalid Request: id must be a string or an integer", None),
        );
    }
    let empty = Map::new();
    let params = message
        .get("params")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let request = Request {
        id,
        method,
        params,
        header: &header,
    };
    match request.lifecycle() {
        Ok(lifecycle) => request.dispatch(lifecycle, tools, call),
        Err(refusal) => refusal,
    }
}

/// How a request negotiates its protocol version.
#[derive(Clone, Copy, PartialEq)]
enum Lifecycle {
    /// After an `initialize` handshake (up to 2025-11-25).
    Legacy,
    /// Each request names its version (2026-07-28 on), or `server/discover`.
    PerRequest,
}

struct Request<'a, H> {
    id: Value,
    method: &'a str,
    params: &'a Map<String, Value>,
    header: &'a H,
}

impl<H: Fn(&str) -> Option<String>> Request<'_, H> {
    fn meta(&self) -> Option<&Map<String, Value>> {
        self.params.get("_meta").and_then(Value::as_object)
    }

    /// Checks the version, the `_meta` and the standard headers, as `rmcp`'s
    /// stateless server does, in its order.
    fn lifecycle(&self) -> Result<Lifecycle, Answer> {
        let header_version = (self.header)("mcp-protocol-version");
        let meta_version = self
            .meta()
            .and_then(|meta| meta.get(META_VERSION))
            .and_then(Value::as_str);
        let is_initialize = self.method == "initialize";
        if is_initialize {
            let body_version = self
                .params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(header) = &header_version
                && header != body_version
            {
                return Err(self.refuse(
                    400,
                    ErrorData::invalid_request(
                        format!(
                            "Invalid Request: MCP-Protocol-Version header ({header}) does not \
                             match initialize params.protocolVersion ({body_version})"
                        ),
                        None,
                    ),
                ));
            }
        } else if let Some(header) = &header_version
            && meta_version.is_none()
            && !known(header)
        {
            return Err(Answer::plain(
                400,
                format!("Bad Request: Unsupported MCP-Protocol-Version: {header}"),
            ));
        }
        if header_version
            .as_deref()
            .is_some_and(|version| version >= ProtocolVersion::STANDARD_HEADERS.as_str())
        {
            self.check_standard_headers(is_initialize)?;
        }
        if is_initialize {
            return Ok(Lifecycle::Legacy);
        }
        let Some(meta_version) = meta_version else {
            let needs_meta = self.method == "server/discover"
                || header_version
                    .as_deref()
                    .is_some_and(|version| version >= ProtocolVersion::NO_INITIALIZE.as_str());
            if needs_meta {
                return Err(self.malformed_meta(&[META_VERSION, META_CAPABILITIES]));
            }
            return Ok(Lifecycle::Legacy);
        };
        match header_version {
            None => {
                return Err(self.mismatch(
                    "request _meta protocolVersion requires MCP-Protocol-Version header",
                ));
            }
            Some(header) if header != meta_version => {
                return Err(self.mismatch(format!(
                    "MCP-Protocol-Version header ({header}) does not match request _meta \
                     protocolVersion ({meta_version})"
                )));
            }
            Some(_) => {}
        }
        if !known(meta_version) {
            return Err(self.refuse(
                400,
                ErrorData::unsupported_protocol_version(
                    serde_json::from_value(json!(meta_version)).unwrap_or(ProtocolVersion::LATEST),
                    ProtocolVersion::KNOWN_VERSIONS,
                ),
            ));
        }
        if meta_version >= ProtocolVersion::NO_INITIALIZE.as_str()
            && !self
                .meta()
                .is_some_and(|meta| meta.contains_key(META_CAPABILITIES))
        {
            return Err(self.malformed_meta(&[META_CAPABILITIES]));
        }
        Ok(Lifecycle::PerRequest)
    }

    /// SEP-2243: `Mcp-Method`, and `Mcp-Name` for `tools/call`, repeat the
    /// body so a proxy can route without reading it.
    fn check_standard_headers(&self, is_initialize: bool) -> Result<(), Answer> {
        match (self.header)("mcp-method") {
            None if is_initialize => {}
            None => return Err(self.mismatch("missing required Mcp-Method header")),
            Some(value) if value != self.method => {
                return Err(self.mismatch(format!(
                    "Mcp-Method header `{value}` does not match body method `{}`",
                    self.method
                )));
            }
            Some(_) => {}
        }
        if self.method == "tools/call"
            && let Some(expected) = self.params.get("name").and_then(Value::as_str)
        {
            let Some(raw) = (self.header)("mcp-name") else {
                return Err(self.mismatch("missing required Mcp-Name header for `tools/call`"));
            };
            let decoded = decode_header_value(&raw)
                .ok_or_else(|| self.mismatch("Mcp-Name header is not valid Base64"))?;
            if decoded != expected {
                return Err(self.mismatch(format!(
                    "Mcp-Name header `{decoded}` does not match body value `{expected}`"
                )));
            }
        }
        Ok(())
    }

    fn dispatch(
        &self,
        lifecycle: Lifecycle,
        tools: &[ToolDef],
        call: impl FnOnce(&ToolDef, Value) -> Value,
    ) -> Answer {
        let result = match self.method {
            "initialize" => {
                let requested = self
                    .params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let version = ProtocolVersion::KNOWN_VERSIONS
                    .iter()
                    .find(|known| known.as_str() == requested && known.has_initialize())
                    .cloned()
                    .unwrap_or(ProtocolVersion::LATEST_WITH_INITIALIZE);
                ServerResult::InitializeResult(
                    crate::server_config().with_protocol_version(version),
                )
            }
            "ping" => ServerResult::empty(()),
            "server/discover" => ServerResult::DiscoverResult(DiscoverResult::from_server_info(
                ProtocolVersion::KNOWN_VERSIONS.to_vec(),
                crate::server_config(),
            )),
            "tools/list" => ServerResult::ListToolsResult(ListToolsResult::with_all_items(
                tools.iter().map(|tool| tool.tool.clone()).collect(),
            )),
            "tools/call" => {
                let name = self.params.get("name").and_then(Value::as_str);
                let Some(tool) = name.and_then(|name| tools.iter().find(|t| t.tool.name == name))
                else {
                    return self.refuse(
                        200,
                        ErrorData::invalid_params(
                            format!("Unknown tool: {}", name.unwrap_or_default()),
                            None,
                        ),
                    );
                };
                let arguments = match self.params.get("arguments") {
                    None | Some(Value::Null) => Value::Object(Map::new()),
                    Some(arguments @ Value::Object(_)) => arguments.clone(),
                    Some(_) => {
                        return self.refuse(
                            200,
                            ErrorData::invalid_params("arguments must be an object", None),
                        );
                    }
                };
                let envelope = call(tool, arguments);
                ServerResult::CallToolResult(if envelope["ok"] == Value::Bool(true) {
                    CallToolResult::structured(envelope)
                } else {
                    CallToolResult::structured_error(envelope)
                })
            }
            _ => {
                let status = if lifecycle == Lifecycle::PerRequest {
                    404
                } else {
                    200
                };
                return self.refuse(
                    status,
                    ErrorData::new(
                        ErrorCode::METHOD_NOT_FOUND,
                        format!("Method not found: {}", self.method),
                        None,
                    ),
                );
            }
        };
        let mut result = result;
        match lifecycle {
            Lifecycle::PerRequest => result.fill_missing_cache_hints(),
            Lifecycle::Legacy => result.strip_result_type_for_legacy_peer(),
        }
        Answer::json(
            200,
            &json!({"jsonrpc": "2.0", "id": self.id, "result": result}),
        )
    }

    fn refuse(&self, status: u16, error: ErrorData) -> Answer {
        error_answer(status, self.id.clone(), error)
    }

    fn mismatch(&self, message: impl Into<String>) -> Answer {
        self.refuse(400, ErrorData::header_mismatch(message.into(), None))
    }

    fn malformed_meta(&self, keys: &[&str]) -> Answer {
        self.refuse(
            400,
            ErrorData::invalid_params(
                format!(
                    "Invalid params: request _meta is missing or has malformed required \
                     fields: {}",
                    keys.join(", ")
                ),
                None,
            ),
        )
    }
}

fn known(version: &str) -> bool {
    ProtocolVersion::KNOWN_VERSIONS
        .iter()
        .any(|known| known.as_str() == version)
}

fn error_answer(status: u16, id: Value, error: ErrorData) -> Answer {
    Answer::json(status, &json!({"jsonrpc": "2.0", "id": id, "error": error}))
}

/// A header value as sent, or `=?base64?…?=` for one that cannot travel as is.
fn decode_header_value(value: &str) -> Option<String> {
    match value
        .strip_prefix(BASE64_PREFIX)
        .and_then(|inner| inner.strip_suffix(BASE64_SUFFIX))
    {
        Some(inner) => String::from_utf8(STANDARD.decode(inner).ok()?).ok(),
        None => Some(value.to_owned()),
    }
}
