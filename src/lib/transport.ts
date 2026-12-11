import { invoke as tauriInvoke, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";

/**
 * What the window can do on this platform (batch 6, Ticket 03). The Mac and
 * Windows apps have all of it; the website (Ticket 04) has none, and the
 * window leaves those features out instead of failing.
 */
export interface Capabilities {
  /** The Pomodoro timer, its menu bar text and notifications. */
  pomodoro: boolean;
  /** Focus and break sounds. */
  sound: boolean;
  /** Keep in menu bar (the tray item). */
  menuBar: boolean;
  /** The global Quick Capture shortcut. */
  quickCapture: boolean;
  /** The window's size and place kept between launches. */
  windowPlacement: boolean;
}

/**
 * The one way the window reaches the core and hears from the shell: a
 * command by name with its arguments, and the shell's events. Its desktop
 * implementation is Tauri's; the website's speaks HTTP (Ticket 04).
 */
export interface Transport {
  /** Forwards exactly the arguments it is given. */
  call<T>(command: string, ...rest: [args?: InvokeArgs, options?: InvokeOptions]): Promise<T>;
  listen<T>(event: string, handler: (event: { payload: T }) => unknown): Promise<UnlistenFn>;
  capabilities: Capabilities;
}

/** The Mac and Windows apps: the core in the app, through Tauri. */
export const desktopTransport: Transport = {
  call: <T>(command: string, ...rest: [args?: InvokeArgs, options?: InvokeOptions]) =>
    tauriInvoke<T>(command, ...rest),
  listen: <T>(event: string, handler: (event: { payload: T }) => unknown) => tauriListen<T>(event, handler),
  capabilities: { pomodoro: true, sound: true, menuBar: true, quickCapture: true, windowPlacement: true },
};

export const transport: Transport = desktopTransport;
export type { InvokeArgs, InvokeOptions, UnlistenFn };
