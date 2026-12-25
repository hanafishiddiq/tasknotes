//! What the Mac asks of the Account besides keeping its copy in step: the
//! person (`/v1/me`), Agent Keys, Snapshots, the export, the one-time
//! import, and signing out. Each call is one request with the device
//! session.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tasknotes_core::directory::{AccountInfo, AgentKeyInfo};
use tasknotes_core::snapshot::{Snapshot, SnapshotEntry};

use crate::remote::{agent, read};
use crate::wire::{RemoteError, Reply, failure, query_value};

/// An Agent Key just made: its secret is shown this once.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct NewAgentKey {
    pub key: AgentKeyInfo,
    pub secret: String,
}

/// The Account at `origin`, reached with a device session.
pub struct Online {
    origin: String,
    account: String,
    token: String,
    agent: ureq::Agent,
}

impl Online {
    pub fn new(origin: &str, account: &str, token: &str) -> Self {
        Self {
            origin: origin.to_owned(),
            account: account.to_owned(),
            token: token.to_owned(),
            agent: agent(),
        }
    }

    pub fn me(&self) -> Result<AccountInfo, RemoteError> {
        field(self.call("GET", "/v1/me", None)?, "account")
    }

    pub fn set_display_name(&self, name: &str) -> Result<AccountInfo, RemoteError> {
        let body = json!({"display_name": name});
        field(
            self.call("PATCH", "/v1/me", Some(json_body(&body)))?,
            "account",
        )
    }

    pub fn keys(&self) -> Result<Vec<AgentKeyInfo>, RemoteError> {
        field(self.call("GET", "/v1/keys", None)?, "keys")
    }

    pub fn create_key(&self, name: &str) -> Result<NewAgentKey, RemoteError> {
        let body = json!({"name": name});
        let reply = self.call("POST", "/v1/keys", Some(json_body(&body)))?;
        parse(reply)
    }

    pub fn revoke_key(&self, id: &str) -> Result<(), RemoteError> {
        self.call("DELETE", &format!("/v1/keys/{}", query_value(id)), None)?;
        Ok(())
    }

    pub fn snapshots(&self) -> Result<Vec<SnapshotEntry>, RemoteError> {
        field(self.call("GET", &self.db("snapshots"), None)?, "snapshots")
    }

    /// Takes a Manual Snapshot now.
    pub fn take_snapshot(&self) -> Result<SnapshotEntry, RemoteError> {
        parse(self.call("POST", &self.db("snapshots"), Some(Vec::new()))?)
    }

    pub fn snapshot(&self, id: &str) -> Result<Snapshot, RemoteError> {
        let path = self.db(&format!("snapshots/{}", query_value(id)));
        parse(self.call("GET", &path, None)?)
    }

    /// Restores a Snapshot over the Account; every copy rebuilds. Answers
    /// the Pre-restore Snapshot kept first.
    pub fn restore(&self, id: &str) -> Result<SnapshotEntry, RemoteError> {
        let path = self.db(&format!("snapshots/{}/restore", query_value(id)));
        field(self.call("POST", &path, Some(Vec::new()))?, "pre_restore")
    }

    /// The JSON export, with images; `private` adds the Notes excluded from
    /// AI.
    pub fn export_json(&self, private: bool) -> Result<Vec<u8>, RemoteError> {
        let path = if private {
            self.db("export.json?private=true")
        } else {
            self.db("export.json")
        };
        Ok(self.call("GET", &path, None)?.body)
    }

    /// Loads a Snapshot into the Account, which must hold nothing yet; the
    /// answer names the images whose bytes are to follow.
    pub fn import(&self, snapshot: &Snapshot) -> Result<Vec<String>, RemoteError> {
        let body = serde_json::to_vec(snapshot).map_err(|e| unreadable(e.to_string()))?;
        field(self.call("POST", &self.db("import"), Some(body))?, "images")
    }

    /// The bytes of an image a loaded Snapshot names.
    pub fn put_image(&self, id: &str, media_type: &str, bytes: &[u8]) -> Result<(), RemoteError> {
        let url = format!(
            "{}{}",
            self.origin,
            self.db(&format!("images/{}", query_value(id)))
        );
        let reply = read(
            self.agent
                .put(&url)
                .header("Authorization", format!("Bearer {}", self.token))
                .header("Content-Type", media_type)
                .send(bytes),
        )?;
        match reply.status {
            200..=299 => Ok(()),
            _ => Err(failure(&reply)),
        }
    }

    /// Ends this Mac's session online; an ended one is already signed out.
    pub fn sign_out(&self) -> Result<(), RemoteError> {
        match self.call("POST", "/signout", Some(Vec::new())) {
            Ok(_) | Err(RemoteError::SignedOut) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn db(&self, path: &str) -> String {
        crate::wire::db(&self.account, path)
    }

    fn call(&self, method: &str, path: &str, body: Option<Vec<u8>>) -> Result<Reply, RemoteError> {
        let url = format!("{}{path}", self.origin);
        let bearer = format!("Bearer {}", self.token);
        let response = match (method, body) {
            ("GET", _) => self.agent.get(&url).header("Authorization", &bearer).call(),
            ("DELETE", _) => self
                .agent
                .delete(&url)
                .header("Authorization", &bearer)
                .call(),
            ("PATCH", body) => self
                .agent
                .patch(&url)
                .header("Authorization", &bearer)
                .header("Content-Type", "application/json")
                .send(&body.unwrap_or_default()[..]),
            (_, body) => self
                .agent
                .post(&url)
                .header("Authorization", &bearer)
                .header("Content-Type", "application/json")
                .send(&body.unwrap_or_default()[..]),
        };
        let reply = read(response)?;
        match reply.status {
            200..=299 => Ok(reply),
            _ => Err(failure(&reply)),
        }
    }
}

fn json_body(value: &Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

fn unreadable(why: String) -> RemoteError {
    RemoteError::Unreachable(why)
}

fn parse<T: DeserializeOwned>(reply: Reply) -> Result<T, RemoteError> {
    serde_json::from_slice(&reply.body).map_err(|e| unreadable(e.to_string()))
}

fn field<T: DeserializeOwned>(reply: Reply, name: &str) -> Result<T, RemoteError> {
    let mut value: Value = parse(reply)?;
    serde_json::from_value(value[name].take()).map_err(|e| unreadable(e.to_string()))
}
