// The panic guard (batch 6, Ticket 01; Step 0 rule 5).
//
// A Rust panic stops the wasm instance with a trap. The request that hit it
// would then never answer: the trap ends the code that was driving its
// future, and every other request waiting on the same instance dies with
// it. The worker-build shim resets the instance before the next request,
// but by then the callers are left hanging.
//
// This entry wraps the Rust Worker and its Durable Object. Each request
// races its Rust answer against the trap. When a trap is reported, every
// request still waiting answers 500 at once, and nothing is written: a
// panic inside a transaction never commits. The next request runs on a
// fresh instance.
import { DurableObject, WorkerEntrypoint } from "cloudflare:workers";
import RustWorker, { Account as RustAccount, Directory as RustDirectory } from "../build/index.js";

const waiting = new Set();

addEventListener("error", (event) => {
  if (event.error instanceof WebAssembly.RuntimeError) {
    for (const answer of waiting) answer();
    waiting.clear();
  }
});

function failed(code, message) {
  return Response.json({ ok: false, error: { code, message } }, { status: 500 });
}

const TRAPPED = Symbol("trapped");

async function guarded(run) {
  let answer;
  // Only a signal: a Response must be made in the request's own context.
  const trapped = new Promise((resolve) => {
    answer = () => resolve(TRAPPED);
  });
  waiting.add(answer);
  try {
    const result = await Promise.race([Promise.resolve().then(run), trapped]);
    return result === TRAPPED ? failed("internal", "Something went wrong; nothing was saved") : result;
  } catch (error) {
    console.error("request failed", error);
    return failed("internal", "Something went wrong");
  } finally {
    waiting.delete(answer);
  }
}

export default class Worker extends WorkerEntrypoint {
  fetch(request) {
    return guarded(() => new RustWorker(this.ctx, this.env).fetch(request));
  }
}

export class Account extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.rust = new RustAccount(ctx, env);
  }

  fetch(request) {
    return guarded(() => this.rust.fetch(request));
  }

  webSocketMessage(socket, message) {
    return this.rust.webSocketMessage(socket, message);
  }

  webSocketClose(socket, code, reason, wasClean) {
    return this.rust.webSocketClose(socket, code, reason, wasClean);
  }

  webSocketError(socket, error) {
    return this.rust.webSocketError(socket, error);
  }
}

export class Directory extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.rust = new RustDirectory(ctx, env);
  }

  fetch(request) {
    return guarded(() => this.rust.fetch(request));
  }
}
