"use strict";

// ---------- Things to add: plain elements and groups of the film, in the colours and text styles of its template

const tint = (name, other) => colorsOf().includes(name) ? name : other;
const palette = () => ({ accent: accent(), ink: tint("ink", "#14182b"), paper: tint("paper", "#ffffff"), soft: tint("soft", "#8a90a6") });
const styleFor = (...names) => names.find(name => stylesOf().includes(name)) ?? stylesOf()[0];
const styleSize = style => pick(S.film.template.tokens?.text?.[style]?.size) ?? 48;
const drawnIn = (at = 0, time = 0.8) => [{ id: "in", at, tracks: { drawn: [[0, 0], [time, 1, "power2InOut"]] } }];
const popIn = (at = 0) => [{ id: "in", at, tracks: { opacity: [[0, 0], [0.2, 1]], scale: [[0, 0.6], [0.45, 1, "backOut(1.7)"]] } }];
const riseIn = (at = 0, by = 40) => [{ id: "in", at, tracks: { opacity: [[0, 0], [0.35, 1]], y: [[0, by], [0.5, 0, "power3Out"]] } }];
const slideIn = (at = 0, by = -60) => [{ id: "in", at, tracks: { opacity: [[0, 0], [0.35, 1]], x: [[0, by], [0.5, 0, "power3Out"]] } }];
const words = (text, style, more) => ({ id: "text", kind: "text", content: [{ text }], style, ...more });
const regular = (n, turn = 0, inner) => { const all = [], m = inner ? n * 2 : n; for (let i = 0; i < m; i++) { const r = inner && i % 2 ? inner : 50, a = -Math.PI / 2 + turn + i / m * Math.PI * 2; all.push(`${(50 + r * Math.cos(a)).toFixed(1)} ${(50 + r * Math.sin(a)).toFixed(1)}`); } return `M${all.join("L")}Z`; };
const filledPath = (d, id) => ({ size: [260, 260], make: c => ({ id, kind: "path", view: [100, 100], d, fill: c.accent, motion: popIn() }) });
const linePath = (d, id, size, more = {}) => ({ size, make: c => ({ id, kind: "path", view: [100, 100], d, stroke: { width: 10, color: c.accent }, ...more, motion: drawnIn() }) });

/** Everything in the library. `size` is width and height in pixels of the film, `place` where it goes by itself: shares of the free room. */
const LIBRARY = [
  ["Shapes", [
    ["Rectangle", { size: [360, 220], make: c => ({ id: "box", kind: "rect", fill: c.accent, motion: popIn() }) }], ["Rounded box", { size: [360, 220], make: c => ({ id: "box", kind: "rect", radius: 32, fill: c.accent, motion: popIn() }) }],
    ["Circle", { size: [260, 260], make: c => ({ id: "circle", kind: "ellipse", fill: c.accent, motion: popIn() }) }], ["Triangle", filledPath("M50 4L98 92H2Z", "triangle")], ["Star", filledPath(regular(5, 0, 21), "star")], ["Hexagon", filledPath(regular(6), "hexagon")], ["Diamond", filledPath(regular(4), "diamond")],
    ["Line", linePath("M0 50H100", "line", [460, 20])], ["Dashed line", linePath("M0 50H100", "line", [460, 20], { line: { dash: [24, 18] } })], ["Arrow", linePath("M0 50H100", "arrow", [420, 60], { line: { end: "arrow" } })], ["Double arrow", linePath("M0 50H100", "arrow", [420, 60], { line: { start: "arrow", end: "arrow" } })],
    ["Curved arrow", linePath("M4 90C10 20 60 0 96 30", "arrow", [360, 220], { line: { end: "arrow" } })], ["Bracket", linePath("M90 2C40 2 60 48 10 50C60 52 40 98 90 98", "bracket", [90, 360])], ["Check", linePath("M6 54L38 86L94 14", "check", [220, 200])], ["Cross", linePath("M10 10L90 90M90 10L10 90", "cross", [200, 200])],
  ]],
  ["Text", [
    ["Title", { size: [1200, 140], make: (c, s) => ({ ...words("Your title", s.title, { align: "center" }), id: "title", h: undefined, motion: riseIn() }), isText: true }], ["Subtitle", { size: [1200, 70], make: (c, s) => ({ ...words("One more line that says what it is about", s.body, { align: "center" }), id: "subtitle", h: undefined, motion: riseIn() }), isText: true }],
    ["Quote", { size: [1100, 330], make: (c, s) => ({ id: "quote", kind: "group", children: [{ ...words("“", s.title, { x: 0, y: -10, w: 120, color: c.accent, motion: popIn() }), id: "mark" }, { ...words("Write what somebody said about it.", s.heading, { x: 130, y: 20, w: 970, motion: riseIn(0.15) }), id: "said" }, { ...words("Name, what they do", s.body, { x: 130, y: 240, w: 970, motion: riseIn(0.35) }), id: "who" }] }) }],
    ["List", { size: [900, 330], make: (c, s) => ({ id: "list", kind: "group", children: ["First point", "Second point", "Third point"].flatMap((text, i) => [{ id: `dot-${i + 1}`, kind: "ellipse", x: 0, y: i * 115 + 18, w: 26, h: 26, fill: c.accent, motion: popIn(i * 0.3) }, { ...words(text, s.body, { x: 62, y: i * 115, w: 830, motion: riseIn(i * 0.3, 24) }), id: `point-${i + 1}` }]) }) }],
    ["Counter", { size: [700, 150], make: (c, s) => ({ id: "counter", kind: "text", style: s.title, align: "center", h: undefined, count: { from: 0, to: 12500, time: 1.5, separator: " " } }), isText: true, isCount: true }],
  ]],
  ["Callouts", [
    ["Speech bubble", { size: [560, 260], make: (c, s) => ({ id: "bubble", kind: "group", children: [{ id: "shape", kind: "path", x: 0, y: 0, w: 560, h: 260, view: [560, 260], d: "M32 0H528A32 32 0 01560 32V168A32 32 0 01528 200H190L110 258L128 200H32A32 32 0 010 168V32A32 32 0 0132 0Z", fill: c.accent, motion: popIn() }, words("Say it here", s.body, { x: 30, y: 66, w: 500, align: "center", color: c.paper, motion: riseIn(0.2, 16) })] }) }],
    ["Highlight frame", { size: [560, 320], make: c => ({ id: "frame", kind: "rect", radius: 18, stroke: { width: 10, color: c.accent }, motion: drawnIn(0, 0.9) }) }], ["Drawn circle", { size: [420, 280], make: c => ({ id: "ring", kind: "ellipse", stroke: { width: 10, color: c.accent }, motion: drawnIn(0, 0.9) }) }],
    ["Underline", linePath("M1 60C30 30 60 78 99 38", "underline", [520, 50])], ["Marker", { size: [520, 90], isBehind: true, make: c => ({ id: "marker", kind: "rect", radius: 8, fill: c.accent, opacity: 0.35, origin: [0, 45], motion: [{ id: "in", at: 0, tracks: { scaleX: [[0, 0], [0.6, 1, "power2InOut"]] } }] }) }],
    ["Number", { size: [130, 130], make: (c, s) => ({ id: "number", kind: "group", motion: popIn(), children: [{ id: "disc", kind: "ellipse", x: 0, y: 0, w: 130, h: 130, fill: c.accent }, words("1", s.heading, { x: 0, y: 0, w: 130, h: 130, align: "center", valign: "middle", color: c.paper })] }) }],
    ["Click ring", { size: [180, 180], still: 0.35, make: c => ({ id: "click", kind: "group", children: [{ id: "wave", kind: "ellipse", x: 0, y: 0, w: 180, h: 180, stroke: { width: 8, color: c.accent }, motion: [{ id: "in", at: 0.15, tracks: { opacity: [[0, 1], [0.6, 0, "power1In"]], scale: [[0, 0.3], [0.6, 1, "power2Out"]] } }] }, { id: "press", kind: "ellipse", x: 60, y: 60, w: 60, h: 60, fill: c.accent, motion: [{ id: "in", at: 0, tracks: { opacity: [[0, 0], [0.12, 0.8], [0.5, 0.8], [0.8, 0]], scale: [[0, 1.3], [0.15, 0.85], [0.35, 1]] } }] }] }) }],
    ["Note with an arrow", { size: [620, 240], make: (c, s) => ({ id: "note", kind: "group", children: [words("Look here", s.body, { x: 0, y: 150, w: 330, motion: riseIn(0.4, 20) }), { id: "arrow", kind: "path", x: 340, y: 10, w: 270, h: 180, view: [100, 100], d: "M2 92C30 96 80 70 96 8", stroke: { width: 9, color: c.accent }, line: { end: "arrow" }, motion: drawnIn() }] }) }],
  ]],
  ["Lower thirds", [
    ["Name and bar", { size: [820, 150], place: [0.06, 0.88], make: (c, s) => ({ id: "lower-third", kind: "group", children: [{ id: "bar", kind: "rect", x: 0, y: 0, w: 12, h: 150, fill: c.accent, origin: [6, 150], motion: [{ id: "in", at: 0, tracks: { scaleY: [[0, 0], [0.45, 1, "power3Out"]] } }] }, { ...words("Name Surname", s.heading, { x: 44, y: 0, w: 776, motion: slideIn(0.15, -40) }), id: "name" }, { ...words("What they do", s.body, { x: 44, y: 92, w: 776, motion: slideIn(0.28, -40) }), id: "role" }] }) }],
    ["Name in a box", { size: [760, 170], place: [0.06, 0.88], make: (c, s) => ({ id: "lower-third", kind: "group", motion: slideIn(0, -80), children: [{ id: "plate", kind: "rect", x: 0, y: 0, w: 760, h: 170, radius: 20, fill: c.ink }, { ...words("Name Surname", s.heading, { x: 40, y: 18, w: 680, color: c.paper }), id: "name" }, { ...words("What they do", s.body, { x: 40, y: 102, w: 680, color: c.paper, opacity: 0.8 }), id: "role" }] }) }],
    ["Name over a line", { size: [820, 160], place: [0.06, 0.88], make: (c, s) => ({ id: "lower-third", kind: "group", children: [{ ...words("Name Surname", s.heading, { x: 0, y: 0, w: 820, motion: riseIn(0.2, 50) }), id: "name" }, { id: "rule", kind: "path", x: 0, y: 94, w: 820, h: 4, view: [100, 4], d: "M0 2H100", stroke: { width: 5, color: c.accent }, motion: drawnIn(0, 0.6) }, { ...words("What they do", s.body, { x: 0, y: 108, w: 820, motion: riseIn(0.35, -30) }), id: "role" }] }) }],
  ]],
  ["Buttons and badges", [
    ["Button", { size: [420, 110], make: (c, s) => ({ id: "button", kind: "group", motion: popIn(), children: [{ id: "face", kind: "rect", x: 0, y: 0, w: 420, h: 110, radius: 55, fill: c.accent }, words("Try it now", s.body, { x: 0, y: 0, w: 420, h: 110, align: "center", valign: "middle", color: c.paper })] }) }],
    ["Outlined button", { size: [420, 110], make: (c, s) => ({ id: "button", kind: "group", children: [{ id: "face", kind: "rect", x: 0, y: 0, w: 420, h: 110, radius: 55, stroke: { width: 6, color: c.accent }, motion: drawnIn(0, 0.7) }, words("Find out more", s.body, { x: 0, y: 0, w: 420, h: 110, align: "center", valign: "middle", motion: riseIn(0.3, 16) })] }) }],
    ["Badge", { size: [240, 84], place: [0.94, 0.08], make: (c, s) => ({ id: "badge", kind: "group", motion: popIn(), children: [{ id: "face", kind: "rect", x: 0, y: 0, w: 240, h: 84, radius: 14, fill: c.accent }, words("New", s.body, { x: 0, y: 0, w: 240, h: 84, align: "center", valign: "middle", color: c.paper })] }) }],
    ["Link", { size: [620, 96], place: [0.5, 0.9], make: (c, s) => ({ id: "link", kind: "group", motion: riseIn(), children: [{ id: "face", kind: "rect", x: 0, y: 0, w: 620, h: 96, radius: 48, fill: c.ink }, words("example.com", s.body, { x: 0, y: 0, w: 620, h: 96, align: "center", valign: "middle", color: c.paper })] }) }],
  ]],
  ["Progress", [
    ["Bar", { size: [900, 28], place: [0.5, 0.94], isWhole: true, make: c => ({ id: "progress", kind: "group", children: [{ id: "track", kind: "rect", x: 0, y: 0, w: 900, h: 28, radius: 14, fill: c.soft, opacity: 0.35 }, { id: "done", kind: "rect", x: 0, y: 0, w: 900, h: 28, radius: 14, fill: c.accent, origin: [0, 14], motion: [{ id: "run", at: 0, fit: "end", tracks: { scaleX: [[0, 0], [1, 1, "none"]] } }] }] }) }],
    ["Ring", { size: [260, 260], place: [0.92, 0.1], isWhole: true, make: c => ({ id: "progress", kind: "group", children: [{ id: "track", kind: "ellipse", x: 0, y: 0, w: 260, h: 260, stroke: { width: 26, color: c.soft }, opacity: 0.35 }, { id: "done", kind: "ellipse", x: 0, y: 0, w: 260, h: 260, stroke: { width: 26, color: c.accent }, motion: [{ id: "run", at: 0, fit: "end", tracks: { drawn: [[0, 0], [1, 1, "none"]] } }] }] }) }],
  ]],
  ["Backgrounds", [
    ["Gradient", { isBack: true, make: c => ({ id: "gradient", kind: "rect", fill: { linear: { angle: 135, stops: [[0, c.accent], [1, c.ink]] } } }) }], ["Light gradient", { isBack: true, make: c => ({ id: "gradient", kind: "rect", fill: { linear: { angle: 180, stops: [[0, c.paper], [1, c.soft]] } } }) }],
    ["Soft shapes", { isBack: true, make: (c, s, { w, h }) => ({ id: "glow", kind: "group", children: [["one", 0.18, 0.2, 0.55], ["two", 0.86, 0.78, 0.6]].map(([id, x, y, size], i) => ({ id, kind: "ellipse", x: Math.round(w * x - Math.max(w, h) * size / 2), y: Math.round(h * y - Math.max(w, h) * size / 2), w: Math.round(Math.max(w, h) * size), h: Math.round(Math.max(w, h) * size), fill: i ? c.soft : c.accent, opacity: 0.35, motion: [{ id: "soft", tracks: { blur: [[0, 90]], x: [[0, 0], [6, i ? -80 : 80, "sineInOut"]] } }] })) }) }],
  ]],
  ["Cover", [["Blurred box", { size: [420, 160], make: () => ({ id: "cover", kind: "cover", amount: 24, radius: 12 }) }], ["Blurred circle", { size: [240, 240], make: () => ({ id: "cover", kind: "cover", amount: 24, radius: 120 }) }]]],
];
const THINGS = () => LIBRARY.flatMap(([group, all]) => all.map(([name, own]) => ({ group, name, ...own })));

/** Gives a thing and everything in it names that are free. */
function named(element, taken = takenElements()) {
  const each = one => { one.id = freeId(one.id, taken); taken.add(one.id); insides(one).forEach(each); };
  each(element);
  return element;
}
const clean = value => Array.isArray(value) ? value.map(clean) : isObject(value) ? Object.fromEntries(Object.entries(value).filter(([, one]) => one !== undefined).map(([key, one]) => [key, clean(one)])) : value;
const stylesNow = () => ({ title: styleFor("title", "heading"), heading: styleFor("heading", "title"), body: styleFor("body", "caption", "heading") });
/** Where a thing lies in every format: at the same share of the free room. */
function placeOfThing(thing, point) {
  const out = output();
  if (thing.isBack) return boxFor((w, h) => ({ x: 0, y: 0, w, h }));
  const [tw, th] = thing.size, [fx, fy] = point ? [clamp((point.x - tw / 2) / Math.max(1, out.w - tw), 0, 1), clamp((point.y - th / 2) / Math.max(1, out.h - th), 0, 1)] : thing.place ?? [0.5, 0.5];
  return boxFor((w, h, isShown) => { const wide = Math.min(tw, w * 0.94); return { x: Math.round(isShown && point ? point.x - tw / 2 : (w - wide) * fx), y: Math.round(isShown && point ? point.y - th / 2 : (h - th) * fy), w: Math.round(thing.isText ? wide : tw), h: Math.round(th) }; });
}
function buildThing(thing, point) {
  const made = clean(thing.make(palette(), stylesNow(), output())), box = placeOfThing(thing, point);
  const element = { ...made, ...box };
  if (thing.isText) delete element.h;
  return element;
}
/** Adds a thing. It begins a little before the playhead, so that it is there at once and its entrance can be played. */
function insertThing(thing, where = {}) {
  const home = where.scene && where.section !== "film" ? lineScene(where.scene) : lineSceneAt(where.t ?? S.t), isFilm = where.section === "film" && !thing.isCount && !thing.isBack;
  if (!home) return toast(scenes().length ? "Fix the errors of the film first." : "Add a scene first.");
  const element = named(buildThing(thing, where.x != null ? where : null)), item = isFilm ? ofFilm(element.id) : ofScene(home.id, element.id), isTimed = where.t != null && where.x == null;
  let from = thing.isBack || thing.isWhole ? home.from : isTimed ? onFrame(where.t) : Math.max(home.from, onFrame(S.t - (thing.still ?? 1)));
  if (thing.isCount) from = home.from;
  if (thing.isCount && S.t - home.from > 1.6) element.count.at = ms(S.t - home.from - 1.5);
  if (isFilm) { element.from = ms(from); element.to = ms(Math.min(total(), from + 4)); } else if (from - home.from > 1e-3) element.from = ms(from - home.from);
  const under = home.elements[0]?.kind === "rect" ? home.elements[0].id : null, back = thing.isBack && under, others = list(S.film.script.elements).map(idOf);
  return tryTo(() => {
    if (isFilm) { const before = where.above === undefined ? null : others[where.above == null ? 0 : others.indexOf(where.above) + 1]; return [{ op: "insert", path: "script/elements", value: element, ...(before && { before }) }]; }
    const { after, before } = back ? { after: under, before: list(sceneOf(home.id).elements).find(extra => extra.after === under)?.element.id } : where.above == null ? {} : ownPlace(home.id, element.id, where.above);
    return [{ op: "insert", path: `script/scenes/${home.id}/elements`, value: { ...(after && { after }), element }, ...(before && { before }) }];
  }, `Add ${thing.name.toLowerCase()}`, () => { choose(item); if (isTimed || sceneAt(S.t) !== home.id && !isFilm) S.t = snap(Math.min(from + 1, (isFilm ? total() : home.to) - 0.1)); }).then(seq => { if (seq) toast(`Added ${thing.name.toLowerCase()} ${isFilm ? "over the film" : `to ${home.id}`}`, [["Play it", loopMove], undoStep(seq)], "info"); return seq && item; });
}

// ---------- Previews, drawn by the engine itself in the colours of this film

const SHOWN = [340, 200], FRAMES = 14;
/** The film with an empty scene at its end that holds only this thing. */
function previewOps(thing) {
  const element = named(buildThing(thing), new Set()), all = Object.values(element).some(isChoice) ? element : element;
  return [{ op: "set", path: "template/layouts/preview-of-a-thing", value: { formats: formats(), elements: [] } }, { op: "insert", path: "script/scenes", value: { id: "preview-of-a-thing", layout: "preview-of-a-thing", length: 3, elements: [...(thing.group === "Cover" ? [{ element: { id: "below-a-cover", kind: "text", content: [{ text: "secret@mail.com" }], style: stylesNow().heading, color: palette().ink, x: 0, w: output().w, y: Math.round(output().h / 2 - styleSize(stylesNow().heading) * 0.6), align: "center" } }] : []), { element: all }] } },
    ...list(S.film.script.elements).filter(own => own.to == null).map(own => ({ op: "set", path: `script/elements/${own.id}/hidden`, value: true }))];
}
function previewArea(thing) {
  const out = output(), box = placeOfThing(thing), at = key => pick(box[key]), pad = thing.isBack ? 0 : 30;
  let [x, y, w, h] = [at("x") - pad, at("y") - pad, at("w") + pad * 2, at("h") + pad * 2];
  const ratio = SHOWN[0] / SHOWN[1];
  if (w / h > ratio) { const more = w / ratio - h; y -= more / 2; h += more; } else { const more = h * ratio - w; x -= more / 2; w += more; }
  if (w > out.w || h > out.h) return [0, 0, out.w, out.h];
  return [clamp(x, 0, out.w - w), clamp(y, 0, out.h - h), w, h].map(Math.round);
}
const lookKey = () => code(JSON.stringify([S.film.template.tokens, S.out]));
/** One picture of a thing, `t` seconds after it came. */
const previewOf = (thing, t) => wish(`thing|${thing.group}/${thing.name}|${t.toFixed(2)}|${lookKey()}`, async () => {
  const answer = await askDraft({ output: S.out, t: total() + t, w: SHOWN[0], area: previewArea(thing).join(","), clear: true, ops: previewOps(thing) });
  return answer && URL.createObjectURL(await answer.blob());
});
let playTimer = 0;
/** Plays the entrance of a thing in its tile while the pointer is on it. */
function playThing(thing) {
  clearInterval(playTimer);
  S.shownThing = thing ? { name: `${thing.group}/${thing.name}`, n: 0 } : null;
  if (thing) playTimer = setInterval(() => { if (!S.shownThing) return clearInterval(playTimer); S.shownThing.n = (S.shownThing.n + 1) % (FRAMES + 6); render(); }, 1000 / 12);
  render();
}
function viewThing(thing) {
  const key = `${thing.group}/${thing.name}`, isPlaying = S.shownThing?.name === key, n = isPlaying ? Math.min(S.shownThing.n, FRAMES - 1) : null;
  if (isPlaying) for (let i = 0; i < FRAMES; i++) previewOf(thing, i / 12);
  const still = previewOf(thing, thing.still ?? (thing.isWhole ? 1.8 : 1.6)), url = (isPlaying && previewOf(thing, n / 12)) || still;
  return h("button", { key, class: "thing", draggable: "true", title: `Click to add it, or drag it onto the picture or the timeline`, onclick: () => insertThing(thing), onpointerenter: () => playThing(thing), onpointerleave: () => playThing(null), onfocus: e => { if (e.target.matches(":focus-visible")) playThing(thing); }, onblur: () => playThing(null),
    ondragstart: e => { playThing(null); S.carry = { kind: "thing", thing, size: thing.size ?? [output().w, output().h] }; e.dataTransfer.effectAllowed = "copy"; e.dataTransfer.setData("text/plain", thing.name); }, ondragend: endCarry },
    h("i", { style: url ? `background-image:url(${url})` : null }), h("span", null, thing.name));
}
function viewInsert() {
  if (!S.film || !total()) return [h("div", { key: "none", class: "none" }, h("p", { class: "soft" }, "Add a scene first. Then shapes, texts and callouts can go into it."))];
  const text = (S.wanted ?? "").trim().toLowerCase(), groups = LIBRARY.map(([group]) => [group, THINGS().filter(thing => thing.group === group && (!text || `${thing.name} ${group}`.toLowerCase().includes(text)))]).filter(([, all]) => all.length), hasJoins = !text || allJoins().some(({ name, about }) => `${name} ${about} transitions`.toLowerCase().includes(text));
  const hasEffects = !text || kitOf("effects").some(({ name, about }) => `${name} ${about} effects`.toLowerCase().includes(text));
  return [h("div", { key: "search", class: "mediabar" }, h("input", { id: "insert-text", type: "search", value: S.wanted ?? "", placeholder: "Search shapes, texts, callouts…", "aria-label": "Search things to add", oninput: e => { S.wanted = e.target.value; render(); } })),
    h("div", { key: "all", class: "scroll things" }, groups.map(([group, all]) => part(`insert-${group}`, group, h("div", { class: "thinggrid" }, all.map(viewThing)))), hasEffects && part("insert-effects", "Effects", h("div", { class: "f" }, h("button", { disabled: !S.kit, onclick: openLayerGallery }, icon("effect"), "Choose an effect…"), h("p", { class: "soft" }, "It lies over a part of the film and gets a bar on the timeline."))), hasJoins && part("insert-joins", "Transitions", viewJoinSide(text)), !groups.length && !hasJoins && !hasEffects && h("p", { key: "none", class: "none soft" }, "Nothing has that name."))];
}

// ---------- Tips and ends of lines

/** A path that is one straight line, by its two ends in pixels of its own box. */
function lineEnds(item) {
  const found = /^M\s*(-?[\d.]+)[ ,]+(-?[\d.]+)\s*(?:L\s*(-?[\d.]+)[ ,]+(-?[\d.]+)|H\s*(-?[\d.]+))\s*$/.exec(read(item, "d") ?? ""), box = boxOf(item), view = read(item, "view");
  if (!found || !box || read(item, "kind") !== "path") return null;
  const [, x1, y1, x2, y2, across] = found.map(Number), kx = view ? box.w / view[0] : 1, ky = view ? box.h / view[1] : 1;
  return [{ x: x1 * kx, y: y1 * ky }, Number.isFinite(across) ? { x: across * kx, y: y1 * ky } : { x: x2 * kx, y: y2 * ky }];
}
/** The box and the drawing of a line between two points of the film. */
function lineFrom(a, b) {
  const x = Math.min(a.x, b.x), y = Math.min(a.y, b.y), w = Math.max(2, Math.round(Math.abs(b.x - a.x))), high = Math.max(2, Math.round(Math.abs(b.y - a.y))), own = p => `${Math.round(clamp(p.x - x, 0, w))} ${Math.round(clamp(p.y - y, 0, high))}`;
  return { box: { x: Math.round(x), y: Math.round(y), w, h: high }, view: [w, high], d: `M${own(a)}L${own(b)}` };
}
/** Drags one end of a line; the other one stays. */
function dragLineEnd(e, box, item, n) {
  e.stopPropagation();
  e.preventDefault();
  const base = S.film.revision, matrix = shapeOf(box).matrix, ends = lineEnds(item).map(p => point(matrix, box.x + p.x, box.y + p.y)), other = ends[1 - n], back = outerOf(box).inverse(), lines = linesFor(box);
  let ops = null;
  follow(e, {
    click: () => {}, cancel: cancelChange,
    move: ({ e }) => {
      const found = stickTo(inFilm(e), lines, e);
      let to = found.p;
      if (e.shiftKey) { const long = Math.hypot(to.x - other.x, to.y - other.y), angle = Math.round(Math.atan2(to.y - other.y, to.x - other.x) / (Math.PI / 4)) * Math.PI / 4; to = { x: other.x + Math.cos(angle) * long, y: other.y + Math.sin(angle) * long }; }
      const inner = p => point(back, p.x, p.y), pair = n ? [inner(other), inner(to)] : [inner(to), inner(other)], made = lineFrom(...pair), parent = parentOf(box), at0 = parent ? { x: parent.x, y: parent.y } : { x: 0, y: 0 };
      const values = { ...made.box, x: made.box.x - at0.x, y: made.box.y - at0.y, view: made.view, d: made.d };
      ops = () => writes(item, values, ["view", "d"]);
      S.drawing = { tool: "line", a: n ? other : to, b: n ? to : other };
      S.guides = e.shiftKey ? [] : found.marks;
      tryLive(ops);
      paint();
    },
    end: () => { S.drawing = null; S.guides = []; if (ops) tryTo(ops, "Move the end", null, base); else endLive(false); },
  });
}
