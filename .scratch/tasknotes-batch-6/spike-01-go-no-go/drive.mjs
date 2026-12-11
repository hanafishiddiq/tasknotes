// Drives the go/no-go probe and records the evidence.
//
//   SPIKE_URL=http://127.0.0.1:8787 SPIKE_TOKEN=... SPIKE_TARGET=local node drive.mjs
//
// Every Durable Object name carries a fresh run id, so runs never share state.
// Writes evidence/<target>.json and prints a Markdown summary.
import { readFileSync, writeFileSync } from "node:fs";

const base = process.env.SPIKE_URL ?? "http://127.0.0.1:8787";
const token = process.env.SPIKE_TOKEN;
const target = process.env.SPIKE_TARGET ?? "local";
const run = `${target}-${Date.now().toString(36)}`;
const fixture = (name) => JSON.parse(readFileSync(new URL(`fixtures/${name}`, import.meta.url)));

async function call(object, probe, body) {
  const started = performance.now();
  let response;
  try {
    response = await fetch(`${base}/do/${object}-${run}/${probe}`, {
      method: "POST",
      headers: { "x-spike-token": token, "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(30_000),
    });
  } catch (error) {
    return { status: "no answer", ms: Math.round(performance.now() - started), json: { error: String(error.cause ?? error) } };
  }
  const text = await response.text();
  const ms = Math.round(performance.now() - started);
  let json;
  try {
    json = JSON.parse(text);
  } catch {
    json = { status: response.status, text };
  }
  return { status: response.status, ms, json };
}

async function exec(object, statements, options = {}) {
  const results = [];
  let transaction;
  const size = options.in_transaction ? statements.length : 80;
  for (let i = 0; i < statements.length; i += size) {
    const answer = await call(object, "exec", { statements: statements.slice(i, i + size), ...options });
    if (answer.status !== 200) throw new Error(`${object}: HTTP ${answer.status} ${JSON.stringify(answer.json)}`);
    results.push(...answer.json.results);
    transaction = answer.json.transaction;
  }
  return { results, transaction };
}

const LIMIT_ERROR = /too many SQL variables|too many terms in compound|not authorized|SQLITE_AUTH|LIKE or GLOB pattern too complex|prohibited|not allowed/i;
const group = (errors) =>
  Object.entries(
    errors.reduce((acc, e) => {
      const key = e.replace(/: [a-z_0-9.]+$/i, "").replace(/(table|index|column|trigger)( name)?:? [\w."]+/gi, "$1 …");
      acc[key] = (acc[key] ?? 0) + 1;
      return acc;
    }, {}),
  ).sort((a, b) => b[1] - a[1]);
// Bound parameters of a statement: the highest ?N, or the count of bare ?.
const paramCount = (sql) => {
  const numbered = [...sql.matchAll(/\?(\d+)/g)].map((m) => Number(m[1]));
  return numbered.length ? Math.max(...numbered) : (sql.match(/\?/g) ?? []).length;
};
const oneLine = (sql, n = 90) => sql.replace(/\s+/g, " ").trim().slice(0, n);

const evidence = { target, run, base: target === "local" ? base : "(workers.dev, throwaway)", at: new Date().toISOString() };
const md = [];
const log = (line = "") => md.push(line);

// 1. transactionSync --------------------------------------------------------
{
  const tx = await call("tx", "tx");
  evidence.transaction = tx;
  log(`### 1. transactionSync from Rust (${tx.ms} ms)`);
  log("```json\n" + JSON.stringify(tx.json, null, 1) + "\n```");
  const fk = await call("fk", "fkdeferred");
  const after = await call("fk", "fkstate");
  evidence.deferred_fk = { probe: fk, next_request: after };
  log(`Deferred foreign-key violation left at commit: HTTP ${fk.status} \`${oneLine(JSON.stringify(fk.json), 200)}\`; next request on the same object: \`${oneLine(JSON.stringify(after.json), 200)}\``);
}

// 1b. How values bind -------------------------------------------------------
{
  const bind = await call("bind", "bind");
  evidence.binding = bind;
  log(`\n### 1b. How a Rust integer binds`);
  for (const row of bind.json) log(`- ${row.bound}: \`${Object.values(row)[1]}\``);
}

// 2. Migration chain v0 → v28 ----------------------------------------------
const chain = fixture("migration-chain.json");
{
  const bindFor = (sql) => Array(paramCount(sql)).fill(1);
  const { results } = await exec("chain", chain.map((sql) => ({ sql, params: bindFor(sql) })));
  const refused = chain.map((sql, i) => ({ sql, ...results[i] })).filter((r) => !r.ok);
  evidence.migration_chain = { statements: chain.length, refused: refused.map((r) => ({ sql: oneLine(r.sql, 200), error: r.error })) };
  log(`\n### 2. Migration chain, empty file → v28, statement by statement`);
  log(`${chain.length} statements, ${chain.length - refused.length} accepted, ${refused.length} refused:`);
  for (const [error, n] of group(refused.map((r) => r.error))) log(`- ${n} × \`${error}\``);
  for (const r of refused) log(`  - \`${oneLine(r.sql, 60)}\``);

  const accepted = chain.filter((sql, i) => results[i].ok);
  const inTx = await exec("chain-tx", accepted.map((sql) => ({ sql, params: bindFor(sql) })), { in_transaction: true });
  evidence.migration_chain.in_one_transaction = inTx.transaction;
  log(`\nThe ${accepted.length} accepted statements again, inside one transactionSync: \`${inTx.transaction}\``);

  const live = (await exec("chain", [{ sql: "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY rowid" }], { row_limit: 1000 })).results[0].rows;
  const native = fixture("native-schema.json");
  const fts = native.filter((o) => /VIRTUAL TABLE/i.test(o.sql)).map((o) => o.name);
  const isShadow = (type, name) => type === "table" && fts.some((t) => /^_(data|idx|content|docsize|config)$/.test(name.slice(t.length)) && name.startsWith(t));
  const hostTable = (name) => name.startsWith("_cf_") || name.startsWith("__miniflare");
  const mine = live.filter(([type, name, , sql]) => sql && !name.startsWith("sqlite_") && !hostTable(name) && !isShadow(type, name));
  const key = (type, name, sql) => `${type} ${name} ${sql}`;
  const want = new Set(native.map((o) => key(o.type, o.name, o.sql)));
  const got = new Set(mine.map(([type, name, , sql]) => key(type, name, sql)));
  const missing = [...want].filter((k) => !got.has(k));
  const extra = [...got].filter((k) => !want.has(k));
  evidence.schema_compare = { native: want.size, durable_object: got.size, missing, extra, cf_tables: live.filter(([, n]) => hostTable(n)).map(([, n]) => n) };
  log(`\nSchema after the chain compared with the native v28 file: native ${want.size} objects, Durable Object ${got.size}, missing ${missing.length}, extra ${extra.length}. Host tables left out: ${evidence.schema_compare.cf_tables.join(", ") || "none visible"}.`);

  const schema = await exec("schema", native.map((o) => ({ sql: o.sql })));
  const schemaRefused = schema.results.filter((r) => !r.ok);
  evidence.final_schema = { statements: native.length, refused: schemaRefused.map((r) => r.error) };
  log(`The ${native.length} CREATE statements of the final v28 schema on an empty object: ${native.length - schemaRefused.length} accepted, ${schemaRefused.length} refused.`);
}

// 3. Every statement the core runs ------------------------------------------
{
  const queries = fixture("queries.json");
  const lanes = { query: "queries", pragma: "pragmas", ddl: "ddl", "transaction-control": "txctl", file: "file" };
  const report = {};
  for (const [kind, object] of Object.entries(lanes)) {
    const list = queries.filter((q) => q.kind === kind);
    if (!list.length) continue;
    if (kind === "query") await exec(object, chain.map((sql) => ({ sql, params: Array(paramCount(sql)).fill(1) })));
    // The text "1", not null or a number: LIMIT refuses null, and a JS number
    // binds as REAL 1.0, which FTS5 MATCH reads as a syntax error near ".".
    const { results } = await exec(object, list.map((q) => ({ sql: q.sql, params: Array(q.params ?? paramCount(q.sql)).fill("1") })), { row_limit: 0 });
    const rows = list.map((q, i) => ({ ...q, ...results[i] }));
    const limit = rows.filter((r) => !r.ok && LIMIT_ERROR.test(r.error));
    const other = rows.filter((r) => !r.ok && !LIMIT_ERROR.test(r.error));
    report[kind] = {
      statements: list.length,
      ok: rows.filter((r) => r.ok).length,
      limit_or_authorizer: limit.map((r) => ({ params: r.params, sql: oneLine(r.sql, 160), error: r.error, native_prepare_error: r.native_prepare_error })),
      other_errors: group(other.map((r) => r.error)),
      other_samples: other.map((r) => ({ error: r.error, sql: oneLine(r.sql, 160) })),
      ran: rows.filter((r) => r.ok && kind !== "query").map((r) => oneLine(r.sql, 80)),
      refused_sql: rows.filter((r) => !r.ok && kind !== "query").map((r) => oneLine(r.sql, 80)),
      max_params_accepted: Math.max(0, ...rows.filter((r) => r.ok).map((r) => r.params ?? 0)),
    };
  }
  evidence.queries = report;
  log(`\n### 3. Every distinct statement the core's test suite ran, plus the widest reads (the text \"1\" bound to every parameter)`);
  for (const [kind, r] of Object.entries(report)) {
    log(`- **${kind}**: ${r.statements} statements, ${r.ok} ran, ${r.limit_or_authorizer.length} refused by a limit or the authorizer, ${r.statements - r.ok - r.limit_or_authorizer.length} other errors; widest accepted ${r.max_params_accepted} parameters.`);
    const refusedGroups = group(r.limit_or_authorizer.map((x) => x.error));
    for (const [error, n] of refusedGroups) log(`  - refused ${n} × \`${error}\``);
    for (const x of r.limit_or_authorizer.filter((x) => kind === "query")) log(`    - ${x.params} params: \`${oneLine(x.sql, 70)}\``);
    for (const [error, n] of r.other_errors) log(`  - other ${n} × \`${oneLine(error, 120)}\``);
    for (const x of r.other_samples.filter((x) => kind === "query" && !/constraint failed/.test(x.error))) log(`    - \`${oneLine(x.error, 60)}\`: \`${oneLine(x.sql, 90)}\``);
    if (kind !== "query") for (const sql of r.ran) log(`  - ran: \`${sql}\``);
  }
}

// 4. The ticket's named limit checks ----------------------------------------
{
  const limits = fixture("limits.json");
  const schema = fixture("native-schema.json");
  await exec("limits", schema.map((o) => ({ sql: o.sql })));
  await exec("limits", [{ sql: "INSERT INTO lists (id, name, revision, created_at, updated_at, removed_at) VALUES ('l', ?, 1, 0, 0, 1)", params: ["x" + "a".repeat(99)] }]);
  const { results } = await exec("limits", limits.map((l) => ({ sql: l.sql, params: l.bind ?? Array(l.params).fill("1") })));
  evidence.limits = limits.map((l, i) => ({ check: l.check, params: l.params, expect: l.expect, ok: results[i].ok, error: results[i].error, rows: results[i].rows }));
  log(`\n### 4. Named limit checks`);
  log(`| Check | Params | Expected | Durable Object |`);
  log(`|---|---|---|---|`);
  for (const e of evidence.limits) {
    const seen = e.ok ? `ok ${JSON.stringify(e.rows?.[0] ?? [])}` : `refused: \`${oneLine(e.error, 80)}\``;
    log(`| ${e.check} | ${e.params} | ${e.expect} | ${seen} |`);
  }
}

// 5. Same answers as native SQLite (FTS5, tree walks, Custom Order) ---------
{
  const semantic = fixture("semantic.json");
  const schema = fixture("native-schema.json");
  await exec("semantic", schema.map((o) => ({ sql: o.sql })));
  const seeded = await exec("semantic", semantic.seed, { in_transaction: true });
  const { results } = await exec("semantic", semantic.checks.map((c) => ({ sql: c.sql, params: c.params })), { row_limit: 1000 });
  evidence.semantic = { seed: seeded.transaction, checks: semantic.checks.map((c, i) => ({ check: c.check, same: results[i].ok && JSON.stringify(results[i].rows) === JSON.stringify(c.native_rows), native: c.native_rows, durable_object: results[i].rows ?? results[i].error })) };
  log(`\n### 5. Same answers as native SQLite (synthetic rows; seed in one transactionSync: \`${seeded.transaction}\`)`);
  for (const c of evidence.semantic.checks) {
    log(`- ${c.same ? "same" : "**DIFFERENT**"}: ${c.check} → \`${oneLine(JSON.stringify(c.durable_object), 160)}\``);
  }
}

// 6. A Rust panic inside transactionSync (last: it may poison the isolate) --
{
  const panic = await call("panic", "panic");
  const same = await call("panic", "count");
  const other = await call("tx", "count");
  evidence.panic = { probe: panic, same_object_next: same, other_object_next: other };
  log(`\n### 6. Rust panic inside transactionSync`);
  log(`- the request: HTTP ${panic.status} \`${oneLine(JSON.stringify(panic.json), 160)}\``);
  log(`- next request, same object: HTTP ${same.status} \`${oneLine(JSON.stringify(same.json), 160)}\``);
  log(`- next request, another object: HTTP ${other.status} \`${oneLine(JSON.stringify(other.json), 160)}\``);
}

writeFileSync(new URL(`evidence/${target}.json`, import.meta.url), JSON.stringify(evidence, null, 1) + "\n");
writeFileSync(new URL(`evidence/${target}.md`, import.meta.url), md.join("\n") + "\n");
console.log(md.join("\n"));
