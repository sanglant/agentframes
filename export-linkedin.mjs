// Writes film.json: global-dashboard-linkedin as AgentFrames scenes. Geometry and motion mirror its compositions/*.html.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const P = "../grank-videos/global-dashboard-linkedin/assets/";
const out = process.argv[2] ?? join(here, "film.json");
const { scenes, captions, voices, duration } = JSON.parse(readFileSync(join(here, P, "timeline.json"), "utf8"));
const FPS = 30;
const INK = "#050a27", ORANGE = "#f89632", SOFT = "#444444";
const fonts = { medium: "fonts/GalanoGrotesqueMedium.ttf", semibold: "fonts/GalanoGrotesqueSemiBold.ttf", extrabold: "fonts/GalanoGrotesqueExtraBold.ttf" };

writeFileSync(join(here, "fonts/fonts.json"), JSON.stringify({ fonts: Object.fromEntries(Object.entries(fonts).map(([k, v]) => [k, v.slice(6)])) }));
const measure = (items) =>
  JSON.parse(execFileSync(join(here, "target/release/agentframes"), ["measure", join(here, "fonts/fonts.json"), JSON.stringify(items)], { encoding: "utf8" }));

const alpha = (hex, a) => hex + Math.round(a * 255).toString(16).padStart(2, "0");
const tw = (prop, from, to, at, dur, ease = "power1Out") => ({ prop, from, to, at, dur, ease });
const group = (children, rest = {}) => ({ kind: "group", children, ...rest });
const rect = (x, y, w, h, fill, rest = {}) => ({ kind: "rect", x, y, w, h, fill, ...rest });
const text = (font, size, x, y, w, h, spans, rest = {}) => ({ kind: "text", font, size, x, y, w, h, spans, ...rest });

const STOPS = [0, 0.2, 0.4, 0.6, 0.8, 1];
const cloud = (cx, cy, rx, ry, hex, alphas) => ({ cx, cy, rx, ry, stops: alphas.map((a, i) => [STOPS[i], alpha(hex, a)]) });
const ground = {
  kind: "radials", x: 0, y: 0, w: 1920, h: 1080, fill: "#f8f9fa",
  layers: [cloud(520, 820, 900, 620, "#f89632", [0.12, 0.106, 0.072, 0.036, 0.012, 0]), cloud(420, 360, 1000, 720, "#6968fb", [0.17, 0.15, 0.1, 0.05, 0.017, 0])],
};
const LOGO_W = (132 / 25) * 36;
const logo = { kind: "svg", src: P + "accuranker-logo.svg", x: 160, y: 34, w: LOGO_W, h: 36 };
const appWindow = (slot, rest = {}) =>
  group([
    rect(154, 92, 1612, 942, INK, { radius: 18, shadow: { dy: 30, blur: 80, color: alpha(INK, 0.24) } }),
    ...[0, 1, 2].map((i) => rect(172 + i * 22, 104, 13, 13, "#a8a8b5", { radius: 4 })),
    slot,
  ], rest);
const recordingStill = (file) => ({ kind: "image", src: `${P}brand/${file}`, x: 160, y: 128, w: 1600, h: 900 });

const chapters = scenes.filter((s) => s.id !== "intro" && s.id !== "outro");
const titled = (id) => id.replace(/(^|-)(.)/g, (_, dash, c) => (dash && " ") + c.toUpperCase());
const sentence = (id) => { const l = id.replace(/-/g, " "); return l[0].toUpperCase() + l.slice(1); };
const LI_X = 160 + LOGO_W + 56;
const LI_W = (1760 - LI_X - 16 * (chapters.length - 1)) / chapters.length;
function chapterItem(i, label, bar, rest) {
  const x = LI_X + i * (LI_W + 16);
  const track = [rect(x, 67, LI_W, 6, alpha(INK, 0.14))];
  if (bar) track.push(rect(x, 67, LI_W, 6, ORANGE, { origin: [x, 70], ...bar }));
  return group([text("medium", 28, x, 31, LI_W, 28, [{ text: label, color: INK }]), group(track, { x, y: 67, w: LI_W, h: 6, clip: 3 })], rest);
}

const pillWidths = measure(captions.map((c) => ({ font: "semibold", size: 46, text: c.text })));
function captionsOf(scene) {
  return captions.flatMap((c, i) => {
    if (c.start < scene.start || c.start >= scene.end) return [];
    const w = pillWidths[i], x = 960 - (w + 80) / 2, at = c.start - scene.start, end = c.end - scene.start;
    const left = Math.round(x);
    return group([
      rect(left, 943, Math.round(x + w + 80) - left, 93, INK, { radius: 18, shadow: { dy: 12, blur: 32, color: alpha(INK, 0.28) } }),
      text("semibold", 46, x + 40, 959, w, 57, [{ text: c.text, color: "#ffffff" }]),
    ], {
      base: { opacity: 0 },
      tweens: [tw("opacity", 0, 1, at, 0.18, "power2Out"), tw("y", 14, 0, at, 0.18, "power2Out"), tw("opacity", 1, 0, end - 0.12, 0.12, "power2In")],
    });
  });
}

const ELBOW = "M0 0L0 64A28 28 0 0 0 28 92L104 92L104 80L28 80A16 16 0 0 1 12 64L12 0Z";
const elbow = (x, y, at, dur, more = []) => ({
  kind: "path", d: ELBOW, fill: ORANGE, x, y, w: 104, h: 92, base: { clipRight: 104, clipBottom: 92 },
  tweens: [tw("clipRight", 104, 0, at, dur, "power2InOut"), tw("clipBottom", 92, 0, at, dur, "power2InOut"), ...more],
});

function intro(scene) {
  const length = scene.end - scene.start;
  const [, middle, last] = captions.filter((c) => c.start >= scene.start && c.end <= scene.end).map((c) => c.start - scene.start);
  const leave = (i) => {
    const at = middle + 0.45 + i * 0.03;
    return [tw("y", 0, -40, at, 0.18, "power3In"), tw("opacity", 1, 0, at, 0.18, "power3In"), tw("blur", 0, 8, at, 0.18, "power3In")];
  };
  const big = (label, x, y, tweens) => text("extrabold", 152, x, y, 1400, 152, [{ text: label, color: INK }], { ls: -3.04, base: { opacity: 0 }, tweens });
  const card = [
    big("Global Dashboard", 152, 290, [tw("opacity", 0, 1, 0.05, 0.45, "power3Out"), tw("y", 48, 0, 0.05, 0.45, "power3Out"), ...leave(0)]),
    elbow(176, 458, 0.25, 0.35, leave(1)),
    big("Group By", 312, 462, [tw("opacity", 0, 1, 0.4, 0.45, "power3Out"), tw("x", -48, 0, 0.4, 0.45, "power3Out"), ...leave(2)]),
    text("medium", 44, 160, 682, 1000, 55, [{ text: "All your domains. Grouped your way.", color: SOFT }], {
      base: { opacity: 0 }, tweens: [tw("opacity", 0, 1, 0.55, 0.4, "power2Out"), tw("y", 20, 0, 0.55, 0.4, "power2Out"), ...leave(3)],
    }),
  ];

  const ROW = 112.11;
  const shot = (x, y) => ({ kind: "image", src: P + "cover/grouped-by-domain.png", x, y, w: 3344.42, h: 1964.85 });
  const crop = (x, y, w, h, ix, iy, rest = {}) => group([shot(x + ix, y + iy)], { x, y, w, h, clip: 0, ...rest });
  const T = 330;
  const rollOut = (y, at) => [tw("y", y, y - 56, at, 0.2, "power3In"), tw("opacity", 1, 0, at, 0.2, "power3In"), tw("blur", 0, 6, at, 0.2, "power3In")];
  const rollIn = (y, at) => [tw("y", y + 70, y, at + 0.06, 0.34, "expoOut"), tw("opacity", 0, 1, at + 0.06, 0.34, "expoOut"), tw("blur", 8, 0, at + 0.06, 0.34, "expoOut")];
  const unfold = (y, at, dur) => [tw("opacity", 1, 1, at, dur, "none"), tw("blur", 0, 0, at, dur, "none"), tw("y", y, 0, at, dur, "expoOut")];
  const table = group([
    crop(160, T + 302.13, 1600, 114.01, -482.66, -733.49, { base: { y: -2 * ROW }, tweens: [...rollOut(-2 * ROW, middle + 1.6), ...unfold(-2 * ROW, last + 0.06, 0.55)] }),
    crop(160, T + 190.02, 1600, ROW, -482.66, -621.38, { base: { opacity: 0 }, tweens: [...rollIn(-ROW, middle + 1.6), ...rollOut(-ROW, middle + 2.39), ...unfold(-ROW, last + 0.04, 0.5)] }),
    crop(160, T + 77.91, 1600, ROW, -482.66, -509.26, { base: { opacity: 0 }, tweens: rollIn(0, middle + 2.39) }),
    crop(160, T, 1600, 77.91, -482.66, -431.35),
  ], { x: 160, y: T, w: 1600, h: 416.15, clip: 16, base: { clipBottom: 2 * ROW + 1.9 }, tweens: [tw("clipBottom", 2 * ROW + 1.9, 0, last + 0.04, 0.55, "expoOut")] });
  const lift = group([table], {
    drop: { dy: 22, blur: 88, color: alpha(INK, 0.16) }, base: { opacity: 0 },
    tweens: [tw("opacity", 0, 1, middle + 0.69, 0.55, "expoOut"), tw("y", 90, 0, middle + 0.69, 0.55, "expoOut")],
  });
  const control = group([
    rect(160, 192, 624, 114, "#ffffff", { radius: 14, shadow: { dy: 18, blur: 40, color: alpha(INK, 0.14) } }),
    crop(184, 192, 576, 114, -746.79, -172.92),
  ], { origin: [472, 249], base: { opacity: 0 }, tweens: [tw("opacity", 0, 1, last - 0.1, 0.4, "expoOut"), tw("y", 24, 0, last - 0.1, 0.4, "expoOut"), tw("scale", 0.94, 1, last - 0.1, 0.4, "expoOut")] });
  const [newW] = measure([{ font: "extrabold", size: 34, ls: 2.72, text: "NEW" }]);
  const sticker = group([
    rect(724, 160, 132, 60, "#d56c00", { radius: 14, shadow: { dy: 10, blur: 24, color: alpha(INK, 0.22) } }),
    text("extrabold", 34, 790 - newW / 2, 173, newW, 34, [{ text: "NEW", color: "#ffffff" }], { ls: 2.72 }),
  ], { origin: [790, 190], base: { opacity: 0 }, tweens: [tw("opacity", 0, 1, last + 0.2, 0.32, "back2Out"), tw("scale", 1.9, 1, last + 0.2, 0.32, "back2Out"), tw("rotation", -16, -7, last + 0.2, 0.32, "back2Out")] });

  const handoff = length - 0.8;
  const items = chapters.map((c, i) => chapterItem(i, sentence(c.id), null, { base: { opacity: 0.5 } }));
  return [
    ground, logo,
    group(items, { base: { opacity: 0 }, tweens: [tw("opacity", 0, 1, handoff + 0.25, 0.35)] }),
    ...card,
    group([control, lift, sticker], { origin: [960, 475.2], tweens: [tw("scale", 1, 0.94, handoff, 0.22, "power2In"), tw("opacity", 1, 0, handoff, 0.22, "power2In")] }),
    appWindow(recordingStill("recording-first.jpg"), { base: { opacity: 0 }, tweens: [tw("opacity", 1, 1, handoff, 0.6, "none"), tw("y", 1000, 0, handoff, 0.6, "expoOut")] }),
  ];
}

function stage(scene) {
  const now = chapters.indexOf(scene), length = scene.end - scene.start;
  const items = chapters.map((c, i) => {
    if (i < now) return chapterItem(i, titled(c.id), {}, { base: { opacity: 0.75 } });
    if (i > now) return chapterItem(i, titled(c.id), null, { base: { opacity: 0.5 } });
    return chapterItem(i, titled(c.id), { base: { scaleX: 0 }, tweens: [tw("scaleX", 0, 1, 0, length, "none")] }, {
      tweens: [tw("opacity", 0.5, 1, 0, 0.2), tw("opacity", 1, 0.75, length - 0.2, 0.2)],
    });
  });
  return [ground, logo, appWindow(rect(160, 128, 1600, 900, "#10163a")), ...items];
}

function outro(scene) {
  const words = ["Filter", "Group", "Save"];
  const at = words.map((w) => captions.find((c) => c.start >= scene.start && c.text === `${w}.`).start - scene.start);
  const widths = measure([...words.map((w) => ({ font: "extrabold", size: 156, ls: -3.12, text: `${w}.` })), { font: "medium", size: 36, text: "accuranker.com" }]);
  const signLogo = (132 / 25) * 52;
  const width = Math.max(...words.map((_, i) => i * 160 + widths[i]), 8 + signLogo + 28 + 31 + widths[3]);
  const L = (1920 - width) / 2, leave = Math.max(0, at[0] - 0.5);
  const lockup = words.flatMap((w, i) => {
    const move = i ? tw("x", -48, 0, at[i], 0.4, "power3Out") : tw("y", 48, 0, at[i], 0.4, "power3Out");
    const word = text("extrabold", 156, L + i * 160, 130 + i * 180, widths[i], 156, [{ text: w, color: INK }, { text: ".", color: ORANGE }], {
      ls: -3.12, base: { opacity: 0 }, tweens: [tw("opacity", 0, 1, at[i], 0.4, "power3Out"), move],
    });
    return i ? [elbow(L + 24 + (i - 1) * 160, 306 + (i - 1) * 180, at[i] - 0.2, 0.25), word] : [word];
  });
  const sx = L + 8, sign = group([
    { kind: "svg", src: P + "accuranker-logo.svg", x: sx, y: 770, w: signLogo, h: 52 },
    rect(sx + signLogo + 28, 770, 3, 52, alpha(INK, 0.2)),
    text("medium", 36, sx + signLogo + 59, 770, widths[3], 52, [{ text: "accuranker.com", color: SOFT }]),
  ], { base: { opacity: 0 }, tweens: [tw("opacity", 0, 1, at[2] + 0.7, 0.4, "power2Out"), tw("y", 20, 0, at[2] + 0.7, 0.4, "power2Out")] });
  const items = chapters.map((c, i) => chapterItem(i, titled(c.id), {}, { base: { opacity: 0.75 } }));
  return [
    ground,
    group([logo, ...items], { tweens: [tw("opacity", 1, 0, leave, 0.3)] }),
    appWindow(recordingStill("recording-last.jpg"), { tweens: [tw("opacity", 1, 0, leave, 0.3, "power2In"), tw("y", 0, 36, leave, 0.3, "power2In")] }),
    ...lockup, sign,
  ];
}

const firstFrame = (seconds) => Math.ceil(seconds * FPS - 1e-6);
const recordingStart = firstFrame(chapters[0].start);
const film = {
  width: 1920, height: 1080, fps: FPS, fonts,
  scenes: scenes.map((s) => {
    const first = firstFrame(s.start), frames = firstFrame(s.end === scenes.at(-1).end ? duration : s.end) - first;
    const chapter = chapters.includes(s);
    return {
      id: s.id, first, frames, phase: +(first / FPS - s.start).toFixed(6),
      under: s.id === "intro" ? intro(s) : s.id === "outro" ? outro(s) : stage(s),
      ...(chapter && { video: { src: P + "screen.mp4", first: first - recordingStart, x: 160, y: 128, w: 1600, h: 900 } }),
      over: captionsOf(s),
    };
  }),
  audio: scenes.map((s) => ({ src: `${P}vo/${s.id}.mp3`, at: s.voStart })),
};
writeFileSync(out, JSON.stringify(film, null, 1));
console.log(`${out}: ${film.scenes.length} scenes, ${film.scenes.at(-1).first + film.scenes.at(-1).frames} frames`);
