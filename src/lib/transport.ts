import type { InvokeArgs, InvokeOptions } from "@tauri-apps/api/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
// The desktop's, or the website's in a build with the `website` condition
// (`package.json`, `vite.web.config.ts`): neither holds the other's code.
import { platform } from "#platform";

/**
 * What the window can do on this platform (batch 6, Ticket 03). The Mac and
 * Windows apps have all of it; the website (Ticket 04) has none, and the
 * window leaves those features out instead of failing.
 */
export interface Capabilities {
  /** The Pomodoro timer, its menu bar text and notifications. Its history shows everywhere. */
  pomodoro: boolean;
  /** Focus and break sounds. */
  sound: boolean;
  /** Keep in menu bar (the tray item). */
  menuBar: boolean;
  /** The global Quick Capture shortcut. */
  quickCapture: boolean;
  /** The window's size and place kept between launches. */
  windowPlacement: boolean;
  /** A page in a browser: its own sign-in, downloads and shortcuts, and no data from before Accounts. */
  website: boolean;
}

/**
 * The one way the window reaches the core and hears from the shell: a
 * command by name with its arguments, and the shell's events. The desktop's
 * goes through Tauri; the website's to the same core in a Web Worker.
 */
export interface Transport {
  /** Forwards exactly the arguments it is given. */
  call<T>(command: string, ...rest: [args?: InvokeArgs, options?: InvokeOptions]): Promise<T>;
  listen<T>(event: string, handler: (event: { payload: T }) => unknown): Promise<UnlistenFn>;
  capabilities: Capabilities;
}

export const transport: Transport = platform;
export type { InvokeArgs, InvokeOptions, UnlistenFn };
