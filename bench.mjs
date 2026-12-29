// Renders global-dashboard-linkedin with HyperFrames and AgentFrames in turn: node bench.mjs [rounds]
// Taking turns spreads the load of other programs over both engines.
import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";

const ROUNDS = +(process.argv[2] ?? 3);
const LINKEDIN = "../grank-videos/global-dashboard-linkedin", AF = "./target/release/agentframes";
mkdirSync("out", { recursive: true });

function timed(cmd, args, cwd = ".") {
  const start = process.hrtime.bigint();
  const run = spawnSync("/usr/bin/time", ["-f", "%U %S", cmd, ...args], { cwd, encoding: "utf8" });
  if (run.status !== 0) throw new Error(`${cmd} ${args.join(" ")}\n${run.stdout}${run.stderr}`);
  const cpu = run.stderr.trim().split("\n").at(-1).split(" ").reduce((a, b) => a + +b, 0);
  return { wall: Number(process.hrtime.bigint() - start) / 1e9, cpu };
}
const here = process.cwd();
const hf = (out, ...more) => timed("npx", ["--yes", "hyperframes@0.9.65", "render", "-o", `${here}/out/${out}`, ...more], LINKEDIN);
const af = (film, out, ...more) => timed(AF, ["render", film, "-o", `out/${out}`, ...more]);

// One caption changes, as when somebody corrects a typo.
const edited = JSON.parse(readFileSync("film.json", "utf8"));
const label = edited.scenes.find((s) => s.id === "filter").over[1].children[1].spans[0];
label.text = label.text.replace("Kingdom.", "Kingdom!");
writeFileSync("out/edited.json", JSON.stringify(edited).replaceAll('"../grank-videos', '"../../grank-videos').replaceAll('"fonts/', '"../fonts/'));
writeFileSync("out/original.json", readFileSync("film.json", "utf8").replaceAll('"../grank-videos', '"../../grank-videos').replaceAll('"fonts/', '"../fonts/'));

const cases = {
  "HyperFrames, x264": () => hf("hf-x264.mp4"),
  "AgentFrames, x264": () => af("film.json", "af-x264.mp4"),
  "HyperFrames, --gpu": () => hf("hf-gpu.mp4", "--gpu"),
  "AgentFrames, VAAPI": () => af("film.json", "af-vaapi.mp4", "--encoder", "vaapi"),
  "AgentFrames, x264, one caption edited": () => {
    rmSync("out/cache", { recursive: true, force: true });
    af("out/original.json", "warm.mp4", "--cache", "out/cache");
    return af("out/edited.json", "af-edited.mp4", "--cache", "out/cache");
  },
};
const results = Object.fromEntries(Object.keys(cases).map((k) => [k, []]));
for (let round = 1; round <= ROUNDS; round++) {
  for (const [name, run] of Object.entries(cases)) {
    const load = loadavg()[0].toFixed(0), r = run();
    results[name].push(r);
    console.log(`round ${round}  ${name.padEnd(38)} ${r.wall.toFixed(1)} s, CPU ${r.cpu.toFixed(0)} s (load before: ${load})`);
  }
}
const median = (a) => a.toSorted((x, y) => x - y)[Math.floor(a.length / 2)];
console.log("\nmedian");
for (const [name, runs] of Object.entries(results)) {
  console.log(`${name.padEnd(38)} ${median(runs.map((r) => r.wall)).toFixed(1)} s, CPU ${median(runs.map((r) => r.cpu)).toFixed(0)} s`);
}
for (const f of ["hf-x264", "af-x264", "hf-gpu", "af-vaapi"]) console.log(`${f}.mp4 ${(statSync(`out/${f}.mp4`).size / 1e6).toFixed(1)} MB`);
