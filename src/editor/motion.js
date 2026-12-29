"use strict";

// ---------- Keyframes: what moves, when, and how

/** The rows below a layer. Both sides of a position are one row, because one drag on the picture changes them together. */
const ROWS = {
  place: ["Position", ["x", "y"]], scale: ["Scale", ["scale", "scaleX", "scaleY"]], rotation: ["Rotation", ["rotation"]],
  opacity: ["Opacity", ["opacity"]], blur: ["Blur", ["blur"]], drawn: ["Drawn", ["drawn"]], cut: ["Cut off", ["clipRight", "clipBottom"]],
};
const rowOf = prop => Object.keys(ROWS).find(row => ROWS[row][1].includes(prop));

/** The curves of the engine (`Ease::apply` in model.rs). */
const power = n => p => p ** n, turned = f => p => 1 - f(1 - p), both = f => p => p < 0.5 ? f(p * 2) / 2 : 1 - f(2 - p * 2) / 2;
const expo = p => 2 ** (10 * (p - 1)) * p + p ** 6 * (1 - p), sine = p => 1 - Math.cos(p * Math.PI / 2), backing = over => p => p * p * ((over + 1) * p - over);
const CURVES = { none: p => p, expoIn: expo, expoOut: turned(expo), sineIn: sine, sineOut: turned(sine), sineInOut: p => (1 - Math.cos(p * Math.PI)) / 2, back2Out: turned(backing(2)) };
for (const n of [1, 2, 3]) Object.assign(CURVES, { [`power${n}In`]: power(n + 1), [`power${n}Out`]: turned(power(n + 1)), [`power${n}InOut`]: both(power(n + 1)) });
/** An own curve as in CSS, by its two handles. */
function bezier([a, b, c, d]) {
  const at = (u, first, second) => 3 * (1 - u) * (1 - u) * u * first + 3 * (1 - u) * u * u * second + u ** 3;
  return p => { let low = 0, high = 1; for (let i = 0; i < 24; i++) { const middle = (low + high) / 2; if (at(middle, a, c) < p) low = middle; else high = middle; } return p <= 0 ? 0 : p >= 1 ? 1 : at((low + high) / 2, b, d); };
}
const handlesOf = name => /^bezier\((.+)\)$/.exec(name)?.[1].split(",").map(Number) ?? null;
/** The handles that come closest to a curve of the list, to start an own one from. */
const CLOSEST = { none: [0.33, 0.33, 0.67, 0.67], sineIn: [0.12, 0, 0.39, 0], sineOut: [0.61, 1, 0.88, 1], sineInOut: [0.37, 0, 0.63, 1], power1In: [0.11, 0, 0.5, 0], power1Out: [0.5, 1, 0.89, 1], power1InOut: [0.45, 0, 0.55, 1],
  power2In: [0.32, 0, 0.67, 0], power2Out: [0.33, 1, 0.68, 1], power2InOut: [0.65, 0, 0.35, 1], power3In: [0.5, 0, 0.75, 0], power3Out: [0.25, 1, 0.5, 1], power3InOut: [0.76, 0, 0.24, 1], expoIn: [0.7, 0, 0.84, 0], expoOut: [0.16, 1, 0.3, 1] };
const nearHandles = name => handlesOf(name) ?? CLOSEST[name] ?? (name.startsWith("backIn") ? [0.36, 0, 0.66, -0.56] : [0.34, 1.56, 0.64, 1]);
function curve(name) {
  if (CURVES[name]) return CURVES[name];
  if (name.startsWith("bezier")) return bezier(handlesOf(name));
  const [, way, over] = /^back(In|Out)\((.+)\)$/.exec(name) ?? [];
  return !way ? CURVES.power1Out : way === "In" ? backing(Number(over)) : turned(backing(Number(over)));
}
const EASES = [
  ["Slows down", [["sineOut", "Gently"], ["power1Out", "Softly"], ["power2Out", "Clearly"], ["power3Out", "Strongly"], ["expoOut", "Sharply"]]],
  ["Speeds up", [["sineIn", "Gently"], ["power1In", "Softly"], ["power2In", "Clearly"], ["power3In", "Strongly"], ["expoIn", "Sharply"]]],
  ["Both", [["sineInOut", "Gently"], ["power1InOut", "Softly"], ["power2InOut", "Clearly"], ["power3InOut", "Strongly"]]],
  ["Other", [["none", "Even"], ["backOut(1.7)", "Overshoots"], ["backIn(1.7)", "Winds up"]]],
];
const easeName = name => { if (name.startsWith("bezier")) return "Own curve"; const [group, own] = EASES.flatMap(([group, all]) => all.map(one => [group, one])).find(([, one]) => one[0] === name) ?? []; return !own ? name : group === "Other" ? own[1] : `${group === "Both" ? "Speeds up, slows down" : group} ${own[1].toLowerCase()}`; };
/** What a new keyframe gets: things start and stop calmly. */
const USUAL_EASE = "power1InOut";

// ---------- The keyframes of an element, with presets resolved, in seconds of the film

/** The bars from the outermost element to this one. */
function barsTo(item) {
  const find = (bars, id) => { for (const bar of list(bars)) { if (bar.id === id) return [bar]; const below = find(bar.inside, id); if (below) return [bar, ...below]; } };
  return find(item.source === "film" ? S.line?.elements : lineScene(item.scene)?.elements, item.id) ?? [];
}
const topOf = item => { const [top] = barsTo(item); return !top || top.id === item.id ? item : { ...item, id: top.id, source: top.source }; };
function windowOf(item) { const { begin, stop } = timesOfItem(item), bar = barsTo(item).at(-1); return bar?.from != null && bar.to > bar.from ? { from: bar.from, to: Math.min(bar.to, stop) } : { from: begin, to: stop }; }

function motionModel(item, given = read(item, "motion"), more) {
  const win = windowOf(item), presets = { ...S.film.template.presets, ...more }, scene = lineScene(item.scene ?? S.sel), cues = sceneOf(scene?.id)?.cues || {}, bar = barsTo(item).at(-1);
  const entries = list(given).map(entry => {
    const preset = entry.preset ? pick(presets[entry.preset]) : null, params = { ...preset?.params, ...entry.with }, number = value => typeof value === "string" ? Number(params[value.slice(1)]) : value;
    const tracks = Object.entries(pick(preset ? preset.tracks : entry.tracks) || {}).map(([prop, keys]) => [prop, list(keys).map(([t, v, ease, bend]) => ({ t: number(t), v: number(v), ease: ease ?? "power1Out", bend: bend ?? null }))]).filter(([, keys]) => keys.length);
    const start = () => {
      const at = entry.at ?? 0;
      if (typeof at === "number") return win.from + at;
      if ("start" in at) return win.from + at.start;
      if ("end" in at) return win.to + at.end;
      if (at.clip) { const clip = scene?.clips.find(clip => clip.id === at.clip); return clip ? clip.from + (at.offset ?? 0) : null; }
      const cue = pick(cues[at.cue]);
      if (typeof cue === "number") return scene.from + cue + (at.offset ?? 0);
      // Only the server knows when a phrase is spoken.
      const [prop, [a, b]] = tracks.find(([, keys]) => keys.length > 1) ?? [null, []], tween = b && bar?.tweens?.find(tween => tween.prop === prop && Math.abs(tween.end - tween.start - b.t + a.t) < 2e-3);
      return tween ? tween.start - a.t : null;
    };
    const from = start(), fit = preset ? preset.fit : entry.fit, stretch = fit === "end" ? Math.max(1e-3, win.to - from) : 1;
    return { entry, id: entry.id, preset: entry.preset ?? null, from, fit, stretch, tracks: from == null ? {} : Object.fromEntries(tracks.map(([prop, keys]) => [prop, keys.map(({ t, v, ease, bend }) => ({ at: from + t * stretch, v, ease, bend }))])) };
  });
  return { item, win, entries, told: [], props: new Set() };
}
const usualOf = (item, prop) => prop === "opacity" || prop === "scale" ? read(item, prop) ?? 1 : prop.startsWith("scale") || prop === "drawn" ? 1 : 0;
/** Only a line can draw itself. */
const hasLine = item => ["path", "rect", "ellipse"].includes(read(item, "kind")) && read(item, "stroke") != null;
const tracksOf = (model, prop) => model.entries.filter(own => own.tracks[prop]?.length).map(own => ({ own, keys: own.tracks[prop] })).sort((a, b) => a.keys[0].at - b.keys[0].at || a.keys.at(-1).at - b.keys.at(-1).at);

function valueAt(model, prop, t) {
  const tracks = tracksOf(model, prop);
  let value = tracks[0]?.keys[0].v ?? usualOf(model.item, prop);
  for (const { own, keys } of tracks) {
    if (t < keys[0].at - 1e-6) break;
    value = keys[0].v;
    for (let i = 1; i < keys.length && t >= keys[i - 1].at; i++) {
      const [a, b] = [keys[i - 1], keys[i]];
      if (t >= b.at - 1e-6) { value = b.v; continue; }
      const share = curve(b.ease)((t - a.at) / (b.at - a.at)), through = throughOf(own, prop, i);
      if (!through) { value = a.v + (b.v - a.v) * share; continue; }
      const along = share * (through.length - 1), n = clamp(Math.floor(along), 0, through.length - 2);
      value = through[n] + (through[n + 1] - through[n]) * (along - n);
    }
  }
  return value;
}
// ---------- Bent paths, laid out as the engine does (`curve` in project/motion.rs)

const cubic = ([a, b, c, d], u) => { const v = 1 - u; return v ** 3 * a + 3 * v * v * u * b + 3 * v * u * u * c + u ** 3 * d; };
const pathThrough = (a, b) => { const straight = (b.v - a.v) / 3, [out, into] = b.bend ?? [straight, -straight]; return [a.v, a.v + out, b.v + into, b.v]; };
const measured = new Map();
/** 65 values at equal distances along the way into a keyframe, or nothing for a straight one. */
function throughOf(own, prop, i) {
  const keys = own.tracks[prop], [a, b] = [keys[i - 1], keys[i]], other = { x: "y", y: "x" }[prop], theirs = other && list(own.tracks[other]), j = theirs ? theirs.findIndex((key, n) => n && Math.abs(key.at - b.at) < 1e-6 && Math.abs(theirs[n - 1].at - a.at) < 1e-6 && key.ease === b.ease) : -1;
  if (!b.bend && !(j > 0 && theirs[j].bend)) return null;
  const mine = pathThrough(a, b), pair = j > 0 ? pathThrough(theirs[j - 1], theirs[j]) : null, key = `${mine}|${pair}`;
  if (measured.has(key)) return measured.get(key);
  const lengths = [0], place = u => [cubic(mine, u), pair ? cubic(pair, u) : 0];
  for (let n = 1; n <= 256; n++) { const p = place((n - 1) / 256), q = place(n / 256); lengths.push(lengths[n - 1] + Math.hypot(p[0] - q[0], p[1] - q[1])); }
  const whole = lengths[256], found = whole > 0 ? [] : null;
  for (let piece = 0, n = 1; found && piece <= 64; piece++) {
    const wanted = whole * piece / 64;
    while (n < 256 && lengths[n] < wanted) n++;
    const step = lengths[n] - lengths[n - 1];
    found.push(cubic(mine, (n - 1 + (step > 0 ? (wanted - lengths[n - 1]) / step : 0)) / 256));
  }
  if (measured.size > 400) measured.clear();
  measured.set(key, found);
  return found;
}
const keyAt = (keys, at) => list(keys).find(key => Math.abs(key.at - at) < near());
/** Both sides of a position get the same moments and curves, or the engine does not take them for one path. */
function pairUp(model, own) {
  ownTracks(model, own);
  model.props.add("x").add("y");
  const times = [...list(own.tracks.x), ...list(own.tracks.y)].map(key => key.at);
  for (const [prop, other] of [["x", "y"], ["y", "x"]]) {
    const lacking = times.filter(at => !keyAt(own.tracks[prop], at)).map(at => ({ at, v: tidy(prop, valueAt(model, prop, at)), ease: keyAt(own.tracks[other], at).ease, bend: null }));
    own.tracks[prop] = [...list(own.tracks[prop]), ...lacking.filter((key, i) => !lacking.slice(0, i).some(one => Math.abs(one.at - key.at) < near()))].sort((a, b) => a.at - b.at);
  }
  for (const key of own.tracks.y) { const twin = keyAt(own.tracks.x, key.at); key.at = twin.at; key.ease = twin.ease; }
}
/** Sets the handles of the way into a keyframe: `[out, in]` as points, or nothing for a straight way. */
function setBend(model, own, at, handles) {
  pairUp(model, own);
  for (const prop of ["x", "y"]) keyAt(own.tracks[prop], at).bend = handles ? handles.map(p => Math.round(p[prop]) + 0) : null;
}
/** The pieces of a position's way, each with both ends and its handles as offsets. */
function piecesOf(model, own) {
  const times = [...new Set(["x", "y"].flatMap(prop => list(own.tracks[prop]).map(key => key.at)))].sort((a, b) => a - b).filter((at, i, all) => !i || at - all[i - 1] > 1e-4), spot = at => ({ at, x: valueAt(model, "x", at), y: valueAt(model, "y", at) });
  return times.slice(1).map((at, i) => {
    const a = spot(times[i]), b = spot(at), keys = { x: keyAt(own.tracks.x, at), y: keyAt(own.tracks.y, at) }, isBent = !!(keys.x?.bend || keys.y?.bend), side = n => ({ x: keys.x?.bend?.[n] ?? (n ? a.x - b.x : b.x - a.x) / 3, y: keys.y?.bend?.[n] ?? (n ? a.y - b.y : b.y - a.y) / 3 });
    return { a, b, out: side(0), into: side(1), isBent, id: keyId("place", own, at) };
  });
}
const isStraight = ({ a, b, out, into }) => { const d = { x: b.x - a.x, y: b.y - a.y }, off = p => Math.abs(p.x * d.y - p.y * d.x) / (Math.hypot(d.x, d.y) || 1); return off(out) < 1 && off(into) < 1; };
/** Whether the way goes through a point without a corner. */
const isSmooth = (before, after) => { if (!before || !after) return false; const p = before.into, q = after.out, m = Math.hypot(p.x, p.y), n = Math.hypot(q.x, q.y); return m > 0.5 && n > 0.5 && (before.isBent || after.isBent) && (p.x * q.x + p.y * q.y) / m / n < -0.9995; };

const MOVES = Object.values(ROWS).flatMap(([, props]) => props);
const stateAt = (model, t) => Object.fromEntries(MOVES.map(prop => [prop, valueAt(model, prop, t)]));

const DIGITS = { drawn: 3, x: 0, y: 0, rotation: 1, blur: 1, opacity: 3, scale: 3, scaleX: 3, scaleY: 3, clipRight: 0, clipBottom: 0 };
const tidy = (prop, value) => { const by = 10 ** (DIGITS[prop] ?? 3); return Math.round(value * by) / by + 0; };
function motionJson(model) {
  return model.entries.filter(own => !own.isChanged || Object.values(own.tracks).some(keys => keys.length)).map(own => {
    if (!own.isChanged) return own.entry;
    const { preset, with: _, tracks: __, fit: ___, ...rest } = own.entry;
    const tracks = MOVES.filter(prop => own.tracks[prop]?.length).map(prop => [prop, own.tracks[prop].map(({ at, v, ease, bend }, i) => [ms((at - own.from) / own.stretch), v, ...(i && (ease !== "power1Out" || bend) ? [ease] : []), ...(i && bend ? [bend] : [])])]);
    return { ...rest, ...(own.fit && { fit: own.fit }), tracks: Object.fromEntries(tracks) };
  });
}

// ---------- Changing them

const near = () => 0.5 / fps();
function ownTracks(model, own) {
  if (own.preset) { model.told.push(nameOf(own.preset)); own.preset = null; }
  own.isChanged = true;
  return own;
}
function handMade(model) {
  let own = model.entries.find(own => own.id === "keys" && own.from != null);
  if (!own) { own = { entry: { id: freeId("keys", new Set(model.entries.map(own => own.id))) }, preset: null, from: model.win.from, stretch: 1, tracks: {}, isChanged: true }; own.id = own.entry.id; model.entries.push(own); }
  return ownTracks(model, own);
}
/** Entries that change one property at the same time become one. */
function untangle(model, own) {
  for (const prop of MOVES) {
    const keys = own.tracks[prop];
    if (!keys?.length) continue;
    const other = tracksOf(model, prop).find(track => track.own !== own && track.keys[0].at < own.tracks[prop].at(-1).at - 1e-6 && track.keys.at(-1).at > own.tracks[prop][0].at + 1e-6);
    if (!other) continue;
    ownTracks(model, other.own);
    for (const [prop, keys] of Object.entries(other.own.tracks)) {
      const mine = own.tracks[prop] ?? [], isTaken = key => mine.some(one => Math.abs(one.at - key.at) < near());
      own.tracks[prop] = [...mine, ...keys.filter(key => !isTaken(key))].sort((a, b) => a.at - b.at);
    }
    other.own.tracks = {};
    return untangle(model, own);
  }
}
/** Moves that followed on from each other still do: what comes before or after takes the new value along. */
function jointed(model, prop, change) {
  const isJoined = (a, b) => Math.abs(a.keys.at(-1).v - b.keys[0].v) < 1e-6, before = tracksOf(model, prop), pairs = before.slice(1).map((track, i) => [before[i], track]).filter(([a, b]) => isJoined(a, b)).map(([a, b]) => [a.own, b.own]);
  const own = change();
  const carry = (track, from, to) => {
    if (Math.abs(from - to) < 1e-6) return;
    ownTracks(model, track.own);
    const isShare = prop === "opacity" || prop.startsWith("scale");
    for (const key of track.keys) key.v = tidy(prop, isShare && Math.abs(from) > 1e-6 ? key.v * to / from : isShare ? key.v : key.v + to - from);
  };
  const now = tracksOf(model, prop), i = now.findIndex(track => track.own === own);
  if (i < 0) return;
  for (let n = i + 1; n < now.length && pairs.some(([a, b]) => a === now[n - 1].own && b === now[n].own); n++) carry(now[n], now[n].keys[0].v, now[n - 1].keys.at(-1).v);
  for (let n = i - 1; n >= 0 && pairs.some(([a, b]) => a === now[n].own && b === now[n + 1].own); n--) carry(now[n], now[n].keys.at(-1).v, now[n + 1].keys[0].v);
}

/** Writes values at a moment. Without keyframes so far, the old value stays at the moment the work started from, `anchor`. */
function putKeys(model, t, values, { ease, anchor } = {}) {
  for (const [prop, given] of Object.entries(values)) {
    const v = tidy(prop, given);
    model.props.add(prop);
    jointed(model, prop, () => {
      const tracks = tracksOf(model, prop), isIn = track => t >= track.keys[0].at - near() && t <= track.keys.at(-1).at + near();
      let own = (tracks.find(track => !track.own.preset && isIn(track)) ?? tracks.find(isIn))?.own;
      if (own) ownTracks(model, own);
      else {
        const old = tracksOf(model, prop).findLast(track => track.keys.at(-1).at < t), begin = Math.max(old?.keys.at(-1).at ?? -Infinity, anchor != null && anchor < t - near() ? anchor : -Infinity);
        const start = begin > -Infinity ? valueAt(model, prop, begin) : null, later = !tracks.length && anchor > t + near() ? valueAt(model, prop, anchor) : null;
        own = handMade(model);
        const keys = own.tracks[prop] ??= [];
        if (!keys.length && start != null) keys.push({ at: begin, v: start, ease: USUAL_EASE });
        if (!keys.length && later != null) keys.push({ at: anchor, v: later, ease: USUAL_EASE });
      }
      const keys = own.tracks[prop], here = keys.find(key => Math.abs(key.at - t) < near());
      if (here) { here.v = v; if (ease) here.ease = ease; }
      else {
        const i = keys.findIndex(key => key.at > t), next = keys[i], added = { at: t, v, ease: ease ?? next?.ease ?? USUAL_EASE, bend: null };
        // A point on a bent way divides it: both halves keep their shape.
        if (i > 0 && next.bend) { const [a, b, c, d] = pathThrough(keys[i - 1], next), u = curve(next.ease)((t - keys[i - 1].at) / (next.at - keys[i - 1].at)), mix = (p, q) => p + (q - p) * u, p = mix(a, b), q = mix(b, c), w = mix(c, d), m = mix(p, q), n = mix(q, w), at = mix(m, n); added.bend = [Math.round(p - a), Math.round(m - at)]; next.bend = [Math.round(n - at), Math.round(w - d)]; }
        keys.splice(i < 0 ? keys.length : i, 0, added);
      }
      untangle(model, own);
      return own;
    });
  }
}
/** One keyframe of a row: all its properties at one time of one entry. */
const keyId = (row, own, at) => `${row}|${own.id}|${Math.round(at * 1000)}`;
function eachKey(model, ids, work) {
  for (const own of model.entries) for (const [prop, keys] of Object.entries(own.tracks)) {
    const chosen = keys.filter(key => ids.has(keyId(rowOf(prop), own, key.at)));
    if (chosen.length) { model.props.add(prop); work(own, prop, chosen); }
  }
}
function shiftKeys(model, ids, by) {
  const found = new Set(), changed = new Set();
  eachKey(model, ids, (own, prop, chosen) => {
    ownTracks(model, own);
    changed.add(own);
    for (const key of chosen) { key.at += by; found.add(keyId(rowOf(prop), own, key.at)); }
    own.tracks[prop] = own.tracks[prop].filter(key => chosen.includes(key) || !chosen.some(one => Math.abs(one.at - key.at) < near())).sort((a, b) => a.at - b.at);
  });
  for (const own of changed) untangle(model, own);
  return found;
}
const dropKeys = (model, ids) => eachKey(model, ids, (own, prop, chosen) => {
  ownTracks(model, own);
  const keys = own.tracks[prop];
  // The handles at the ends stay when a point between them goes.
  for (const key of chosen) { const i = keys.indexOf(key), next = keys[i + 1]; if (i > 0 && next && (key.bend || next.bend)) next.bend = [pathThrough(keys[i - 1], key)[1] - keys[i - 1].v, pathThrough(key, next)[2] - next.v]; keys.splice(i, 1); }
});

/** Changes the keyframes of an element in one edit. */
function editKeys(item, label, change, { after, base } = {}) {
  let told = [];
  return tryTo(() => {
    const model = motionModel(item);
    change(model);
    told = [...new Set(model.told)];
    const motion = motionJson(model), next = motion.length ? motion : undefined;
    if (same(next, list(read(item, "motion")).length ? read(item, "motion") : undefined)) return null;
    return motionWrites(item, next, model.props.has("x") || model.props.has("y"));
  }, label, after, base).then(seq => { if (seq && told.length) toast(`${told.join(" and ")} ${told.length > 1 ? "are" : "is"} made of own keyframes now, so that the moves fit together.`, null, "info"); return seq; });
}
/** Distances fit one picture shape, so other formats keep the moves they have. */
const motionWrites = (item, motion, isPlaced) => writes(item, { motion }, isPlaced ? ["motion"] : []);

const pickedKeys = () => S.pick?.kind === "element" ? S.keys : new Set();
/** The moments and values of what is selected on the lanes. */
function chosenKeys(item = S.pick, ids = pickedKeys()) {
  const found = new Map();
  if (item?.kind !== "element" || !ids.size) return [];
  eachKey(motionModel(item), ids, (own, prop, chosen) => {
    for (const key of chosen) { const id = keyId(rowOf(prop), own, key.at), one = found.get(id) ?? { id, row: rowOf(prop), own, at: key.at, ease: key.ease, isFirst: own.tracks[prop][0] === key, values: {} }; one.values[prop] = key.v; found.set(id, one); }
  });
  return [...found.values()].sort((a, b) => a.at - b.at);
}
function deleteKeys() {
  const ids = new Set(S.keys), n = ids.size;
  return editKeys(S.pick, n > 1 ? "Delete keyframes" : "Delete the keyframe", model => dropKeys(model, ids), { after: () => S.keys.clear() })
    .then(seq => seq && toast(`Deleted ${plural(n, "keyframe")}`, ["Undo", () => takeBack(steps().find(step => step.active.includes(seq)))], "info"));
}
function copyKeys() {
  const all = chosenKeys(), first = all[0]?.at;
  S.clip = { kind: "keys", keys: all.map(({ at, values, ease }) => ({ by: at - first, values, ease })) };
  toast(`Copied ${plural(all.length, "keyframe")}. Ctrl V puts them at the playhead, also on another layer.`, null, "info");
}
function pasteKeys() {
  const { keys } = S.clip, item = S.pick, t = S.t;
  if (item?.kind !== "element") return toast("Select the layer that gets the keyframes first.");
  const found = new Set();
  editKeys(item, "Paste keyframes", model => {
    for (const { by, values, ease } of keys) putKeys(model, t + by, values, { ease });
    for (const own of model.entries) for (const [prop, all] of Object.entries(own.tracks)) for (const key of all) if (keys.some(({ by, values }) => prop in values && Math.abs(t + by - key.at) < near())) found.add(keyId(rowOf(prop), own, key.at));
  }, { after: () => { S.keys = found; } });
}

// ---------- The state “Animate”

function toggleAnimate() {
  S.anim = S.anim ? null : { from: S.t };
  render();
}
const isAnimating = item => !!S.anim && item?.kind === "element";
/** Where the first move starts: the last keyframe before the playhead, or where Animate was turned on. */
function anchorFor(item, t = S.t) {
  const times = motionModel(item).entries.filter(own => !own.preset).flatMap(own => Object.values(own.tracks).flat()).map(key => key.at).filter(at => at < t - near());
  const from = S.anim?.key === barKey(item) || !S.anim?.key ? S.anim?.from : null;
  if (from == null) return times.length ? Math.max(...times) : null;
  return from < t - near() ? Math.max(from, ...times) : times.length ? Math.max(...times) : from;
}
const keyValues = (item, values, label, base) => { const t = S.t, anchor = anchorFor(item, t); return editKeys(item, label, model => putKeys(model, t, values, { anchor }), { base }); };

/** Holds the present values at the playhead: of one row, or of every row that moves. */
function keyHere(item = S.pick, only) {
  if (item?.kind !== "element") return toast("Select a layer first, then add a keyframe.");
  const model = motionModel(item), t = S.t, moving = Object.keys(ROWS).filter(row => ROWS[row][1].some(prop => tracksOf(model, prop).length)), rows = only ? [only] : moving.length ? moving : ["place"];
  if (t < model.win.from - near() || t > model.win.to + near()) return toast(`Move the playhead to where ${item.id} shows first.`);
  const values = Object.fromEntries(rows.flatMap(row => propsIn(model, row).map(prop => [prop, valueAt(model, prop, t)])));
  editKeys(item, "Add a keyframe", model => putKeys(model, t, values));
}
/** The properties of a row that are in use; a new row starts with its first one, or both sides of a position. */
const propsIn = (model, row) => { const used = ROWS[row][1].filter(prop => tracksOf(model, prop).length); return row === "place" ? ["x", "y"] : used.length ? used : [ROWS[row][1][0]]; };

/** All moments with a keyframe, with those of presets. */
const momentsOf = (model, row) => [...new Set(model.entries.flatMap(own => Object.entries(own.tracks).filter(([prop]) => !row || rowOf(prop) === row).flatMap(([, keys]) => keys.map(key => Math.round(key.at * 1000)))))].sort((a, b) => a - b).map(n => n / 1000);

/** Plays what is selected over and over: the chosen keyframes, or the whole move, with a little time around it. */
function loopMove() {
  if (S.loop) return stop();
  const item = S.pick;
  if (item?.kind === "cut") { const { at, length } = joinOf(item); return loopRange(at - 0.7, at + length + 0.7); }
  if (item?.kind !== "element") return toast("Select a layer that moves, or a cut. Then this plays it over and over.");
  const chosen = chosenKeys().map(key => key.at), model = motionModel(item), all = chosen.length > 1 ? chosen : momentsOf(model);
  if (!all.length) return loopRange(Math.max(model.win.from - 0.3, S.t - 1), Math.min(model.win.to + 0.3, S.t + 1.5));
  loopRange(Math.max(0, all[0] - 0.3), all.at(-1) + 0.5);
}

// ---------- The rows on the timeline

const ROW = 24;
function dragKeys(e, item, id, ids) {
  const isMore = e.shiftKey || e.ctrlKey || e.metaKey, chosen = new Set(isMore ? [...S.keys, ...ids] : S.keys.has(id) ? S.keys : ids), base = S.film.revision, pps = zoom();
  const model = motionModel(item), times = chosenKeys(item, chosen).map(key => key.at), others = momentsOf(model).filter(at => !times.some(own => Math.abs(own - at) < 2e-3)), sticky = [...edges(), ...others];
  let by = 0;
  follow(e, {
    scroller: $("lanes"),
    click: () => { if (isMore && S.keys.has(id)) S.keys.delete(id); else if (isMore) S.keys = chosen; else { S.keys = new Set(ids); if (ids.length === 1) seek(times[0], true); } render(); },
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const stuck = stick(times.map(t => t + dx / pps), sticky, e);
      by = clamp(dx / pps + stuck.by, model.win.from - times[0], model.win.to - times.at(-1));
      S.keys = chosen;
      tryLive(() => { const model = motionModel(item); shiftKeys(model, chosen, by); return motionWrites(item, motionJson(model), model.props.has("x") || model.props.has("y")); });
      S.live = { keys: { ids: chosen, by }, guide: stuck.guide, tip: times.length > 1 ? `${times.length} keyframes, ${by >= 0 ? "+" : "−"}${Math.abs(by).toFixed(2)} s` : `keyframe at ${short(times[0] + by)}` };
      paint();
    },
    end: () => {
      if (Math.abs(by) < 1e-3) { S.live = null; endLive(false); return; }
      delete S.live.guide; delete S.live.tip;
      let found = chosen;
      editKeys(item, times.length > 1 ? "Move keyframes" : "Move the keyframe", model => { found = shiftKeys(model, chosen, by); }, { base, after: () => { S.keys = found; } }).then(seq => { if (!seq) { S.live = null; render(); } });
    },
  });
}

/** Moves a preset in time, or changes how long it takes. */
function dragPreset(e, item, own, edge) {
  const pps = zoom(), base = S.film.revision, all = Object.values(own.tracks).flat().map(key => key.at), from = Math.min(...all), to = Math.max(...all), isOut = atEnd(own.entry), seconds = motionTime(own.entry);
  let by = 0;
  const moved = () => writes(item, { motion: list(read(item, "motion")).map(entry => entry.id !== own.id ? entry : edge ? { ...entry, ...(isOut && edge === "from" && { at: { end: ms(entry.at.end + by) } }), with: { ...entry.with, time: ms(seconds + (edge === "to" ? by : -by)) } } : { ...entry, at: movedAnchor(entry.at, by) }) });
  const rect = e.currentTarget.getBoundingClientRect();
  follow(e, {
    scroller: $("lanes"),
    click: () => { S.keys.clear(); openPop({ kind: "preset", id: own.id }, rect); },
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const t = edge === "to" ? to : from, stuck = stick([t + dx / pps], edges(), e), win = windowOf(item);
      by = clamp(dx / pps + stuck.by, edge ? edge === "to" ? 1 / fps() - seconds : -Infinity : win.from - from, edge ? edge === "from" ? seconds - 1 / fps() : Infinity : win.to - to);
      tryLive(moved);
      S.live = { preset: { id: own.id, by, edge }, guide: stuck.guide, tip: edge ? `${nameOf(own.preset)}, ${(to - from + (edge === "to" ? by : -by)).toFixed(2)} s` : `${nameOf(own.preset)} at ${short(from + by)}` };
      paint();
    },
    end: () => {
      if (Math.abs(by) < 1e-3) { S.live = null; return; }
      act(moved, "Change the motion", null, base);
    },
  });
}
const movedAnchor = (at, by) => !isObject(at) ? ms((at ?? 0) + by) : "end" in at ? { end: ms(at.end + by) } : "start" in at ? { start: ms(at.start + by) } : { ...at, offset: ms((at.offset ?? 0) + by) };

/** Turns a preset into keyframes that can be changed one by one. It keeps what its times count from. */
const freePreset = (item, id) => editKeys(item, "Turn into keyframes", model => { const own = model.entries.find(own => own.id === id); ownTracks(model, own); model.told = []; Object.keys(own.tracks).forEach(prop => model.props.add(prop)); model.props.delete("x"); model.props.delete("y"); }, { after: () => { S.pop = null; } });

const giveEase = (model, ids, ease) => eachKey(model, ids, (own, prop, chosen) => { ownTracks(model, own); for (const key of chosen) key.ease = ease; });
/** Shows a curve while its handles are dragged. */
function tryEase(item, ids, ease) {
  S.trialEase = ease && { ids, ease };
  if (ease) tryLive(() => trialOps(item)); else endLive(true);
}
const setEase = (item, ids, ease) => editKeys(item, "Change the curve", model => giveEase(model, ids, ease));

/** The shapes a stretch of the path can have, seen in the direction of the move. `side` says how far each handle bows to the left. */
const SHAPES = [["Straight", null, "M4 15H44"], ["Arc left", [0.35, 0.35], "M4 22C16 2 32 2 44 22"], ["Arc right", [-0.35, -0.35], "M4 8C16 28 32 28 44 8"], ["S-curve", [0.45, -0.45], "M4 15C16 -8 32 38 44 15"]];
const shapeHandles = ({ a, b }, side) => { const d = { x: b.x - a.x, y: b.y - a.y }, left = { x: d.y, y: -d.x }; return side && [{ x: d.x / 3 + left.x * side[0], y: d.y / 3 + left.y * side[0] }, { x: -d.x / 3 + left.x * side[1], y: -d.y / 3 + left.y * side[1] }]; };
const hasShape = (piece, side) => side ? piece.isBent && shapeHandles(piece, side).every((p, i) => { const own = [piece.out, piece.into][i]; return Math.hypot(p.x - own.x, p.y - own.y) < 2; }) : !piece.isBent;
/** The stretches of the path that these keyframes end, or all of them. */
const stretches = (model, ids) => model.entries.flatMap(own => piecesOf(model, own).map(piece => ({ ...piece, own: own.id }))).filter(piece => !ids?.size || ids.has(piece.id));

function viewPathShapes(item, ids, { isShort } = {}) {
  const pieces = stretches(motionModel(item), ids);
  if (!pieces.length) return null;
  const set = side => editKeys(item, side ? "Bend the path" : "Straighten the path", model => { for (const piece of stretches(model, ids)) setBend(model, ownOf(model, piece.own), piece.b.at, shapeHandles(piece, side)); });
  return h("div", { key: "path", class: "pathshapes", role: "group", "aria-label": "Path" }, h("h3", { class: "lab" }, "Path", h("span", { class: "soft" }, " the line it moves along")),
    h("div", null, SHAPES.map(([name, side, d]) => h("button", { key: name, class: "shape", "aria-pressed": String(pieces.every(piece => hasShape(piece, side))), onclick: () => set(side) }, h("svg", { viewBox: "0 0 48 30", "aria-hidden": "true" }, h("path", { d }), h("circle", { cx: 4, cy: +/M4 (\d+)/.exec(d)[1], r: 2.5 }), h("circle", { cx: 44, cy: +/(\d+)$/.exec(d.replace("H44", "H44 15"))[1], r: 2.5 })), h("span", null, name)))),
    !isShort && h("p", { class: "soft" }, "Or drag the round grip on the picture for any other shape.", pieces.length === 1 && [" ", h("button", { class: "link", title: "Double click on the point does the same", onclick: () => turnCorner(item, pieces[0].own, pieces[0].b.at) }, "Round or sharp corner at its end")]));
}

const curvePath = (name, w, height, from = 0, to = 1) => { const f = curve(name), at = p => height - (f(p) * (to - from) + from) * height; return Array.from({ length: 25 }, (_, i) => `${i ? "L" : "M"}${(i / 24 * w).toFixed(1)} ${at(i / 24).toFixed(1)}`).join(""); };

function viewKeyRows(item, isAll, depth = 1) {
  const model = trialModel(item, true), live = S.live, pps = zoom(), t = S.t, isMine = isSame(item, S.pick), chosen = isMine ? S.keys : new Set(), rows = Object.keys(ROWS).filter(row => ROWS[row][1].some(prop => tracksOf(model, prop).length) || (isAll || S.anim && isMine) && row !== "cut" && (row !== "drawn" || hasLine(item)));
  const x = at => (at * pps).toFixed(1);
  return rows.map((row, n) => {
    const [name, props] = ROWS[row], moments = momentsOf(model, row), here = moments.find(at => Math.abs(at - t) < near()), before = moments.findLast(at => at < t - near()), after = moments.find(at => at > t + near()), kids = [];
    for (const own of model.entries) {
      const used = props.filter(prop => own.tracks[prop]?.length);
      if (!used.length) continue;
      const times = [...new Set(used.flatMap(prop => own.tracks[prop].map(key => Math.round(key.at * 1000))))].sort((a, b) => a - b).map(n => n / 1000);
      if (own.preset) {
        const moved = live?.preset?.id === own.id ? live.preset : null, from = times[0] + (moved && moved.edge !== "to" ? moved.by : 0), to = times.at(-1) + (moved && moved.edge !== "from" ? moved.by : 0), isOut = atEnd(own.entry), hasTime = motionTime(own.entry) != null;
        kids.push(h("div", { key: `p-${own.id}`, class: "kpreset", role: "button", tabindex: "0", "aria-label": `Motion ${nameOf(own.preset)}, ${short(from)} to ${short(to)}. Press Enter to change it.`, title: S.isDragging ? null : `${nameOf(own.preset)}: drag to move it, drag its end to make it longer, click for more`, style: `left:${x(from)}px;width:${Math.max(8, (to - from) * pps).toFixed(1)}px`,
          onpointerdown: e => { e.stopPropagation(); if (e.button) return; if (!isMine) choose(item); dragPreset(e, item, own, e.target.dataset.edge); }, onkeydown: e => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); openPop({ kind: "preset", id: own.id }, e.currentTarget.getBoundingClientRect()); } } },
          h("i", { class: "kend", style: "left:0" }), h("i", { class: "kend", style: "left:100%" }), (to - from) * pps > 56 && h("span", null, nameOf(own.preset)), hasTime && h("b", { class: `edge ${isOut ? "from" : "to"}`, "data-edge": isOut ? "from" : "to" })));
        continue;
      }
      const ids = times.map(at => keyId(row, own, at)), put = i => times[i] + (isMine && live?.keys?.ids.has(ids[i]) ? live.keys.by : 0), prop = used[0];
      for (let i = 1; i < times.length; i++) {
        const key = used.map(prop => own.tracks[prop].find(key => Math.abs(key.at - times[i]) < 1e-3)).find(Boolean), a = Math.min(put(i - 1), put(i)), wide = Math.abs(put(i) - put(i - 1)) * pps, isOn = S.pop?.kind === "ease" && S.pop.ids.includes(ids[i]);
        kids.push(h("button", { key: `s-${ids[i]}`, class: "kseg", "data-on": isOn, "aria-label": row === "place" ? `Path and speed to ${short(times[i])}: ${easeName(key.ease)}` : `${name}: ${easeName(key.ease)}. Change the curve.`, title: S.isDragging ? null : row === "place" ? `Click to bend the path or to change the speed (${easeName(key.ease).toLowerCase()})` : `${easeName(key.ease)}. Click to choose another curve.`, style: `left:${x(a)}px;width:${wide.toFixed(1)}px`,
          onpointerdown: e => { e.stopPropagation(); }, onclick: e => { const rect = e.currentTarget.getBoundingClientRect(); if (!isMine) choose(item); openPop({ kind: "ease", ids: [ids[i]] }, rect); } },
          h("svg", { viewBox: "0 0 100 16", preserveAspectRatio: "none", "aria-hidden": "true" }, h("path", { d: curvePath(key.ease, 100, 16, 0.18, 0.82) }))));
      }
      times.forEach((at, i) => kids.push(h("b", { key: `k-${ids[i]}`, class: "kf", role: "button", tabindex: "0", "aria-pressed": String(chosen.has(ids[i])), "data-here": Math.abs(at - t) < near(), "aria-label": `${name} keyframe at ${short(at)}${tellValue(model, row, at)}`, title: S.isDragging ? null : `${name} at ${short(at)}${tellValue(model, row, at)}`, style: `left:${x(put(i))}px`,
        onpointerdown: e => { e.stopPropagation(); if (e.button) return; if (!isMine) choose(item); dragKeys(e, item, ids[i], [ids[i]]); },
        oncontextmenu: e => { e.preventDefault(); e.stopPropagation(); if (!isMine) choose(item); if (!S.keys.has(ids[i])) S.keys = new Set([ids[i]]); const rect = e.currentTarget.getBoundingClientRect(); openMenu([["Copy", copyKeys, "Ctrl C"], ["Paste at the playhead", pasteAny, "Ctrl V", !S.clip], ["Delete", deleteKeys, "Del"], null, ["Speed and path…", () => openPop({ kind: "ease", ids: [...S.keys] }, rect), null, times.indexOf(at) === 0], ["Go there", () => seek(at, true)], ["Play it in a loop", loopMove, "Shift Space"]], e.clientX, e.clientY); },
        onkeydown: e => {
          const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
          if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); S.keys = new Set(e.shiftKey ? [...S.keys, ids[i]] : [ids[i]]); seek(at, true); }
          else if (by && !e.repeat && !S.busy) { e.preventDefault(); e.stopPropagation(); let found; editKeys(item, "Move the keyframe", model => { found = shiftKeys(model, new Set([ids[i]]), by / fps()); }, { after: () => { S.keys = found; } }).then(() => document.querySelector('.kf[aria-pressed="true"]')?.focus()); }
        } })));
    }
    const step = (sign, label, to) => h("button", { class: "icon bare tiny", disabled: to == null, "aria-label": `${label} keyframe of ${name}`, title: `${label} keyframe`, onclick: () => seek(to, true) }, icon(sign));
    return lane("keys", `keys-${barKey(item)}-${row}`, ROW, [row === "cut" ? h("i", { class: "twisty" }) : h("button", { class: "icon bare tiny watch", "data-on": moments.length > 0, "aria-pressed": String(moments.length > 0), "aria-label": moments.length ? `Take all keyframes of ${name} away` : `Start to animate ${name}`, title: moments.length ? "Takes the keyframes away and keeps this value" : "Keeps keyframes of this value from now on", onclick: () => toggleWatch(item, row) }, icon("watch")), h("span", { class: "cut grow" }, name), h("span", { class: "values" }, viewValues(item, row, model)), step("back", "Previous", before),
      h("button", { class: "icon bare tiny kadd", "data-on": here != null, "aria-label": here != null ? `Delete the ${name} keyframe here` : `Add a ${name} keyframe here`, title: here != null ? "Delete the keyframe at the playhead" : "Add a keyframe at the playhead", onclick: () => {
        if (here == null) return keyHere(item, row);
        const ids = new Set(model.entries.filter(own => !own.preset).map(own => keyId(row, own, here)));
        editKeys(item, "Delete the keyframe", model => dropKeys(model, ids));
      } }, icon("key")), step("next", "Next", after)],
    [h("i", { key: "win", class: "kwin", style: `left:${x(model.win.from)}px;width:${((model.win.to - model.win.from) * pps).toFixed(1)}px` }), kids],
    { class: "lane moves", style: `height:${ROW}px;--depth:${depth}`, "data-last": n === rows.length - 1 });
  });
}
function tellValue(model, row, at) {
  const v = prop => valueAt(model, prop, at);
  return `: ${{ place: () => `${tidy("x", v("x"))}, ${tidy("y", v("y"))} px`, scale: () => `${Math.round(v("scale") * v("scaleX") * 100)}%`, rotation: () => `${tidy("rotation", v("rotation"))}°`, opacity: () => `${Math.round(v("opacity") * 100)}%`, blur: () => `${tidy("blur", v("blur"))} px`, drawn: () => `${Math.round(v("drawn") * 100)}%`, cut: () => `${v("clipRight")}, ${v("clipBottom")} px` }[row]()}`;
}

// ---------- The small window for a choice at the pointer

function openPop(pop, rect) { S.pop = { ...pop, x: rect.left + rect.width / 2, y: rect.top, bottom: rect.bottom, item: S.pick }; render(); setTimeout(() => ($("pop").querySelector("[aria-pressed=true], [aria-checked=true]") ?? $("pop").querySelector("button"))?.focus({ preventScroll: true })); }
const closePop = () => { S.pop = null; render(); };
addEventListener("pointerdown", e => { if (S.pop && !e.target.closest("#pop")) closePop(); }, true);
$("pop").onkeydown = e => {
  if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closePop(); $("lanes")?.focus({ preventScroll: true }); }
  const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -5, ArrowDown: 5 }[e.key];
  if (!by || !e.target.closest(".ease, .kind")) return;
  const all = [...$("pop").querySelectorAll(".ease, .kind")], next = all[clamp(all.indexOf(e.target) + by, 0, all.length - 1)];
  e.preventDefault();
  e.stopPropagation();
  next?.focus();
};

function viewEases(current, set, tryIt) {
  return [EASES.map(([group, all]) => h("div", { key: group, class: "easerow", role: "group", "aria-label": group }, h("span", { class: "soft" }, group), h("div", null, all.map(([name, label]) => h("button", { key: name, class: "ease", "aria-pressed": String(name === current), "aria-label": easeName(name), title: easeName(name), onclick: () => set(name) },
    h("svg", { viewBox: "-3 -7 46 34", "aria-hidden": "true" }, h("path", { class: "axis", d: "M0 20H40M0 0H40" }), h("path", { d: curvePath(name, 40, 20) })), h("span", null, label))),
    group === "Other" && h("button", { key: "own", class: "ease ownstart", "aria-pressed": String(!!handlesOf(current)), title: "Your own curve, starting from the one that is chosen", onclick: () => handlesOf(current) || set(`bezier(${nearHandles(current)})`) }, h("svg", { viewBox: "-3 -7 46 34", "aria-hidden": "true" }, h("path", { class: "axis", d: "M0 20H40M0 0H40" }), h("path", { d: "M0 20C22 20 14 0 40 0" }), h("path", { class: "arm", d: "M0 20H22M40 0H14" }), h("circle", { cx: 22, cy: 20, r: 3 }), h("circle", { cx: 14, cy: 0, r: 3 })), h("span", null, "Own"))))), viewOwnCurve(current, set, tryIt)];
}
/** An own curve: two handles on a graph of time and way. */
function viewOwnCurve(current, set, tryIt = () => {}) {
  const isOwn = !!handlesOf(current), W = 220, H = 96, low = -0.5, high = 1.5, x = v => v * W, y = v => (high - v) / (high - low) * H;
  if (!isOwn) return null;
  const now = S.curve ?? handlesOf(current), name = `bezier(${now})`;
  const drag = (e, n) => {
    e.preventDefault(); e.stopPropagation();
    const box = e.currentTarget.closest("svg").getBoundingClientRect();
    follow(e, { click: () => {}, cancel: () => { S.curve = null; tryIt(null); },
      move: ({ e }) => { const next = [...now], round = v => Math.round(v * 100) / 100; next[n] = round(clamp((e.clientX - box.left) / box.width, 0, 1)); next[n + 1] = round(clamp(high - (e.clientY - box.top) / box.height * (high - low), low, high)); if (e.shiftKey) next[n + 1] = Math.round(next[n + 1]); S.curve = next; tryIt(`bezier(${next})`); render(); },
      end: () => { const next = S.curve; Promise.resolve(next && set(`bezier(${next})`)).then(() => { S.curve = null; tryIt(null); render(); }); } });
  };
  const nudge = (e, n) => { const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key]; if (!by || S.busy) return; e.preventDefault(); e.stopPropagation(); const next = [...now]; next[n] = clamp(Math.round((next[n] + by[0] * 0.05) * 100) / 100, 0, 1); next[n + 1] = clamp(Math.round((next[n + 1] + by[1] * 0.05) * 100) / 100, low, high); set(`bezier(${next})`); };
  const grip = (n, ax, ay) => [h("path", { key: `l${n}`, class: "arm", d: `M${x(ax)} ${y(ay)}L${x(now[n])} ${y(now[n + 1])}` }), h("circle", { key: `h${n}`, class: "armend", cx: x(now[n]), cy: y(now[n + 1]), r: 6, tabindex: "0", role: "slider", "aria-label": n ? "Handle at the end" : "Handle at the start", "aria-valuetext": `${now[n]}, ${now[n + 1]}`, onpointerdown: e => drag(e, n), onkeydown: e => nudge(e, n) })];
  return h("div", { key: "own", class: "easerow own" }, h("span", { class: "soft" }, "Own curve"), h("svg", { class: "graph", viewBox: `-8 -8 ${W + 16} ${H + 16}` }, h("path", { class: "axis", d: `M0 ${y(0)}H${W}M0 ${y(1)}H${W}M0 0V${H}M${W} 0V${H}` }), h("path", { class: "shape", d: Array.from({ length: 61 }, (_, i) => `${i ? "L" : "M"}${x(i / 60).toFixed(1)} ${y(curve(name)(i / 60)).toFixed(1)}`).join("") }), grip(0, 0, 0), grip(2, 1, 1)),
    h("p", { class: "soft num" }, `Across is time, up is the way. ${now.join(", ")}`));
}
function viewPop() {
  const { kind, item, ids, id } = S.pop, model = item?.kind === "element" && isThere(item) ? motionModel(item) : null;
  if (kind === "ease" && model) {
    const keys = chosenKeys(item, new Set(ids)), current = keys[0]?.ease;
    if (!keys.length) return null;
    return [h("header", { key: "head", class: "pophead" }, h("b", null, keys[0].row === "place" ? "Path and speed" : "How it changes"), h("button", { class: "bare", title: "Play it over and over (Shift Space)", onclick: loopMove }, icon(S.loop ? "pause" : "loop"), S.loop ? "Stop" : "Loop"), iconButton("x", "Close", { onclick: closePop })),
      keys[0].row === "place" && viewPathShapes(item, new Set(ids)),
      h("h3", { key: "speed", class: "lab" }, "Speed", h("span", { class: "soft" }, " how fast it goes along the way")),
      viewEases(current, ease => setEase(item, new Set(ids), ease), ease => tryEase(item, new Set(ids), ease))];
  }
  if (kind === "preset" && model) {
    const own = model.entries.find(own => own.id === id), side = own && atEnd(own.entry) ? "out" : "in";
    if (!own?.preset) return null;
    return [h("header", { key: "head", class: "pophead" }, h("b", null, nameOf(own.preset)), h("button", { class: "bare", onclick: loopMove }, icon(S.loop ? "pause" : "loop"), S.loop ? "Stop" : "Loop"), iconButton("x", "Close", { onclick: closePop })),
      h("p", { key: "about", class: "soft" }, "A ready motion of the template. Its parts can be changed one by one once it is made of keyframes."),
      h("div", { key: "acts", class: "acts" }, h("button", { class: "main", onclick: () => freePreset(item, id) }, icon("key"), "Turn into keyframes"), h("button", { onclick: () => { S.pop = null; act(() => writes(item, { motion: ((rest = list(read(item, "motion")).filter(entry => entry.id !== id)) => rest.length ? rest : undefined)() }), "Remove the motion"); } }, icon("bin"), "Remove"))];
  }
  if (kind === "join") return viewJoinPop();
  if (kind === "scene") return [h("header", { key: "head", class: "pophead" }, h("b", null, S.pop.after ? `New scene after ${S.pop.after}` : "The first scene"), iconButton("x", "Close", { onclick: closePop })), h("ul", { key: "list", class: "layouts" }, viewSceneKinds(S.pop.after))];
  if (kind === "drop") return viewDropPop();
  if (kind === "output") return viewOutputPop();
  if (kind === "menu") return viewMenu();
  if (kind === "color") return viewColorPop();
  if (kind === "pauses") return viewPausePop();
  return null;
}

// ---------- On the picture

/** The matrix of an element's box in another state of its motion. */
function matrixIn(box, state) {
  const [ox, oy] = read(itemOfBox(box), "origin") ?? [box.w / 2, box.h / 2], px = box.x + ox, py = box.y + oy, turn = (read(itemOfBox(box), "rotation") ?? 0) + state.rotation;
  return outerOf(box).multiply(new DOMMatrix().translate(px + state.x, py + state.y).rotate(turn).scale(state.scale * state.scaleX, state.scale * state.scaleY).translate(-px, -py));
}
/** Where the middle of an element is, in pixels of the film. */
function middleIn(box, state) {
  const [ox, oy] = read(itemOfBox(box), "origin") ?? [box.w / 2, box.h / 2];
  return point(outerOf(box), box.x + ox + state.x, box.y + oy + state.y);
}
/** The keyframes as they will be when the pointer lets go. */
function trialModel(item, isLane) {
  const model = motionModel(item);
  if (S.trialEase) giveEase(model, S.trialEase.ids, S.trialEase.ease);
  if (S.trialBend) S.trialBend(model);
  if (S.trial && !isLane) putKeys(model, S.trial.at, S.trial.values, { anchor: S.trial.anchor });
  return model;
}

// ---------- Bending the path, as with a pen tool

const ownOf = (model, id) => model.entries.find(own => own.id === id);
/** After a click on a point of the path, whatever lies there gets the second one of a double click. */
function isSecondClick(e) {
  const way = S.lastPress?.way && e.timeStamp - S.lastPress.at < 500 && Math.hypot(e.clientX - S.lastPress.x, e.clientY - S.lastPress.y) < 6 && S.lastPress.way;
  if (!way) return false;
  S.lastPress = null;
  way();
  return true;
}
/** Shows a change of the handles, and writes it when the pointer lets go. */
function followBend(e, item, id, at, change) {
  const base = S.film.revision, chosen = keyId("place", { id }, at);
  e.stopPropagation();
  e.preventDefault();
  follow(e, {
    click: last => { if (isSecondClick(e)) return; S.keys = new Set([chosen]); openPop({ kind: "ease", ids: [chosen] }, { left: last.clientX, width: 0, top: last.clientY - 8, bottom: last.clientY + 8 }); },
    cancel: () => { endLive(false); S.trialBend = S.move = null; },
    move: held => {
      const make = change(held);
      S.trialBend = model => make(model, ownOf(model, id));
      tryLive(() => trialOps(item));
      S.move = { tip: "bends the path", isPath: true };
      paint();
    },
    end: () => {
      const make = S.trialBend;
      S.move = null;
      if (make) editKeys(item, "Bend the path", make, { base, after: () => { S.keys = new Set([chosen]); } }).then(() => { S.trialBend = null; render(); });
    },
  });
}
/** The line itself follows the pointer: both handles share the way, depending on where it was taken. */
function dragWay(e, box, item, id, piece, rest) {
  const start = inFilm(e);
  // Close to the middle of the element a drag is meant for the element, unless the grip was taken.
  if (e.button || rest && Math.hypot(start.x - rest.x, start.y - rest.y) * scaleOfFrame() < 24) return;
  const back = outerOf(box).inverse(), film = middleIn(box, { x: 0, y: 0 }), here = turnOnly(back, start.x - film.x, start.y - film.y), way = prop => [piece.a[prop], piece.a[prop] + piece.out[prop], piece.b[prop] + piece.into[prop], piece.b[prop]];
  const u = clamp(Array.from({ length: 101 }, (_, i) => i / 100).map(u => ({ u, far: Math.hypot(cubic(way("x"), u) - here.x, cubic(way("y"), u) - here.y) })).sort((a, b) => a.far - b.far)[0].u, 0.08, 0.92);
  const share = u <= 1 / 6 ? 0 : u <= 0.5 ? ((6 * u - 1) / 2) ** 3 / 2 : u <= 5 / 6 ? (1 - ((6 * (1 - u) - 1) / 2) ** 3) / 2 + 0.5 : 1, first = (1 - share) / (3 * u * (1 - u) ** 2), second = share / (3 * u * u * (1 - u));
  followBend(e, item, id, piece.b.at, ({ dx, dy }) => {
    const k = scaleOfFrame(), by = turnOnly(back, dx / k, dy / k);
    return (model, own) => setBend(model, own, piece.b.at, [{ x: piece.out.x + by.x * first, y: piece.out.y + by.y * first }, { x: piece.into.x + by.x * second, y: piece.into.y + by.y * second }]);
  });
}
/** Moves one handle. On a round point the other side turns along, unless Alt is held. */
function dragBend(e, box, item, id, at, side) {
  const model = motionModel(item), pieces = piecesOf(model, ownOf(model, id)), i = pieces.findIndex(piece => Math.abs(piece.b.at - at) < near()), piece = pieces[i], other = side === "out" ? pieces[i - 1] : pieces[i + 1], isRound = side === "out" ? isSmooth(other, piece) : isSmooth(piece, other), back = outerOf(box).inverse();
  followBend(e, item, id, at, ({ dx, dy, e }) => {
    const k = scaleOfFrame(), by = turnOnly(back, dx / k, dy / k), moved = { x: piece[side].x + by.x, y: piece[side].y + by.y }, own = side === "out" ? [moved, piece.into] : [piece.out, moved];
    return (model, entry) => {
      setBend(model, entry, at, own);
      if (!isRound || e.altKey) return;
      const old = side === "out" ? other.into : other.out, long = Math.hypot(old.x, old.y), size = Math.hypot(moved.x, moved.y) || 1, turned = { x: -moved.x / size * long, y: -moved.y / size * long };
      setBend(model, entry, other.b.at, side === "out" ? [other.out, turned] : [turned, other.into]);
    };
  });
}
/** Makes the way go round a point, or gives it a sharp corner. */
function turnCorner(item, id, at) {
  const label = "Change the corner";
  return editKeys(item, label, model => {
    const own = ownOf(model, id), pieces = piecesOf(model, own), i = pieces.findIndex(piece => Math.abs(piece.b.at - at) < near()), before = pieces[i], after = i < 0 ? pieces.find(piece => Math.abs(piece.a.at - at) < near()) : pieces[i + 1], isRound = isSmooth(before, after) || !(before && after) && (before ?? after)?.isBent && !isStraight(before ?? after);
    const third = (p, q) => ({ x: (q.x - p.x) / 3, y: (q.y - p.y) / 3 }), line = before && after ? { x: after.b.x - before.a.x, y: after.b.y - before.a.y } : null, long = line ? Math.hypot(line.x, line.y) || 1 : 1, size = piece => Math.hypot(piece.b.x - piece.a.x, piece.b.y - piece.a.y) / 3;
    const put = (piece, handles) => setBend(model, own, piece.b.at, isStraight({ ...piece, out: handles[0], into: handles[1] }) ? null : handles);
    if (before) put(before, [before.out, isRound || !line ? third(before.b, before.a) : { x: -line.x / long * size(before), y: -line.y / long * size(before) }]);
    if (after) put(after, [isRound || !line ? third(after.a, after.b) : { x: line.x / long * size(after), y: line.y / long * size(after) }, after.into]);
    // At an end there is only one side: it bows out a little.
    if (!line && !isRound) { const piece = before ?? after, d = { x: piece.b.x - piece.a.x, y: piece.b.y - piece.a.y }, up = { x: d.y / 4, y: -d.x / 4 }, one = before ? [piece.out, { x: -d.x / 3 + up.x, y: -d.y / 3 + up.y }] : [{ x: d.x / 3 + up.x, y: d.y / 3 + up.y }, piece.into]; setBend(model, own, piece.b.at, one); }
  }, { after: () => { S.keys = new Set([keyId("place", { id }, at)]); } });
}

/** Alt and a click on the element where one of its points is: the corner there changes. */
function cornerHere(place) {
  const box = boxForPick(), item = S.pick, model = box && motionModel(item), own = model?.entries.find(own => !own.preset && ["x", "y"].some(prop => keyAt(own.tracks[prop], S.t))), middle = own && middleIn(box, stateNow(box));
  if (!own || Math.hypot(place.x - middle.x, place.y - middle.y) * scaleOfFrame() > 24) return false;
  turnCorner(item, own.id, S.t);
  return true;
}

function dragPathKey(e, box, item, key) {
  e.stopPropagation();
  e.preventDefault();
  const base = S.film.revision, turn = outerOf(box).inverse(), at0 = { x: valueAt(motionModel(item), "x", key.at), y: valueAt(motionModel(item), "y", key.at) };
  let values = null;
  follow(e, {
    // The second click of two meets the element, which is at this point by then.
    click: () => {
      if (isSecondClick(e)) return;
      S.lastPress = { at: e.timeStamp, x: e.clientX, y: e.clientY, way: () => turnCorner(item, key.own, key.at) };
      S.keys = new Set([key.id]);
      seek(key.at, true);
    },
    cancel: () => { endLive(false); S.trial = null; S.move = null; },
    move: ({ dx, dy, e }) => {
      const k = scaleOfFrame();
      let x = dx / k, y = dy / k;
      if (e.shiftKey) Math.abs(x) > Math.abs(y) ? y = 0 : x = 0;
      const own = turnOnly(turn, x, y);
      values = { x: Math.round(at0.x + own.x), y: Math.round(at0.y + own.y) };
      S.trial = { at: key.at, values };
      tryLive(() => trialOps(item));
      S.move = { tip: `${short(key.at)}: ${values.x}, ${values.y}`, isPath: true };
      paint();
    },
    end: () => {
      S.move = null;
      if (!values) return;
      editKeys(item, "Move the keyframe", model => putKeys(model, key.at, values), { base, after: () => { S.keys = new Set([key.id]); } }).then(() => { S.trial = null; render(); });
    },
  });
}

/** The way of the selected element with its keyframes, and where it is at the keyframes around the playhead. */
function viewMoves(k, box) {
  const item = S.pick, lines = [], kids = [], isBusy = S.move && !S.move.isPath;
  if (!box || S.writing) return { lines, kids };
  const model = trialModel(item), moments = momentsOf(model);
  if (!moments.length) return { lines, kids };
  const t = S.t, tracks = [...tracksOf(model, "x"), ...tracksOf(model, "y")], first = Math.min(...tracks.map(track => track.keys[0].at)), last = Math.max(...tracks.map(track => track.keys.at(-1).at));
  const rest = middleIn(box, stateNow(box)), spot = at => middleIn(box, stateAt(model, at)), to = p => `${(p.x * k).toFixed(1)} ${(p.y * k).toFixed(1)}`;
  if (tracks.length && last > first) {
    const n = clamp(Math.round((last - first) * fps()), 2, 240), dots = Array.from({ length: n + 1 }, (_, i) => spot(first + (last - first) * i / n));
    const long = dots.reduce((sum, p, i) => i ? sum + Math.hypot(p.x - dots[i - 1].x, p.y - dots[i - 1].y) : 0, 0) * k;
    if (long > 3) {
      const origin = middleIn(box, { x: 0, y: 0 }), outer = outerOf(box), film = p => { const by = turnOnly(outer, p.x, p.y); return { x: origin.x + by.x, y: origin.y + by.y }; }, plus = (p, q) => ({ x: p.x + q.x, y: p.y + q.y });
      const all = model.entries.map(own => ({ own, pieces: piecesOf(model, own) })), way = all.flatMap(({ pieces }) => pieces.map((piece, i) => `${i ? "" : `M${to(film(piece.a))}`}${piece.isBent ? `C${to(film(plus(piece.a, piece.out)))} ${to(film(plus(piece.b, piece.into)))} ${to(film(piece.b))}` : `L${to(film(piece.b))}`}`)).join("");
      lines.push(h("path", { key: "way-under", class: "way under", d: way }), h("path", { key: "way", class: "way", d: way }));
      const isBentYet = all.some(({ pieces }) => pieces.some(piece => piece.isBent));
      let isTold = isBentYet || !!S.trialBend;
      for (const { own, pieces } of all) pieces.forEach((piece, i) => {
        const from = film(piece.a), end = film(piece.b), p1 = film(plus(piece.a, piece.out)), p2 = film(plus(piece.b, piece.into)), smooth = { a: isSmooth(pieces[i - 1], piece), b: isSmooth(piece, pieces[i + 1]) };
        lines.push(h("path", { key: `grab-${piece.id}`, class: "waygrab", d: `M${to(from)}C${to(p1)} ${to(p2)} ${to(end)}`, onpointerdown: e => dragWay(e, box, item, own.id, piece, rest) }));
        // A grip in the middle of every stretch says that it can be bent; it keeps clear of the element itself.
        const wayAt = u => ({ x: cubic([from.x, p1.x, p2.x, end.x], u), y: cubic([from.y, p1.y, p2.y, end.y], u) }), now = middleIn(box, stateNow(box)), far = p => Math.hypot(p.x - now.x, p.y - now.y) * k, u = [0.5, 0.35, 0.65, 0.2, 0.8].find(u => far(wayAt(u)) > 30), grip = u != null && wayAt(u);
        if (grip && Math.hypot(end.x - from.x, end.y - from.y) * k > 48) {
          kids.push(h("b", { key: `g-${piece.id}`, class: "waygrip", role: "button", tabindex: "0", "aria-label": `Bend the path before ${short(piece.b.at)}. Press Enter for the shapes.`, title: S.isDragging ? null : "Drag to bend the path", style: `left:${grip.x * k}px;top:${grip.y * k}px`, onpointerdown: e => dragWay(e, box, item, own.id, piece, null), onkeydown: e => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); e.stopPropagation(); openPop({ kind: "ease", ids: [piece.id] }, e.currentTarget.getBoundingClientRect()); } } }));
          if (!isTold && !S.isDragging) { isTold = true; kids.push(h("span", { key: "bend-hint", class: "wayhint", style: `left:${grip.x * k}px;top:${grip.y * k + 14}px` }, "Drag to bend the path")); }
        }
        if (!piece.isBent) return;
        lines.push(h("path", { key: `arms-${piece.id}`, class: "wayarm", d: `M${to(from)}L${to(p1)}M${to(end)}L${to(p2)}` }));
        for (const [side, p, isIt] of [["out", p1, smooth.a], ["into", p2, smooth.b]]) kids.push(h("b", { key: `h-${side}-${piece.id}`, class: "wayhandle", title: S.isDragging ? null : `Bends the path. ${isIt ? "Alt makes a corner." : ""}`, style: `left:${p.x * k}px;top:${p.y * k}px`, onpointerdown: e => dragBend(e, box, item, own.id, piece.b.at, side) }));
      });
      // One dot per frame: far apart where it is fast.
      if (long / n > 4) lines.push(h("path", { key: "dots", class: "waydots", d: dots.map(p => `M${to(p)}h.01`).join("") }));
      for (const own of model.entries) {
        const times = [...new Set(["x", "y"].flatMap(prop => list(own.tracks[prop]).map(key => Math.round(key.at * 1000))))].map(n => n / 1000);
        for (const at of times) {
          // Where the element is right now, a drag is meant for the element.
          const p = spot(at), id = keyId("place", own, at), isHere = Math.abs(at - t) < near() || Math.hypot(p.x - rest.x, p.y - rest.y) * k < 24;
          if (own.preset) { kids.push(h("i", { key: `w-${id}`, class: "waykey fixed", style: `left:${p.x * k}px;top:${p.y * k}px` })); continue; }
          kids.push(h("b", { key: `w-${id}`, class: "waykey", "data-here": isHere, "data-on": S.keys.has(id), title: S.isDragging ? null : `Keyframe at ${short(at)}. Drag to move it, click to go there, double click for a round or a sharp corner.`, style: `left:${p.x * k}px;top:${p.y * k}px`, onpointerdown: isHere ? null : e => e.altKey ? (e.stopPropagation(), e.preventDefault(), turnCorner(item, own.id, at)) : dragPathKey(e, box, item, { id, at, own: own.id }) }));
        }
      }
    }
  }
  if (isBusy) return { lines, kids };
  for (const [name, at] of [["before", moments.findLast(at => at < t - near())], ["after", moments.find(at => at > t + near())]]) {
    if (at == null || at < model.win.from - 1e-3 || at > model.win.to + 1e-3) continue;
    const state = stateAt(model, at), shape = { matrix: matrixIn(box, state), x: box.x, y: box.y, w: box.w, h: box.h }, now = shapeOf(box), far = cornersOf(shape).some((p, i) => Math.hypot(p.x - cornersOf(now)[i].x, p.y - cornersOf(now)[i].y) * k > 3);
    if (!far) continue;
    // Of a picture the file is shown, of a text the last picture, which has nothing else in its place.
    const src = ["image", "svg", "video"].includes(box.kind) && read(item, "src"), url = src && thumbOf(src, read(item, "in") ?? 0, 320), faint = clamp(state.opacity * 0.4, 0.08, 0.4);
    if (url) kids.unshift(h("div", { key: `ghost-${name}`, class: "ghost", style: `width:${box.w * k}px;height:${box.h * k}px;border-radius:${(Number(read(item, "radius") ?? read(item, "clip")) || 0) * k}px;transform:${cssOf(shape, k)};opacity:${faint};background:url(${url}) center / cover` }));
    else if (box.kind === "text" && stillUrl && box.seen && !$("still").hidden) kids.unshift(viewCutout(`ghost-${name}`, "ghost", box, shape, k, faint));
    lines.push(h("path", { key: `at-${name}`, class: "around", d: pathOf(cornersOf(shape), k) }));
    const top = boundsOf(cornersOf(shape));
    kids.push(h("span", { key: `when-${name}`, class: "when num", style: `left:${top.l * k}px;top:${top.b * k + 3}px` }, short(at)));
  }
  return { lines, kids };
}

/** Goes to the keyframe before or after the playhead. */
function toKey(by) {
  if (S.pick?.kind !== "element") return toast("Select a layer that moves first.");
  const all = momentsOf(motionModel(S.pick)), next = by < 0 ? all.findLast(at => at < S.t - near()) : all.find(at => at > S.t + near());
  if (next != null) seek(next, true);
}

// ---------- In the properties

const MOVE_FIELDS = [["x", "Moved across", { unit: "px" }], ["y", "Moved down", { unit: "px" }], ["scale", "Scale", { unit: "%", factor: 100, least: 0, step: 5 }], ["rotation", "Turned by", { unit: "°" }], ["opacity", "Opacity", { unit: "%", factor: 100, least: 0, most: 100, step: 5 }], ["blur", "Blur", { unit: "px", least: 0 }]];

/** The values of the motion at the playhead. Changing one writes a keyframe there. */
function viewMotionNow(item) {
  const model = motionModel(item), chosen = chosenKeys(item), t = chosen.length === 1 ? chosen[0].at : S.t, isIn = t >= model.win.from - near() && t <= model.win.to + near();
  const here = momentsOf(model).some(at => Math.abs(at - t) < near()), last = chosen.length ? chosen.filter(key => !key.isFirst) : [], frame = Math.round(t * fps());
  if (!isIn) return h("p", { key: "keys", class: "note" }, `${item.id} does not show at the playhead.`);
  return h("section", { key: "keys", class: "keybox" }, h("h3", { class: "lab" }, icon("key"), chosen.length > 1 ? `${chosen.length} keyframes selected` : `${here ? "Keyframe" : "New keyframe"} at ${short(t)}`),
    chosen.length < 2 && h("div", { class: "pair" }, MOVE_FIELDS.map(([prop, label, rest]) => {
      const now = () => valueAt(motionModel(item), prop, t);
      return numberField(label, { path: `keys/${barKey(item)}/${prop}/${frame}`, value: tidy(prop, now()), look: () => tidy(prop, now()), ops: value => { const model = motionModel(item); putKeys(model, t, { [prop]: value }, { anchor: anchorFor(item, t) }); return motionWrites(item, motionJson(model), prop === "x" || prop === "y"); }, ...rest });
    })),
    last.length > 0 && h("div", { class: "f" }, h("span", { class: "lab" }, "How it gets there"), last[0].row === "place" && viewPathShapes(item, S.keys), viewEases(last[0].ease, ease => setEase(item, S.keys, ease), ease => tryEase(item, S.keys, ease))),
    h("div", { class: "acts" }, h("button", { onclick: () => loopMove() }, icon("loop"), S.loop ? "Stop" : "Play in a loop"), chosen.length > 0 && h("button", { onclick: deleteKeys }, icon("bin"), "Delete")));
}
