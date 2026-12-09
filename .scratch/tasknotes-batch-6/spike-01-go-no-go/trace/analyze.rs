//! Prepares every traced statement against a v28 database and reports its
//! bound-parameter count, so the Durable Object replay can bind that many.
use std::io::BufRead;
fn main() {
    let mut args = std::env::args().skip(1);
    let db = args.next().unwrap();
    let input = args.next().unwrap();
    let conn = rusqlite::Connection::open(db).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for line in std::io::BufReader::new(std::fs::File::open(input).unwrap()).lines() {
        let sql: String = serde_json::from_str(&line.unwrap()).unwrap();
        if !seen.insert(sql.clone()) { continue; }
        let out = match conn.prepare(&sql) {
            Ok(stmt) => serde_json::json!({"sql": sql, "params": stmt.parameter_count(), "readonly": stmt.readonly()}),
            Err(e) => serde_json::json!({"sql": sql, "native_prepare_error": e.to_string()}),
        };
        println!("{}", out);
    }
}
