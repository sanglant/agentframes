"use strict";

// ---------- Keyframes: what moves, when, and how

/** The rows below a layer. Both sides of a position are one row, because one drag on the picture changes them together. */
const ROWS = {
  place: ["Position", ["x", "y"]], scale: ["Scale", ["scale", "scaleX", "scaleY"]], rotation: ["Rotation", ["rotation"]],
  opacity: ["Opacity", ["opacity"]], blur: ["Blur", ["blur"]], cut: ["Cut off", ["clipRight", "clipBottom"]],
};
const rowOf = prop => Object.keys(ROWS).find(row => ROWS[row][1].includes(prop));

/** The curves of the engine (`Ease::apply` in model.rs). */
const power = n => p => p ** n, turned = f => p => 1 - f(1 - p), both = f => p => p < 0.5 ? f(p * 2) / 2 : 1 - f(2 - p * 2) / 2;
const expo = p => 2 ** (10 * (p - 1)) * p + p ** 6 * (1 - p), sine = p => 1 - Math.cos(p * Math.PI / 2), backing = over => p => p * p * ((over + 1) * p - over);
const CURVES = { none: p => p, expoIn: expo, expoOut: turned(expo), sineIn: sine, sineOut: turned(sine), sineInOut: p => (1 - Math.cos(p * Math.PI)) / 2, back2Out: turned(backing(2)) };
for (const n of [1, 2, 3]) Object.assign(CURVES, { [`power${n}In`]: power(n + 1), [`power${n}Out`]: turned(power(n + 1)), [`power${n}InOut`]: both(power(n + 1)) });
function curve(name) {
  if (CURVES[name]) return CURVES[name];
  const [, way, over] = /^back(In|Out)\((.+)\)$/.exec(name) ?? [];
  return !way ? CURVES.power1Out : way === "In" ? backing(Number(over)) : turned(backing(Number(over)));
}
const EASES = [
  ["Slows down", [["sineOut", "Gently"], ["power1Out", "Softly"], ["power2Out", "Clearly"], ["power3Out", "Strongly"], ["expoOut", "Sharply"]]],
  ["Speeds up", [["sineIn", "Gently"], ["power1In", "Softly"], ["power2In", "Clearly"], ["power3In", "Strongly"], ["expoIn", "Sharply"]]],
  ["Both", [["sineInOut", "Gently"], ["power1InOut", "Softly"], ["power2InOut", "Clearly"], ["power3InOut", "Strongly"]]],
  ["Other", [["none", "Even"], ["backOut(1.7)", "Overshoots"], ["backIn(1.7)", "Winds up"]]],
];
const easeName = name => { const [group, own] = EASES.flatMap(([group, all]) => all.map(one => [group, one])).find(([, one]) => one[0] === name) ?? []; return !own ? name : group === "Other" ? own[1] : `${group === "Both" ? "Speeds up, slows down" : group} ${own[1].toLowerCase()}`; };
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
    const tracks = Object.entries(pick(preset ? preset.tracks : entry.tracks) || {}).map(([prop, keys]) => [prop, list(keys).map(([t, v, ease]) => ({ t: number(t), v: number(v), ease: ease ?? "power1Out" }))]).filter(([, keys]) => keys.length);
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
    return { entry, id: entry.id, preset: entry.preset ?? null, from, fit, stretch, tracks: from == null ? {} : Object.fromEntries(tracks.map(([prop, keys]) => [prop, keys.map(({ t, v, ease }) => ({ at: from + t * stretch, v, ease }))])) };
  });
  return { item, win, entries, told: [], props: new Set() };
}
const usualOf = (item, prop) => prop === "opacity" || prop === "scale" ? read(item, prop) ?? 1 : prop.startsWith("scale") ? 1 : 0;
const tracksOf = (model, prop) => model.entries.filter(own => own.tracks[prop]?.length).map(own => ({ own, keys: own.tracks[prop] })).sort((a, b) => a.keys[0].at - b.keys[0].at || a.keys.at(-1).at - b.keys.at(-1).at);

function valueAt(model, prop, t) {
  const tracks = tracksOf(model, prop);
  let value = tracks[0]?.keys[0].v ?? usualOf(model.item, prop);
  for (const { keys } of tracks) {
    if (t < keys[0].at - 1e-6) break;
    value = keys[0].v;
    for (let i = 1; i < keys.length && t >= keys[i - 1].at; i++) {
      const [a, b] = [keys[i - 1], keys[i]];
      value = t >= b.at - 1e-6 ? b.v : a.v + (b.v - a.v) * curve(b.ease)((t - a.at) / (b.at - a.at));
    }
  }
  return value;
}
const MOVES = Object.values(ROWS).flatMap(([, props]) => props);
const stateAt = (model, t) => Object.fromEntries(MOVES.map(prop => [prop, valueAt(model, prop, t)]));

const DIGITS = { x: 0, y: 0, rotation: 1, blur: 1, opacity: 3, scale: 3, scaleX: 3, scaleY: 3, clipRight: 0, clipBottom: 0 };
const tidy = (prop, value) => { const by = 10 ** (DIGITS[prop] ?? 3); return Math.round(value * by) / by + 0; };
function motionJson(model) {
  return model.entries.filter(own => !own.isChanged || Object.values(own.tracks).some(keys => keys.length)).map(own => {
    if (!own.isChanged) return own.entry;
    const { preset, with: _, tracks: __, fit: ___, ...rest } = own.entry;
    const tracks = MOVES.filter(prop => own.tracks[prop]?.length).map(prop => [prop, own.tracks[prop].map(({ at, v, ease }, i) => [ms((at - own.from) / own.stretch), v, ...(i && ease !== "power1Out" ? [ease] : [])])]);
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
      else { const i = keys.findIndex(key => key.at > t), next = keys[i]; keys.splice(i < 0 ? keys.length : i, 0, { at: t, v, ease: ease ?? next?.ease ?? USUAL_EASE }); }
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
const dropKeys = (model, ids) => eachKey(model, ids, (own, prop, chosen) => { ownTracks(model, own); own.tracks[prop] = own.tracks[prop].filter(key => !chosen.includes(key)); });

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
    cancel: () => { S.live = null; },
    move: ({ dx, e }) => {
      const stuck = stick(times.map(t => t + dx / pps), sticky, e);
      by = clamp(dx / pps + stuck.by, model.win.from - times[0], model.win.to - times.at(-1));
      S.keys = chosen;
      S.live = { keys: { ids: chosen, by }, guide: stuck.guide, tip: times.length > 1 ? `${times.length} keyframes, ${by >= 0 ? "+" : "−"}${Math.abs(by).toFixed(2)} s` : `keyframe at ${short(times[0] + by)}` };
      paint();
    },
    end: () => {
      if (Math.abs(by) < 1e-3) { S.live = null; return; }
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
  const rect = e.currentTarget.getBoundingClientRect();
  follow(e, {
    scroller: $("lanes"),
    click: () => { S.keys.clear(); openPop({ kind: "preset", id: own.id }, rect); },
    cancel: () => { S.live = null; },
    move: ({ dx, e }) => {
      const t = edge === "to" ? to : from, stuck = stick([t + dx / pps], edges(), e), win = windowOf(item);
      by = clamp(dx / pps + stuck.by, edge ? edge === "to" ? 1 / fps() - seconds : -Infinity : win.from - from, edge ? edge === "from" ? seconds - 1 / fps() : Infinity : win.to - to);
      S.live = { preset: { id: own.id, by, edge }, guide: stuck.guide, tip: edge ? `${nameOf(own.preset)}, ${(to - from + (edge === "to" ? by : -by)).toFixed(2)} s` : `${nameOf(own.preset)} at ${short(from + by)}` };
      paint();
    },
    end: () => {
      if (Math.abs(by) < 1e-3) { S.live = null; return; }
      act(() => writes(item, { motion: list(read(item, "motion")).map(entry => entry.id !== own.id ? entry : edge ? { ...entry, ...(isOut && edge === "from" && { at: { end: ms(entry.at.end + by) } }), with: { ...entry.with, time: ms(seconds + (edge === "to" ? by : -by)) } } : { ...entry, at: movedAnchor(entry.at, by) }) }), "Change the motion", null, base);
    },
  });
}
const movedAnchor = (at, by) => !isObject(at) ? ms((at ?? 0) + by) : "end" in at ? { end: ms(at.end + by) } : "start" in at ? { start: ms(at.start + by) } : { ...at, offset: ms((at.offset ?? 0) + by) };

/** Turns a preset into keyframes that can be changed one by one. It keeps what its times count from. */
const freePreset = (item, id) => editKeys(item, "Turn into keyframes", model => { const own = model.entries.find(own => own.id === id); ownTracks(model, own); model.told = []; Object.keys(own.tracks).forEach(prop => model.props.add(prop)); model.props.delete("x"); model.props.delete("y"); }, { after: () => { S.pop = null; } });

const curvePath = (name, w, height, from = 0, to = 1) => { const f = curve(name), at = p => height - (f(p) * (to - from) + from) * height; return Array.from({ length: 25 }, (_, i) => `${i ? "L" : "M"}${(i / 24 * w).toFixed(1)} ${at(i / 24).toFixed(1)}`).join(""); };

function viewKeyRows(item) {
  const model = motionModel(item), live = S.live, pps = zoom(), t = S.t, rows = Object.keys(ROWS).filter(row => ROWS[row][1].some(prop => tracksOf(model, prop).length) || S.anim && row !== "cut");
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
          onpointerdown: e => { e.stopPropagation(); dragPreset(e, item, own, e.target.dataset.edge); }, onkeydown: e => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); e.stopPropagation(); openPop({ kind: "preset", id: own.id }, e.currentTarget.getBoundingClientRect()); } } },
          h("i", { class: "kend", style: "left:0" }), h("i", { class: "kend", style: "left:100%" }), (to - from) * pps > 56 && h("span", null, nameOf(own.preset)), hasTime && h("b", { class: `edge ${isOut ? "from" : "to"}`, "data-edge": isOut ? "from" : "to" })));
        continue;
      }
      const ids = times.map(at => keyId(row, own, at)), put = i => times[i] + (live?.keys?.ids.has(ids[i]) ? live.keys.by : 0), prop = used[0];
      for (let i = 1; i < times.length; i++) {
        const key = used.map(prop => own.tracks[prop].find(key => Math.abs(key.at - times[i]) < 1e-3)).find(Boolean), a = Math.min(put(i - 1), put(i)), wide = Math.abs(put(i) - put(i - 1)) * pps, isOn = S.pop?.kind === "ease" && S.pop.ids.includes(ids[i]);
        kids.push(h("button", { key: `s-${ids[i]}`, class: "kseg", "data-on": isOn, "aria-label": `${name}: ${easeName(key.ease)}. Change the curve.`, title: S.isDragging ? null : `${easeName(key.ease)}. Click to choose another curve.`, style: `left:${x(a)}px;width:${wide.toFixed(1)}px`,
          onpointerdown: e => { e.stopPropagation(); }, onclick: e => openPop({ kind: "ease", ids: [ids[i]] }, e.currentTarget.getBoundingClientRect()) },
          h("svg", { viewBox: "0 0 100 16", preserveAspectRatio: "none", "aria-hidden": "true" }, h("path", { d: curvePath(key.ease, 100, 16, 0.18, 0.82) }))));
      }
      times.forEach((at, i) => kids.push(h("b", { key: `k-${ids[i]}`, class: "kf", role: "button", tabindex: "0", "aria-pressed": String(S.keys.has(ids[i])), "data-here": Math.abs(at - t) < near(), "aria-label": `${name} keyframe at ${short(at)}${tellValue(model, row, at)}`, title: S.isDragging ? null : `${name} at ${short(at)}${tellValue(model, row, at)}`, style: `left:${x(put(i))}px`,
        onpointerdown: e => { e.stopPropagation(); if (!e.button) dragKeys(e, item, ids[i], [ids[i]]); },
        onkeydown: e => {
          const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
          if (e.key === "Enter" || e.key === " ") { e.preventDefault(); e.stopPropagation(); S.keys = new Set(e.shiftKey ? [...S.keys, ids[i]] : [ids[i]]); seek(at, true); }
          else if (by && !e.repeat && !S.busy) { e.preventDefault(); e.stopPropagation(); let found; editKeys(item, "Move the keyframe", model => { found = shiftKeys(model, new Set([ids[i]]), by / fps()); }, { after: () => { S.keys = found; } }).then(() => document.querySelector('.kf[aria-pressed="true"]')?.focus()); }
        } })));
    }
    const step = (sign, label, to) => h("button", { class: "icon bare tiny", disabled: to == null, "aria-label": `${label} keyframe of ${name}`, title: `${label} keyframe`, onclick: () => seek(to, true) }, icon(sign));
    return lane("keys", `keys-${row}`, ROW, [h("span", { class: "cut grow" }, name), step("back", "Previous", before),
      h("button", { class: "icon bare tiny kadd", "data-on": here != null, "aria-label": here != null ? `Delete the ${name} keyframe here` : `Add a ${name} keyframe here`, title: here != null ? "Delete the keyframe at the playhead" : "Add a keyframe at the playhead", onclick: () => {
        if (here == null) return keyHere(item, row);
        const ids = new Set(model.entries.filter(own => !own.preset).map(own => keyId(row, own, here)));
        editKeys(item, "Delete the keyframe", model => dropKeys(model, ids));
      } }, icon("key")), step("next", "Next", after)],
    [h("i", { key: "win", class: "kwin", style: `left:${x(model.win.from)}px;width:${((model.win.to - model.win.from) * pps).toFixed(1)}px` }), kids, !kids.length && t >= model.win.from && t < model.win.to && h("span", { key: "hint", class: "hint soft", style: `left:${Math.max(8, t * pps + 10).toFixed(0)}px` }, { place: "Move it on the picture", scale: "Drag a corner on the picture", rotation: "Turn it on the picture", opacity: "Change the opacity in the properties", blur: "Change the blur in the properties" }[row])],
    { class: "lane moves", "data-last": n === rows.length - 1 });
  });
}
function tellValue(model, row, at) {
  const v = prop => valueAt(model, prop, at);
  return `: ${{ place: () => `${tidy("x", v("x"))}, ${tidy("y", v("y"))} px`, scale: () => `${Math.round(v("scale") * v("scaleX") * 100)}%`, rotation: () => `${tidy("rotation", v("rotation"))}°`, opacity: () => `${Math.round(v("opacity") * 100)}%`, blur: () => `${tidy("blur", v("blur"))} px`, cut: () => `${v("clipRight")}, ${v("clipBottom")} px` }[row]()}`;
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

function viewEases(current, set) {
  return EASES.map(([group, all]) => h("div", { key: group, class: "easerow", role: "group", "aria-label": group }, h("span", { class: "soft" }, group), h("div", null, all.map(([name, label]) => h("button", { key: name, class: "ease", "aria-pressed": String(name === current), "aria-label": easeName(name), title: easeName(name), onclick: () => set(name) },
    h("svg", { viewBox: "-3 -7 46 34", "aria-hidden": "true" }, h("path", { class: "axis", d: "M0 20H40M0 0H40" }), h("path", { d: curvePath(name, 40, 20) })), h("span", null, label))))));
}
function viewPop() {
  const { kind, item, ids, id } = S.pop, model = item?.kind === "element" && isThere(item) ? motionModel(item) : null;
  if (kind === "ease" && model) {
    const keys = chosenKeys(item, new Set(ids)), current = keys[0]?.ease;
    if (!keys.length) return null;
    return [h("header", { key: "head", class: "pophead" }, h("b", null, "How it moves"), h("button", { class: "bare", title: "Play it over and over (L)", onclick: loopMove }, icon(S.loop ? "pause" : "loop"), S.loop ? "Stop" : "Loop"), iconButton("x", "Close", { onclick: closePop })),
      viewEases(current, ease => editKeys(item, "Change the curve", model => eachKey(model, new Set(ids), (own, prop, chosen) => { ownTracks(model, own); for (const key of chosen) key.ease = ease; })))];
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
function trialModel(item) {
  const model = motionModel(item);
  if (S.trial) putKeys(model, S.trial.at, S.trial.values, { anchor: S.trial.anchor });
  return model;
}

function dragPathKey(e, box, item, key) {
  e.stopPropagation();
  e.preventDefault();
  const base = S.film.revision, turn = outerOf(box).inverse(), at0 = { x: valueAt(motionModel(item), "x", key.at), y: valueAt(motionModel(item), "y", key.at) };
  let values = null;
  follow(e, {
    click: () => { S.keys = new Set([key.id]); seek(key.at, true); },
    cancel: () => { S.trial = null; S.move = null; },
    move: ({ dx, dy, e }) => {
      const k = scaleOfFrame();
      let x = dx / k, y = dy / k;
      if (e.shiftKey) Math.abs(x) > Math.abs(y) ? y = 0 : x = 0;
      const own = turnOnly(turn, x, y);
      values = { x: Math.round(at0.x + own.x), y: Math.round(at0.y + own.y) };
      S.trial = { at: key.at, values };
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
      lines.push(h("path", { key: "way-under", class: "way under", d: `M${dots.map(to).join("L")}` }), h("path", { key: "way", class: "way", d: `M${dots.map(to).join("L")}` }));
      // One dot per frame: far apart where it is fast.
      if (long / n > 4) lines.push(h("path", { key: "dots", class: "waydots", d: dots.map(p => `M${to(p)}h.01`).join("") }));
      for (const own of model.entries) {
        const times = [...new Set(["x", "y"].flatMap(prop => list(own.tracks[prop]).map(key => Math.round(key.at * 1000))))].map(n => n / 1000);
        for (const at of times) {
          // Where the element is right now, a drag is meant for the element.
          const p = spot(at), id = keyId("place", own, at), isHere = Math.abs(at - t) < near() || Math.hypot(p.x - rest.x, p.y - rest.y) * k < 24;
          if (own.preset) { kids.push(h("i", { key: `w-${id}`, class: "waykey fixed", style: `left:${p.x * k}px;top:${p.y * k}px` })); continue; }
          kids.push(h("b", { key: `w-${id}`, class: "waykey", "data-here": isHere, "data-on": S.keys.has(id), title: S.isDragging ? null : `Keyframe at ${short(at)}. Drag to move it, click to go there.`, style: `left:${p.x * k}px;top:${p.y * k}px`, onpointerdown: isHere ? null : e => dragPathKey(e, box, item, { id, at }) }));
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
    last.length > 0 && h("div", { class: "f" }, h("span", { class: "lab" }, "How it gets there"), viewEases(last[0].ease, ease => editKeys(item, "Change the curve", model => eachKey(model, S.keys, (own, prop, all) => { ownTracks(model, own); for (const key of all) key.ease = ease; })))),
    h("div", { class: "acts" }, h("button", { onclick: () => loopMove() }, icon("loop"), S.loop ? "Stop" : "Play in a loop"), chosen.length > 0 && h("button", { onclick: deleteKeys }, icon("bin"), "Delete")));
}
