import { Keeper } from "./keeper";
import type { Asked, Told } from "./messages";

/** What the page types lack of a worker's own scope. */
const scope = self as unknown as { postMessage(told: Told, transfer?: Transferable[]): void } & EventTarget;
const keeper = new Keeper((told: Told, transfer: Transferable[] = []) => scope.postMessage(told, transfer));
// What the core calls (`extern "C"` in crates/tasknotes-web).
Object.assign(scope, { tasknotesHost: { heard: (json: string) => keeper.heard(json) } });

const failed = (error: unknown) => {
  console.error("Tasknotes stopped", error);
  scope.postMessage({ tell: "broken" } satisfies Told);
};
self.addEventListener("message", ({ data }: MessageEvent<Asked>) => { keeper.take(data).catch(failed); });
self.addEventListener("unhandledrejection", ({ reason }) => failed(reason));
