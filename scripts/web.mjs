import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { readFile, realpath } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = await realpath(fileURLToPath(new URL("../", import.meta.url)));
const host = "127.0.0.1";
const windows = process.platform === "win32";
const usage = [
  "node scripts/web.mjs build [all|workbench|fast]",
  "node scripts/web.mjs serve [port]",
].join("\n");

const assets = new Map([
  ["/workbench/", ["packages/latech-workbench/index.html"]],
  ["/workbench/styles.css", ["packages/latech-workbench/styles.css"]],
  ["/workbench/app.js", ["packages/latech-workbench/app.js"]],
  ["/workbench/ui/project.js", ["packages/latech-workbench/ui/project.js"]],
  ["/workbench/ui/editor.js", ["packages/latech-workbench/ui/editor.js"]],
  ["/workbench/ui/icons.js", ["packages/latech-workbench/ui/icons.js"]],
  ["/workbench/ui/panels.js", ["packages/latech-workbench/ui/panels.js"]],
  ["/workbench/ui/source-bundle.js", ["packages/latech-workbench/ui/source-bundle.js"]],
  ["/workbench/engine/worker.js", ["packages/latech-workbench/engine/worker.js"]],
  ["/workbench/engine/client.js", ["packages/latech-workbench/engine/client.js"]],
  ["/workbench/engine/source-request.js", ["packages/latech-workbench/engine/source-request.js"]],
  ["/latech-math/dist/index.js", ["packages/latech-math/dist/index.js", "workbench"]],
  ["/latech-math/latech_wasm.wasm", ["packages/latech-math/latech_wasm.wasm", "workbench"]],
  ["/latech-math/latech_math.wasm", ["packages/latech-math/latech_math.wasm", "workbench"]],
  ["/latech-math/latech_analysis.wasm", ["packages/latech-math/latech_analysis.wasm", "workbench"]],
  ["/fast/", ["packages/latech-fast-math/demo/index.html"]],
  ["/fast/playground.css", ["packages/latech-fast-math/demo/playground.css"]],
  ["/fast/playground.js", ["packages/latech-fast-math/demo/playground.js"]],
  ["/dist/index.js", ["packages/latech-fast-math/dist/index.js", "fast"]],
]);

const redirects = new Map([
  ["/", "/workbench/"],
  ["/workbench", "/workbench/"],
  ["/fast", "/fast/"],
]);
const types = {
  ".css": "text/css; charset=utf-8",
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".wasm": "application/wasm",
};

function run(command, args, cwd, failure) {
  const result = spawnSync(command, args, {
    cwd,
    env: { ...process.env, CARGO_NET_OFFLINE: "true", RUSTUP_AUTO_INSTALL: "0" },
    stdio: "inherit",
  });
  if (result.error) throw new Error(`${failure} ${result.error.message}`);
  if (result.status !== 0) throw new Error(failure);
}

function buildWorkbench() {
  const shell = windows ? "powershell.exe" : "pwsh";
  const script = resolve(repoRoot, "scripts/build-wasm.ps1");
  run(shell, ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-SkipTypescript"],
    repoRoot, "Workbench WASM build failed. Check PowerShell, the Rust toolchain, and the installed WASM target.");
  buildTypeScript("latech-math");
}

function buildTypeScript(packageName) {
  const directory = resolve(repoRoot, "packages", packageName);
  const compiler = resolve(directory, "node_modules/typescript/bin/tsc");
  const args = ["-p", "tsconfig.json"];
  const failure = `TypeScript build failed for ${packageName}. Check the package's compiler or tsc on PATH.`;
  if (existsSync(compiler)) {
    run(process.execPath, [compiler, ...args], directory, failure);
  } else if (windows) {
    run("cmd.exe", ["/d", "/c", "tsc", ...args], directory, failure);
  } else {
    run("tsc", args, directory, failure);
  }
}

function plain(response, status, message) {
  response.writeHead(status, { "Content-Type": "text/plain; charset=utf-8" });
  response.end(`${message}\n`);
}

async function serveAsset(request, response) {
  response.setHeader("Cache-Control", "no-store");
  response.setHeader("X-Content-Type-Options", "nosniff");
  if (request.method !== "GET" && request.method !== "HEAD") {
    response.setHeader("Allow", "GET, HEAD");
    return plain(response, 405, "Use GET or HEAD.");
  }

  // The URL selects a fixed file. Request text never forms part of a filesystem path.
  const [pathname] = request.url.split("?", 1);
  const redirect = redirects.get(pathname);
  if (redirect) {
    response.writeHead(308, { Location: redirect }).end();
    return;
  }
  const asset = assets.get(pathname);
  if (!asset) return plain(response, 404, "Preview asset not found.");

  const [name, build] = asset;
  const filename = resolve(repoRoot, name);
  try {
    const canonical = await realpath(filename);
    if (relative(filename, canonical)) return plain(response, 403, "Preview asset is outside its allowed path.");
    const bytes = await readFile(canonical);
    response.writeHead(200, {
      "Content-Type": types[extname(name)],
      "Content-Length": bytes.length,
    });
    response.end(request.method === "HEAD" ? undefined : bytes);
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "ENOTDIR") {
      const message = build ? `Run node scripts/web.mjs build ${build}.` : "Check the local checkout.";
      return plain(response, 404, `Preview asset is missing. ${message}`);
    }
    console.error(`Could not read ${name}. ${error.message}`);
    plain(response, 500, "Could not read the preview asset.");
  }
}

function serve(port) {
  const server = createServer(serveAsset);
  server.on("error", (error) => {
    console.error(`Could not start the preview on ${host}:${port}. ${error.message}`);
    process.exitCode = 1;
  });
  server.listen(port, host, () => {
    const base = `http://${host}:${server.address().port}`;
    console.log(`Workbench  ${base}/workbench/\nFast Math  ${base}/fast/\nPID ${process.pid}`);
  });
  for (const signal of ["SIGINT", "SIGTERM"]) {
    process.on(signal, () => server.close());
  }
}

const [command, argument, ...extra] = process.argv.slice(2);
try {
  if (!command || command === "--help") {
    console.log(usage);
  } else if (command === "build" && extra.length === 0) {
    const target = argument ?? "all";
    if (!["all", "workbench", "fast"].includes(target)) throw new Error(usage);
    if (target !== "fast") buildWorkbench();
    if (target !== "workbench") buildTypeScript("latech-fast-math");
  } else if (command === "serve" && extra.length === 0) {
    const port = argument ?? "4173";
    if (!/^\d{1,5}$/.test(port) || Number(port) > 65535) {
      throw new Error("Specify a port from 1 to 65535, or 0 to choose an available port.");
    }
    serve(Number(port));
  } else {
    throw new Error(usage);
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
