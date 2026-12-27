// Keep npm, Tauri hooks and Builder on the same commands and one run record.
import { spawnSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(import.meta.url);
const root = resolve(dirname(script), "../..");
const cwd = resolve(root, "frontend/windows");
const [name, ...args] = process.argv.slice(2);
const check = ["typescript/bin/tsc", "--noEmit"];
const vite = "vite/bin/vite.js";
const app = ["@tauri-apps/cli/tauri.js", "dev"];
const commands = {
  app: [app],
  example: [[...app, "--", "--", "--example"]],
  check: [check],
  "vite:dev": [[vite]],
  "vite:build": [check, [vite, "build"]],
};

function run(program, params) {
  const result = spawnSync(program, params, { cwd, stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 130);
}

if (!Object.hasOwn(commands, name)) process.exit(2);
// Vite can still build for "vite build --version". Never pass a preview into a recipe.
if (args.some(arg => ["--plan", "--list", "--preview", "--dry-run", "--no-run"].includes(arg))) {
  console.log(commands[name].map(cmd => cmd.join(" ")).join(" && "));
  process.exit(0);
}
const [tool, ...defaults] = commands[name].at(-1);
const executable = resolve(cwd, "node_modules", tool);
const version = args.some(arg => ["-v", "-V", "--version"].includes(arg));
if (version || args.some(arg => ["-h", "--help"].includes(arg))) {
  const subcommand = defaults[0] === "dev" || defaults[0] === "build" ? [defaults[0]] : [];
  run(process.execPath, [executable, ...(version ? ["--version"] : [...subcommand, "--help"])]);
} else if (name === "check" && args.some(arg => ["--showConfig", "--listFilesOnly"].includes(arg))) {
  run(process.execPath, [executable, ...defaults, ...args]);
} else if (!/^[a-zA-Z0-9_-]{1,96}$/.test(process.env.RUN_HISTORY_PARENT_ID ?? "")) {
  const win = process.platform === "win32";
  run(win ? "py" : "python3", [
    ...(win ? ["-3"] : []), "-B", resolve(root, "tools/run_history.py"),
    "--root", root, "--project", "comsolrunner", "--kind", name === "check" ? "test" : "build",
    "--module", name.replace(":", "-"), "--", process.execPath, script, name, ...args,
  ]);
} else {
  for (const [program, ...params] of commands[name].slice(0, -1)) {
    run(process.execPath, [resolve(cwd, "node_modules", program), ...params]);
  }
  run(process.execPath, [executable, ...defaults, ...args]);
}
