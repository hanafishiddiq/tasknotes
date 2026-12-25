import type { AccountEvent, AccountStatus } from "../lib/account-api";

/** What the page asks of the worker that holds the core. */
export type Asked =
  /** Open the copy of this Account, and keep it in step with the Account. */
  | { do: "open"; account: string; device: string; timeZone: string | null }
  /** A command of the window's; `bytes` for an image. */
  | { do: "call"; id: number; command: string; args: string; bytes?: Uint8Array; headers?: Record<string, string> }
  /** Signed out: close the copy, and remove it unless changes still wait in it. */
  | { do: "forget"; id: number; account: string }
  | { do: "shown"; shown: boolean }
  /** The network may be back. */
  | { do: "online" };

/** What the worker tells the page. */
export type Told =
  | { tell: "answer"; id: number; json?: string; value?: unknown; error?: string }
  | { tell: "opened"; status: AccountStatus }
  | { tell: "event"; event: AccountEvent }
  /** The core stopped for good: only a new page helps. */
  | { tell: "broken" };
