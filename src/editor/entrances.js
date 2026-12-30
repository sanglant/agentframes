"use strict";

// ---------- Ready-made entrances whose parts follow each other. They write ordinary motion, which can be changed afterwards.

/** Name, what moves by itself, seconds between two parts, where it begins, and the tracks for letters of a size in pixels. */
const ENTRANCES = {
  text: [
    ["Letters rise", "letters", 0.03, "start", size => ({ opacity: [[0, 0], [0.3, 1]], y: [[0, size * 0.6], [0.5, 0, "power3Out"]] })],
    ["Letters fall", "letters", 0.04, "start", size => ({ opacity: [[0, 0], [0.12, 1]], y: [[0, size * -1.2], [0.7, 0, "bounceOut"]] })],
    ["Letters pop", "letters", 0.03, "middle", () => ({ opacity: [[0, 0], [0.15, 1]], scale: [[0, 0.3], [0.45, 1, "backOut(2.5)"]] })],
    ["Letters appear", "letters", 0.04, "random", () => ({ opacity: [[0, 0], [0.35, 1]] })],
    ["Typed", "letters", 0.05, "start", () => ({ opacity: [[0, 0], [0.02, 1, "none"]] })],
    ["Words fade in", "words", 0.12, "start", () => ({ opacity: [[0, 0], [0.5, 1]] })],
    ["Words rise", "words", 0.08, "start", size => ({ opacity: [[0, 0], [0.35, 1]], y: [[0, size * 0.5], [0.6, 0, "expoOut"]] })],
    ["Words sharpen", "words", 0.1, "start", size => ({ opacity: [[0, 0], [0.5, 1]], blur: [[0, size * 0.25], [0.6, 0, "power2Out"]] })],
    ["Lines slide", "lines", 0.12, "start", size => ({ opacity: [[0, 0], [0.4, 1]], x: [[0, size * -1.5], [0.7, 0, "power4Out"]] })],
    ["Lines rise", "lines", 0.15, "start", size => ({ opacity: [[0, 0], [0.4, 1]], y: [[0, size * 0.8], [0.7, 0, "power3Out"]] })],
  ],
  parts: [
    ["Rise", "parts", 0.1, "start", () => ({ opacity: [[0, 0], [0.35, 1]], y: [[0, 48], [0.6, 0, "power3Out"]] })],
    ["Slide", "parts", 0.1, "start", () => ({ opacity: [[0, 0], [0.35, 1]], x: [[0, -120], [0.7, 0, "power4Out"]] })],
    ["Fade in", "parts", 0.15, "start", () => ({ opacity: [[0, 0], [0.5, 1]] })],
    ["Pop", "parts", 0.08, "middle", () => ({ opacity: [[0, 0], [0.15, 1]], scale: [[0, 0.6], [0.5, 1, "backOut(2)"]] })],
  ],
};
const lettersSize = item => pick(S.film.template.tokens?.text?.[read(item, "style")]?.size) ?? 40;
function entranceEntry(item, [, by, each, from, tracks]) {
  const isText = by !== "parts", whole = ([prop, keys]) => [prop, keys.map(([t, v, ...rest]) => [t, tidy(prop, v), ...rest])];
  return { tracks: Object.fromEntries(Object.entries(tracks(lettersSize(item))).map(whole)), stagger: staggerJson({ each, by, from }, isText) };
}
const isEntrance = (item, one) => { const now = motionOf(item, "in"), made = entranceEntry(item, one); return !!now && same(now.tracks, made.tracks) && same(now.stagger, made.stagger); };
function setEntrance(item, one) {
  return tryTo(() => {
    const all = list(read(item, "motion")), old = motionOf(item, "in"), i = all.indexOf(old), rest = all.filter(entry => entry !== old);
    if (one) rest.splice(i < 0 ? 0 : i, 0, { id: old?.id ?? freeId("in", new Set(all.map(idOf))), at: old?.at ?? 0, ...entranceEntry(item, one) });
    const model = motionModel(item, rest), own = one && model.entries[i < 0 ? 0 : i];
    if (own) fits(model, own);
    return writes(item, { motion: rest.length ? rest : undefined });
  }, one ? "Change the entrance" : "Remove the entrance");
}

const openEntrances = (item = S.pick, rect) => {
  if (item?.kind !== "element" || !hasParts(item)) return toast("Select a text, a group or a list first.");
  openPop({ kind: "entrances" }, rect ?? document.querySelector('.bar[data-on="true"]')?.getBoundingClientRect() ?? { left: innerWidth / 2, width: 0, top: innerHeight / 2, bottom: innerHeight / 2 });
};
function entranceParts(item, by) {
  if (by === "parts") return [["", ""], ["", ""], ["", ""], ["", ""]];
  const all = (barsTo(item).at(-1)?.text || "Your text here").split(/\s+/).filter(Boolean), words = [];
  for (const word of all) if (!words.length || [...words, word].join(" ").length <= (by === "lines" ? 22 : 13)) words.push(cutText(word, 13)); else break;
  if (by === "lines") { const half = Math.ceil(words.length / 2); return words.length > 1 ? [[words.slice(0, half).join(" "), "\n"], [words.slice(half).join(" "), ""]] : [[words[0], "\n"], [words[0], ""]]; }
  return words.flatMap((word, i) => by === "words" ? [[word, i < words.length - 1 ? " " : ""]] : [...word].map((letter, n, letters) => [letter, n === letters.length - 1 && i < words.length - 1 ? " " : ""]));
}
function viewEntrances() {
  const { item } = S.pop, kind = item?.kind === "element" && isThere(item) ? hasParts(item) : null;
  if (!kind) return null;
  const font = kind === "text" ? fontFor(pick(S.film.template.tokens?.text?.[read(item, "style")]?.font)) : null, own = motionModel(item).entries.find(own => own.id === motionOf(item, "in")?.id);
  requestAnimationFrame(runEntrances);
  return [h("header", { key: "head", class: "pophead" }, h("b", null, kind === "text" ? "How the text comes in" : "How the layers come in"), h("button", { class: "bare", title: "Play it over and over (Shift Space)", onclick: loopMove }, icon(S.loop ? "pause" : "loop"), S.loop ? "Stop" : "Loop"), iconButton("x", "Close", { onclick: closePop })),
    h("div", { key: "all", class: "entrances" }, ENTRANCES[kind].map((one, i) => {
      const [name, by] = one, isOn = isEntrance(item, one);
      return h("button", { key: name, class: "entrance", "aria-pressed": String(isOn), "data-n": String(i), "data-by": by, onclick: () => setEntrance(item, isOn ? null : one) },
        h("span", { class: "sample", "aria-hidden": "true", style: font?.state === "ready" ? `font-family:"${font.family}";font-weight:${font.weight ?? 400}` : null }, h("span", null, entranceParts(item, by).map(([part, after], n) => [h("i", { key: `p${n}` }, part), after === "\n" ? h("br", { key: `b${n}` }) : after]))), h("span", null, name));
    })),
    own && staggerOf(own.entry) && viewStagger(item, own)];
}
/** Lets every tile play its entrance twice, and again when it is pointed at. Somebody who wants less motion sees them at rest. */
function runEntrances() {
  if (S.pop?.kind !== "entrances" || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const size = lettersSize(S.pop.item), round = 2.8, css = { opacity: ({ opacity }) => ({ opacity }), scale: ({ scale }) => ({ scale }), blur: ({ blur }, k) => ({ filter: `blur(${blur * k}px)` }), x: ({ x }, k) => ({ translate: `${x * k}px 0` }), y: ({ y }, k) => ({ translate: `0 ${y * k}px` }) };
  for (const tile of $("pop").querySelectorAll(".entrance")) {
    const parts = [...tile.querySelectorAll("i")], one = ENTRANCES[hasParts(S.pop.item)]?.[Number(tile.dataset.n)], isLoose = tile.dataset.by === "parts", k = isLoose ? 0.2 : parseFloat(getComputedStyle(parts[0]).fontSize) / size, mark = `${parts.length}`;
    if (!one || tile.runs === mark) continue;
    tile.runs = mark;
    const all = [], again = () => all.every(run => run.playState === "finished") && all.forEach(run => { run.currentTime = 0; run.play(); });
    tile.onpointerenter = tile.onfocus = again;
    const steps = partSteps(parts.length, one[3]);
    parts.forEach((part, i) => {
      part.getAnimations().forEach(run => run.cancel());
      for (const [prop, [[, from], [time, to, ease = "power1Out"]]] of Object.entries(one[4](size))) {
        const f = curve(ease), begin = 0.25 + steps[i] * one[2];
        all.push(part.animate([{ offset: 0, ...css[prop]({ [prop]: from }, k) }, { offset: begin / round, ...css[prop]({ [prop]: from }, k), easing: `linear(${Array.from({ length: 41 }, (_, i) => +f(i / 40).toFixed(3))})` }, { offset: Math.min(1, (begin + time) / round), ...css[prop]({ [prop]: to }, k) }, { offset: 1, ...css[prop]({ [prop]: to }, k) }], { duration: round * 1000, iterations: 2 }));
      }
    });
  }
}
