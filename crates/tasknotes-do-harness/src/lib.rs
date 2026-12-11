//! Runs the core inside SQLite-backed Durable Objects, through the core's
//! Durable Object storage backend (ADR 0015), in `wrangler dev` (Miniflare)
//! only. Never deployed; synthetic data only.
//!
//! - `/run/<name>`: the conformance scenario (`tasknotes_core::conformance`).
//!   `run.mjs` compares its report with the native one in
//!   `expected/native.txt`.
//! - `/tests`, `/test/<object>/<file>/<test>`: the core's integration tests
//!   (`crates/tasknotes-core/tests`, brought in by `build.rs`), each in a
//!   fresh Durable Object. `run-tests.mjs` runs them all.

use tasknotes_core::audit::Interface;
use tasknotes_core::conformance;
use tasknotes_core::tasks::TaskStore;
use wasm_bindgen::JsValue;
use worker::*;

#[path = "../../tasknotes-core/tests/support/mod.rs"]
mod support;

mod core_tests {
    include!(concat!(env!("OUT_DIR"), "/core-tests/registry.rs"));
}

#[durable_object]
pub struct Harness {
    state: State,
}

impl DurableObject for Harness {
    fn new(state: State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, _req: Request) -> Result<Response> {
        let storage: JsValue = self.state.storage().as_raw().into();
        let refused = |error: tasknotes_core::tasks::TaskError| {
            Response::error(format!("{}: {error}", error.code()), 500)
        };
        let desktop = match TaskStore::on_durable_object(storage.clone(), Interface::Desktop) {
            Ok(store) => store,
            Err(error) => return refused(error),
        };
        let mcp = match TaskStore::on_durable_object(storage, Interface::Mcp) {
            Ok(store) => store,
            Err(error) => return refused(error),
        };
        match conformance::run(&desktop, &mcp) {
            Ok(report) => Response::ok(conformance::render(&report)),
            Err(error) => refused(error),
        }
    }
}

fn find_test(file: &str, name: &str) -> Option<fn()> {
    let (_, tests) = core_tests::FILES.iter().find(|(f, _)| *f == file)?;
    tests
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, test)| *test)
}

/// One integration test, in a Durable Object of its own.
#[durable_object]
pub struct Tests {
    state: State,
}

impl DurableObject for Tests {
    fn new(state: State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        let path = req.path();
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let ["test", _, file, name] = parts.as_slice() else {
            return Response::error("use /test/<object>/<file>/<test>", 404);
        };
        let name = name.replace("%3A", ":");
        let Some(test) = find_test(file, &name) else {
            return Response::error(format!("no test {file}::{name}"), 404);
        };
        // A failed assertion panics, and a panic stops the wasm instance:
        // this request then never answers. The hook says which test it was,
        // with the message, and `run-tests.mjs` reads it from the log.
        let id = format!("{file}::{name}");
        std::panic::set_hook(Box::new(move |info| {
            let line = serde_json::json!({"test": id, "panic": info.to_string()});
            console_error!("TEST-PANIC {line}");
        }));
        support::durable::give(self.state.storage().as_raw().into());
        ticking_clock();
        test();
        Response::ok("ok")
    }
}

/// A Durable Object's clock barely moves while one request runs, so two
/// writes of one test could share a millisecond and tie on `created_at`,
/// which no test means. Online each write is its own request and time moves
/// between them; natively a file write takes long enough. For the tests
/// only, `Date.now()` here never answers the same millisecond twice: it
/// answers the real time, or one past the last answer.
fn ticking_clock() {
    use std::cell::Cell;
    use wasm_bindgen::closure::Closure;
    thread_local!(static TICKING: Cell<bool> = const { Cell::new(false) });
    if TICKING.with(|ticking| ticking.replace(true)) {
        return;
    }
    let global = js_sys::global();
    let Ok(date) = js_sys::Reflect::get(&global, &"Date".into()) else {
        return;
    };
    let Ok(real) = js_sys::Reflect::get(&date, &"now".into()) else {
        return;
    };
    let real = js_sys::Function::from(real);
    let this = date.clone();
    let last = Cell::new(f64::MIN);
    let now = Closure::<dyn Fn() -> f64>::new(move || {
        let real = real
            .call0(&this)
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let next = real.max(last.get() + 1.0);
        last.set(next);
        next
    });
    let _ = js_sys::Reflect::set(&date, &"now".into(), now.as_ref());
    now.forget();
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    // A fresh object name is a fresh, empty database.
    let path = req.path();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match parts.as_slice() {
        ["run", name] if !name.is_empty() => {
            let stub = env.durable_object("HARNESS")?.get_by_name(name)?;
            stub.fetch_with_request(req).await
        }
        ["tests"] => {
            let names: Vec<String> = core_tests::FILES
                .iter()
                .flat_map(|(file, tests)| {
                    tests.iter().map(move |(name, _)| format!("{file}::{name}"))
                })
                .collect();
            Response::from_json(&names)
        }
        ["test", object, _, _] if !object.is_empty() => {
            let stub = env.durable_object("TESTS")?.get_by_name(object)?;
            stub.fetch_with_request(req).await
        }
        _ => Response::error(
            "use /run/<name>, /tests or /test/<object>/<file>/<test>",
            404,
        ),
    }
}
