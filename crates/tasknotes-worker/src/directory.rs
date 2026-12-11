//! The Directory Durable Object (batch 6, ADR 0017): one object, named
//! `directory`, holding `tasknotes_core::directory`. Only the Worker calls
//! it, with one [`Call`] per request; no address reaches it from outside.
//!
//! Every request passes through it (its session or Agent Key is checked
//! here), so it also keeps the per-address rate limits: sign-ins started
//! (`SIGN_IN_LIMIT` per 10 minutes, default 20) and signed-in requests
//! (`REQUEST_LIMIT` a minute, default 1,200). Past either it answers
//! `rate_limited`, which the Worker sends as 429.

use std::cell::RefCell;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tasknotes_core::directory::{
    DeviceSignIn, Directory as Rules, DirectoryError, Erased, GoogleIdentity, SessionKind,
};
use tasknotes_core::limits::RateLimit;
use wasm_bindgen::JsValue;
use worker::*;

/// One question to the Directory.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Call {
    BeginSignIn {
        device: Option<DeviceSignIn>,
        /// The address the sign-in comes from, for its rate limit.
        address: String,
    },
    IssueDeviceCode {
        account_id: String,
        challenge: String,
    },
    RedeemDeviceCode {
        code: String,
        verifier: String,
    },
    CreateAgentKey {
        account_id: String,
        name: String,
    },
    AgentKeys {
        account_id: String,
    },
    AgentKey {
        secret: String,
        address: String,
    },
    RevokeAgentKey {
        account_id: String,
        key_id: String,
    },
    TakeSignIn {
        state: String,
    },
    SignIn {
        who: GoogleIdentity,
    },
    StartSession {
        account_id: String,
        kind: SessionKind,
    },
    Session {
        token: String,
        address: String,
    },
    EndSession {
        token: String,
    },
    Account {
        id: String,
    },
    SetDisplayName {
        id: String,
        name: String,
    },
    SetTimeZone {
        id: String,
        zone: String,
    },
    // Admin (the Operator only; the Worker checks who asks).
    Overview,
    SetSignupLimit {
        limit: Option<u32>,
    },
    SetQuota {
        account_id: String,
        bytes: i64,
    },
    DeletionPreview {
        account_id: String,
    },
    BeginAccountDeletion {
        account_id: String,
        email: String,
    },
    FinishAccountDeletion {
        account_id: String,
        erased: Erased,
    },
}

/// The Directory's refusal.
#[derive(Debug)]
pub struct Refusal {
    pub code: String,
    pub message: String,
    /// For `rate_limited`: whole seconds to wait.
    pub retry_after: Option<u64>,
}

/// The Directory's answer: the value, or its refusal.
pub type Answer = std::result::Result<Value, Refusal>;

/// Asks the Directory, from the Worker.
pub async fn ask(env: &Env, call: &Call) -> Result<Answer> {
    let stub = env.durable_object("DIRECTORY")?.get_by_name("directory")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_body(Some(JsValue::from_str(&serde_json::to_string(call)?)));
    let mut answer = stub
        .fetch_with_request(Request::new_with_init("https://directory/", &init)?)
        .await?;
    let body: Value = answer.json().await?;
    if body["ok"] == json!(true) {
        Ok(Ok(body["value"].clone()))
    } else {
        Ok(Err(Refusal {
            code: body["error"]["code"]
                .as_str()
                .unwrap_or("internal")
                .to_owned(),
            message: body["error"]["message"].as_str().unwrap_or("").to_owned(),
            retry_after: body["error"]["retry_after"].as_u64(),
        }))
    }
}

#[durable_object]
pub struct Directory {
    state: State,
    rules: RefCell<Option<Rc<Rules>>>,
    sign_ins: RefCell<RateLimit>,
    requests: RefCell<RateLimit>,
}

/// How long a sign-in limit window lasts.
const SIGN_IN_WINDOW_MS: i64 = 10 * 60 * 1000;
const MINUTE_MS: i64 = 60 * 1000;

/// A limit from the Worker's variables, or its default.
pub fn limit_of(env: &Env, name: &str, default: u32) -> u32 {
    crate::sign_in::var(env, name)
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

impl Directory {
    fn rules(&self) -> std::result::Result<Rc<Rules>, DirectoryError> {
        if let Some(rules) = self.rules.borrow().as_ref() {
            return Ok(Rc::clone(rules));
        }
        let storage: JsValue = self.state.storage().as_raw().into();
        let rules = Rc::new(Rules::on_durable_object(storage)?);
        *self.rules.borrow_mut() = Some(Rc::clone(&rules));
        Ok(rules)
    }

    /// Counts a request against its address's limit.
    fn limited(&self, call: &Call, now: i64) -> Option<u64> {
        let (limit, address) = match call {
            Call::BeginSignIn { address, .. } => (&self.sign_ins, address),
            Call::Session { address, .. } | Call::AgentKey { address, .. } => {
                (&self.requests, address)
            }
            _ => return None,
        };
        limit.borrow_mut().hit(address, now).err()
    }

    fn answer(&self, call: Call) -> std::result::Result<Value, DirectoryError> {
        let rules = self.rules()?;
        let now = Date::now().as_millis() as i64;
        Ok(match call {
            Call::BeginSignIn { device, .. } => to_value(&rules.begin_sign_in(device, now)?),
            Call::IssueDeviceCode {
                account_id,
                challenge,
            } => json!(rules.issue_device_code(&account_id, &challenge, now)?),
            Call::RedeemDeviceCode { code, verifier } => {
                let (token, account) = rules.redeem_device_code(&code, &verifier, now)?;
                json!({"token": token, "account": account})
            }
            Call::CreateAgentKey { account_id, name } => {
                let (key, secret) = rules.create_agent_key(&account_id, &name, now)?;
                json!({"key": key, "secret": secret})
            }
            Call::AgentKeys { account_id } => to_value(&rules.agent_keys(&account_id)?),
            Call::AgentKey { secret, .. } => to_value(&rules.agent_key(&secret, now)?),
            Call::RevokeAgentKey { account_id, key_id } => {
                rules.revoke_agent_key(&account_id, &key_id, now)?;
                Value::Null
            }
            Call::TakeSignIn { state } => to_value(&rules.take_sign_in(&state, now)?),
            Call::SignIn { who } => to_value(&rules.sign_in(&who, now)?),
            Call::StartSession { account_id, kind } => {
                json!(rules.start_session(&account_id, kind, now)?)
            }
            Call::Session { token, .. } => to_value(&rules.session(&token, now)?),
            Call::EndSession { token } => {
                rules.end_session(&token)?;
                Value::Null
            }
            Call::Account { id } => to_value(&rules.account(&id)?),
            Call::SetDisplayName { id, name } => to_value(&rules.set_display_name(&id, &name)?),
            Call::SetTimeZone { id, zone } => to_value(&rules.set_time_zone(&id, &zone)?),
            Call::Overview => json!({
                "accounts": rules.accounts()?,
                "waitlist": rules.waitlist()?,
                "signup_limit": rules.signup_limit()?,
                "log": rules.operator_log(100)?,
            }),
            Call::SetSignupLimit { limit } => {
                rules.set_signup_limit(limit, now)?;
                Value::Null
            }
            Call::SetQuota { account_id, bytes } => {
                to_value(&rules.set_quota(&account_id, bytes, now)?)
            }
            Call::DeletionPreview { account_id } => to_value(&rules.deletion_preview(&account_id)?),
            Call::BeginAccountDeletion { account_id, email } => {
                to_value(&rules.begin_account_deletion(&account_id, &email, now)?)
            }
            Call::FinishAccountDeletion { account_id, erased } => {
                rules.finish_account_deletion(&account_id, &erased, now)?;
                Value::Null
            }
        })
    }
}

impl DurableObject for Directory {
    fn new(state: State, env: Env) -> Self {
        Self {
            state,
            rules: RefCell::new(None),
            sign_ins: RefCell::new(RateLimit::new(
                limit_of(&env, "SIGN_IN_LIMIT", 20),
                SIGN_IN_WINDOW_MS,
            )),
            requests: RefCell::new(RateLimit::new(
                limit_of(&env, "REQUEST_LIMIT", 1200),
                MINUTE_MS,
            )),
        }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let call: Call = match req.json().await {
            Ok(call) => call,
            Err(_) => {
                return Response::from_json(&json!({
                    "ok": false,
                    "error": {"code": "invalid_input", "message": "Not a Directory call"}
                }));
            }
        };
        if let Some(wait) = self.limited(&call, Date::now().as_millis() as i64) {
            return Response::from_json(&json!({
                "ok": false,
                "error": {
                    "code": "rate_limited",
                    "message": format!("Too many requests; try again in {wait} seconds"),
                    "retry_after": wait,
                }
            }));
        }
        Response::from_json(&match self.answer(call) {
            Ok(value) => json!({"ok": true, "value": value}),
            Err(error) => json!({
                "ok": false,
                "error": {"code": error.code(), "message": error.to_string()}
            }),
        })
    }
}

fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}
