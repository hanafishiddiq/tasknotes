//! Speaks MCP (newline-delimited JSON-RPC 2.0) to Tasknotes as a client
//! does. Synthetic data only.
//!
//! `tasknotes-mcp` reaches only an Account, with an Agent Key (batch 6,
//! ADR 0018, Ticket 03). With `TASKNOTES_TEST_URL` (the Worker's
//! `test/thin.test.mjs` sets it) each test gets a fresh synthetic Account in
//! `wrangler dev` and spawns the real binary with its own Agent Key. Without
//! it the same stdio bridge answers in-process through `remote::answer`, the
//! Account's own `/mcp`, on a store in a temporary directory opened as MCP.
//! Tests that also reach into that store directly (the person in the
//! window) run only in-process and return early on a remote run
//! (`local_only`).

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use serde_json::{Value, json};
use tasknotes_cli::remote::Reply;
use tasknotes_core::audit::Interface;
use tasknotes_core::tasks::TaskStore;
use tasknotes_mcp::stdio::Bridge;

pub const PROTOCOL: &str = "2025-06-18";

pub struct Data {
    pub dir: tempfile::TempDir,
    /// The Agent Key of this test's own Account, on a remote run.
    key: Option<String>,
}

/// The Account's address on a remote run.
pub fn account_url() -> Option<String> {
    std::env::var("TASKNOTES_TEST_URL")
        .ok()
        .filter(|url| !url.is_empty())
}

/// True on a run against the Account in `wrangler dev`. A test that also
/// seeds or reads the Account's store directly (the person's own edits beside
/// the AI's) runs only in-process, on the same code the Account runs, and
/// returns early here. Nothing here tests the retired local mode.
pub fn remote_run() -> bool {
    account_url().is_some()
}

/// A fresh synthetic Account and its Agent Key, from the test's minting
/// helper (`TASKNOTES_TEST_MINT`).
fn mint_key() -> String {
    let mint = std::env::var("TASKNOTES_TEST_MINT").expect("TASKNOTES_TEST_MINT");
    let answer: Value = ureq::post(&mint)
        .send_empty()
        .unwrap()
        .body_mut()
        .read_json()
        .unwrap();
    answer["secret"].as_str().unwrap().to_owned()
}

impl Data {
    /// A client with an Agent Key: on a remote run, a fresh synthetic
    /// Account; otherwise an empty store answered in-process.
    pub fn trusted() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            key: account_url().is_some().then(mint_key),
        }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn db(&self) -> PathBuf {
        self.dir.path().join("tasknotes.db")
    }

    /// The store directly: the person in the window (in-process only).
    pub fn desktop(&self) -> TaskStore {
        TaskStore::open(&self.db()).unwrap()
    }

    /// Start the server and complete the MCP handshake.
    pub fn server(&self) -> Server {
        let mut server = self.connect();
        server.initialize();
        server
    }

    /// The server before the handshake.
    pub fn connect(&self) -> Server {
        match &self.key {
            Some(key) => Server::spawn(self.path(), key),
            None => Server::in_account(self.db()),
        }
    }
}

pub struct Server {
    process: Option<(Child, Option<ChildStdin>, PathBuf, tempfile::TempDir)>,
    /// In-process: the bridge, the store's file and where answers go.
    bridge: Option<(Bridge, PathBuf, Sender<String>)>,
    lines: Receiver<String>,
    next_id: i64,
}

impl Server {
    /// The real binary with an Agent Key, on a remote run.
    fn spawn(home: &Path, key: &str) -> Self {
        let stderr_dir = tempfile::tempdir().unwrap();
        let stderr_path = stderr_dir.path().join("stderr.txt");
        let mut child = Command::new(env!("CARGO_BIN_EXE_tasknotes-mcp"))
            .env_remove("TASKNOTES_DATA_DIR")
            .env("TASKNOTES_AGENT_KEY", key)
            .env("TASKNOTES_URL", account_url().unwrap())
            .env("HOME", home.join("home"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(&stderr_path).unwrap())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        Self {
            process: Some((child, stdin, stderr_path, stderr_dir)),
            bridge: None,
            lines,
            next_id: 1,
        }
    }

    /// The stdio bridge answered by the Account's `/mcp` in-process.
    fn in_account(db: PathBuf) -> Self {
        let (tx, lines) = channel();
        Self {
            process: None,
            bridge: Some((Bridge::default(), db, tx)),
            lines,
            next_id: 1,
        }
    }

    pub fn send_line(&mut self, line: &str) {
        if let Some((bridge, db, tx)) = self.bridge.as_mut() {
            if line.trim().is_empty() {
                return;
            }
            let tools = tasknotes_mcp::tools::all();
            let db = db.clone();
            let mut post = |body: &[u8], headers: &[(&str, &str)]| {
                // `Account::post` sends the body as JSON.
                let header = |name: &str| {
                    headers
                        .iter()
                        .find(|(given, _)| given.eq_ignore_ascii_case(name))
                        .map(|(_, value)| (*value).to_owned())
                        .or_else(|| (name == "content-type").then(|| "application/json".to_owned()))
                };
                let answer =
                    tasknotes_mcp::remote::answer(header, body, &tools, |tool, arguments| {
                        let store = TaskStore::open_as(&db, Interface::Mcp).unwrap();
                        tasknotes_mcp::envelope(&store, tool, arguments)
                    });
                Ok(Reply {
                    status: answer.status,
                    content_type: answer.content_type.to_owned(),
                    body: answer.body.into_bytes(),
                })
            };
            for answer in bridge.answer(line, &mut post) {
                tx.send(answer.to_string()).unwrap();
            }
            return;
        }
        let (_, stdin, _, _) = self.process.as_mut().unwrap();
        let stdin = stdin.as_mut().unwrap();
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    /// The next message the server writes, as JSON; panics after 15 s.
    pub fn read(&mut self) -> Value {
        match self.lines.recv_timeout(Duration::from_secs(15)) {
            Ok(line) => serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("stdout line is not JSON ({e}): {line:?}")),
            Err(RecvTimeoutError::Timeout) => panic!("no reply from the MCP server"),
            Err(RecvTimeoutError::Disconnected) => panic!("the MCP server closed stdout"),
        }
    }

    /// Whether the server writes anything within `wait`.
    pub fn silent_for(&mut self, wait: Duration) -> bool {
        matches!(
            self.lines.recv_timeout(wait),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected)
        )
    }

    /// Send one request and return its full JSON-RPC response.
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.send_line(&message.to_string());
        let response = self.read();
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id, "reply to another request: {response}");
        response
    }

    pub fn notify(&mut self, method: &str) {
        self.send_line(&json!({"jsonrpc": "2.0", "method": method}).to_string());
    }

    pub fn initialize(&mut self) -> Value {
        let response = self.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "synthetic-test-client", "version": "0.0.1"},
            }),
        );
        assert!(
            response.get("result").is_some(),
            "initialize failed: {response}"
        );
        self.notify("notifications/initialized");
        response
    }

    pub fn tools(&mut self) -> Vec<Value> {
        let response = self.request("tools/list", json!({}));
        response["result"]["tools"].as_array().unwrap().clone()
    }

    /// Call a tool and return its envelope. Checks the result is the same
    /// envelope as text and as structured content, flagged as an error
    /// exactly when the envelope says `ok: false`.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let response = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = response
            .get("result")
            .unwrap_or_else(|| panic!("{tool} returned a protocol error: {response}"));
        let envelope = result["structuredContent"].clone();
        assert_eq!(envelope["schema_version"], 1, "{tool}: {result}");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            envelope,
            "{tool}: text and structured content agree"
        );
        assert_eq!(
            result["isError"],
            envelope["ok"] == false,
            "{tool}: {result}"
        );
        envelope
    }

    /// Call and require `ok: true`.
    pub fn ok(&mut self, tool: &str, arguments: Value) -> Value {
        let envelope = self.call(tool, arguments.clone());
        assert_eq!(
            envelope["ok"], true,
            "{tool} {arguments} failed: {envelope}"
        );
        envelope
    }

    /// Call and require a refusal with `code`; returns the `error` object.
    pub fn refused(&mut self, tool: &str, arguments: Value, code: &str) -> Value {
        let envelope = self.call(tool, arguments.clone());
        assert_eq!(envelope["ok"], false, "{tool} {arguments}: {envelope}");
        assert_eq!(
            envelope["error"]["code"], code,
            "{tool} {arguments}: {envelope}"
        );
        envelope["error"].clone()
    }

    /// What the binary wrote on stderr; nothing in-process.
    pub fn stderr(&self) -> String {
        self.process
            .as_ref()
            .map(|(_, _, path, _)| std::fs::read_to_string(path).unwrap_or_default())
            .unwrap_or_default()
    }

    /// Close stdin and wait for the server to exit; returns its status code.
    pub fn close(mut self) -> Option<i32> {
        let Some((child, stdin, _, _)) = self.process.as_mut() else {
            return Some(0);
        };
        drop(stdin.take());
        for _ in 0..150 {
            if let Some(status) = child.try_wait().unwrap() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the MCP server did not exit after stdin closed");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some((child, _, _, _)) = self.process.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
