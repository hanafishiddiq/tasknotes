//! `tasknotes-mcp` reaches the person's Account with an Agent Key only
//! (batch 6, Ticket 03): a data directory named with `--data-dir` or
//! `TASKNOTES_DATA_DIR` is retired with a message pointing to Agent Keys,
//! before any key is looked for, and nothing is written on stdout.

use std::process::{Command, Stdio};

fn refused(command: &mut Command) -> String {
    let dir = tempfile::tempdir().unwrap();
    let output = command
        .env_remove("TASKNOTES_AGENT_KEY")
        .env("HOME", dir.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty(), "stdout belongs to the protocol");
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "nothing is created"
    );
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn a_data_directory_is_retired_and_points_to_agent_keys() {
    let dir = tempfile::tempdir().unwrap();
    for said in [
        refused(
            Command::new(env!("CARGO_BIN_EXE_tasknotes-mcp"))
                .arg("--data-dir")
                .arg(dir.path()),
        ),
        refused(
            Command::new(env!("CARGO_BIN_EXE_tasknotes-mcp")).env("TASKNOTES_DATA_DIR", dir.path()),
        ),
    ] {
        assert!(said.starts_with("tasknotes-mcp: "), "{said}");
        assert!(
            said.contains("Agent Key") && said.contains("TASKNOTES_DATA_DIR"),
            "{said}"
        );
    }
    assert!(!dir.path().join("tasknotes.db").exists());
}
