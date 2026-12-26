import { spawn } from "node:child_process";

const usage = [
  "node scripts/web.mjs build [all|workbench|fast]",
  "node scripts/web.mjs serve [port]",
].join("\n");

const args = process.argv.slice(2);
const [command, argument] = args;
if (!command || command === "--help") {
  console.log(usage);
} else if (args.length > 2 || !["build", "serve"].includes(command) ||
           (command === "build" && !["all", "workbench", "fast"].includes(argument ?? "all"))) {
  console.error(usage);
  process.exitCode = 1;
} else {
  const posix = process.platform !== "win32";
  const child = spawn("blood", ["run", "latech.scripts.web.main", "--", ...args], {
    cwd: new URL("../", import.meta.url),
    stdio: "inherit",
    detached: posix,
  });
  // Stop the runner and the preview it starts if only the wrapper receives a signal.
  if (posix && child.pid) {
    for (const signal of ["SIGINT", "SIGTERM"]) {
      process.on(signal, () => {
        try {
          process.kill(-child.pid, signal);
        } catch (error) {
          if (error.code !== "ESRCH") throw error;
        }
      });
    }
  }
  child.on("error", error => {
    console.error(`Could not start Blood. ${error.message}`);
    process.exitCode = 1;
  });
  child.on("exit", (code, signal) => {
    process.exitCode = code ?? (signal === "SIGINT" || signal === "SIGTERM" ? 0 : 1);
  });
}
