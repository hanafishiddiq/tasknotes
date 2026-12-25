// Compiles the core for the website (batch 6, Ticket 04) into
// `src/web/core/`: the wasm with SQLite inside, and its JavaScript glue.
//   node scripts/build-web-core.mjs [--dev]
// `--dev` leaves out the size pass. Needs Rust with the wasm32 target; the
// other tools are downloaded once, checked against the sums below, and kept
// in `~/.cache/tasknotes-tools`.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const crate = join(root, "crates/tasknotes-web");
const out = join(root, "src/web/core");
const host = `${process.platform}-${process.arch}`;
const release = "https://github.com";

// The version of wasm-bindgen must be the one in crates/tasknotes-web/Cargo.lock.
const TOOLS = {
  "wasm-bindgen": {
    file: "wasm-bindgen",
    "darwin-arm64": [
      `${release}/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-aarch64-apple-darwin.tar.gz`,
      "b90ddb9357f584b1af897d58ad77e4cce2b48fc17e2a967bc249a87f72809444",
    ],
    "linux-x64": [
      `${release}/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-x86_64-unknown-linux-musl.tar.gz`,
      "9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f",
    ],
  },
  "wasm-opt": {
    file: "bin/wasm-opt",
    "darwin-arm64": [
      `${release}/WebAssembly/binaryen/releases/download/version_133/binaryen-version_133-arm64-macos.tar.gz`,
      "ad66da82ac13f163e424b1643f16c6dfcccc98b5966296b43e52d3cab04f84a8",
    ],
    "linux-x64": [
      `${release}/WebAssembly/binaryen/releases/download/version_133/binaryen-version_133-x86_64-linux.tar.gz`,
      "2dc9c7813f5375db93d96ead4b78222fcc3e2677bbb832297af4797782a37489",
    ],
  },
  // Only where the system's clang cannot make wasm (Apple's tools cannot).
  "wasi-sdk": {
    file: "bin/clang",
    "darwin-arm64": [
      `${release}/WebAssembly/wasi-sdk/releases/download/wasi-sdk-35/wasi-sdk-35.0-arm64-macos.tar.gz`,
      "257b6c4cf1fa06006418c59e7c53a5ccf7d7020a8f18698ddef5550c17db3109",
    ],
    "linux-x64": [
      `${release}/WebAssembly/wasi-sdk/releases/download/wasi-sdk-35/wasi-sdk-35.0-x86_64-linux.tar.gz`,
      "92848e3c1e3ba924d88489232ab916af7e7ff143ae9dd5f0e437ee0ba4e88d72",
    ],
  },
};

async function tool(name) {
  const { file, [host]: source } = TOOLS[name];
  if (!source) throw new Error(`No ${name} is pinned for ${host}`);
  const [url, sum] = source;
  const dir = join(homedir(), ".cache/tasknotes-tools", `${name}-${sum.slice(0, 12)}`);
  if (!existsSync(join(dir, file))) {
    console.log(`Downloading ${name}…`);
    const answer = await fetch(url);
    if (!answer.ok) throw new Error(`${url} answered ${answer.status}`);
    const bytes = Buffer.from(await answer.arrayBuffer());
    const found = createHash("sha256").update(bytes).digest("hex");
    if (found !== sum) throw new Error(`${name} is not the pinned one: ${found}`);
    mkdirSync(dirname(dir), { recursive: true });
    const partial = mkdtempSync(`${dir}.partial-`);
    writeFileSync(join(partial, "tool.tar.gz"), bytes);
    execFileSync("tar", ["-xzf", "tool.tar.gz", "--strip-components=1"], { cwd: partial });
    rmSync(join(partial, "tool.tar.gz"));
    rmSync(dir, { recursive: true, force: true });
    renameSync(partial, dir);
  }
  return join(dir, file);
}

/** A C compiler for wasm32, for SQLite: the one asked for, the system's, or the pinned one. */
async function wasmCompiler() {
  const env = {};
  if (process.env.CC_wasm32_unknown_unknown) return env;
  // Apple's `ar` leaves wasm objects out of an archive without a word.
  const probe = process.platform === "darwin" ? {} : spawnSync("clang", ["--target=wasm32-unknown-unknown", "-c", "-x", "c", "-", "-o",
    join(tmpdir(), "tasknotes-wasm-probe.o")], { input: "int probe(void) { return 1; }" });
  if (probe.status === 0) return env;
  const clang = await tool("wasi-sdk");
  return { CC_wasm32_unknown_unknown: clang, AR_wasm32_unknown_unknown: join(dirname(clang), "llvm-ar") };
}

// What rustc uses, all in the browsers of `vite.web.config.ts`; newer
// features (`--all-features`) make wasm that browsers still refuse.
const FEATURES = ["bulk-memory", "bulk-memory-opt", "nontrapping-float-to-int", "sign-ext", "mutable-globals",
  "reference-types", "multivalue"].map((feature) => `--enable-${feature}`);

const dev = process.argv.includes("--dev");
const env = { ...process.env, ...(await wasmCompiler()) };
execFileSync("cargo", ["build", "--release", "--locked", "--target", "wasm32-unknown-unknown",
  "--manifest-path", join(crate, "Cargo.toml")], { stdio: "inherit", env });
const target = process.env.CARGO_TARGET_DIR ?? join(crate, "target");
rmSync(out, { recursive: true, force: true });
execFileSync(await tool("wasm-bindgen"), ["--target", "web", "--out-name", "tasknotes", "--out-dir", out,
  join(target, "wasm32-unknown-unknown/release/tasknotes_web.wasm")], { stdio: "inherit" });
const wasm = join(out, "tasknotes_bg.wasm");
if (!dev) {
  execFileSync(await tool("wasm-opt"), ["-Os", ...FEATURES, wasm, "-o", wasm], { stdio: "inherit" });
}
console.log(`src/web/core/tasknotes_bg.wasm: ${(statSync(wasm).size / 1e6).toFixed(2)} MB`);
