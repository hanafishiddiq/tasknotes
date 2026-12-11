//! Runs the built `tasknotes` binary as a separate process against a
//! temporary data directory. Synthetic data only.
//!
//! With `TASKNOTES_TEST_URL` (the Worker's `test/thin.test.mjs` sets it),
//! a trusted CLI is instead a fresh synthetic Account in `wrangler dev`,
//! reached with its own Agent Key (batch 6, ADR 0018); tests of the local
//! data file itself return early there (`local_only`).

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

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

/// True on a remote run, where a test of the local data file (its access
/// file, Backups, SQLite itself, or the desktop's store on the same file)
/// has nothing to test: such a test returns early.
pub fn local_only() -> bool {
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
    /// A fresh data directory the person has not granted access to yet.
    pub fn untrusted() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            key: None,
        }
    }

    /// A data directory where the person has granted CLI access.
    pub fn trusted() -> Self {
        let mut cli = Self::untrusted();
        if local_only() {
            cli.key = Some(mint_key());
            return cli;
        }
        std::fs::write(
            cli.dir.path().join("ai-access.json"),
            r#"{"schema_version":1,"cli":true}"#,
        )
        .unwrap();
        cli
    }

    pub fn data_dir(&self) -> &Path {
        self.dir.path()
    }

    pub fn db(&self) -> PathBuf {
        self.dir.path().join("tasknotes.db")
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tasknotes"));
        match &self.key {
            Some(key) => command
                .env("TASKNOTES_AGENT_KEY", key)
                .env("TASKNOTES_URL", account_url().unwrap()),
            None => command
                .arg("--data-dir")
                .arg(self.dir.path())
                .env_remove("TASKNOTES_AGENT_KEY"),
        };
        command
            .args(args)
            // Never reach a real data directory, whatever the environment.
            .env_remove("TASKNOTES_DATA_DIR")
            .env("HOME", self.dir.path().join("home"))
            .stdin(Stdio::null());
        command
    }

    pub fn run(&self, args: &[&str]) -> Run {
        finish(self.command(args).output().unwrap())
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
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is not one JSON document ({e}): {stdout:?}"));
    assert_eq!(
        json["schema_version"], 1,
        "envelope carries its schema version"
    );
    Run {
        code: output.status.code().unwrap(),
        json,
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

/// The error code of a failed run, after checking its exit code.
pub fn error_code(run: &Run, exit: i32) -> String {
    assert_eq!(run.code, exit, "unexpected exit for {}", run.json);
    assert_eq!(run.json["ok"], false);
    assert!(run.stderr.is_empty(), "nothing on stderr: {}", run.stderr);
    run.json["error"]["code"].as_str().unwrap().to_owned()
}
