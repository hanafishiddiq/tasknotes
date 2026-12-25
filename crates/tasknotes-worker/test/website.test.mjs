// The website in real browsers (batch 6, Ticket 04): the Worker in
// `wrangler dev` serves `dist-web/` (`pnpm build:web` first), a synthetic
// person signs in through the fake Google, and Chromium, Firefox and WebKit
// (headless, Playwright's) use it on a computer's screen and a phone's.
// WEBSITE_BROWSERS picks some of them. Synthetic people and data only.
import { after, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import * as playwright from "playwright";
import { world } from "./world.mjs";

assert.ok(existsSync("../../dist-web/index.html"), "Build the website first: pnpm build:web");

const { base, people, signIn, withSession, json, setNext } = world(8802, { OPERATOR_EMAIL: "operator@example.test" }, { https: true });
const BROWSERS = (process.env.WEBSITE_BROWSERS ?? "chromium,firefox,webkit").split(",");
const DESKTOP = { viewport: { width: 1280, height: 800 } };
const PHONE = { viewport: { width: 375, height: 667 }, deviceScaleFactor: 2, hasTouch: true };

const running = new Map();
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
  if (!running.has(name)) running.set(name, await playwright[name].launch());
  return running.get(name);
}
after(async () => { for (const browser of running.values()) await browser.close(); });

let nextPerson = 0;
function person(name) {
  nextPerson += 1;
  return { sub: `4000000000000000${String(nextPerson).padStart(4, "0")}`, email: `${name}-${nextPerson}@example.test`, name: `Synthetic ${name}` };
}

/** A browser of its own for `who`, signed in through the website's own button. */
async function visit(browser, who, screen = DESKTOP) {
  const context = await (await browserOf(browser)).newContext({ ...screen, ignoreHTTPSErrors: true });
  const page = await context.newPage();
  const said = [];
  page.on("console", (message) => { if (["error", "warning"].includes(message.type())) said.push(message.text()); });
  page.on("pageerror", (error) => said.push(String(error)));
  setNext(who);
  await page.goto(base);
  await page.getByRole("button", { name: "Continue with Google" }).click();
  await page.getByRole("textbox", { name: "Task title" }).waitFor({ timeout: 10_000 })
    .catch(async (error) => {
      throw new Error(`${browser} at ${page.url()} shows: ${await page.locator("body").innerText()}\n${said.join("\n")}`, { cause: error });
    });
  return { context, page, said };
}

/** What a browser complained about, but for the first visit's "not signed in". */
function noise({ said }) {
  return said.filter((line) => !/status of 401/.test(line));
}

/** Whether this browser keeps its copy in files that outlive the tab. */
const keeps = (page) => page.evaluate(async () => {
  try {
    const root = await navigator.storage.getDirectory();
    await root.getDirectoryHandle(".tasknotes");
    return true;
  } catch {
    return false;
  }
});

async function addTask(page, title) {
  const field = page.getByRole("textbox", { name: "Task title" });
  await field.fill(title);
  await field.press("Enter");
  await page.locator(".task-row", { hasText: title }).first().waitFor();
}

for (const browser of BROWSERS) {
  test(`${browser}: a Task added in one browser shows in another, and stays after a reload`, async () => {
    const who = person(browser);
    const one = await visit(browser, who);
    const two = await visit(browser, who, PHONE);
    await addTask(one.page, "Synthetic shared task");
    await two.page.getByText("Synthetic shared task").first().waitFor({ timeout: 5_000 });
    await one.page.reload();
    await one.page.getByText("Synthetic shared task").first().waitFor({ timeout: 5_000 });
    console.log(browser, "keeps files:", await keeps(one.page));
    assert.deepEqual(noise(one), []);
    assert.deepEqual(noise(two), []);
    await one.context.close();
    await two.context.close();
  });
}
