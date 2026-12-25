// The website's numbers (batch 6, Ticket 04): an Account of 5,000 synthetic
// Tasks in `wrangler dev`, opened by headless Chromium with a phone's
// screen, a slowed main thread (4x) and a phone's line (150 ms there and
// back, 1.2 MB/s), then used on a computer. `pnpm build:web` first, then
// `npm run bench:website`; it prints each number as it has it. Nothing is deployed.
import { after, test } from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { phoneLine } from "./phone-line.mjs";
import { world } from "./world.mjs";

const TASKS = Number(process.env.BENCH_TASKS ?? 5000);
const { base, people, signIn, withSession, json, myId, setNext } =
  // Plain HTTP on this computer: Chromium caches nothing that came with a certificate made here.
  world(8804, { OPERATOR_EMAIL: "operator@example.test" });

function summary(ms) {
  const sorted = [...ms].sort((a, b) => a - b);
  const at = (q) => Math.round(sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))] * 10) / 10;
  return { n: ms.length, median_ms: at(0.5), p95_ms: at(0.95), max_ms: at(1) };
}

/** Times every command the page asks of its worker, and when the whole Account was here. */
function watchCommands() {
  window.commands = [];
  window.whole = null;
  const post = Worker.prototype.postMessage;
  const asked = new Map();
  const watched = new WeakSet();
  Worker.prototype.postMessage = function (message, ...rest) {
    if (!watched.has(this)) {
      watched.add(this);
      this.addEventListener("message", ({ data }) => {
        const status = data?.tell === "opened" ? data.status : data?.event?.status;
        if (status && !status.loading) window.whole ??= performance.now();
        if (data?.tell === "opened") window.openedAt = performance.now();
        const call = data?.tell === "answer" && asked.get(data.id);
        if (call) window.commands.push({ command: call.command, ms: performance.now() - call.at });
      });
    }
    if (message?.do === "call") asked.set(message.id, { command: message.command, at: performance.now() });
    return post.call(this, message, ...rest);
  };
}

test("measure", async () => {
  const { session } = await signIn(people.operator);
  const headers = withSession(session, { Origin: base });
  const db = await myId(session);
  let sent = 0;
  const command = async (name, args) => {
    const answer = await json(`/v1/db/${db}/commands`, {
      method: "POST", headers, body: { command: name, args, read_revision: 0, client_change_id: `bench-${sent++}` },
    });
    assert.equal(answer.json.ok, true, JSON.stringify(answer.json));
    return answer.json.result;
  };
  const filling = Date.now();
  let next = 0;
  await Promise.all(Array.from({ length: 8 }, async () => {
    while (next < TASKS) {
      const i = next++;
      await command("create_task", { title: `Synthetic task ${i}`, description: `Synthetic notes for task ${i}` });
    }
  }));

  console.log(`filled in ${Math.round((Date.now() - filling) / 1000)} s`);
  const browser = await chromium.launch();
  after(() => browser.close());
  // Each number as it comes, so a run cut short still says something.
  const report = new Proxy({ tasks: TASKS }, {
    set(all, name, value) { console.log(`${name}: ${JSON.stringify(value)}`); all[name] = value; return true; },
  });
  const open = async (screen, line, slowdown) => {
    const context = await browser.newContext({ ...screen, proxy: { server: line.address } });
    const page = await context.newPage();
    page.setDefaultTimeout(60_000);
    await page.addInitScript(watchCommands);
    if (slowdown) await (await context.newCDPSession(page)).send("Emulation.setCPUThrottlingRate", { rate: slowdown });
    return { context, page };
  };
  const signedIn = async (page) => {
    setNext(people.operator);
    await page.goto(base);
    await page.getByRole("button", { name: "Continue with Google" }).click();
    await page.locator(".task-row").first().waitFor();
  };

  // --- A phone -----------------------------------------------------------
  const slowLine = await phoneLine({ delay: 150, bytesPerSecond: 1_200_000 });
  const phone = await open({ viewport: { width: 375, height: 667 }, deviceScaleFactor: 2, hasTouch: true, isMobile: true }, slowLine, 4);
  setNext(people.operator);
  await phone.page.goto(base);
  const button = phone.page.getByRole("button", { name: "Continue with Google" });
  await button.waitFor();
  report.phone_sign_in_page_ms = await phone.page.evaluate(() => Math.round(performance.now()));
  await button.click();
  await phone.page.locator(".task-row").first().waitFor();
  report.phone_first_tasks_with_nothing_kept_ms = await phone.page.evaluate(() => Math.round(performance.now()));
  await phone.page.waitForFunction(() => window.whole !== null);
  report.phone_whole_account_ms = await phone.page.evaluate(() => Math.round(window.whole));
  await phone.page.waitForTimeout(500);
  const again = [];
  for (let i = 0; i < 5; i++) {
    await phone.page.reload();
    await phone.page.locator(".task-row").first().waitFor();
    again.push(await phone.page.evaluate(() => performance.now()));
  }
  report.phone_first_tasks_from_the_kept_copy = summary(again);
  report.phone_last_reload = await phone.page.evaluate(() => ({
    html_ms: Math.round(performance.getEntriesByType("navigation")[0].responseEnd),
    window_ms: Math.round(performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? 0),
    copy_open_ms: Math.round(window.openedAt),
    requests: performance.getEntriesByType("resource").map((r) => [r.name.replace(/.*\//, "").slice(0, 24), Math.round(r.startTime), Math.round(r.responseEnd), r.transferSize]),
    commands: window.commands.slice(0, 12).map(({ command, ms }) => `${command} ${Math.round(ms)}`),
  }));
  await phone.context.close();
  slowLine.close();

  // --- A computer ----------------------------------------------------------
  const line = await phoneLine();
  const { page, context } = await open({ viewport: { width: 1280, height: 800 } }, line);
  await signedIn(page);
  await page.waitForFunction(() => window.whole !== null);
  await page.evaluate(() => { window.commands.length = 0; });

  // A press on the check until the row shows it.
  const feedback = [];
  for (let i = 0; i < 40; i++) {
    feedback.push(await page.evaluate(async () => {
      // The one before is still being saved: its row takes no press yet.
      while (document.querySelector(".task-row .task-check[aria-disabled=true], .task-row .task-check:disabled")) {
        await new Promise((frame) => requestAnimationFrame(frame));
      }
      const box = document.querySelector(".task-row button.task-check");
      // Done when no check offers what this one did: "Complete …" became "Reopen …".
      const offered = CSS.escape(box.getAttribute("aria-label"));
      const at = performance.now();
      box.click();
      while (performance.now() - at < 2_000 && document.querySelector(`.task-row button.task-check[aria-label="${offered}"]`)) {
        await new Promise((frame) => requestAnimationFrame(frame));
      }
      return performance.now() - at;
    }));
    // Longer than the pause in which a second check is taken for a double click.
    await page.waitForTimeout(500);
  }
  report.feedback_after_a_check = summary(feedback);

  // Another client's Task until it shows here.
  const remote = [];
  for (let i = 0; i < 50; i++) {
    const title = `Synthetic remote ${i}`;
    const shown = page.evaluate(async (wanted) => {
      while (![...document.querySelectorAll(".task-row")].some((row) => row.textContent.includes(wanted))) {
        await new Promise((frame) => requestAnimationFrame(frame));
      }
      return Date.now();
    }, title);
    const at = Date.now();
    await command("create_task", { title, description: "", priority: "urgent" });
    remote.push(await shown - at);
  }
  report.remote_change = summary(remote);

  const pages = await page.evaluate(() => window.commands.filter(({ command }) => command === "list_tasks").map(({ ms }) => ms));
  report.list_page = summary(pages);

  // Only an indication: the real number needs a real wheel or finger.
  await page.mouse.move(700, 500);
  const frames = page.evaluate(async () => {
    const gaps = [];
    let last = performance.now();
    const until = last + 4_000;
    while (last < until) {
      await new Promise((frame) => requestAnimationFrame(frame));
      const now = performance.now();
      gaps.push(now - last);
      last = now;
    }
    return gaps;
  });
  for (let i = 0; i < 60; i++) { await page.mouse.wheel(0, 240); await page.waitForTimeout(50); }
  report.frames_while_scrolling_headless = summary(await frames);
  await context.close();
  line.close();
});
