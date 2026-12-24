// Writes the relay in one file, `client/relay/relay.js`. The apps contain it, to put it on Cloudflare by themselves.
// Usage: npm run bundle            writes the file
//        npm run bundle -- --check only checks that it is up to date

import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const target = new URL("../client/relay/relay.js", import.meta.url);
const directory = mkdtempSync(join(tmpdir(), "navette-bundle-"));
try {
  const wrangler = fileURLToPath(new URL("node_modules/wrangler/bin/wrangler.js", import.meta.url));
  const { status } = spawnSync(process.execPath, [wrangler, "deploy", "--dry-run", "--outdir", directory], {
    cwd: fileURLToPath(new URL(".", import.meta.url)),
    stdio: ["ignore", "ignore", "inherit"],
    env: { ...process.env, WRANGLER_SEND_METRICS: "false", WRANGLER_HIDE_BANNER: "true" },
  });
  if (status !== 0) throw new Error("wrangler failed");
  const code = readFileSync(join(directory, "index.js"), "utf8")
    .replaceAll("\r\n", "\n")
    .replace(/\/\/# sourceMappingURL=.*\n?$/, "");
  if (!process.argv.includes("--check")) writeFileSync(target, code);
  else if (readFileSync(target, "utf8") !== code) throw new Error("client/relay/relay.js is old: npm run bundle");
} finally {
  rmSync(directory, { recursive: true, force: true });
}
