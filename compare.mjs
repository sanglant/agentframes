// PSNR per scene of a film against a reference render: node compare.mjs <film.mp4> <reference.mp4>
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";

const [film, reference] = process.argv.slice(2);
const run = spawnSync("ffmpeg", ["-v", "error", "-i", film, "-i", reference, "-lavfi", "[0:v][1:v]psnr=stats_file=out/psnr.log", "-an", "-f", "null", "-"], { stdio: "inherit" });
if (run.status !== 0) process.exit(1);
const mse = readFileSync("out/psnr.log", "utf8").trim().split("\n").map((l) => +l.match(/mse_avg:(\S+)/)[1]);
const db = (m) => (m === 0 ? "inf" : (10 * Math.log10(65025 / m)).toFixed(1));
const mean = (a) => a.reduce((x, y) => x + y, 0) / a.length;
for (const s of JSON.parse(readFileSync("film.json", "utf8")).scenes) {
  const part = mse.slice(s.first, s.first + s.frames), worst = Math.max(...part);
  console.log(`${s.id.padEnd(10)} mean ${db(mean(part))} dB, worst ${db(worst)} dB at ${((s.first + part.indexOf(worst)) / 30).toFixed(2)} s`);
}
console.log(`film       mean ${db(mean(mse))} dB over ${mse.length} frames`);
