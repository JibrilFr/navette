// What .github/workflows/release.yml needs to publish a version.
// Usage: node scripts/release.mjs version         checks and writes the version of these sources
//        node scripts/release.mjs notes           writes what changed in this version
//        node scripts/release.mjs files <folder>  adds the other files of the release to those of the apps

import { createHash } from "node:crypto";
import { copyFileSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { env, argv } from "node:process";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (path) => readFileSync(join(root, path), "utf8");

const version = /^version = "(\d+\.\d+\.\d+)"$/m.exec(read("Cargo.toml"))?.[1];
if (!version) throw new Error("no version in Cargo.toml");

function notes() {
  const [, part] = read("CHANGELOG.md").split(new RegExp(`^## ${version.replaceAll(".", "\\.")}.*$`, "m"));
  if (!part) throw new Error(`CHANGELOG.md says nothing about ${version}`);
  return part.split(/^## /m)[0].trim();
}

/** The settings of the relay, for one file that is already built. */
function relaySettings() {
  const text = read("server/wrangler.jsonc").replaceAll(/^\s*\/\/.*$/gm, "");
  const { $schema, ...settings } = JSON.parse(text);
  return { ...settings, main: "relay.js", no_bundle: true };
}

function files(folder) {
  const hash = (name) => createHash("sha256").update(readFileSync(join(folder, name))).digest("hex");
  const describe = (name) => ({ name, length: readFileSync(join(folder, name)).length, sha256: hash(name) });
  const apps = { windows: describe("Navette.exe"), android: describe(`Navette-${version}.apk`) };
  writeFileSync(join(folder, "latest.json"), `${JSON.stringify({ version, files: apps }, null, 2)}\n`);
  copyFileSync(join(root, "client/relay/relay.js"), join(folder, "relay.js"));
  writeFileSync(join(folder, "relay.json"), `${JSON.stringify(relaySettings(), null, 2)}\n`);
  const sums = readdirSync(folder).sort().map((name) => `${hash(name)}  ${name}\n`);
  writeFileSync(join(folder, "SHA256SUMS"), sums.join(""));
}

const [, , action, folder] = argv;
if (action === "version") {
  if (env.GITHUB_REF_TYPE === "tag" && env.GITHUB_REF_NAME !== `v${version}`) throw new Error(`the version is ${version}`);
  notes();
  console.log(`number=${version}`);
} else if (action === "notes") {
  console.log(notes());
} else if (action === "files" && folder) {
  files(folder);
} else {
  throw new Error("what to do?");
}
