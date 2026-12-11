//! `POST /mcp`: the remote MCP (batch 6, Ticket 02, ADR 0018).
//!
//! Stateless Streamable HTTP for Claude Code, claude.ai and the Claude app:
//! the same tools, schemas and envelopes as the local `tasknotes-mcp`. Only
//! an Agent Key (`Authorization: Bearer tnk_…`) opens it; the request goes
//! to that key's own Account, whose Durable Object answers it
//! (`tasknotes_mcp::remote`) under the interface `mcp`, whatever the client
//! says.
//! A browser page from another origin is refused, as the protocol requires.
//!
//! `POST /cli` is the `tasknotes` command line with an Agent Key: the same
//! door, always the interface `cli`; the Account runs the command
//! (`tasknotes_cli::run_in_account`) and sends back its outcome.

use tasknotes_core::audit::Interface;
use tasknotes_core::directory::AGENT_KEY_PREFIX;
use worker::*;

use crate::sign_in::{self, SignedIn, bearer};
use crate::{forwarded, refuse};

pub async fn serve(req: Request, env: &Env) -> Result<Response> {
    agent_door(req, env, "mcp", Interface::Mcp).await
}

pub async fn serve_cli(req: Request, env: &Env) -> Result<Response> {
    agent_door(req, env, "cli", Interface::Cli).await
}

/// An Agent Key's request, sent to `route` of its own Account as
/// `interface`, whatever the client said: each door is one interface, so
/// the audit names the right one.
async fn agent_door(
    req: Request,
    env: &Env,
    route: &str,
    interface: Interface,
) -> Result<Response> {
    if req.method() != Method::Post {
        // No stream to open and no session to end.
        let headers = Headers::new();
        headers.set("Allow", "POST")?;
        return Ok(Response::error("Method Not Allowed", 405)?.with_headers(headers));
    }
    if let Some(origin) = req.headers().get("Origin")?
        && Some(origin) != sign_in::var(env, "PUBLIC_ORIGIN")
    {
        return refuse(403, "cross_site", "This origin may not use Tasknotes MCP");
    }
    if !bearer(&req).is_some_and(|token| token.starts_with(AGENT_KEY_PREFIX)) {
        return unauthorized();
    }
    let mut signed: SignedIn = match sign_in::signed_in(&req, env).await? {
        Some(Ok(signed)) if signed.agent_key.is_some() => signed,
        Some(Ok(_)) | None => return unauthorized(),
        Some(Err(refusal)) => return Ok(refusal),
    };
    let stub = env
        .durable_object("ACCOUNT")?
        .get_by_name(&signed.account_id)?;
    signed.interface = interface;
    let url = format!(
        "https://account.internal/v1/db/{}/{route}",
        signed.account_id
    );
    stub.fetch_with_request(forwarded(&req, &signed, &url)?)
        .await
}

/// No Agent Key, or one that no longer works.
fn unauthorized() -> Result<Response> {
    let headers = Headers::new();
    headers.set("Content-Type", "application/json")?;
    headers.set("WWW-Authenticate", "Bearer realm=\"tasknotes\"")?;
    let body = serde_json::json!({"ok": false, "error": {
        "code": "not_signed_in",
        "message": "Tasknotes MCP needs an Agent Key: Authorization: Bearer tnk_…",
    }});
    Ok(Response::ok(body.to_string())?
        .with_status(401)
        .with_headers(headers))
}
