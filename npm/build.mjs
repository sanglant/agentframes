// Builds the program for the npm package. `npm install -g` from the repository runs this too, so it needs Rust there.
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dirname, "..");
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const run = (program, ...args) => spawnSync(program, args, { cwd: root, stdio: "inherit" });
const built = run("cargo", "build", "--release", "--locked");
if (built.error) {
  console.error("AgentFrames is built from source here and needs Rust: https://rustup.rs");
  process.exit(1);
}
if (built.status !== 0) process.exit(1);
const program = join(root, "npm/agentframes");
if (process.platform === "win32") {
  copyFileSync(join(target, "release/agentframes.exe"), `${program}.exe`);
  // npm makes the command from the first line of the file that package.json names, which is the same one on every system.
  writeFileSync(program, `#!/usr/bin/env node
const { spawnSync } = require("node:child_process");
const { error, status } = spawnSync(require("node:path").join(__dirname, "agentframes.exe"), process.argv.slice(2), { stdio: "inherit" });
if (error) console.error(error.message);
process.exit(status ?? 1);
`);
} else {
  copyFileSync(join(target, "release/agentframes"), program);
  // Only makes the package smaller.
  run("strip", program);
  chmodSync(program, 0o755);
}
