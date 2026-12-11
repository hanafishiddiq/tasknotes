//! Runs CLI commands as the Account runs them. Synthetic data only.
//!
//! The CLI reaches only an Account, with an Agent Key (batch 6, ADR 0018,
//! Ticket 03). With `TASKNOTES_TEST_URL` (the Worker's `test/thin.test.mjs`
//! sets it) each test gets a fresh synthetic Account in `wrangler dev` and
//! runs the built `tasknotes` binary with its own Agent Key. Without it the
//! words go to `run_in_account`, the function the Account itself runs them
//! with, on a store in a temporary directory opened as the CLI. Tests that
//! also reach into that store directly (the person in the window) run only
//! in-process and return early on a remote run (`local_only`).

#![allow(dead_code)]

use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::Value;
use tasknotes_core::audit::Interface;
use tasknotes_core::tasks::TaskStore;

pub struct Cli {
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
pub fn mint_key() -> String {
    let mint = std::env::var("TASKNOTES_TEST_MINT").expect("TASKNOTES_TEST_MINT");
    let answer: serde_json::Value = ureq::post(&mint)
        .send_empty()
        .unwrap()
        .body_mut()
        .read_json()
        .unwrap();
    answer["secret"].as_str().unwrap().to_owned()
}

pub struct Run {
    pub code: i32,
    pub json: Value,
    pub stderr: String,
}

impl Cli {
    /// A CLI with an Agent Key: on a remote run, a fresh synthetic Account;
    /// otherwise an empty store the commands run on in-process.
    pub fn trusted() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            key: account_url().is_some().then(mint_key),
        }
    }

    pub fn db(&self) -> PathBuf {
        self.dir.path().join("tasknotes.db")
    }

    /// The built binary with this test's Agent Key (a remote run only).
    pub fn command(&self, args: &[&str]) -> Command {
        let key = self
            .key
            .as_ref()
            .expect("the binary runs only against an Account");
        let mut command = Command::new(env!("CARGO_BIN_EXE_tasknotes"));
        command
            .env("TASKNOTES_AGENT_KEY", key)
            .env("TASKNOTES_URL", account_url().unwrap())
            .args(args)
            .env_remove("TASKNOTES_DATA_DIR")
            .env("HOME", self.dir.path().join("home"))
            .stdin(Stdio::null());
        command
    }

    pub fn run(&self, args: &[&str]) -> Run {
        if self.key.is_some() {
            return finish(self.command(args).output().unwrap());
        }
        let store = TaskStore::open_as(&self.db(), Interface::Cli).unwrap();
        let words: Vec<String> = args.iter().map(|&word| word.to_owned()).collect();
        let outcome = tasknotes_cli::run_in_account(&store, &words);
        // Read back as the CLI prints it: one JSON document.
        let stdout = format!("{}\n", outcome.body);
        finish_text(outcome.exit_code, stdout, String::new())
    }

    /// Run and require success; returns the envelope.
    pub fn ok(&self, args: &[&str]) -> Value {
        let run = self.run(args);
        assert_eq!(run.code, 0, "{args:?} failed: {}", run.json);
        assert_eq!(run.json["ok"], true);
        run.json
    }
}

pub fn finish(output: std::process::Output) -> Run {
    finish_text(
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn finish_text(code: i32, stdout: String, stderr: String) -> Run {
    let json: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is not one JSON document ({e}): {stdout:?}"));
    assert_eq!(
        json["schema_version"], 1,
        "envelope carries its schema version"
    );
    Run { code, json, stderr }
}

/// The error code of a failed run, after checking its exit code.
pub fn error_code(run: &Run, exit: i32) -> String {
    assert_eq!(run.code, exit, "unexpected exit for {}", run.json);
    assert_eq!(run.json["ok"], false);
    assert!(run.stderr.is_empty(), "nothing on stderr: {}", run.stderr);
    run.json["error"]["code"].as_str().unwrap().to_owned()
}
