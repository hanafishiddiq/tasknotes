//! Runs the core's conformance scenario (`tasknotes_core::conformance`)
//! inside a SQLite-backed Durable Object, through the core's Durable Object
//! storage backend (ADR 0015). `run.mjs` starts it in `wrangler dev`
//! (Miniflare) and compares its report with the native one in
//! `expected/native.txt`. Never deployed; synthetic data only.

use tasknotes_core::audit::Interface;
use tasknotes_core::conformance;
use tasknotes_core::tasks::TaskStore;
use wasm_bindgen::JsValue;
use worker::*;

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

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    // /run/<object name>: a fresh name is a fresh, empty database.
    let path = req.path();
    match path.trim_start_matches('/').split_once('/') {
        Some(("run", name)) if !name.is_empty() => {
            let stub = env.durable_object("HARNESS")?.get_by_name(name)?;
            stub.fetch_with_request(req).await
        }
        _ => Response::error("use /run/<name>", 404),
    }
}
