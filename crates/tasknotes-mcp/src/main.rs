//! `tasknotes-mcp`: the local Model Context Protocol server for Tasknotes.
//!
//! An MCP client (Claude Desktop, Claude Code, …) starts this binary and
//! speaks JSON-RPC over its stdin and stdout. It holds no business or
//! privacy rule of its own: every tool calls the shared core (ADR-0001),
//! opened as `Interface::Mcp`, and answers with the CLI's versioned JSON
//! envelope. stdout carries only protocol messages.
//!
//! With an Agent Key (`TASKNOTES_AGENT_KEY` or the keychain, and
//! `TASKNOTES_URL`) and no data directory named, it passes each message to
//! the person's Account instead (batch 6, ADR 0018); otherwise it opens no
//! network socket.

mod bridge;
mod server;

use std::process::ExitCode;

use rmcp::ServiceExt;
use tasknotes_cli::access::Environment;

const USAGE: &str = "Usage: tasknotes-mcp [--data-dir DIR]";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect()
    {
        Ok(args) => args,
        Err(_) => return fail("Every argument must be valid UTF-8 text"),
    };
    let flag = match args.as_slice() {
        [] => None,
        [flag, dir] if flag == "--data-dir" => Some(dir.as_str()),
        _ => return fail(USAGE),
    };
    let env = Environment {
        data_dir: std::env::var_os("TASKNOTES_DATA_DIR"),
        home: std::env::var_os("HOME"),
        xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
        stdin_is_terminal: false,
        agent_key: std::env::var_os(tasknotes_cli::remote::KEY_VARIABLE),
        url: std::env::var_os(tasknotes_cli::remote::URL_VARIABLE),
        keychain: true,
    };
    // A data directory named outright is used as before (until the data
    // moves into the Account, Ticket 03).
    if flag.is_none() && env.data_dir.as_ref().is_none_or(|d| d.is_empty()) {
        match tasknotes_cli::remote::Connection::find(&env) {
            Ok(Some(account)) => return bridge::serve(&account),
            Ok(None) => {}
            Err(error) => return fail(&error.message),
        }
    }
    let data_dir = match tasknotes_cli::access::data_dir(flag, &env) {
        Ok(dir) => dir,
        Err(error) => return fail(&error.message),
    };
    let tasknotes = server::Tasknotes::new(data_dir);
    tasknotes.keep_daily_backups();
    let service = match tasknotes.serve(rmcp::transport::stdio()).await {
        Ok(service) => service,
        Err(error) => return fail(&format!("MCP handshake failed: {error}")),
    };
    match service.waiting().await {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => fail(&format!("MCP server stopped: {error}")),
    }
}

/// Diagnostics go to stderr; stdout belongs to the protocol.
fn fail(message: &str) -> ExitCode {
    eprintln!("tasknotes-mcp: {message}");
    ExitCode::from(2)
}
