// Runs the end-to-end tests of the client against the real relay, started on this computer with `wrangler dev`.
// Usage: node scripts/end-to-end.mjs [arguments for cargo test]
//        node scripts/end-to-end.mjs --serve    only starts the relay, until Enter is pressed
// It needs `npm ci` in `server/`, cargo and openssl.

import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { get } from "node:https";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const directory = mkdtempSync(join(tmpdir(), "navette-e2e-"));
const [key, certificate] = [join(directory, "key.pem"), join(directory, "certificate.pem")];
const setupCode = "end-to-end-setup-code";

function run(command, args, options = {}) {
  const { status, error } = spawnSync(command, args, { stdio: "inherit", cwd: root, ...options });
  if (error) throw error;
  return status ?? 1;
}

const freePort = () =>
  new Promise((resolve) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });

const isReady = (port) =>
  new Promise((resolve) => {
    get({ host: "localhost", port, path: "/v1/health", rejectUnauthorized: false }, (response) => {
      response.resume();
      resolve(response.statusCode === 200);
    }).on("error", () => resolve(false));
  });

let relay;
let status = 1;
try {
  const subject = ["-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost"];
  const curve = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1"];
  const authority = ["-addext", "basicConstraints=critical,CA:FALSE"];
  const files = ["-keyout", key, "-out", certificate];
  const environment = { ...process.env, MSYS_NO_PATHCONV: "1" };
  const created = run("openssl", ["req", "-x509", "-nodes", "-days", "2", ...curve, ...subject, ...authority, ...files], {
    env: environment,
  });
  if (created !== 0) throw new Error("openssl failed");

  const port = await freePort();
  const wrangler = join(root, "server", "node_modules", "wrangler", "bin", "wrangler.js");
  const options = ["--port", port, "--local-protocol", "https", "--https-key-path", key, "--https-cert-path", certificate];
  const state = ["--persist-to", join(directory, "state")];
  relay = spawn(process.execPath, [wrangler, "dev", ...options.map(String), ...state], {
    cwd: join(root, "server"),
    stdio: ["ignore", process.env.RELAY_LOG ? "inherit" : "ignore", "inherit"],
    env: { ...process.env, WRANGLER_SEND_METRICS: "false", CI: "1", SETUP_CODE: setupCode },
  });
  const deadline = Date.now() + 60_000;
  while (!(await isReady(port))) {
    if (Date.now() > deadline || relay.exitCode !== null) throw new Error("the relay did not start");
    await new Promise((resolve) => setTimeout(resolve, 250));
  }

  const variables = {
    NAVETTE_TEST_RELAY: `127.0.0.1:${port}`,
    NAVETTE_TEST_CERTIFICATE: certificate,
    NAVETTE_TEST_SETUP_CODE: setupCode,
  };
  const cargoArguments = ["test", "-p", "navette-client", "--test", "relay", ...process.argv.slice(2), "--", "--ignored", "--nocapture"];
  if (process.argv.includes("--serve")) {
    console.log(JSON.stringify(variables));
    await new Promise((resolve) => process.stdin.once("data", resolve).once("end", resolve));
    process.stdin.destroy();
    status = 0;
  } else {
    status = run("cargo", cargoArguments, { env: { ...process.env, ...variables } });
  }
} finally {
  if (relay?.pid && relay.exitCode === null) {
    const stopped = new Promise((resolve) => relay.once("exit", resolve));
    // `wrangler dev` starts other processes, that Windows does not stop with it.
    if (process.platform === "win32") run("taskkill", ["/pid", String(relay.pid), "/t", "/f"], { stdio: "ignore" });
    else relay.kill("SIGTERM");
    await stopped;
  }
  rmSync(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
process.exitCode = status;
