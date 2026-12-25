// `wrangler dev` wants the website's folder to be there. The API's tests do
// not read it, so an empty one does; `pnpm build:web` makes the real one.
import { mkdirSync } from "node:fs";
mkdirSync(new URL("../../../dist-web", import.meta.url), { recursive: true });
