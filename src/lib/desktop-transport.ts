import { invoke as tauriInvoke, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import type { Transport } from "./transport";

/** The Mac and Windows apps: the core in the app, through Tauri. */
export const platform: Transport = {
  call: <T>(command: string, ...rest: [args?: InvokeArgs, options?: InvokeOptions]) =>
    tauriInvoke<T>(command, ...rest),
  listen: <T>(event: string, handler: (event: { payload: T }) => unknown) => tauriListen<T>(event, handler),
  capabilities: {
    pomodoro: true, sound: true, menuBar: true, quickCapture: true, windowPlacement: true, website: false,
  },
};
