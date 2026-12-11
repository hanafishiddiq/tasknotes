//! The Directory Durable Object (batch 6, ADR 0017): one object, named
//! `directory`, holding `tasknotes_core::directory`. Only the Worker calls
//! it, with one [`Call`] per request; no address reaches it from outside.

use std::cell::RefCell;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tasknotes_core::directory::{
    DeviceSignIn, Directory as Rules, DirectoryError, GoogleIdentity, SessionKind,
};
use wasm_bindgen::JsValue;
use worker::*;

/// One question to the Directory.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Call {
    BeginSignIn {
        device: Option<DeviceSignIn>,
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
}

/// The Directory's answer: the value, or its refusal.
pub type Answer = std::result::Result<Value, (String, String)>;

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
        Ok(Err((
            body["error"]["code"]
                .as_str()
                .unwrap_or("internal")
                .to_owned(),
            body["error"]["message"].as_str().unwrap_or("").to_owned(),
        )))
    }
}

#[durable_object]
pub struct Directory {
    state: State,
    rules: RefCell<Option<Rc<Rules>>>,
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

    fn answer(&self, call: Call) -> std::result::Result<Value, DirectoryError> {
        let rules = self.rules()?;
        let now = Date::now().as_millis() as i64;
        Ok(match call {
            Call::BeginSignIn { device } => to_value(&rules.begin_sign_in(device, now)?),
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
            Call::AgentKey { secret } => to_value(&rules.agent_key(&secret, now)?),
            Call::RevokeAgentKey { account_id, key_id } => {
                rules.revoke_agent_key(&account_id, &key_id, now)?;
                Value::Null
            }
            Call::TakeSignIn { state } => to_value(&rules.take_sign_in(&state, now)?),
            Call::SignIn { who } => to_value(&rules.sign_in(&who, now)?),
            Call::StartSession { account_id, kind } => {
                json!(rules.start_session(&account_id, kind, now)?)
            }
            Call::Session { token } => to_value(&rules.session(&token, now)?),
            Call::EndSession { token } => {
                rules.end_session(&token)?;
                Value::Null
            }
            Call::Account { id } => to_value(&rules.account(&id)?),
            Call::SetDisplayName { id, name } => to_value(&rules.set_display_name(&id, &name)?),
        })
    }
}

impl DurableObject for Directory {
    fn new(state: State, _env: Env) -> Self {
        Self {
            state,
            rules: RefCell::new(None),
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
