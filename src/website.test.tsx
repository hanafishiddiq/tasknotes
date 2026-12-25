import { readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { deviceName } from "./web/device";

const root = resolve(__dirname, "..");
const read = (path: string) => readFileSync(join(root, path), "utf8");

/** Asked only where the capability is there: the Mac's shell answers these. */
const DESKTOP_ONLY = new Set([
  "cancel_sign_in", "get_shell_settings", "notification_permission", "open_notification_settings", "pomodoro_command",
  "pomodoro_state", "prepare_move", "qa_probe_active", "qa_report", "send_move", "set_keep_in_menu_bar",
  "set_pomodoro_durations", "set_pomodoro_silent", "set_quick_capture", "take_pomodoro_tip", "take_quick_capture",
  "turn_on_notifications",
]);

describe("the website answers what the window asks", () => {
  const asked = new Set(readdirSync(join(root, "src"), { recursive: true, encoding: "utf8" })
    .filter((name) => /\.tsx?$/.test(name) && !/\.test\.|^test\/|^web\//.test(name))
    .flatMap((name) => [...read(join("src", name)).matchAll(/\binvoke(?:<[^(]*>)?\(\s*"([a-z_]+)"/g)].map((match) => match[1])));
  const answered = new Set([
    // The lists both the Mac and the website answer from.
    ...[...read("crates/tasknotes-client/src/window.rs").matchAll(/^ {4}"([a-z_]+)",$/gm)].map((match) => match[1]),
    ...[...(read("src/web/transport.ts") + read("src/web/keeper.ts")).matchAll(/case "([a-z_]+)":/g)].map((match) => match[1]),
    // The one the web core takes by itself: its images come along.
    ...[...read("crates/tasknotes-web/src/lib.rs").matchAll(/"(create_task)"/g)].map((match) => match[1]),
  ]);

  it("finds the commands", () => {
    expect(asked.size).toBeGreaterThan(70);
    expect(answered.size).toBeGreaterThan(70);
  });

  it("knows every one that is not the desktop's alone", () => {
    expect([...asked].filter((command) => !answered.has(command) && !DESKTOP_ONLY.has(command)).sort()).toEqual([]);
  });

  it("keeps no desktop command it does answer, or that nobody asks", () => {
    expect([...DESKTOP_ONLY].filter((command) => answered.has(command) || !asked.has(command))).toEqual([]);
  });
});

describe("how a browser is named beside its edits", () => {
  it.each([
    ["Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1", 5, "Safari on iPhone"],
    ["Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/140.0 Mobile/15E148 Safari/604.1", 5, "Chrome on iPhone"],
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15", 5, "Safari on iPad"],
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15", 0, "Safari on Mac"],
    ["Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36", 5, "Chrome on Android phone"],
    ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0", 0, "Edge on Windows"],
    ["Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0", 0, "Firefox on Linux"],
    ["something else", 0, "Browser"],
  ])("%s", (agent, touchPoints, name) => expect(deviceName(agent, touchPoints)).toBe(name));
});
