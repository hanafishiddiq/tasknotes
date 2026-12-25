// The website in real browsers (batch 6, Ticket 04): the Worker in
// `wrangler dev` serves `dist-web/` (`pnpm build:web` first), a synthetic
// person signs in through the fake Google, and Chromium, Firefox and WebKit
// (headless, Playwright's) use it on a computer's screen and a phone's.
// WEBSITE_BROWSERS picks some of them, WEBSITE_JOURNEYS (a pattern) some
// of the tests. Synthetic people and data only.
import { after, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";
import * as playwright from "playwright";
import { phoneLine } from "./phone-line.mjs";
import { world } from "./world.mjs";

assert.ok(existsSync("../../dist-web/index.html"), "Build the website first: pnpm build:web");

const { base, people, signIn, withSession, json, setNext } = world(8802, { OPERATOR_EMAIL: "operator@example.test" }, { https: true, host: "website.test" });
const BROWSERS = (process.env.WEBSITE_BROWSERS ?? "chromium,firefox,webkit").split(",");
const DESKTOP = { viewport: { width: 1280, height: 800 } };
const PHONE = { viewport: { width: 375, height: 667 }, deviceScaleFactor: 2, hasTouch: true };

const running = new Map();
const servers = [];
/** Browsers with a profile on disk, open now. */
const profiles = new Set();
let ready;
const setUp = () => (ready ??= start());
async function start() {
  // The operator lifts the Sign-up Limit so every test gets its own Account.
  const operator = withSession((await signIn(people.operator)).session, { Origin: base });
  const lifted = await json("/admin/api/signup-limit", { method: "PUT", headers: operator, body: { limit: null } });
  assert.equal(lifted.status, 200, JSON.stringify(lifted.json));
}

async function browserOf(name) {
  await setUp();
  if (!running.has(name)) {
    running.set(name, (async () => {
      const server = await playwright[name].launchServer();
      servers.push(server);
      return playwright[name].connect(server.wsEndpoint());
    })());
  }
  return running.get(name);
}
// Killed, not closed: WebKit's own way out can hang, and the run with it.
after(() => Promise.all([
  ...servers.map((server) => server.kill()),
  ...[...profiles].map((context) => Promise.race([context.close(), new Promise((late) => { setTimeout(late, 5_000).unref(); })])),
]));

let nextPerson = 0;
function person(name) {
  nextPerson += 1;
  return { sub: `4000000000000000${String(nextPerson).padStart(4, "0")}`, email: `${name}-${nextPerson}@example.test`, name: `Synthetic ${name}` };
}

const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

/** The fake Google signs in whoever is next: one at a time. */
let door = Promise.resolve();
function inTurn(enters) {
  const mine = door.then(enters);
  door = mine.catch(() => {});
  return mine;
}
async function enter(page, who) {
  await inTurn(async () => {
    setNext(who);
    await page.goto(base);
    await page.getByRole("button", { name: "Continue with Google" }).click();
    await page.getByRole("textbox", { name: "Task title" }).waitFor({ timeout: 15_000 });
  }).catch(async (error) => {
    throw new Error(`${page.url()} shows: ${await page.locator("body").innerText()}`, { cause: error });
  });
}

function listen(page) {
  const said = [];
  page.on("console", (message) => { if (["error", "warning"].includes(message.type())) said.push(message.text()); });
  page.on("pageerror", (error) => said.push(String(error)));
  return said;
}

/** A browser of its own for `who`, signed in through the website's own button. */
async function visit(browser, who, screen = DESKTOP, profile = null, speed = {}) {
  const line = await phoneLine(speed);
  const options = {
    ...screen, ignoreHTTPSErrors: true, reducedMotion: "reduce", proxy: { server: line.address },
  };
  const context = profile ? await playwright[browser].launchPersistentContext(profile, options)
    : await (await browserOf(browser)).newContext(options);
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  const said = listen(page);
  await enter(page, who);
  if (profile) profiles.add(context);
  context.on("close", () => { line.close(); profiles.delete(context); });
  return { context, page, said, line };
}

/** What a browser complained about, but for the first visit's "not signed in". */
const noise = ({ said }) => said.filter((line) => !/status of 401/.test(line)
  // Firefox about the fake Google's own address, WebKit about a viewport key only the others know.
  && !/google\.test” has been classified as a bounce tracker/.test(line)
  && !/"interactive-widget" not recognized/.test(line));

async function addTask(page, title) {
  const field = page.getByRole("textbox", { name: "Task title" });
  await field.fill(title);
  await field.press("Enter");
  await row(page, title).waitFor();
}
/** Until nothing is left that would go with this tab: the page no longer asks before it closes. */
async function allSent(page) {
  await page.waitForFunction(() => window.dispatchEvent(new Event("beforeunload", { cancelable: true })));
}

/** Whether this browser keeps the copy in files that outlive the tab. */
const keepsFiles = (page) => page.evaluate(async () => {
  try {
    await (await navigator.storage.getDirectory()).getDirectoryHandle(".tasknotes");
    return true;
  } catch {
    return false;
  }
});
const row = (page, title) => page.locator(".task-row", { hasText: title }).first();

async function openPlace(page, name) {
  await page.getByRole("button", { name: "Menu" }).tap();
  await page.locator("dialog.drawer[open]").getByRole("button", { name, exact: true }).tap();
  await page.locator("dialog.drawer[open]").waitFor({ state: "detached" }).catch(() => {});
}

/** Axe on what shows now, contrast included: the unit tests' jsdom draws nothing. */
async function assertAccessible(page, where) {
  await page.evaluate(axe);
  const found = await page.evaluate(async () => (await window.axe.run(document, {
    runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"],
    // Marked experimental by axe: "Open <title>" on a row, a count beside a place's name.
    rules: { "label-content-name-mismatch": { enabled: false } },
  })).violations.map(({ id, nodes }) => `${id}: ${nodes.slice(0, 3).map((node) => `${node.target} ${node.any[0]?.message ?? ""}`).join(" | ")}`));
  assert.deepEqual(found, [], where);
}

/** Nothing wider than the screen, and every control takes a finger: 44 px both ways. */
async function assertFitsAFinger(page, where) {
  const wrong = await page.evaluate(() => {
    const problems = [];
    const width = document.documentElement.clientWidth;
    if (document.documentElement.scrollWidth > width) problems.push(`the page is ${document.documentElement.scrollWidth}px wide`);
    const layer = document.querySelector("dialog[open]") ?? document.body;
    for (const area of [layer, ...layer.querySelectorAll(".main-scroll, .task-sheet-scroll, .note-editor, .note-list-items, .sidebar")]) {
      if (area.scrollWidth > area.clientWidth + 1 && area.clientWidth > 0) problems.push(`${area.className} scrolls sideways`);
    }
    for (const control of layer.querySelectorAll("button, a[href], input:not([type=file]), select, textarea")) {
      if (!control.checkVisibility({ visibilityProperty: true }) || control.disabled) continue;
      const label = control.closest("label");
      control.scrollIntoView({ block: "center", inline: "center" });
      // A checkbox or radio is pressed by its label.
      const box = (label && /checkbox|radio/.test(control.type) ? label : control).getBoundingClientRect();
      if (box.width === 0) continue;
      const x = box.left + box.width / 2, y = box.top + box.height / 2;
      for (const [dx, dy] of [[-21, 0], [21, 0], [0, -21], [0, 21]]) {
        const hit = document.elementFromPoint(x + dx, y + dy);
        if (hit && (control.contains(hit) || (label && label.contains(hit)))) continue;
        problems.push(`${control.getAttribute("aria-label") ?? control.textContent} (${control.className}) is ${Math.round(box.width)}x${Math.round(box.height)}`);
        break;
      }
    }
    return problems;
  });
  assert.deepEqual(wrong, [], where);
}

// Drawn by a canvas in the page: a synthetic photo.
const photo = (page) => page.evaluate(async () => {
  const canvas = document.createElement("canvas");
  canvas.width = 640; canvas.height = 480;
  const ink = canvas.getContext("2d");
  ink.fillStyle = "#3a7"; ink.fillRect(0, 0, 640, 480);
  const blob = await new Promise((done) => canvas.toBlob(done, "image/jpeg"));
  return [...new Uint8Array(await blob.arrayBuffer())];
});

const journeys = [];
for (const browser of BROWSERS) {
  journeys.push([`${browser}: one Account in two browsers`, async () => {
    const who = person(browser);
    const one = await visit(browser, who);
    const two = await visit(browser, who, PHONE);
    await addTask(one.page, "Synthetic shared task");
    await row(two.page, "Synthetic shared task").waitFor({ timeout: 3_000 });
    // From the phone's row check back to the computer.
    await row(two.page, "Synthetic shared task").locator(".task-check").tap();
    await one.page.getByRole("button", { name: "Show Completed (1)" }).waitFor({ timeout: 3_000 });

    await one.page.reload();
    await one.page.getByRole("button", { name: "Show Completed (1)" }).waitFor();
    // A second tab of the same browser works beside the first.
    const tab = await one.context.newPage();
    tab.setDefaultTimeout(10_000);
    await tab.goto(base);
    await addTask(tab, "From the second tab");
    await row(one.page, "From the second tab").waitFor({ timeout: 3_000 });
    assert.deepEqual([...noise(one), ...noise(two)], []);
    await one.context.close();
    await two.context.close();
  }]);

  journeys.push([`${browser}: Offline shows, keeps what was changed, and sends it after`, async () => {
    const who = person(browser);
    // A profile on disk: Playwright's WebKit has no files without one, as a private window.
    const profile = mkdtempSync(join(tmpdir(), "tasknotes-website-"));
    const here = await visit(browser, who, DESKTOP, profile);
    assert.equal(await keepsFiles(here.page), true);
    const there = await visit(browser, who);
    await addTask(here.page, "Before the tunnel");
    await row(there.page, "Before the tunnel").waitFor();
    here.line.cut();
    await here.page.getByRole("status", { name: "Offline" }).waitFor({ timeout: 40_000 });
    await addTask(here.page, "In the tunnel");
    await here.page.getByText("1 waiting").waitFor();
    assert.equal(await row(there.page, "In the tunnel").count(), 0);
    here.line.mend();
    await row(there.page, "In the tunnel").waitFor({ timeout: 40_000 });
    await here.page.getByRole("status", { name: "Offline" }).waitFor({ state: "detached" });
    await here.context.close();
    await there.context.close();
    rmSync(profile, { recursive: true, force: true });
  }]);

  journeys.push([`${browser}: the phone layout at 375 px`, async () => {
    const who = person(browser);
    const { page, context, said } = await visit(browser, who, PHONE);
    await addTask(page, "A synthetic Task with a title long enough to need two lines on a phone");
    await addTask(page, "Call the synthetic plumber");
    await assertFitsAFinger(page, "Tasks");
    await assertAccessible(page, "Tasks");

    // An open Task is a sheet over everything; Back closes it and stays in Tasknotes.
    await row(page, "Call the synthetic plumber").locator(".task-open").tap();
    const sheet = page.locator("dialog.task-sheet[open]");
    await sheet.waitFor();
    assert.deepEqual(await sheet.boundingBox(), { x: 0, y: 0, width: 375, height: 667 });
    await sheet.getByLabel("Priority", { exact: true }).selectOption("high");
    await sheet.getByLabel("Progress percentage").fill("40");
    await sheet.getByRole("button", { name: "Apply progress" }).tap();
    await sheet.getByText("0% → 40%").waitFor();
    await sheet.getByRole("textbox", { name: "Add subtask" }).fill("Find the synthetic number");
    await sheet.getByRole("textbox", { name: "Add subtask" }).press("Enter");
    await sheet.getByRole("checkbox").waitFor();
    // A photo, as the phone's own picker (camera or gallery) hands it over.
    const choosing = page.waitForEvent("filechooser");
    await sheet.getByRole("button", { name: "Add image" }).tap();
    await (await choosing).setFiles({ name: "photo.jpg", mimeType: "image/jpeg", buffer: Buffer.from(await photo(page)) });
    await sheet.locator("img.task-image").waitFor();
    await sheet.getByRole("button", { name: "Save changes" }).tap();
    await sheet.getByRole("button", { name: "Save changes" }).waitFor({ state: "detached" });
    await assertFitsAFinger(page, "Task sheet");
    await assertAccessible(page, "Task sheet");
    await page.goBack();
    await sheet.waitFor({ state: "detached" });
    const shown = row(page, "Call the synthetic plumber");
    await shown.getByText("40%").waitFor();
    assert.equal(await shown.locator(".priority-pill--high svg").isVisible(), true);

    // The photo is in the Account, not only on this page.
    await allSent(page);
    await page.reload();
    await row(page, "Call the synthetic plumber").locator(".task-open").tap();
    await page.locator("dialog.task-sheet[open] img.task-image").waitFor();
    assert.ok(await page.locator("img.task-image").evaluate((image) => image.decode().then(() => image.naturalWidth)) > 0);
    // Nor "not found" where the Task is here before what the Account says of its photo.
    const slow = await visit(browser, who, PHONE, null, { delay: 150, bytesPerSecond: 1_200_000 });
    await row(slow.page, "Call the synthetic plumber").locator(".task-open").tap();
    await slow.page.locator("dialog.task-sheet[open] img.task-image").waitFor();
    await slow.context.close();
    await page.getByRole("button", { name: "Tasks", exact: true }).tap();

    await page.getByRole("button", { name: "Menu" }).tap();
    await page.getByRole("textbox", { name: "New list name" }).fill("Synthetic garden");
    await page.getByRole("textbox", { name: "New list name" }).press("Enter");
    await page.getByRole("button", { name: "Rename Synthetic garden" }).waitFor();
    // A List inside it, for the arrow that opens and closes it.
    await page.getByRole("button", { name: "New List inside Synthetic garden" }).tap();
    await page.getByRole("textbox", { name: "New List name in Synthetic garden" }).fill("Synthetic beds");
    await page.getByRole("textbox", { name: "New List name in Synthetic garden" }).press("Enter");
    await page.getByRole("button", { name: "Collapse Synthetic garden" }).waitFor();
    await page.getByRole("button", { name: "Synthetic beds", exact: true }).waitFor();
    await assertFitsAFinger(page, "Drawer");
    await assertAccessible(page, "Drawer");
    await page.goBack();
    await page.locator("dialog.drawer[open]").waitFor({ state: "detached" });

    await openPlace(page, "All notes");
    await page.getByRole("button", { name: "New note" }).tap();
    await page.locator(".note-editor:visible .note-content").tap();
    await page.keyboard.type("Synthetic note\nwith a line under it");
    await assertFitsAFinger(page, "Note");
    await assertAccessible(page, "Note");
    await page.getByRole("button", { name: "Back to the notes list" }).tap();
    await page.locator(".note-list-item", { hasText: "Synthetic note" }).waitFor();
    await assertFitsAFinger(page, "Notes list");

    for (const place of ["Settings", "Removed", "Pomodoro"]) {
      await openPlace(page, place);
      await page.waitForTimeout(300);
      await assertFitsAFinger(page, place);
      await assertAccessible(page, place);
    }
    // Light too: its colours are others.
    await page.getByRole("button", { name: "Menu" }).tap();
    await page.getByRole("button", { name: "Switch to light theme" }).tap();
    await assertAccessible(page, "Drawer, light");
    await page.goBack();
    await openPlace(page, "All tasks");
    await assertAccessible(page, "Tasks, light");
    await row(page, "Call the synthetic plumber").locator(".task-open").tap();
    await sheet.waitFor();
    await assertAccessible(page, "Task sheet, light");
    assert.deepEqual(noise({ said }), []);
    await context.close();
  }]);

  journeys.push([`${browser}: Undo, Removed, an Agent Key and a Bulk Change`, async () => {
    const { page, context, said } = await visit(browser, person(browser));
    await addTask(page, "Synthetic taken away");
    await page.getByRole("button", { name: "Open Synthetic taken away" }).click();
    await page.getByRole("button", { name: "Move to Removed" }).click();
    await row(page, "Synthetic taken away").waitFor({ state: "detached" });
    // A browser is on a Mac or not, as this computer says: ⌘Z or Ctrl+Z.
    await page.keyboard.press("ControlOrMeta+z");
    await row(page, "Synthetic taken away").waitFor();
    await page.getByRole("button", { name: "Open Synthetic taken away" }).click();
    await page.getByRole("button", { name: "Move to Removed" }).click();
    await page.getByRole("button", { name: "Removed", exact: true }).click();
    await page.getByRole("button", { name: "Restore Synthetic taken away" }).click();
    await page.getByRole("button", { name: "All tasks" }).click();
    await row(page, "Synthetic taken away").waitFor();

    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByLabel("Name", { exact: true }).fill("Synthetic agent");
    await page.getByRole("button", { name: "Create key" }).click();
    const secret = await page.locator(".agent-key-secret").innerText();
    await page.getByRole("button", { name: "Done", exact: true }).click();
    const tool = async (name, args) => (await json("/mcp", {
      method: "POST",
      headers: { Authorization: `Bearer ${secret}`, Accept: "application/json, text/event-stream" },
      body: { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } },
    })).json.result.structuredContent;
    const ids = [];
    for (const title of ["Synthetic one", "Synthetic two"]) ids.push((await tool("task_create", { title })).item.id);
    const asked = await tool("bulk_preview", { action: "set_task_status", ids, status: "completed" });
    assert.equal(asked.item?.status, "pending", JSON.stringify(asked));
    await page.getByRole("button", { name: "Waiting for approval, 1" }).click();
    await page.getByRole("button", { name: /^Approve: / }).click();
    await page.getByRole("heading", { name: "Nothing waiting for approval" }).waitFor();
    // The window shows the decision at once; the Account has it a moment later.
    let decided;
    for (let tries = 0; tries < 20 && (decided?.item?.status ?? "pending") === "pending"; tries++) {
      await page.waitForTimeout(100);
      decided = await tool("bulk_status", { id: asked.item.request_id });
    }
    assert.equal(decided.item?.status, "applied", JSON.stringify(decided));
    await page.getByRole("button", { name: "All tasks" }).click();
    await page.getByRole("button", { name: "Show Completed (2)" }).waitFor();
    assert.deepEqual(noise({ said }), []);
    await context.close();
  }]);

  journeys.push([`${browser}: a change waits for its own Account while another is signed in`, async () => {
    const [first, second] = [person(browser), person(browser)];
    const profile = mkdtempSync(join(tmpdir(), "tasknotes-website-"));
    const { page, context, line } = await visit(browser, first, DESKTOP, profile);
    await addTask(page, "Synthetic first person's");
    line.cut();
    await addTask(page, "Synthetic waiting");
    await page.close();
    line.mend();
    const enterAs = async (who) => context.addCookies([
      { name: "tn_session", value: (await inTurn(() => signIn(who))).session.value, url: base, httpOnly: true, secure: true, sameSite: "Lax" }]);
    // This browser still remembers the first person, and opens their copy at once.
    await enterAs(second);
    const other = await context.newPage();
    other.setDefaultTimeout(15_000);
    await other.goto(base);
    await other.waitForFunction((email) => localStorage.getItem("tasknotes.account")?.includes(email), second.email);
    await other.getByRole("textbox", { name: "Task title" }).waitFor();
    assert.equal(await other.locator(".task-row").count(), 0, "the first person's Tasks on the second's page");
    await addTask(other, "Synthetic second person's");
    await other.close();

    await enterAs(first);
    const back = await context.newPage();
    back.setDefaultTimeout(15_000);
    await back.goto(base);
    await row(back, "Synthetic waiting").waitFor();
    // Sent at last: a browser that never saw it has it.
    const elsewhere = await visit(browser, first);
    await row(elsewhere.page, "Synthetic waiting").waitFor();
    assert.equal(await row(elsewhere.page, "Synthetic second person's").count(), 0);
    await elsewhere.context.close();
    await context.close();
    rmSync(profile, { recursive: true, force: true });
  }]);

  journeys.push([`${browser}: a second tab takes over the kept copy, and a Note typed last is kept`, async () => {
    const who = person(browser);
    const profile = mkdtempSync(join(tmpdir(), "tasknotes-website-"));
    const { page, context, line } = await visit(browser, who, DESKTOP, profile);
    const tab = await context.newPage();
    tab.setDefaultTimeout(15_000);
    await tab.goto(base);
    await addTask(tab, "From a copy in memory");
    await page.close();
    await addTask(tab, "After taking over");
    // Offline, a copy in memory would refuse this.
    await tab.waitForTimeout(3_000);
    line.cut();
    await tab.getByRole("status", { name: "Offline" }).waitFor({ timeout: 40_000 });
    await addTask(tab, "Kept while Offline");
    line.mend();
    await tab.getByRole("status", { name: "Offline" }).waitFor({ state: "detached", timeout: 40_000 });
    await tab.getByRole("button", { name: "All notes" }).click();
    await tab.getByRole("button", { name: "New note" }).click();
    await tab.locator(".note-editor:visible .note-content").click();
    await tab.keyboard.type("Synthetic last words");
    // At once, as a person closes a tab.
    const closed = tab.waitForEvent("close");
    // Chromium asks, since the Note is still being saved; the others close without a word.
    tab.on("dialog", (dialog) => void dialog.accept());
    await tab.close({ runBeforeUnload: true });
    await closed;
    const again = await context.newPage();
    again.setDefaultTimeout(15_000);
    await again.goto(base);
    await again.getByRole("button", { name: "All notes" }).click();
    const lastWords = again.locator(".note-list-item", { hasText: "Synthetic last words" });
    await lastWords.waitFor();
    // Once, whether or not the core had saved it before it went.
    await allSent(again);
    await again.reload();
    await again.getByRole("button", { name: "All notes" }).click();
    await lastWords.waitFor();
    assert.equal(await lastWords.count(), 1);
    await context.close();
    rmSync(profile, { recursive: true, force: true });
  }]);

  // Only Chromium takes a finger's own path from a test.
  if (browser === "chromium") journeys.push([`${browser}: a held finger moves a Task, a swipe scrolls`, async () => {
    const { page, context, said } = await visit(browser, person(browser), PHONE);
    for (const title of ["Third", "Second", "First"]) await addTask(page, `${title} synthetic`);
    await openPlace(page, "Inbox");
    await row(page, "Third synthetic").waitFor();
    const titles = () => page.locator(".task-row-title").allInnerTexts();
    assert.deepEqual(await titles(), ["First synthetic", "Second synthetic", "Third synthetic"]);
    const finger = await context.newCDPSession(page);
    const touch = (type, x, y) => finger.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
    const from = await row(page, "First synthetic").boundingBox();
    const to = await row(page, "Third synthetic").boundingBox();
    const [x, start, end] = [180, from.y + 20, to.y + to.height - 6];
    const glide = async () => { for (let step = 1; step <= 8; step++) await touch("touchMove", x, start + ((end - start) * step) / 8); };
    // At once: a swipe, which moves no Task and opens none.
    await touch("touchStart", x, start);
    await glide();
    await touch("touchEnd");
    assert.deepEqual(await titles(), ["First synthetic", "Second synthetic", "Third synthetic"]);
    await page.waitForTimeout(1_000);
    await touch("touchStart", x, start);
    await page.waitForTimeout(600);
    await glide();
    await touch("touchEnd");
    await page.waitForFunction(() => document.querySelectorAll(".task-row-title")[2]?.textContent === "First synthetic");
    assert.equal(await page.locator("dialog[open]").count(), 0);
    assert.deepEqual(await titles(), ["Second synthetic", "Third synthetic", "First synthetic"]);
    assert.deepEqual(noise({ said }), []);
    await context.close();
  }]);

  journeys.push([`${browser}: the computer's layout, an export and signing out`, async () => {
    const { page, context, said } = await visit(browser, person(browser));
    await addTask(page, "Synthetic exported task");
    await assertAccessible(page, "Tasks at 1280");
    await page.getByRole("button", { name: "Open Synthetic exported task" }).click();
    await page.getByRole("region", { name: "Task details" }).waitFor();
    assert.equal(await page.locator("dialog").count(), 0);
    await assertAccessible(page, "Open Task at 1280");
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Settings" }).click();
    await assertAccessible(page, "Settings at 1280");
    const [file] = await Promise.all([
      page.waitForEvent("download"), page.getByRole("button", { name: /Export.*JSON/ }).click()]);
    const saved = join(mkdtempSync(join(tmpdir(), "tasknotes-website-")), "export.json");
    await file.saveAs(saved);
    const exported = JSON.parse(readFileSync(saved, "utf8"));
    rmSync(dirname(saved), { recursive: true });
    assert.ok(JSON.stringify(exported).includes("Synthetic exported task"));

    await page.getByRole("button", { name: "Sign out…" }).click();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await page.getByRole("button", { name: "Continue with Google" }).waitFor();
    await page.reload();
    await page.getByRole("button", { name: "Continue with Google" }).waitFor();
    assert.deepEqual(noise({ said }), []);
    await context.close();
  }]);
}

if (BROWSERS.includes("webkit")) {
  // Playwright's WebKit keeps no files in a passing context: a private window.
  journeys.push(["webkit: a private window only reads while Offline, and says so", async () => {
    const { page, context, line } = await visit("webkit", person("private"));
    assert.equal(await keepsFiles(page), false);
    await addTask(page, "Before the tunnel");
    line.cut();
    await page.getByRole("status", { name: "Offline" }).waitFor({ timeout: 40_000 });
    await page.getByRole("textbox", { name: "Task title" }).fill("In the tunnel");
    await page.getByRole("textbox", { name: "Task title" }).press("Enter");
    await page.getByRole("alert").filter({ hasText: /offline/i }).waitFor();
    assert.equal(await row(page, "In the tunnel").count(), 0);
    // What was typed is still there to add later.
    assert.equal(await page.getByRole("textbox", { name: "Task title" }).inputValue(), "In the tunnel");
    await context.close();
  }]);
}

// A few at a time: each is mostly waiting for a page.
test("the website", { concurrency: 4 }, async (t) => {
  await setUp();
  const picked = journeys.filter(([name]) => new RegExp(process.env.WEBSITE_JOURNEYS ?? "").test(name));
  await Promise.all(picked.map(([name, run]) => t.test(name, () => run().catch(async (error) => {
    // What each of this browser's pages showed when it went wrong.
    const pages = (await running.get(name.split(":")[0]))?.contexts().concat([...profiles]).flatMap((context) => context.pages()) ?? [];
    for (const [at, page] of pages.entries()) {
      await page.screenshot({ path: join(tmpdir(), `tasknotes-website-${name.split(":")[0]}-${at}.png`) }).catch(() => {});
    }
    throw error;
  }))));
});

test("the page is installable, and its policy lets in nothing else", async () => {
  await setUp();
  const page = await fetch(base);
  const policy = page.headers.get("content-security-policy");
  assert.match(policy, /script-src 'self' 'wasm-unsafe-eval';/);
  assert.match(policy, /connect-src 'self' wss:\/\/tasknotes\.adamaja\.store;/);
  assert.doesNotMatch(await page.text(), /<script(?![^>]*\bsrc=)/, "an inline script");
  const manifest = await (await fetch(`${base}/manifest.webmanifest`)).json();
  assert.equal(manifest.display, "standalone");
  for (const { src } of manifest.icons) {
    assert.equal((await fetch(base + src)).headers.get("content-type"), "image/png", src);
  }
});
