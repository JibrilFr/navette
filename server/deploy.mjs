// Puts the latest published relay on Cloudflare. Cloudflare runs this in the copy that its button made: to update the
// relay, run the last build again there. Without a published relay, it uses the files of this copy.

import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import process from "node:process";

const RELEASE = "https://github.com/JibrilFr/navette/releases/latest/download";

async function download(name) {
  const response = await fetch(`${RELEASE}/${name}`);
  if (response.status === 404) return undefined;
  if (!response.ok) throw new Error(`${name}: ${response.status}`);
  return response.text();
}

const options = [];
const [code, settings] = await Promise.all([download("relay.js"), download("relay.json")]);
if (code && settings) {
  // The person can choose another name when they deploy.
  const name = /"name":\s*"([^"]+)"/.exec(readFileSync("wrangler.jsonc", "utf8"))?.[1];
  mkdirSync("latest", { recursive: true });
  writeFileSync("latest/relay.js", code);
  writeFileSync("latest/wrangler.json", JSON.stringify({ ...JSON.parse(settings), ...(name && { name }) }));
  options.push("--config", "latest/wrangler.json");
}
const { status } = spawnSync("npx", ["wrangler", "deploy", ...options], { stdio: "inherit" });
process.exitCode = status ?? 1;
