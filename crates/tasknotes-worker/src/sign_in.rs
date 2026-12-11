//! Google sign-in and sessions (batch 6, ADR 0017).
//!
//! - `GET /signin` starts a Google sign-in: OpenID Connect with
//!   `openid email profile`, a `state` bound to this browser by a short
//!   cookie, a `nonce`, and PKCE (S256).
//! - `GET /auth/callback` takes Google's answer. The code is exchanged at
//!   Google's token endpoint over HTTPS, with the client secret and the PKCE
//!   verifier, so the ID token comes from Google itself: its issuer,
//!   audience, expiry and nonce are checked (OpenID Connect Core 3.1.3.7).
//!   The Directory then opens or creates the Account, or puts the address on
//!   the Waitlist. A new web session is an HTTP-only, Secure, SameSite=Lax
//!   cookie for a rolling 30 days.
//! - `GET /signin?port=<p>&challenge=<sha256 hex>` is a desktop app's
//!   sign-in: after Google, the browser goes to `http://127.0.0.1:<p>/` with
//!   a one-time code, and `POST /v1/device/session {code, verifier}` trades
//!   it for a device session (`Authorization: Bearer tns_…`), the interface
//!   `desktop`.
//! - `POST /signout` ends the session.
//! - `GET /v1/me` reads the signed-in Account; `PATCH /v1/me` changes its
//!   display name.
//! - `GET` / `POST /v1/keys` and `DELETE /v1/keys/<id>`: the Account's Agent
//!   Keys (ADR 0018), for its own sessions only. A key
//!   (`Authorization: Bearer tnk_…`) is the interface `mcp`, or `cli` when
//!   the request says so, and never the person's own window.
//!
//! Configuration: `GOOGLE_CLIENT_ID` and `PUBLIC_ORIGIN` are variables,
//! `GOOGLE_CLIENT_SECRET` a secret. `GOOGLE_AUTH_URL`, `GOOGLE_TOKEN_URL` and
//! `GOOGLE_ISSUER` default to Google's; the tests point them at a fake
//! Google on the loopback address, the only `http:` address taken.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tasknotes_core::audit::Interface;
use tasknotes_core::directory::{
    AGENT_KEY_PREFIX, AccountInfo, AgentKeyUse, DeviceSignIn, GoogleIdentity, PendingSignIn,
    SESSION_DAYS, SESSION_PREFIX, Session, SessionKind, SignIn,
};
use wasm_bindgen::JsValue;
use worker::*;

use crate::directory::{Answer, Call, Refusal, ask};
use crate::refuse;

const SESSION_COOKIE: &str = "tn_session";
const SIGN_IN_COOKIE: &str = "tn_signin";
const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];

/// Who a request comes from, once its session or Agent Key is checked.
pub struct SignedIn {
    pub account_id: String,
    pub interface: Interface,
    /// The session came as the website's cookie: a change must then come
    /// from the website's own origin.
    pub by_cookie: bool,
    /// The session's token; `None` for an Agent Key.
    pub session: Option<String>,
    /// The Agent Key's name, for an AI request.
    pub agent_key: Option<String>,
    /// The Agent Key's id, for an AI request.
    pub agent_key_id: Option<String>,
    /// The Account's quota, in bytes.
    pub quota_bytes: i64,
    /// The website's session token, sent again with the answer so the
    /// cookie rolls with the session (`renewed`).
    pub renew_cookie: Option<String>,
}

type Checked = Option<std::result::Result<SignedIn, Response>>;

/// What a request carries: the website's cookie, a device session
/// (`Authorization: Bearer tns_…`) or an Agent Key (`Bearer tnk_…`).
/// `Ok(None)` when it carries none of them.
pub async fn signed_in(req: &Request, env: &Env) -> Result<Checked> {
    if let Some(secret) = bearer(req).filter(|token| token.starts_with(AGENT_KEY_PREFIX)) {
        return agent(req, env, secret).await;
    }
    let (token, by_cookie) = if let Some(token) = cookie(req, SESSION_COOKIE) {
        (token, true)
    } else if let Some(token) = bearer(req).filter(|token| token.starts_with(SESSION_PREFIX)) {
        (token, false)
    } else {
        return Ok(None);
    };
    let session = match ask(
        env,
        &Call::Session {
            token: token.clone(),
            address: address(req),
        },
    )
    .await?
    {
        Ok(Value::Null) => return not_signed_in(),
        Ok(value) => serde_json::from_value::<Session>(value)?,
        Err(refusal) => return Ok(Some(Err(directory_refusal(&refusal)?))),
    };
    // The cookie holds a website session and a Bearer token a desktop one:
    // a desktop session is never the website (Admin, its origin checks).
    if by_cookie != (session.kind == SessionKind::Web) {
        return not_signed_in();
    }
    if by_cookie && req.method() != Method::Get && !same_origin(req, env) {
        return Ok(Some(Err(refuse(
            403,
            "cross_site",
            "This change did not come from Tasknotes itself",
        )?)));
    }
    Ok(Some(Ok(SignedIn {
        account_id: session.account_id,
        interface: match session.kind {
            SessionKind::Web => Interface::Web,
            SessionKind::Device => Interface::Desktop,
        },
        by_cookie,
        renew_cookie: by_cookie.then(|| token.clone()),
        session: Some(token),
        agent_key: None,
        agent_key_id: None,
        quota_bytes: session.quota_bytes,
    })))
}

/// `response`, with the website's cookie sent again: the session rolls for
/// 30 days from its last use (renewed in the Directory at most once an
/// hour), and so must the cookie, or the browser would drop it 30 days
/// after sign-in (ADR 0017). A WebSocket upgrade is left alone.
pub fn renewed(response: Response, signed: &SignedIn) -> Result<Response> {
    let Some(token) = &signed.renew_cookie else {
        return Ok(response);
    };
    if response.status_code() == 101 {
        return Ok(response);
    }
    let headers = Headers::new();
    for (name, value) in response.headers().entries() {
        headers.append(&name, &value)?;
    }
    headers.append("Set-Cookie", &session_cookie(token))?;
    Ok(response.with_headers(headers))
}

/// An AI request: its key must still work, and it acts as `mcp` or `cli`.
async fn agent(req: &Request, env: &Env, secret: String) -> Result<Checked> {
    let interface = match req
        .headers()
        .get("X-Tasknotes-Interface")
        .ok()
        .flatten()
        .as_deref()
    {
        None | Some("mcp") => Interface::Mcp,
        Some("cli") => Interface::Cli,
        Some(_) => {
            return Ok(Some(Err(refuse(
                400,
                "invalid_input",
                "An Agent Key acts through the CLI or MCP",
            )?)));
        }
    };
    let key = match ask(
        env,
        &Call::AgentKey {
            secret,
            address: address(req),
        },
    )
    .await?
    {
        Ok(Value::Null) => return not_signed_in(),
        Ok(value) => serde_json::from_value::<AgentKeyUse>(value)?,
        Err(refusal) => return Ok(Some(Err(directory_refusal(&refusal)?))),
    };
    Ok(Some(Ok(SignedIn {
        account_id: key.account_id,
        interface,
        by_cookie: false,
        session: None,
        agent_key: Some(key.name),
        agent_key_id: Some(key.key_id),
        quota_bytes: key.quota_bytes,
        renew_cookie: None,
    })))
}

fn not_signed_in() -> Result<Checked> {
    Ok(Some(Err(refuse(
        401,
        "not_signed_in",
        "Sign in to continue",
    )?)))
}

/// A Directory refusal, with the HTTP status that fits its code.
pub(crate) fn directory_refusal(refusal: &Refusal) -> Result<Response> {
    let status = match refusal.code.as_str() {
        "not_found" => 404,
        "invalid_input" | "sign_in_expired" | "email_not_verified" => 400,
        "account_deleting" => 403,
        "rate_limited" => return crate::rate_limited(refusal.retry_after.unwrap_or(60)),
        _ => 503,
    };
    refuse(status, &refusal.code, &refusal.message)
}

/// The address a request comes from, for the per-address limits.
pub(crate) fn address(req: &Request) -> String {
    req.headers()
        .get("CF-Connecting-IP")
        .ok()
        .flatten()
        .unwrap_or_else(|| "unknown".to_owned())
}

/// A request from one of the Account's own sessions, not an Agent Key.
async fn person(req: &Request, env: &Env) -> Result<std::result::Result<SignedIn, Response>> {
    Ok(match signed_in(req, env).await? {
        Some(Ok(signed)) if signed.agent_key.is_none() => Ok(signed),
        Some(Ok(_)) => Err(refuse(
            403,
            "desktop_only",
            "Only the person's own windows manage the Account",
        )?),
        Some(Err(refusal)) => Err(refusal),
        None => Err(refuse(401, "not_signed_in", "Sign in to continue")?),
    })
}

/// The website's own origin is the only one that may change anything with
/// its cookie (with SameSite=Lax as the first guard). A feed WebSocket is a
/// GET but carries the cookie too, so it is checked as well.
pub fn same_origin(req: &Request, env: &Env) -> bool {
    let origin = req.headers().get("Origin").ok().flatten();
    match (origin, var(env, "PUBLIC_ORIGIN")) {
        (Some(origin), Some(ours)) => origin == ours,
        _ => false,
    }
}

#[derive(Deserialize)]
struct StartQuery {
    port: Option<u16>,
    challenge: Option<String>,
}

/// `GET /signin`, for the website, or for a desktop app with `port` and
/// `challenge`.
pub async fn start(req: &Request, env: &Env) -> Result<Response> {
    let Some(config) = Config::of(env) else {
        return not_configured();
    };
    let device = match req.query::<StartQuery>() {
        Ok(StartQuery {
            port: None,
            challenge: None,
        }) => None,
        Ok(StartQuery {
            port: Some(port),
            challenge: Some(challenge),
        }) => Some(DeviceSignIn { port, challenge }),
        _ => {
            return page(
                400,
                "This sign-in link is incomplete. Start again from Tasknotes.",
            );
        }
    };
    let begin = Call::BeginSignIn {
        device,
        address: address(req),
    };
    let pending: PendingSignIn = match ask(env, &begin).await? {
        Ok(value) => serde_json::from_value(value)?,
        Err(refusal) if refusal.code == "rate_limited" => {
            let wait = refusal.retry_after.unwrap_or(60);
            let headers = Headers::new();
            headers.set("Retry-After", &wait.to_string())?;
            return Ok(page(
                429,
                &format!("Too many sign-ins from here. Try again in {wait} seconds."),
            )?
            .with_headers(headers));
        }
        Err(refusal) if refusal.code == "invalid_input" => {
            return refuse(400, &refusal.code, &refusal.message);
        }
        Err(refusal) => return refuse(503, &refusal.code, &refusal.message),
    };
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(pending.verifier.as_bytes()));
    let mut to_google = Url::parse(&config.auth_url)?;
    to_google
        .query_pairs_mut()
        .append_pair("client_id", &config.client_id)
        .append_pair("redirect_uri", &config.redirect_uri())
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email profile")
        .append_pair("state", &pending.state)
        .append_pair("nonce", &pending.nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("prompt", "select_account");
    redirect(
        to_google.as_str(),
        &[format!(
            "{SIGN_IN_COOKIE}={}; Path=/auth; Max-Age=600; HttpOnly; Secure; SameSite=Lax",
            pending.state
        )],
    )
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// `GET /auth/callback`.
pub async fn callback(req: &Request, env: &Env) -> Result<Response> {
    let Some(config) = Config::of(env) else {
        return not_configured();
    };
    let query: CallbackQuery = req.query()?;
    if query.error.is_some() {
        return page(400, "Sign-in was cancelled. Start again from Tasknotes.");
    }
    let (Some(code), Some(state)) = (query.code, query.state) else {
        return page(
            400,
            "This sign-in link is incomplete. Start again from Tasknotes.",
        );
    };
    // The state must come back to the browser that started the sign-in.
    if cookie(req, SIGN_IN_COOKIE)
        .is_none_or(|ours| !crate::same_secret(ours.as_bytes(), state.as_bytes()))
    {
        return page(
            400,
            "This sign-in was started elsewhere. Start again from Tasknotes.",
        );
    }
    let pending: PendingSignIn = match ask(env, &Call::TakeSignIn { state }).await? {
        Ok(value) => serde_json::from_value(value)?,
        Err(_) => return page(400, "This sign-in has expired. Start again from Tasknotes."),
    };
    let who = match config.identity(&code, &pending).await? {
        Ok(who) => who,
        Err(why) => {
            console_warn!("sign-in refused: {why}");
            return page(
                400,
                "Google's answer could not be used. Start again from Tasknotes.",
            );
        }
    };
    let signed: SignIn = match ask(env, &Call::SignIn { who }).await? {
        Ok(value) => serde_json::from_value(value)?,
        Err(refusal) => return page(403, &refusal.message),
    };
    let Some(account) = signed.account() else {
        return page(403, &signed.refusal().unwrap_or_default());
    };
    let forget_sign_in =
        format!("{SIGN_IN_COOKIE}=; Path=/auth; Max-Age=0; HttpOnly; Secure; SameSite=Lax");
    // A desktop app's sign-in: the code goes to the app, not a cookie here.
    if let Some(device) = pending.device {
        let code = match ask(
            env,
            &Call::IssueDeviceCode {
                account_id: account.id.clone(),
                challenge: device.challenge,
            },
        )
        .await?
        {
            Ok(Value::String(code)) => code,
            _ => return page(503, "The sign-in could not be finished. Try again."),
        };
        return redirect(
            &format!("http://127.0.0.1:{}/?code={code}", device.port),
            &[forget_sign_in],
        );
    }
    let token = match start_session(env, &account.id, SessionKind::Web).await? {
        Ok(token) => token,
        Err(response) => return Ok(response),
    };
    redirect(
        &format!("{}/", config.origin),
        &[session_cookie(&token), forget_sign_in],
    )
}

/// `POST /signout`: ends this session, never the Account's data.
pub async fn sign_out(req: &Request, env: &Env) -> Result<Response> {
    let signed = match person(req, env).await? {
        Ok(signed) => signed,
        Err(refusal) => return Ok(refusal),
    };
    let Some(token) = signed.session else {
        return refuse(401, "not_signed_in", "Sign in to continue");
    };
    if let Err(refusal) = ask(env, &Call::EndSession { token }).await? {
        return directory_refusal(&refusal);
    }
    let headers = Headers::new();
    headers.set("Content-Type", "application/json")?;
    headers.set(
        "Set-Cookie",
        &format!("{SESSION_COOKIE}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax"),
    )?;
    Ok(Response::ok(json!({"ok": true}).to_string())?.with_headers(headers))
}

#[derive(Deserialize)]
struct DeviceCode {
    code: String,
    verifier: String,
}

/// `POST /v1/device/session`: a desktop app trades its one-time code and
/// its secret for a device session.
pub async fn device_session(mut req: Request, env: &Env) -> Result<Response> {
    let Ok(DeviceCode { code, verifier }) = req.json::<DeviceCode>().await else {
        return refuse(400, "invalid_input", "Send {\"code\": …, \"verifier\": …}");
    };
    match ask(env, &Call::RedeemDeviceCode { code, verifier }).await? {
        Ok(value) => Response::from_json(&json!({
            "ok": true,
            "token": value["token"],
            "account": value["account"],
        })),
        Err(refusal) => directory_refusal(&refusal),
    }
}

#[derive(Deserialize)]
struct NewKey {
    name: String,
}

/// `/v1/keys` and `/v1/keys/<id>`: the Account's Agent Keys.
pub async fn keys(mut req: Request, env: &Env, key_id: Option<&str>) -> Result<Response> {
    let signed = match person(&req, env).await? {
        Ok(signed) => signed,
        Err(refusal) => return Ok(refusal),
    };
    let account_id = signed.account_id.clone();
    let answer = match (req.method(), key_id) {
        (Method::Get, None) => ask(env, &Call::AgentKeys { account_id }).await?,
        (Method::Post, None) => {
            let Ok(NewKey { name }) = req.json::<NewKey>().await else {
                return refuse(400, "invalid_input", "Send {\"name\": …}");
            };
            ask(env, &Call::CreateAgentKey { account_id, name }).await?
        }
        (Method::Delete, Some(key_id)) => {
            ask(
                env,
                &Call::RevokeAgentKey {
                    account_id,
                    key_id: key_id.to_owned(),
                },
            )
            .await?
        }
        _ => {
            return refuse(
                405,
                "invalid_input",
                "Use GET or POST /v1/keys, or DELETE /v1/keys/<id>",
            );
        }
    };
    let response = match answer {
        Ok(Value::Array(keys)) => Response::from_json(&json!({"ok": true, "keys": keys})),
        // Shown once: the secret is in this answer and nowhere else.
        Ok(Value::Object(created)) => Response::from_json(&json!({
            "ok": true,
            "key": created["key"],
            "secret": created["secret"],
        })),
        Ok(_) => Response::from_json(&json!({"ok": true})),
        Err(refusal) => directory_refusal(&refusal),
    }?;
    renewed(response, &signed)
}

#[derive(Deserialize)]
struct MeChange {
    display_name: String,
}

/// `GET` and `PATCH /v1/me`.
pub async fn me(mut req: Request, env: &Env) -> Result<Response> {
    let signed = match person(&req, env).await? {
        Ok(signed) => signed,
        Err(refusal) => return Ok(refusal),
    };
    let answer = match req.method() {
        Method::Get => {
            ask(
                env,
                &Call::Account {
                    id: signed.account_id.clone(),
                },
            )
            .await?
        }
        Method::Patch => {
            let Ok(change) = req.json::<MeChange>().await else {
                return refuse(400, "invalid_input", "Send {\"display_name\": …}");
            };
            ask(
                env,
                &Call::SetDisplayName {
                    id: signed.account_id.clone(),
                    name: change.display_name,
                },
            )
            .await?
        }
        _ => return refuse(405, "invalid_input", "Use GET or PATCH"),
    };
    renewed(account_answer(answer)?, &signed)
}

fn account_answer(answer: Answer) -> Result<Response> {
    match answer {
        Ok(value) => {
            let account: AccountInfo = serde_json::from_value(value)?;
            Response::from_json(&json!({"ok": true, "account": account}))
        }
        Err(refusal) => directory_refusal(&refusal),
    }
}

async fn start_session(
    env: &Env,
    account_id: &str,
    kind: SessionKind,
) -> Result<std::result::Result<String, Response>> {
    Ok(
        match ask(
            env,
            &Call::StartSession {
                account_id: account_id.to_owned(),
                kind,
            },
        )
        .await?
        {
            Ok(Value::String(token)) => Ok(token),
            Ok(_) => Err(refuse(503, "storage_unavailable", "No session was made")?),
            Err(refusal) => Err(refuse(503, &refusal.code, &refusal.message)?),
        },
    )
}

fn session_cookie(token: &str) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
        SESSION_DAYS * 24 * 60 * 60
    )
}

struct Config {
    client_id: String,
    client_secret: String,
    origin: String,
    auth_url: String,
    token_url: String,
    issuers: Vec<String>,
}

impl Config {
    fn of(env: &Env) -> Option<Self> {
        let token_url = var(env, "GOOGLE_TOKEN_URL").unwrap_or_else(|| GOOGLE_TOKEN_URL.into());
        // The ID token is trusted because it comes straight from the token
        // endpoint: only over HTTPS, or from the loopback address in tests.
        let parsed = Url::parse(&token_url).ok()?;
        let loopback = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost"));
        if parsed.scheme() != "https" && !loopback {
            return None;
        }
        Some(Self {
            client_id: var(env, "GOOGLE_CLIENT_ID")?,
            client_secret: env.secret("GOOGLE_CLIENT_SECRET").ok()?.to_string(),
            origin: var(env, "PUBLIC_ORIGIN")?,
            auth_url: var(env, "GOOGLE_AUTH_URL").unwrap_or_else(|| GOOGLE_AUTH_URL.into()),
            token_url,
            issuers: var(env, "GOOGLE_ISSUER").map_or_else(
                || {
                    GOOGLE_ISSUERS
                        .iter()
                        .map(|issuer| (*issuer).to_owned())
                        .collect()
                },
                |issuer| vec![issuer],
            ),
        })
    }

    fn redirect_uri(&self) -> String {
        format!("{}/auth/callback", self.origin)
    }

    /// Exchanges Google's code and reads the ID token Google sent back.
    async fn identity(
        &self,
        code: &str,
        pending: &PendingSignIn,
    ) -> Result<std::result::Result<GoogleIdentity, String>> {
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("client_id", &self.client_id)
            .append_pair("client_secret", &self.client_secret)
            .append_pair("redirect_uri", &self.redirect_uri())
            .append_pair("code_verifier", &pending.verifier)
            .finish();
        let headers = Headers::new();
        headers.set("Content-Type", "application/x-www-form-urlencoded")?;
        headers.set("Accept", "application/json")?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(JsValue::from_str(&form)));
        let mut answer = Fetch::Request(Request::new_with_init(&self.token_url, &init)?)
            .send()
            .await?;
        if answer.status_code() != 200 {
            return Ok(Err(format!(
                "the token endpoint answered {}",
                answer.status_code()
            )));
        }
        let tokens: Value = answer.json().await?;
        let Some(id_token) = tokens["id_token"].as_str() else {
            return Ok(Err("no ID token".into()));
        };
        Ok(self.read_id_token(id_token, pending, Date::now().as_millis() as i64))
    }

    fn read_id_token(
        &self,
        id_token: &str,
        pending: &PendingSignIn,
        now: i64,
    ) -> std::result::Result<GoogleIdentity, String> {
        let payload = id_token.split('.').nth(1).ok_or("not a JWT")?;
        let bytes = URL_SAFE_NO_PAD
            .decode(payload.trim_end_matches('='))
            .map_err(|_| "not base64url")?;
        let claims: Value = serde_json::from_slice(&bytes).map_err(|_| "not JSON")?;
        let issuer = claims["iss"].as_str().unwrap_or_default();
        if !self.issuers.iter().any(|ours| ours == issuer) {
            return Err(format!("issuer {issuer:?}"));
        }
        let audience_ok = match &claims["aud"] {
            Value::String(aud) => *aud == self.client_id,
            Value::Array(auds) => {
                auds.iter().any(|aud| aud.as_str() == Some(&self.client_id))
                    && claims["azp"].as_str() == Some(&self.client_id)
            }
            _ => false,
        };
        if !audience_ok {
            return Err("audience".into());
        }
        let expires = claims["exp"].as_i64().ok_or("no expiry")?;
        if expires * 1000 <= now {
            return Err("expired".into());
        }
        if claims["nonce"].as_str() != Some(pending.nonce.as_str()) {
            return Err("nonce".into());
        }
        let subject = claims["sub"]
            .as_str()
            .filter(|sub| !sub.is_empty())
            .ok_or("no subject")?;
        let email = claims["email"].as_str().ok_or("no email")?;
        let verified = match &claims["email_verified"] {
            Value::Bool(verified) => *verified,
            Value::String(verified) => verified == "true",
            _ => false,
        };
        Ok(GoogleIdentity {
            subject: subject.to_owned(),
            email: email.to_owned(),
            email_verified: verified,
            name: claims["name"].as_str().map(str::to_owned),
        })
    }
}

pub(crate) fn var(env: &Env, name: &str) -> Option<String> {
    env.var(name)
        .ok()
        .map(|value| value.to_string())
        .filter(|value| !value.is_empty())
}

fn not_configured() -> Result<Response> {
    refuse(
        503,
        "not_configured",
        "Sign-in is not configured on this Worker",
    )
}

fn cookie(req: &Request, name: &str) -> Option<String> {
    let header = req.headers().get("Cookie").ok().flatten()?;
    header.split(';').find_map(|pair| {
        let (key, value) = pair.trim().split_once('=')?;
        (key == name && !value.is_empty()).then(|| value.to_owned())
    })
}

pub fn bearer(req: &Request) -> Option<String> {
    req.headers()
        .get("Authorization")
        .ok()
        .flatten()
        .and_then(|value| value.strip_prefix("Bearer ").map(str::to_owned))
}

/// A 302 to `location` that sets `cookies`: a redirect made by the runtime
/// cannot take headers afterwards.
fn redirect(location: &str, cookies: &[String]) -> Result<Response> {
    let headers = Headers::new();
    headers.set("Location", location)?;
    for cookie in cookies {
        headers.append("Set-Cookie", cookie)?;
    }
    Ok(Response::empty()?.with_status(302).with_headers(headers))
}

/// A short page for the browser, with our own fixed text only, and the
/// way to sign in and to the privacy page.
pub(crate) fn page(status: u16, message: &str) -> Result<Response> {
    let escaped = crate::admin::escape(message);
    Ok(Response::from_html(format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <title>Tasknotes</title><p>{escaped}</p>\
         <p><a href=\"/signin\">Continue with Google</a> · <a href=\"/privacy\">Privacy</a></p>"
    ))?
    .with_status(status))
}
