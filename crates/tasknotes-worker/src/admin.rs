//! Admin at `/admin` and the privacy page at `/privacy` (batch 6, Ticket
//! 02; ADR 0017).
//!
//! Admin is for the Operator only: the website session (cookie) of the
//! Account whose email is `OPERATOR_EMAIL`, a secret set at deploy and
//! never in the repository. Anyone else, an Agent Key or a desktop session
//! gets 404, as if there were no Admin; with no `OPERATOR_EMAIL` nobody
//! has it.
//!
//! - `GET /admin`: the page (`admin.html`, `admin.js`).
//! - `GET /admin/api/overview`: every Account's email, display name, dates,
//!   storage and quota, the Waitlist, the Sign-up Limit and the Operator log.
//! - `PUT /admin/api/signup-limit {limit}`: a number, or `null` for none.
//! - `PUT /admin/api/accounts/<id>/quota {bytes}`.
//! - `GET /admin/api/accounts/<id>/deletion`: what erasing it takes.
//! - `POST /admin/api/accounts/<id>/deletion {email}`: erases it, once its
//!   email is typed: first every door (Directory), then its data (its
//!   Durable Object and its R2 prefix), then the Account itself.
//!
//! No answer carries any Task, List or Note: the Directory holds none, and
//! from an Account only sizes and counts are read.

use serde::Deserialize;
use serde_json::{Value, json};
use tasknotes_core::audit::Interface;
use tasknotes_core::directory::{AccountInfo, DeletionPreview, Erased};
use worker::*;

use crate::directory::{Call, ask};
use crate::sign_in::{self, directory_refusal};
use crate::{refuse, valid_account_id};

const PAGE: &str = include_str!("admin.html");
const SCRIPT: &str = include_str!("admin.js");

pub async fn serve(mut req: Request, env: &Env) -> Result<Response> {
    let path = req.path();
    let signed = match operator(&req, env, path == "/admin").await? {
        Ok(signed) => signed,
        Err(refusal) => return Ok(refusal),
    };
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let response = match (req.method(), parts.as_slice()) {
        (Method::Get, ["admin"]) => Response::from_html(PAGE),
        (Method::Get, ["admin", "admin.js"]) => {
            let headers = Headers::new();
            headers.set("Content-Type", "text/javascript; charset=utf-8")?;
            Ok(Response::ok(SCRIPT)?.with_headers(headers))
        }
        (Method::Get, ["admin", "api", "overview"]) => overview(env).await,
        (Method::Put, ["admin", "api", "signup-limit"]) => {
            let Ok(SignupLimit { limit }) = req.json::<SignupLimit>().await else {
                return refuse(400, "invalid_input", "Send {\"limit\": a number or null}");
            };
            answer(ask(env, &Call::SetSignupLimit { limit }).await?)
        }
        (Method::Put, ["admin", "api", "accounts", id, "quota"]) if valid_account_id(id) => {
            let Ok(Quota { bytes }) = req.json::<Quota>().await else {
                return refuse(400, "invalid_input", "Send {\"bytes\": a whole number}");
            };
            let call = Call::SetQuota {
                account_id: (*id).to_owned(),
                bytes,
            };
            answer(ask(env, &call).await?)
        }
        (Method::Get, ["admin", "api", "accounts", id, "deletion"]) if valid_account_id(id) => {
            deletion_preview(env, id).await
        }
        (Method::Post, ["admin", "api", "accounts", id, "deletion"]) if valid_account_id(id) => {
            let Ok(Confirm { email }) = req.json::<Confirm>().await else {
                return refuse(
                    400,
                    "invalid_input",
                    "Send {\"email\": the Account's email}",
                );
            };
            delete_account(env, id, email).await
        }
        _ => refuse(404, "not_found", "No such address"),
    }?;
    let headers = response.headers().clone();
    headers.set("Cache-Control", "no-store")?;
    headers.set(
        "Content-Security-Policy",
        "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; \
         connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'",
    )?;
    headers.set("X-Content-Type-Options", "nosniff")?;
    headers.set("Referrer-Policy", "no-referrer")?;
    sign_in::renewed(response.with_headers(headers), &signed)
}

#[derive(Deserialize)]
struct SignupLimit {
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct Quota {
    bytes: i64,
}

#[derive(Deserialize)]
struct Confirm {
    email: String,
}

/// The Operator's own website session; otherwise the refusal:
/// signed out, the page asks to sign in; anyone else finds nothing.
async fn operator(
    req: &Request,
    env: &Env,
    page: bool,
) -> Result<std::result::Result<sign_in::SignedIn, Response>> {
    let nothing = || -> Result<Response> {
        if page {
            sign_in::page(404, "There is nothing here.")
        } else {
            refuse(404, "not_found", "No such address")
        }
    };
    let Some(operator) = sign_in::var(env, "OPERATOR_EMAIL") else {
        return Ok(Err(nothing()?));
    };
    let signed = match sign_in::signed_in(req, env).await? {
        Some(Ok(signed)) => signed,
        Some(Err(refusal)) => return Ok(Err(refusal)),
        None if page => {
            return Ok(Err(sign_in::page(401, "Sign in to open Admin.")?));
        }
        None => return Ok(Err(refuse(401, "not_signed_in", "Sign in to continue")?)),
    };
    if signed.interface != Interface::Web || !signed.by_cookie {
        return Ok(Err(nothing()?));
    }
    let account = match ask(
        env,
        &Call::Account {
            id: signed.account_id.clone(),
        },
    )
    .await?
    {
        Ok(value) => serde_json::from_value::<AccountInfo>(value)?,
        Err(refusal) => return Ok(Err(directory_refusal(&refusal)?)),
    };
    if account.email != operator.trim().to_lowercase() {
        return Ok(Err(nothing()?));
    }
    Ok(Ok(signed))
}

fn answer(answer: crate::directory::Answer) -> Result<Response> {
    match answer {
        Ok(Value::Null) => Response::from_json(&json!({"ok": true})),
        Ok(value) => Response::from_json(&json!({"ok": true, "account": value})),
        Err(refusal) => directory_refusal(&refusal),
    }
}

/// One of Admin's questions to an Account's Durable Object (`usage` or
/// `erase`), at an address only the Worker reaches.
async fn ask_account(
    env: &Env,
    account: &str,
    what: &str,
    method: Method,
) -> Result<Option<Value>> {
    let stub = env.durable_object("ACCOUNT")?.get_by_name(account)?;
    let mut init = RequestInit::new();
    init.with_method(method);
    let url = format!("https://account.internal/internal/{account}/{what}");
    let mut response = stub
        .fetch_with_request(Request::new_with_init(&url, &init)?)
        .await?;
    if response.status_code() != 200 {
        return Ok(None);
    }
    Ok(Some(response.json().await?))
}

async fn overview(env: &Env) -> Result<Response> {
    let mut overview = match ask(env, &Call::Overview).await? {
        Ok(value) => value,
        Err(refusal) => return directory_refusal(&refusal),
    };
    if let Some(accounts) = overview["accounts"].as_array_mut() {
        for account in accounts {
            let id = account["id"].as_str().unwrap_or_default().to_owned();
            // An Account being erased has no data left to measure.
            if account.get("deleting_at").is_some() {
                continue;
            }
            if let Some(usage) = ask_account(env, &id, "usage", Method::Get).await? {
                account["storage_bytes"] = usage["storage_bytes"].clone();
                account["snapshots"] = usage["snapshots"].clone();
                account["overwritten"] = usage["overwritten"].clone();
            }
        }
    }
    overview["ok"] = json!(true);
    Response::from_json(&overview)
}

async fn deletion_preview(env: &Env, id: &str) -> Result<Response> {
    let call = Call::DeletionPreview {
        account_id: id.to_owned(),
    };
    let preview: DeletionPreview = match ask(env, &call).await? {
        Ok(value) => serde_json::from_value(value)?,
        Err(refusal) => return directory_refusal(&refusal),
    };
    let usage = if preview.account.deleting_at.is_none() {
        ask_account(env, id, "usage", Method::Get)
            .await?
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    Response::from_json(&json!({
        "ok": true,
        "account": preview.account,
        "sessions": preview.sessions,
        "agent_keys": preview.agent_keys,
        "database_bytes": usage["database_bytes"],
        "image_bytes": usage["image_bytes"],
        "images": usage["images"],
        "snapshots": usage["snapshots"],
        // Shared Lists arrive with Ticket 05; until then no Member can
        // lose one.
        "shared_lists": [],
    }))
}

async fn delete_account(env: &Env, id: &str, email: String) -> Result<Response> {
    let begin = Call::BeginAccountDeletion {
        account_id: id.to_owned(),
        email,
    };
    if let Err(refusal) = ask(env, &begin).await? {
        return directory_refusal(&refusal);
    }
    let Some(erased) = ask_account(env, id, "erase", Method::Post).await? else {
        return refuse(
            503,
            "storage_unavailable",
            "The Account is closed, but its data could not all be erased yet. Try again.",
        );
    };
    let erased: Erased = serde_json::from_value(erased)?;
    let finish = Call::FinishAccountDeletion {
        account_id: id.to_owned(),
        erased: erased.clone(),
    };
    if let Err(refusal) = ask(env, &finish).await? {
        return directory_refusal(&refusal);
    }
    Response::from_json(&json!({"ok": true, "erased": erased}))
}

/// `GET /privacy`: plain language, for anyone, before signing in.
pub fn privacy(env: &Env) -> Result<Response> {
    let contact = match sign_in::var(env, "OPERATOR_CONTACT") {
        Some(contact) => format!("<strong>{}</strong>", escape(&contact)),
        None => "the person who runs this Tasknotes".to_owned(),
    };
    let headers = Headers::new();
    headers.set("Content-Type", "text/html; charset=utf-8")?;
    headers.set("Cache-Control", "public, max-age=3600")?;
    headers.set(
        "Content-Security-Policy",
        "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'",
    )?;
    Ok(Response::ok(PRIVACY.replace("{contact}", &contact))?.with_headers(headers))
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const PRIVACY: &str = r#"<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Tasknotes · Privacy</title>
<style>body{font:16px/1.55 -apple-system,system-ui,sans-serif;max-width:40rem;margin:3rem auto;padding:0 1.25rem;color:#1d1d1f}h1{font-size:1.6rem}h2{font-size:1.1rem;margin-top:2rem}@media(prefers-color-scheme:dark){body{background:#1c1c1e;color:#f2f2f7}a{color:#64a8ff}}</style>
<h1>Privacy in Tasknotes</h1>
<p>Tasknotes keeps your Tasks, Lists and Notes so you can reach them from your Mac, your Windows PC and the website. This page says, plainly, what that means.</p>
<h2>What is kept</h2>
<ul>
<li>From Google: your email address, your name and the id Google gives your account. Tasknotes asks Google for nothing else: not your Gmail, Drive, contacts or calendar.</li>
<li>What you make: Tasks, Lists, Notes, their images, their history, and the daily Snapshots that let you go back.</li>
<li>When you signed up, when you last used Tasknotes, and how much storage you use.</li>
<li>Agent Keys only as a fingerprint (a hash), never the key itself.</li>
<li>One cookie, which keeps you signed in. No ads, no trackers, and nothing is sold or shared for marketing.</li>
</ul>
<h2>Where it is kept</h2>
<p>On Cloudflare, in their Durable Objects and R2 storage, which Cloudflare encrypts on disk. It is not end-to-end encrypted: search, the rules that keep your data consistent, and AI access run on the server, and they need to read it.</p>
<h2>Who can reach it</h2>
<ul>
<li><strong>You</strong>, through your own signed-in devices and the website.</li>
<li><strong>AI tools you connect</strong> with an Agent Key you made. They never see Notes you mark “Exclude from AI”, and you can revoke a key at any time.</li>
<li><strong>The Operator</strong>, the person who runs this Tasknotes, controls the Cloudflare account, so the data is technically within their reach, and within Cloudflare’s. The Operator does not open anyone’s Account: their Admin page shows only each Account’s email, dates and storage used.</li>
</ul>
<h2>Deleting your Account</h2>
<p>Ask {contact} for Account Deletion. Your Account, Tasks, Lists, Notes, images and Snapshots are then erased for good. Cloudflare may keep a disaster-recovery copy of the database for up to 30 days, after which it is gone too.</p>
<p><a href="/signin">Continue with Google</a></p>
</html>
"#;
