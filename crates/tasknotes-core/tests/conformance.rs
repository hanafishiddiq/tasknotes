//! The conformance scenario on the native backend (ADR 0015). The Durable
//! Object harness runs the same scenario and must report the same lines;
//! this run writes the expected report for it. Synthetic data only.
#![cfg(feature = "conformance")]

use tasknotes_core::audit::Interface;
use tasknotes_core::conformance;
use tasknotes_core::tasks::TaskStore;

#[test]
fn the_conformance_scenario_runs_on_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("conformance.db");
    let desktop = TaskStore::open(&db).unwrap();
    let mcp = TaskStore::open_as(&db, Interface::Mcp).unwrap();
    let report = conformance::render(&conformance::run(&desktop, &mcp).unwrap());
    let expected = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tasknotes-do-harness/expected/native.txt");
    if std::env::var_os("CONFORMANCE_WRITE").is_some() {
        std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
        std::fs::write(&expected, &report).unwrap();
    }
    let recorded = std::fs::read_to_string(&expected).unwrap_or_default();
    assert_eq!(report, recorded, "run with CONFORMANCE_WRITE=1 to record");
}
