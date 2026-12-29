// Compares the installed speech programs on narration whose words and times are known:
// node compare-speech.mjs [--language en] [--with tinyasr,whisper,kirinki] [ElevenLabs file with timestamps ...]
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

const root = import.meta.dirname, program = join(root, "target/release/agentframes");
const args = process.argv.slice(2);
const option = (name, usual) => { const i = args.indexOf(name); return i < 0 ? usual : args.splice(i, 2)[1]; };
const language = option("--language", "en"), wanted = option("--with", "")?.split(",").filter(Boolean);
const usual = join(root, "../grank-videos/global-dashboard-linkedin/vo");
const files = args.length ? args : readdirSync(usual).filter((name) => name.endsWith(".json")).map((name) => join(usual, name));

const key = (word) => word.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
/** The words of an ElevenLabs file with the second at which each starts. Tags such as [excited] are not spoken. */
function known({ alignment: a }) {
  const words = [];
  let word = "", start = 0, tag = 0;
  a.characters.forEach((c, i) => {
    if (c === "[") tag += 1;
    if (!tag && c.trim()) { if (!word) start = a.character_start_times_seconds[i]; word += c; }
    if (c === "]") tag -= 1;
    if ((!c.trim() || i === a.characters.length - 1) && word) { if (key(word)) words.push([start, word]); word = ""; }
  });
  return words;
}
/** Fewest changes that turn one list into the other, and the pairs that stayed equal. */
function compared(a, b) {
  const cost = Array.from({ length: a.length + 1 }, () => new Array(b.length + 1).fill(0));
  for (let i = a.length; i >= 0; i--) for (let j = b.length; j >= 0; j--) {
    if (i === a.length || j === b.length) cost[i][j] = a.length - i + b.length - j;
    else cost[i][j] = Math.min(cost[i + 1][j + 1] + (a[i] !== b[j]), cost[i + 1][j] + 1, cost[i][j + 1] + 1);
  }
  const same = [];
  for (let i = 0, j = 0; i < a.length && j < b.length;) {
    if (cost[i][j] === cost[i + 1][j + 1] + (a[i] !== b[j])) { if (a[i] === b[j]) same.push([i, j]); i++; j++; }
    else if (cost[i][j] === cost[i + 1][j] + 1) i++;
    else j++;
  }
  return { errors: cost[0][0], same };
}

const { programs } = JSON.parse(execFileSync(program, ["speech", "--json"]));
const chosen = programs.filter((p) => !wanted.length || wanted.includes(p.id));
for (const p of chosen.filter((p) => !p.installed)) console.log(`${p.name} is left out, ${p.missing}`);
const dir = mkdtempSync(join(tmpdir(), "speech-"));
try {
  execFileSync(program, ["new", join(dir, "film")]);
  const cases = files.map((file, i) => {
    const said = JSON.parse(readFileSync(file)), audio = `assets/${i}.mp3`;
    writeFileSync(join(dir, "film", audio), Buffer.from(said.audio_base64, "base64"));
    return { name: `${basename(dirname(dirname(file)))}/${basename(file, ".json")}`, audio, words: known(said) };
  });
  const rows = [];
  for (const p of chosen.filter((p) => p.installed)) {
    const sum = { errors: 0, words: 0, wrong: 0, letters: 0, took: 0, seconds: 0, memory: 0, off: [], model: "" };
    for (const { name, audio, words } of cases) {
      const run = spawnSync(program, ["transcribe", join(dir, "film"), audio, "--language", language, "--with", p.id, "--json"], { encoding: "utf8" });
      const told = JSON.parse(run.stdout || "{}");
      if (run.status !== 0) { console.log(`${p.name}, ${name}: ${told.message ?? run.stderr.trim()}`); sum.failed = true; continue; }
      const [own, heard] = [words.map((w) => key(w[1])), told.words.map((w) => key(w[2]))].map((list) => list.filter(Boolean));
      const starts = told.words.filter((w) => key(w[2])).map((w) => w[0]);
      const { errors, same } = compared(own, heard);
      sum.errors += errors; sum.words += own.length;
      sum.wrong += compared([...own.join(" ")], [...heard.join(" ")]).errors; sum.letters += own.join(" ").length;
      sum.took += told.took; sum.seconds += told.seconds; sum.memory = Math.max(sum.memory, told.memory ?? 0); sum.model = told.model;
      sum.off.push(...same.map(([i, j]) => Math.abs(words[i][0] - starts[j])));
      if (errors) console.log(`${p.name}, ${name}: ${errors} of ${own.length} wrong: ${told.text}`);
    }
    if (!sum.words) continue;
    const off = sum.off.sort((a, b) => a - b), at = (share) => `${Math.round((off[Math.floor((off.length - 1) * share)] ?? 0) * 1000)} ms`;
    const percent = (part, all) => `${((100 * part) / all).toFixed(1)}%`;
    rows.push({ program: p.name + (sum.failed ? " (some failed)" : ""), model: sum.model, "wrong words": percent(sum.errors, sum.words), "wrong letters": percent(sum.wrong, sum.letters),
      "word start off, median": at(0.5), "in 95%": at(0.95), "times real time": (sum.seconds / sum.took).toFixed(1), memory: `${sum.memory} MB` });
  }
  console.log(`\n${cases.length} recordings, ${cases.reduce((n, c) => n + c.words.length, 0)} words, language "${language}"`);
  if (rows.length) console.table(rows); else console.log("No program is installed; `agentframes speech` tells what belongs where.");
} finally {
  rmSync(dir, { recursive: true, force: true });
}
