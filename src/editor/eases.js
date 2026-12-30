"use strict";

// ---------- Eases: the program has the list and every curve, so that a new one shows up here by itself

Object.assign(S, { kit: null, easeText: "", easeSeen: null, easeTrial: null });
async function readKit() {
  try { S.kit = await api("/api/effects"); } catch { setTimeout(readKit, 2000); return; }
  for (const { name } of easeSpecs()) easePoints(name);
  render();
}
const easeSpecs = () => list(S.kit?.eases).flatMap(({ family, eases }) => eases.map(ease => ({ family, ...ease })));
function easeParts(name) {
  const [, base, numbers] = /^(\w+)(?:\((.*)\))?$/.exec(name) ?? [null, name], [, stem, way] = /^(.+?)(InOut|In|Out)$/.exec(base) ?? [null, base, ""];
  return { base, stem, way, numbers: numbers ? numbers.split(",").map(Number) : [] };
}
const easeSpec = name => { const { base } = easeParts(name); return easeSpecs().find(spec => easeParts(spec.name).base === base); };

const easeKnown = new Map(), easeLatest = new Map();
let easeTimer = 0;
function easePoints(name) {
  if (easeKnown.has(name)) return easeKnown.get(name);
  easeKnown.set(name, null);
  api(`/api/ease?name=${encodeURIComponent(name)}`).then(({ curve }) => { easeKnown.set(name, curve); easeLatest.set(easeParts(name).base, curve); clearTimeout(easeTimer); easeTimer = setTimeout(render, 16); }, e => { if (e.isOffline) easeKnown.delete(name); });
  return null;
}
/** An own curve as in CSS, by its two handles. It is worked out here, because it changes with every pixel of a drag. */
function bezier([a, b, c, d]) {
  const at = (u, first, second) => 3 * (1 - u) * (1 - u) * u * first + 3 * (1 - u) * u * u * second + u ** 3;
  return p => { let low = 0, high = 1; for (let i = 0; i < 24; i++) { const middle = (low + high) / 2; if (at(middle, a, c) < p) low = middle; else high = middle; } return p <= 0 ? 0 : p >= 1 ? 1 : at((low + high) / 2, b, d); };
}
const handlesOf = name => /^bezier\((.+)\)$/.exec(name)?.[1].split(",").map(Number) ?? null;
function curve(name) {
  const own = handlesOf(name);
  if (own) return bezier(own);
  const points = easePoints(name) ?? easeLatest.get(easeParts(name).base);
  if (!points) return p => p;
  // Rounded between the points, so that the speed is a smooth line too, and never beyond them, so that a step stays a step.
  const last = points.length - 1, step = i => points[i + 1] - points[i], slope = i => { if (i <= 0 || i >= last) return step(clamp(i, 0, last - 1)); const a = step(i - 1), b = step(i); return a * b > 0 ? 2 * a * b / (a + b) : 0; };
  return p => { const n = clamp(p, 0, 1) * last, i = Math.min(Math.floor(n), last - 1), u = n - i, v = 1 - u; return points[i] * v * v * (1 + 2 * u) + slope(i) * u * v * v + points[i + 1] * u * u * (3 - 2 * u) - slope(i + 1) * u * u * v; };
}
/** The handles that come closest to a curve, to show it with handles and to start an own one from it. */
const CLOSEST = {
  none: [0.33, 0.33, 0.67, 0.67], sineIn: [0.12, 0, 0.39, 0], sineOut: [0.61, 1, 0.88, 1], sineInOut: [0.37, 0, 0.63, 1], power1In: [0.11, 0, 0.5, 0], power1Out: [0.5, 1, 0.89, 1], power1InOut: [0.45, 0, 0.55, 1],
  power2In: [0.32, 0, 0.67, 0], power2Out: [0.33, 1, 0.68, 1], power2InOut: [0.65, 0, 0.35, 1], power3In: [0.5, 0, 0.75, 0], power3Out: [0.25, 1, 0.5, 1], power3InOut: [0.76, 0, 0.24, 1], power4In: [0.64, 0, 0.78, 0], power4Out: [0.22, 1, 0.36, 1], power4InOut: [0.83, 0, 0.17, 1],
  expoIn: [0.7, 0, 0.84, 0], expoOut: [0.16, 1, 0.3, 1], expoInOut: [0.87, 0, 0.13, 1], circIn: [0.55, 0, 1, 0.45], circOut: [0, 0.55, 0.45, 1], circInOut: [0.85, 0, 0.15, 1], back2Out: [0.34, 1.66, 0.64, 1],
};
function easeHandles(name) {
  const { base, numbers } = easeParts(name), far = Math.round(0.56 * (numbers[0] ?? 1.7) / 1.7 * 100) / 100;
  return handlesOf(name) ?? CLOSEST[base] ?? { backIn: [0.36, 0, 0.66, -far], backOut: [0.34, 1 + far, 0.64, 1], backInOut: [0.68, -far, 0.32, 1 + far] }[base] ?? null;
}
const nearHandles = name => easeHandles(name) ?? [0.34, 1.56, 0.64, 1];

const easePaths = new Map();
function curvePath(name, w, height, from = 0, to = 1, steps = 60) {
  const key = `${name}|${w}|${height}|${from}|${to}|${steps}`, known = easePaths.get(key);
  if (known) return known;
  const f = curve(name), d = Array.from({ length: steps + 1 }, (_, i) => `${i ? "L" : "M"}${(i / steps * w).toFixed(1)} ${(height - (f(i / steps) * (to - from) + from) * height).toFixed(1)}`).join("");
  if (easePaths.size > 800) easePaths.clear();
  if (handlesOf(name) || easeKnown.get(name)) easePaths.set(key, d);
  return d;
}

// ---------- Their names

const EASE_WORDS = { sine: ["gently", "Gently"], power1: ["softly", "Softly"], power2: ["clearly", "Clearly"], power3: ["strongly", "Strongly"], power4: ["very strongly", "Very strongly"], expo: ["sharply", "Sharply"], circ: ["suddenly", "Suddenly"] };
const EASE_MOVES = { back: ["Overshoots", { Out: "Overshoots", In: "Winds up", InOut: "Winds up and overshoots" }], bounce: ["Bounces", { Out: "Bounces at the end", In: "Bounces at the start", InOut: "Bounces at both ends" }], elastic: ["Swings", { Out: "Swings at the end", In: "Swings at the start", InOut: "Swings at both ends" }] };
const EASE_WAYS = [["Out", "Slows down"], ["In", "Speeds up"], ["InOut", "Both"]];
const EASE_ALONE = { none: "Even", spring: "Spring", steps: "Steps", bezier: "Own curve", back2Out: "Overshoots by 2" };
function easeName(name) {
  const { base, stem, way } = easeParts(name);
  return EASE_ALONE[base] ?? EASE_MOVES[stem]?.[1][way] ?? (EASE_WORDS[stem] && way ? `${way === "InOut" ? "Speeds up, slows down" : way === "Out" ? "Slows down" : "Speeds up"} ${EASE_WORDS[stem][0]}` : nameOf(name));
}

// ---------- The picker

function seeEase(name, tryIt) {
  if (S.easeSeen === name) return;
  S.easeSeen = name;
  if (!S.busy) tryIt(name, true);
  render();
}
function giveTried(name, set, tryIt) {
  return Promise.resolve(set(name)).then(() => { S.curve = S.easeTrial = null; tryIt(null); render(); });
}

function viewEaseNow(current, set, tryIt = () => {}, seconds = 1) {
  const now = S.curve ? `bezier(${S.curve})` : S.easeTrial ?? current, seen = S.easeSeen ?? now, spec = easeSpec(seen), { base } = easeParts(seen), isOwn = !!handlesOf(now), f = curve(seen), all = Array.from({ length: 61 }, (_, i) => f(i / 60));
  const low = isOwn ? -0.5 : Math.min(0, ...all), high = isOwn ? 1.5 : Math.max(1, ...all), W = isOwn ? 264 : 112, H = isOwn ? 120 : 84, x = v => v * W, y = v => (high - v) / (high - low) * H, share = (n, of) => `${(n / of * 100).toFixed(2)}%`;
  const least = Math.min(0, ...all), most = Math.max(1, ...all), at = v => (v - least) / (most - least) * 100, time = clamp(seconds, 0.3, 2.5), style = `--time:${time.toFixed(2)}s;--ease:linear(${all.map(v => +v.toFixed(4))})`;
  return h("div", { key: "now", class: "easenow", "data-own": isOwn, style },
    h("div", { key: "graph", class: "easegraph", style: `aspect-ratio:${W + 16}/${H + 16}` },
      h("svg", { viewBox: `-8 -8 ${W + 16} ${H + 16}`, "aria-hidden": isOwn ? null : "true" }, h("path", { class: "axis", d: `M0 ${y(0).toFixed(1)}H${W}M0 ${y(1).toFixed(1)}H${W}M0 0V${H}M${W} 0V${H}` }), h("path", { class: "shape", d: all.map((v, i) => `${i ? "L" : "M"}${x(i / 60).toFixed(1)} ${y(v).toFixed(1)}`).join("") }), isOwn && !S.easeSeen && viewEaseGrips(handlesOf(now), { W, H, low, high, x, y }, set, tryIt)),
      h("div", { key: `dot-${base}`, class: "easeacross", style: `left:${share(8, W + 16)};width:${share(W, W + 16)};top:${share(8 + y(1), H + 16)};height:${share(y(0) - y(1), H + 16)}` }, h("div", { class: "easeup" }, h("i")))),
    h("div", { key: "about", class: "easeabout" }, h("b", null, easeName(seen)), h("code", { class: "mono", translate: "no" }, isOwn && !S.easeSeen ? handlesOf(now).join(", ") : seen), h("p", { class: "soft" }, isOwn && !S.easeSeen ? "Drag the two round handles. Across is time, up is the way." : spec?.about ?? "")),
    h("div", { key: "way", class: "easeway", title: "Equal steps of time: far apart where it is fast" }, Array.from({ length: 13 }, (_, i) => h("b", { key: i, style: `left:${at(f(i / 12)).toFixed(1)}%` })), h("div", { key: `run-${base}`, class: "easerun", style: `left:${at(0).toFixed(1)}%;width:${(at(1) - at(0)).toFixed(1)}%` }, h("i"))),
    viewEaseNumbers(now, set, tryIt));
}
function viewEaseGrips(now, { low, high, x, y }, set, tryIt) {
  const round = v => Math.round(v * 100) / 100;
  const drag = (e, n) => {
    e.preventDefault(); e.stopPropagation();
    const box = e.currentTarget.closest("svg").getBoundingClientRect(), k = box.width / 280;
    follow(e, { click: () => {}, cancel: () => { S.curve = null; tryIt(null, true); },
      move: ({ e }) => { const next = [...now]; next[n] = round(clamp((e.clientX - box.left - 8 * k) / (264 * k), 0, 1)); next[n + 1] = round(clamp(high - (e.clientY - box.top - 8 * k) / (120 * k) * (high - low), low, high)); if (e.shiftKey) next[n + 1] = Math.round(next[n + 1]); S.curve = next; tryIt(`bezier(${next})`); render(); },
      end: () => S.curve && giveTried(`bezier(${S.curve})`, set, tryIt) });
  };
  const nudge = (e, n) => { const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key]; if (!by || S.busy) return; e.preventDefault(); e.stopPropagation(); const next = [...now]; next[n] = round(clamp(next[n] + by[0] * 0.05, 0, 1)); next[n + 1] = round(clamp(next[n + 1] + by[1] * 0.05, low, high)); set(`bezier(${next})`); };
  return [[0, 0, 0], [2, 1, 1]].map(([n, ax, ay]) => [h("path", { key: `l${n}`, class: "arm", d: `M${x(ax)} ${y(ay)}L${x(now[n])} ${y(now[n + 1])}` }), h("circle", { key: `h${n}`, class: "armend", cx: x(now[n]), cy: y(now[n + 1]), r: 6, tabindex: "0", role: "slider", "aria-label": n ? "Handle at the end" : "Handle at the start", "aria-valuetext": `${now[n]}, ${now[n + 1]}`, onpointerdown: e => drag(e, n), onkeydown: e => nudge(e, n) })]);
}

/** A slider gives the usual number its middle, or one that may go to a thousand could not be set to five. */
const easeBend = ({ usual, least, most }) => { const share = (usual - least) / (most - least); return share > 0 && share < 1 ? Math.log(share) / Math.log(0.5) : 2; };
function viewEaseNumbers(name, set, tryIt) {
  const spec = easeSpec(name), { base, numbers } = easeParts(name);
  if (!spec?.params.length || handlesOf(name)) return null;
  const digits = param => param.whole ? 0 : 2, now = spec.params.map((param, i) => numbers[i] ?? param.usual), made = (i, n) => `${base}(${now.map((old, at) => at === i ? +n.toFixed(digits(spec.params[i])) : old)})`, live = (i, n) => { S.easeTrial = made(i, n); tryIt(S.easeTrial); render(); };
  return h("div", { key: "numbers", class: "easenumbers" }, spec.params.map((param, i) => {
    const label = param.name === "n" ? base === "steps" ? "Steps" : "Overshoot" : nameOf(param.name), bend = easeBend(param), { least, most } = param, back = s => clamp(least + (most - least) * s ** bend, least, most);
    return h("div", { key: param.name, class: "slide", title: nameOf(param.about) }, h("span", null, label), h("input", { type: "range", min: "0", max: "1", step: "0.005", "aria-label": label, "aria-valuetext": String(now[i]), value: String(+(((now[i] - least) / (most - least)) ** (1 / bend)).toFixed(3)), oninput: e => live(i, back(Number(e.target.value))), onchange: e => giveTried(made(i, back(Number(e.target.value))), set, tryIt) }),
      viewNumber({ key: `ease/${param.name}`, value: now[i], digits: digits(param), step: param.whole ? 1 : 0.05, least, most, label, live: n => live(i, n), set: n => giveTried(made(i, n), set, tryIt) }));
  }));
}

function viewEaseList(current, set, tryIt = () => {}) {
  const specs = easeSpecs(), now = easeParts(current).base, words = S.easeText.toLowerCase().split(/\s+/).filter(Boolean), order = [...Object.keys(EASE_WORDS), ...Object.keys(EASE_MOVES)];
  const nameNow = spec => spec.family === "bezier" ? `bezier(${nearHandles(current)})` : easeParts(spec.name).base === now ? current : spec.name;
  const cell = (spec, kids, more = "") => { const name = nameNow(spec), isOn = easeParts(spec.name).base === now, see = isSeen => seeEase(isSeen && !isOn ? name : null, tryIt);
    return h("button", { key: spec.name, class: `ease${more}`, "aria-pressed": String(isOn), "aria-label": `${easeName(spec.name)}. ${spec.about}`, title: easeName(spec.name), onclick: () => isOn || set(name), onpointerenter: () => see(true), onpointerleave: () => see(false), onfocus: () => see(true), onblur: () => see(false) },
      h("svg", { viewBox: "-3 -7 46 34", "aria-hidden": "true" }, h("path", { class: "axis", d: "M0 20H40M0 0H40" }), h("path", { d: curvePath(name, 40, 20) })), kids); };
  const stems = new Map();
  for (const spec of specs) { const { stem } = easeParts(spec.name); stems.set(stem, [...(stems.get(stem) ?? []), spec]); }
  const isWhole = all => EASE_WAYS.every(([way]) => all.some(spec => easeParts(spec.name).way === way)), rows = [...stems].filter(([, all]) => isWhole(all)).sort(([a], [b]) => (order.indexOf(a) + 1 || 99) - (order.indexOf(b) + 1 || 99)), alone = [...stems.values()].filter(all => !isWhole(all)).flat();
  const found = words.length ? specs.filter(spec => { const text = `${easeName(spec.name)} ${spec.name} ${spec.family} ${spec.about}`.toLowerCase(); return words.every(word => text.includes(word)); }) : [];
  const isKnown = specs.length > 0;
  return h("div", { key: "all", class: "eases", onkeydown: easeKeys },
    h("div", { key: "find", class: "easefind" }, icon("search"), h("input", { type: "text", value: S.easeText, placeholder: "Search, such as bounce", "aria-label": "Search for a curve", autocomplete: "off", spellcheck: "false", oninput: e => { S.easeText = e.target.value; render(); },
      onkeydown: e => { if (e.key === "Escape" && S.easeText) { e.preventDefault(); e.stopPropagation(); S.easeText = ""; render(); } else if (e.key === "Enter" && found[0]) { e.preventDefault(); set(nameNow(found[0])); } } })),
    h("div", { key: "list", class: "easelist" }, !isKnown ? h("p", { class: "soft" }, "Reading the curves…")
      : words.length ? found.length ? found.map(spec => cell(spec, h("span", null, h("b", null, easeName(spec.name)), " ", h("code", { class: "mono", translate: "no" }, spec.name), h("span", { class: "soft" }, spec.about)), " wide")) : h("p", { class: "soft" }, "No curve has that name. Try slow, fast, bounce or spring.")
      : [h("div", { key: "alone", class: "easealone", role: "group", "aria-label": "Without a side" }, alone.map(spec => cell(spec, h("span", null, spec.family === "bezier" ? "Own" : easeName(spec.name))))),
        h("div", { key: "head", class: "easeline", "aria-hidden": "true" }, h("span"), EASE_WAYS.map(([way, label]) => h("span", { key: way, class: "soft" }, label))),
        rows.map(([stem, all]) => h("div", { key: stem, class: "easeline", role: "group", "aria-label": EASE_WORDS[stem]?.[1] ?? EASE_MOVES[stem]?.[0] ?? nameOf(stem) }, h("span", null, EASE_WORDS[stem]?.[1] ?? EASE_MOVES[stem]?.[0] ?? nameOf(stem), h("small", { class: "soft", translate: "no" }, stem)), EASE_WAYS.map(([way]) => cell(all.find(spec => easeParts(spec.name).way === way))))) ]));
}
function easeKeys(e) {
  const isInput = e.target.tagName === "INPUT", way = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key], all = [...e.currentTarget.querySelectorAll(".ease")];
  if (!isInput && e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey && !e.altKey) { e.stopPropagation(); e.currentTarget.querySelector(".easefind input").focus(); return; }
  if (!way || isInput && e.key !== "ArrowDown") return;
  e.preventDefault();
  e.stopPropagation();
  if (isInput) return all[0]?.focus();
  const middleOf = node => { const box = node.getBoundingClientRect(); return { x: box.left + box.width / 2, y: box.top + box.height / 2 }; }, from = middleOf(e.target.closest(".ease") ?? all[0]);
  const next = all.map(node => { const p = middleOf(node), dx = p.x - from.x, dy = p.y - from.y; return { node, along: dx * way[0] + dy * way[1], aside: Math.abs(dx * way[1]) + Math.abs(dy * way[0]) }; }).filter(({ along, aside }) => along > 4 && (way[1] || aside < 8)).sort((a, b) => way[1] ? Math.round((a.along - b.along) / 8) || a.aside - b.aside : a.along - b.along)[0];
  next?.node.focus();
}
const viewEases = (current, set, tryIt, seconds) => [viewEaseNow(current, set, tryIt, seconds), viewEaseList(current, set, tryIt)];
