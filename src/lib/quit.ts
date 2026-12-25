import { transport, type UnlistenFn } from "./transport";

/** Sent by the desktop shell on Cmd+Q or when the window is closed; the payload numbers the request. */
export const QUIT_REQUESTED = "tasknotes://quit-requested";

/** Work that must reach the core before the app quits; each resolves false to keep the app open. */
const savers = new Set<() => Promise<boolean>>();

export function saveBeforeQuit(save: () => Promise<boolean>): () => void {
  savers.add(save);
  return () => {
    savers.delete(save);
  };
}

/**
 * Answers each quit request once every saver has finished. When one could not
 * save, the app stays open and `onHeldBack` brings that work into view.
 */
export function listenForQuit(onHeldBack: () => void): Promise<UnlistenFn> {
  return transport.listen<number>(QUIT_REQUESTED, async ({ payload: ticket }) => {
    // All start at once, before anything is waited for: a browser's page may have no later.
    const proceed = (await Promise.all([...savers].map((save) => save()))).every(Boolean);
    if (!proceed) onHeldBack();
    await transport.call("quit_ready", { ticket, proceed });
  });
}
