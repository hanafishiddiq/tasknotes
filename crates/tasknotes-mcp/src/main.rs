//! `tasknotes-mcp`: the Model Context Protocol over stdio for Tasknotes.
//!
//! An MCP client (Claude Desktop, Claude Code, …) starts this binary and
//! speaks JSON-RPC over its stdin and stdout. With an Agent Key
//! (`TASKNOTES_AGENT_KEY` or the keychain, and `TASKNOTES_URL`) it passes
//! each message to the person's Account, whose `/mcp` runs the shared core
//! (batch 6, ADR 0018). stdout carries only protocol messages. The local
//! data directory it once opened is retired (Ticket 03).

use std::process::ExitCode;

use tasknotes_cli::access::Environment;

const USAGE: &str =
    "Usage: tasknotes-mcp (with an Agent Key in TASKNOTES_AGENT_KEY or the keychain)";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let env = Environment {
        data_dir: std::env::var_os("TASKNOTES_DATA_DIR"),
        agent_key: std::env::var_os(tasknotes_cli::remote::KEY_VARIABLE),
        url: std::env::var_os(tasknotes_cli::remote::URL_VARIABLE),
        keychain: true,
    };
    if args.first().is_some_and(|a| a == "--data-dir")
        || env.data_dir.as_ref().is_some_and(|d| !d.is_empty())
    {
        return fail(tasknotes_cli::LOCAL_MODE_RETIRED);
    }
    if !args.is_empty() {
        return fail(USAGE);
    }
    match tasknotes_cli::remote::Account::find(&env) {
        Ok(Some(account)) => {
            tasknotes_mcp::stdio::serve_account(&account);
            ExitCode::SUCCESS
        }
        Ok(None) => fail(tasknotes_cli::NO_AGENT_KEY),
        Err(error) => fail(&error.message),
    }
}

/// Diagnostics go to stderr; stdout belongs to the protocol.
fn fail(message: &str) -> ExitCode {
    eprintln!("tasknotes-mcp: {message}");
    ExitCode::from(2)
}
