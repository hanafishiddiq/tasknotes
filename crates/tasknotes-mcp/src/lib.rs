//! The Tasknotes MCP tools, run by the Account's MCP at `/mcp` (batch 6,
//! ADR 0018), and `tasknotes-mcp`'s stdio bridge to it: one table of tools,
//! so every client gets the same names, schemas and envelopes.
//!
//! Every tool calls the shared core on a store opened as an AI interface and
//! answers with the CLI's versioned JSON envelope. `remote` speaks MCP over
//! stateless Streamable HTTP for the Worker; `stdio` passes a local client's
//! messages to it with an Agent Key. Neither holds a business or privacy
//! rule of its own.

pub mod remote;
#[cfg(not(target_arch = "wasm32"))]
pub mod stdio;
pub mod tools;
mod tools_bulk;
mod tools_note;
mod tools_pomodoro;
mod tools_subtask;
mod tools_task;

use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use serde_json::Value;
use tasknotes_cli::contract;
use tasknotes_core::tasks::TaskStore;

use tools::{Context, ToolDef};

pub const INSTRUCTIONS: &str = "Tasknotes: the person's Tasks, Lists and Notes. \
Every tool answers with one JSON envelope {schema_version, ok, item | items + next_cursor | error}. \
Changes name the revision you last read; a revision_conflict means someone else changed it, \
so read again before retrying. A database_restored means the person restored a backup: \
forget what you read and read again before changing anything. Removed is reversible: nothing is ever deleted. \
Changing several items at once, or removing a List or Note Folder that holds anything, goes through \
bulk_preview: it waits for the person to approve it in the Tasknotes app (you cannot approve it); \
read its outcome with bulk_status.";

/// What the server tells a client about itself.
pub fn server_config() -> ServerConfig {
    ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
        .with_server_info(Implementation::new("tasknotes", env!("CARGO_PKG_VERSION")))
        .with_instructions(INSTRUCTIONS)
}

/// Runs one tool on `store` to its envelope, a refusal included.
pub fn envelope(store: &TaskStore, tool: &ToolDef, arguments: Value) -> Value {
    match tool.call(&Context { store }, arguments) {
        Ok(envelope) => envelope,
        Err(error) => contract::failure(&error),
    }
}
