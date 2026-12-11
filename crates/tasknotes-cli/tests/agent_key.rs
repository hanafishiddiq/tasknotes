//! The CLI reaches the person's Account with an Agent Key only (batch 6,
//! Ticket 03): the local data directory it once opened, `--data-dir`,
//! `TASKNOTES_DATA_DIR` and `access grant` are retired with a message that
//! points to Agent Keys. None of these reach a network or the keychain.

use std::ffi::OsString;
use std::process::{Command, Stdio};

use serde_json::Value;
use tasknotes_cli::access::Environment;

/// Run in-process, never looking in the keychain.
fn run(args: &[&str], env: Environment) -> (i32, Value) {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let outcome = tasknotes_cli::run(&args, &env);
    (outcome.exit_code, outcome.body)
}

fn refusal(body: &Value) -> (&str, &str) {
    assert_eq!(body["ok"], false);
    (
        body["error"]["code"].as_str().unwrap(),
        body["error"]["message"].as_str().unwrap(),
    )
}

#[test]
fn a_data_directory_is_retired_and_points_to_agent_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap();
    let (code, body) = run(
        &["--data-dir", path, "task", "list"],
        Environment::default(),
    );
    assert_eq!(code, 5);
    let (error, message) = refusal(&body);
    assert_eq!(error, "uses_agent_key");
    assert!(
        message.contains("Agent Key") && message.contains("--data-dir"),
        "{message}"
    );
    // Even with a key, a data directory named outright is refused, not ignored.
    let with_key = Environment {
        data_dir: Some(path.into()),
        agent_key: Some("tnk_synthetic".into()),
        ..Environment::default()
    };
    assert_eq!(
        refusal(&run(&["task", "list"], with_key).1).0,
        "uses_agent_key"
    );
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "nothing is created"
    );
}

#[test]
fn the_built_cli_reads_tasknotes_data_dir_only_to_retire_it() {
    let dir = tempfile::tempdir().unwrap();
    // The data directory is refused before any Agent Key is looked for.
    let output = Command::new(env!("CARGO_BIN_EXE_tasknotes"))
        .args(["task", "list"])
        .env("TASKNOTES_DATA_DIR", dir.path())
        .env_remove("TASKNOTES_AGENT_KEY")
        .env("HOME", dir.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(5));
    assert!(output.stderr.is_empty());
    let body: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(body["schema_version"], 1);
    assert_eq!(refusal(&body).0, "uses_agent_key");
    assert!(!dir.path().join("tasknotes.db").exists());
}

#[test]
fn without_an_agent_key_every_command_says_how_to_get_one() {
    for args in [
        &["task", "list"][..],
        &["note", "create", "--title", "A"],
        &["backup", "list"],
    ] {
        let (code, body) = run(args, Environment::default());
        assert_eq!(code, 6, "{args:?}");
        let (error, message) = refusal(&body);
        assert_eq!(error, "not_signed_in");
        assert!(
            message.contains("Agent Key") && message.contains("Settings"),
            "{message}"
        );
    }
}

#[test]
fn access_grant_is_retired_and_points_to_agent_keys() {
    for verb in ["grant", "revoke"] {
        for args in [vec!["access", verb], vec!["access", verb, "--mcp"]] {
            let (code, body) = run(&args, Environment::default());
            assert_eq!(code, 5, "{args:?}");
            let (error, message) = refusal(&body);
            assert_eq!(error, "uses_agent_key");
            assert!(message.contains("Agent Keys"), "{message}");
        }
    }
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_utf8_is_invalid_input() {
    use std::os::unix::ffi::OsStringExt;
    let args = [
        OsString::from("task"),
        OsString::from("create"),
        OsString::from("--title"),
        OsString::from_vec(b"caf\xe9".to_vec()),
    ];
    let outcome = tasknotes_cli::run(&args, &Environment::default());
    assert_eq!(outcome.exit_code, 2);
    assert_eq!(refusal(&outcome.body).0, "invalid_input");
}
