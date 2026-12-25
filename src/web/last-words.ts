import type { AccountEvent } from "../lib/account-api";

/** Notes still being saved when the page went, for the next page to save. */
const LAST_WORDS = "tasknotes.last-words";
/** How many Notes the next page looks through for one it finds already added. */
const RECENT_NOTES = 20;

interface Words {
  account: string;
  command: string;
  input: { id?: string; markdown: string };
}

type Core = <T>(command: string, args: Record<string, unknown>) => Promise<T>;
interface Kept { id: string; markdown: string }

/** At once: a browser may close the page, and the worker with it, without asking or waiting. */
export function keepLastWords(account: string, command: string, args: Record<string, unknown>) {
  try {
    window.localStorage.setItem(LAST_WORDS, JSON.stringify({ account, command, input: args.input }));
  } catch {
    // Without storage they are as safe as the worker is quick.
  }
}

/** The worker has answered: the core holds them. */
export function dropLastWords() {
  try { window.localStorage.removeItem(LAST_WORDS); } catch { /* None were kept. */ }
}

function lastWords(account: string): Words | null {
  try {
    const words = JSON.parse(window.localStorage.getItem(LAST_WORDS) ?? "null") as Words | null;
    return words?.account === account ? words : null;
  } catch {
    return null;
  }
}

/**
 * Saves what the page before could not. The worker may have saved it after
 * all: a Note that already reads so is left alone.
 */
export async function saveLastWords(account: string, core: Core, tell: (event: AccountEvent) => void) {
  const words = lastWords(account);
  if (!words) return;
  dropLastWords();
  const { command, input } = words;
  try {
    const ids = input.id ? [input.id] : (await core<{ items: { id: string }[] }>("list_notes", {
      limit: RECENT_NOTES, cursor: null, folder: { kind: "all" }, text: "",
    })).items.map(({ id }) => id);
    for (const id of ids) {
      if ((await core<Kept | null>("get_note", { id }))?.markdown === input.markdown) return;
    }
    await core(command, { input });
    // Not another client's change, so nothing else has the window read its Notes again.
    tell({ kind: "filling", table: "notes" });
  } catch (error) {
    // Edited elsewhere since, or this tab may change nothing now: the person is told, not left to find out.
    tell({ kind: "refused", command, code: "last_words", message: `${error instanceof Error ? error.message : String(error)}.` });
  }
}
