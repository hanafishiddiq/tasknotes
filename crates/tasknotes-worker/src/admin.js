// Tasknotes Admin (batch 6, Ticket 02; ADR 0017). Every value is put on
// the page with textContent, so nothing an Account holds runs as code.
"use strict";

const $ = (id) => document.getElementById(id);
const MB = 1024 * 1024;

function size(bytes) {
  if (bytes == null) return "—";
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return unit === 0 ? `${bytes} bytes` : `${value.toFixed(1)} ${units[unit]}`;
}

const when = (ms) =>
  ms == null ? "—" : new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
const day = (ms) => (ms == null ? "—" : new Date(ms).toLocaleDateString(undefined, { dateStyle: "medium" }));

function status(text, error = false) {
  $("status").textContent = text;
  $("status").className = error ? "error" : "";
}

async function api(path, { method = "GET", body } = {}) {
  const response = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: body === undefined ? {} : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const answer = await response.json().catch(() => ({}));
  if (!response.ok || answer.ok === false) {
    throw new Error(answer.error?.message ?? `Refused (${response.status})`);
  }
  return answer;
}

function cell(row, text, className) {
  const td = row.insertCell();
  td.textContent = text;
  if (className) td.className = className;
  return td;
}

function button(label, onClick, className = "") {
  const b = document.createElement("button");
  b.textContent = label;
  b.className = className;
  b.addEventListener("click", onClick);
  return b;
}

async function load() {
  const overview = await api("/admin/api/overview");
  const limit = overview.signup_limit;
  $("nolimit").checked = limit == null;
  $("limit").disabled = limit == null;
  $("limit").value = limit ?? "";
  $("limitnote").textContent = `${overview.accounts.length} Account(s) now`;

  const accounts = $("accounts");
  accounts.replaceChildren();
  for (const account of overview.accounts) {
    const row = accounts.insertRow();
    cell(row, account.email);
    cell(row, account.display_name);
    cell(row, day(account.created_at), "num");
    cell(row, when(account.last_active_at), "num");
    const storage = cell(row, "", "num");
    if (account.deleting_at != null) {
      storage.textContent = "Account Deletion under way";
    } else {
      storage.textContent = `${size(account.storage_bytes)} of ${size(account.quota_bytes)}`;
      const bar = document.createElement("div");
      const share = account.quota_bytes > 0 ? Math.min(1, (account.storage_bytes ?? 0) / account.quota_bytes) : 1;
      bar.className = share >= 0.9 ? "bar full" : "bar";
      const fill = document.createElement("i");
      fill.style.width = `${Math.round(share * 100)}%`;
      bar.append(fill);
      storage.append(bar);
    }
    cell(row, account.snapshots ?? "—", "num");
    cell(row, account.overwritten ?? "—", "num");
    const actions = document.createElement("div");
    actions.className = "row";
    row.insertCell().append(actions);
    if (account.deleting_at == null) {
      actions.append(button("Quota…", () => quota(account)));
    }
    actions.append(button(account.deleting_at == null ? "Account Deletion…" : "Finish Account Deletion…", () => askDeletion(account), "danger"));
  }

  const waitlist = $("waitlist");
  waitlist.replaceChildren();
  for (const entry of overview.waitlist) {
    const row = waitlist.insertRow();
    cell(row, entry.email);
    cell(row, day(entry.added_at), "num");
  }
  if (overview.waitlist.length === 0) cell(waitlist.insertRow(), "Nobody is waiting.", "muted");

  const log = $("log");
  log.replaceChildren();
  for (const entry of overview.log) {
    const row = log.insertRow();
    cell(row, when(entry.at), "num");
    cell(row, entry.action.replaceAll("_", " "));
    cell(row, entry.account_id ?? "—");
    cell(row, JSON.stringify(entry.detail));
  }
  await loadKeys();
}

async function loadKeys() {
  const { keys } = await api("/v1/keys");
  const body = $("keys");
  body.replaceChildren();
  for (const key of keys) {
    const row = body.insertRow();
    cell(row, key.name);
    cell(row, day(key.created_at), "num");
    cell(row, when(key.last_used_at), "num");
    row.insertCell().append(
      button("Revoke", async () => {
        if (!confirm(`Revoke “${key.name}”? Anything using it stops at once.`)) return;
        await run(() => api(`/v1/keys/${encodeURIComponent(key.id)}`, { method: "DELETE" }), "Key revoked.");
      }, "danger"),
    );
  }
  if (keys.length === 0) cell(body.insertRow(), "No keys yet.", "muted");
}

async function run(action, done) {
  try {
    await action();
    status(done);
    await load();
  } catch (error) {
    status(error.message, true);
  }
}

$("nolimit").addEventListener("change", () => {
  $("limit").disabled = $("nolimit").checked;
});

$("savelimit").addEventListener("click", () => {
  const limit = $("nolimit").checked ? null : Number($("limit").value);
  if (limit !== null && (!Number.isInteger(limit) || limit < 0)) {
    status("The limit is a whole number, 0 or more.", true);
    return;
  }
  run(() => api("/admin/api/signup-limit", { method: "PUT", body: { limit } }), "Sign-up Limit saved.");
});

function quota(account) {
  const answer = prompt(`Quota for ${account.email}, in MB:`, String(Math.round(account.quota_bytes / MB)));
  if (answer === null) return;
  const mb = Number(answer);
  if (!Number.isFinite(mb) || mb < 0) {
    status("A quota is a number of MB, 0 or more.", true);
    return;
  }
  run(
    () => api(`/admin/api/accounts/${encodeURIComponent(account.id)}/quota`, { method: "PUT", body: { bytes: Math.round(mb * MB) } }),
    "Quota saved.",
  );
}

let deleting = null;

async function askDeletion(account) {
  try {
    const preview = await api(`/admin/api/accounts/${encodeURIComponent(account.id)}/deletion`);
    deleting = preview.account;
    const list = $("erases");
    list.replaceChildren();
    const item = (term, value) => {
      const dt = document.createElement("dt");
      dt.textContent = term;
      const dd = document.createElement("dd");
      dd.textContent = value;
      list.append(dt, dd);
    };
    item("Account", `${preview.account.email} (${preview.account.display_name})`);
    item("Database", size(preview.database_bytes));
    item("Images", preview.images == null ? "—" : `${preview.images} (${size(preview.image_bytes)})`);
    item("Snapshots", preview.snapshots ?? "—");
    item("Signed-in devices", preview.sessions);
    item("Agent Keys", preview.agent_keys);
    item("Shared Lists", preview.shared_lists.length === 0 ? "None" : preview.shared_lists.map((l) => l.name).join(", "));
    $("confirmemail").value = "";
    $("dodelete").disabled = true;
    $("deletion").showModal();
  } catch (error) {
    status(error.message, true);
  }
}

$("confirmemail").addEventListener("input", () => {
  $("dodelete").disabled = $("confirmemail").value.trim().toLowerCase() !== deleting?.email;
});

$("canceldelete").addEventListener("click", () => $("deletion").close());

$("dodelete").addEventListener("click", async () => {
  const account = deleting;
  $("dodelete").disabled = true;
  try {
    const { erased } = await api(`/admin/api/accounts/${encodeURIComponent(account.id)}/deletion`, {
      method: "POST",
      body: { email: $("confirmemail").value },
    });
    $("deletion").close();
    status(`Account Deletion done for ${account.email}: erased ${size(erased.database_bytes)} of data, ${erased.images} image(s), ${erased.snapshots} Snapshot(s).`);
    await load();
  } catch (error) {
    $("deletion").close();
    status(error.message, true);
    await load();
  }
});

$("makekey").addEventListener("click", async () => {
  try {
    const { secret, key } = await api("/v1/keys", { method: "POST", body: { name: $("keyname").value } });
    const box = $("newkey");
    box.replaceChildren();
    const note = document.createElement("p");
    note.textContent = `“${key.name}”: copy it now; it is not shown again.`;
    const code = document.createElement("code");
    code.className = "secret";
    code.textContent = secret;
    box.append(note, code);
    $("keyname").value = "";
    await loadKeys();
  } catch (error) {
    status(error.message, true);
  }
});

load().catch((error) => status(error.message, true));
