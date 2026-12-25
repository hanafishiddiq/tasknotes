import { defineConfig, defaultClientConditions, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

/** What a phone needs of the page that the desktop window does not. */
function websiteHead(): Plugin {
  return {
    name: "website-head",
    transformIndexHtml: {
      order: "pre",
      handler: (html) => html
        .replace("initial-scale=1.0", "initial-scale=1.0, viewport-fit=cover, interactive-widget=resizes-content")
        .replace("</title>", `</title>
<meta name="description" content="Tasknotes: your Tasks and Notes." />
<meta name="mobile-web-app-capable" content="yes" />
<meta name="apple-mobile-web-app-title" content="Tasknotes" />
<link rel="manifest" href="/manifest.webmanifest" />
<link rel="icon" href="/icon.svg" type="image/svg+xml" />
<link rel="apple-touch-icon" href="/apple-touch-icon.png" />`),
    },
  };
}

// The website (batch 6, Ticket 04): the same window as the desktop's, with
// the website's way to the core (`#platform` in package.json). The core is
// built first: `node scripts/build-web-core.mjs`. The Worker serves
// `dist-web/` (crates/tasknotes-worker/wrangler.toml).
export default defineConfig({
  plugins: [react(), websiteHead()],
  publicDir: "public-web",
  resolve: { conditions: ["website", ...defaultClientConditions] },
  worker: { format: "es" },
  build: {
    outDir: "dist-web",
    emptyOutDir: true,
    // The CSP allows no inline script, and no data: address but images'.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    target: ["chrome111", "safari16.4", "firefox114"],
  },
});
