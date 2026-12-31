"use strict";

// ---------- Numbers that can be dragged sideways, typed, or worked out

/** Works out a sum such as `1920/2+40`. A sum that begins with an operator goes on from the value that is there. */
function sumOf(text, now = 0) {
  const raw = String(text).trim().replace(/,/g, ".").replace(/[×x]/g, "*").replace(/÷/g, "/").replace(/−/g, "-").replace(/[%°]|px|dB|s$/g, "").replace(/\s+/g, ""), all = /^[*/]/.test(raw) ? `${now}${raw}` : raw;
  let i = 0;
  const wrong = () => { throw new Error("Write a number or a sum, such as 1920/2."); };
  const atom = () => {
    if (all[i] === "-") { i++; return -atom(); }
    if (all[i] === "+") { i++; return atom(); }
    if (all[i] === "(") { i++; const value = sum(); if (all[i++] !== ")") wrong(); return value; }
    const found = /^\d*\.?\d+/.exec(all.slice(i)) ?? wrong();
    i += found[0].length;
    return Number(found[0]);
  };
  const product = () => { let value = atom(); while ("*/".includes(all[i] ?? " ")) value = all[i++] === "*" ? value * atom() : value / atom(); return value; };
  const sum = () => { let value = product(); while ("+-".includes(all[i] ?? " ")) value = all[i++] === "+" ? value + product() : value - product(); return value; };
  if (!all) wrong();
  const value = sum();
  return i === all.length && Number.isFinite(value) ? value : wrong();
}
/** Follows a pointer over a number: a pixel is a step, with Shift ten, with Alt a tenth. */
function dragNumber(e, { value, step = 1, least = -Infinity, most = Infinity, digits = 0, live, commit, click }) {
  const round = v => { const by = 10 ** digits; return clamp(Math.round(v * by) / by, least, most) + 0; };
  let now = value, at = e.clientX, sum = 0;
  e.preventDefault();
  e.stopPropagation();
  document.documentElement.classList.add("scrubbing");
  follow(e, {
    click: () => { document.documentElement.classList.remove("scrubbing"); click?.(); },
    cancel: () => { document.documentElement.classList.remove("scrubbing"); S.scrub = null; endLive(false); },
    move: ({ e }) => { sum += (e.clientX - at) * step * (e.shiftKey ? 10 : e.altKey ? 0.1 : 1); at = e.clientX; now = round(value + sum); live(now); },
    end: () => { document.documentElement.classList.remove("scrubbing"); if (now === round(value)) { S.scrub = null; endLive(false); return; } Promise.resolve(commit(now)).then(() => { S.scrub = null; render(); }); },
  });
}
function viewNumber({ key, value, unit = "", digits = 0, label, set, ...rest }) {
  const shown = S.scrub?.key === key ? S.scrub.value : value, text = `${+Number(shown).toFixed(digits)}`;
  const done = (e, isKept) => { if (S.editing !== key) return; S.editing = null; const raw = e.target.value; if (!isKept || raw.trim() === text) return render(); try { const next = clamp(sumOf(raw, value), rest.least ?? -Infinity, rest.most ?? Infinity); if (next !== value) set(next); } catch (error) { toast(error.message); } render(); };
  if (S.editing === key) return h("input", { key, id: "editing", raw: true, class: "scrubfield num", value: text, "aria-label": label, onpointerdown: e => e.stopPropagation(), onblur: e => done(e, true), onkeydown: e => { e.stopPropagation(); if (e.key === "Enter") e.target.blur(); else if (e.key === "Escape") done(e, false); } });
  const edit = () => { S.editing = key; render(); setTimeout(() => { $("editing")?.focus(); $("editing")?.select(); }); };
  return h("button", { key, class: "scrub num", "aria-label": `${label}: ${text}${unit}. Press Enter to type.`, title: S.isDragging ? null : `${label}. Drag sideways, or click to type; sums work too.`, onpointerdown: e => e.button || dragNumber(e, { value, digits, live: now => { S.scrub = { key, value: now }; rest.live?.(now); render(); }, commit: set, click: edit, ...rest }), onclick: e => { if (!e.detail) edit(); },
    onkeydown: e => { const by = { ArrowUp: 1, ArrowDown: -1 }[e.key]; if (!by || S.busy) return; e.preventDefault(); e.stopPropagation(); set(clamp(Number((value + by * (rest.step ?? 1) * (e.shiftKey ? 10 : 1)).toFixed(digits)), rest.least ?? -Infinity, rest.most ?? Infinity)); } }, `${text}${unit}`);
}

// ---------- The value of a property at the playhead, moving or not

const isMoving = (model, row) => rowAt(row)[1].some(prop => tracksOf(model, prop).length);
/** What stands on the picture: the place with its offset, the turn with its own angle. */
function shownAt(item, prop, model = motionModel(item), t = S.t) {
  const value = valueAt(model, prop, t);
  return prop === "x" || prop === "y" ? (read(item, prop) ?? 0) + value : prop === "rotation" ? (read(item, "rotation") ?? 0) + value : value;
}
function stillOps(item, values) {
  const own = {}, effects = structuredClone(list(read(item, "effects")));
  for (const [prop, value] of Object.entries(values)) {
    if (prop.startsWith("mask.") && maskOf(item)?.shape) own.mask = { ...(own.mask ?? maskOf(item)), [prop.slice(5)]: tidy(prop, value) };
    else if (isOfEffect(prop)) { const [id, name] = prop.split("."), effect = effects.find(effect => effect.id === id); if (effect) { effect[name] = tidy(prop, value); own.effects = effects; } }
    else if (prop === "stroke") own.stroke = { ...read(item, "stroke"), color: value };
    else own[prop] = tidy(prop, value);
  }
  return writes(item, own);
}
/** Operations that give properties these values: a keyframe where they move, or else the thing itself. */
function valueOps(item, row, values) {
  const model = motionModel(item), own = Object.fromEntries(Object.entries(values).map(([prop, value]) => [prop, prop === "x" || prop === "y" ? value - (read(item, prop) ?? 0) : prop === "rotation" ? value - (read(item, "rotation") ?? 0) : value]));
  if (S.anim || isMoving(model, row)) return keyOps(item, row === "place" ? { x: valueAt(model, "x", S.t), y: valueAt(model, "y", S.t), ...own } : own);
  // Blur is only known as a move, so one keyframe holds it for all the time.
  if (row === "blur" || row === "drawn") { putKeys(model, model.win.from, own); return motionWrites(item, motionJson(model), false); }
  return stillOps(item, values);
}
const VALUES = { place: [["x", "", 0, 1], ["y", "", 0, 1]], size: [["w", "", 0, 1], ["h", "", 0, 1]], scale: [["scale", "%", 0, 1, 100]], rotation: [["rotation", "°", 1, 1]], opacity: [["opacity", "%", 0, 1, 100]], blur: [["blur", "", 1, 0.5]], radius: [["radius", "", 0, 1]], drawn: [["drawn", "%", 0, 1, 100]] };
function limitsOf(item, prop) {
  if (["w", "h", "radius"].includes(prop)) return { unit: "px", least: 0 };
  const { least, most, unit } = paramOf(item, prop) ?? {}, wide = most - least;
  return { unit: unit || undefined, least, most, step: wide > 50 ? 1 : wide > 5 ? 0.1 : 0.01 };
}
function viewShape(item, d) {
  const [w, high] = read(item, "view") ?? [boxOf(item)?.w || 100, boxOf(item)?.h || 100], pad = Math.max(w, high) * 0.08;
  return h("svg", { class: "shapelet", viewBox: `${-pad} ${-pad} ${w + pad * 2} ${high + pad * 2}`, "aria-hidden": "true" }, h("path", { d }));
}
function viewValues(item, row, model) {
  if (row === "d") return viewShape(item, valueAt(model, "d", S.t));
  const one = valueAt(model, rowAt(row)[1][0], S.t);
  if (typeof one === "string") return h("button", { class: "kpaint", "aria-label": `${rowAt(row)[0]}: ${one}. Change it at the playhead.`, title: "Change the colour at the playhead", onclick: e => openPop({ kind: "color", label: rowAt(row)[0], how: { get: () => shownAt(item, rowAt(row)[1][0]), make: value => valueOps(item, row, { [rowAt(row)[1][0]]: value }) } }, e.currentTarget.getBoundingClientRect()) }, h("i", { class: "chip", style: `background:${paintOf(one) ?? "transparent"}` }));
  const own = limitsOf(item, row), given = VALUES[row] ?? (isOfEffect(row) ? [[row, own.unit === "px" ? "" : own.unit ?? "", own.step === 1 ? 0 : own.step === 0.1 ? 1 : 2, own.step]] : []);
  return given.map(([prop, unit, digits, step, factor = 1]) => {
    const value = shownAt(item, prop, model) * factor, make = next => () => valueOps(item, row, { [prop]: next / factor });
    return viewNumber({ key: `v/${barKey(item)}/${prop}`, value: +value.toFixed(digits), unit, digits, step, label: propName(prop), ...(["opacity", "drawn"].includes(prop) && { least: 0, most: 100 }), ...(["scale", "blur", "w", "h", "radius"].includes(prop) && { least: 0 }), ...(isOfEffect(prop) && { least: own.least, most: own.most }), live: next => tryLive(make(next)), set: next => tryTo(make(next), `Change the ${rowAt(row)[0].toLowerCase()}`) });
  });
}
/** The stopwatch: starts to keep keyframes of a property, or takes them all away and keeps the present value. */
function toggleWatch(item, row) {
  const model = motionModel(item);
  if (!isMoving(model, row)) return keyHere(item, row);
  const props = rowAt(row)[1], values = Object.fromEntries(props.filter(prop => !["blur", "drawn", "scaleX", "scaleY", "clipRight", "clipBottom"].includes(prop) && (row === "place" || row === "scale" || tracksOf(model, prop).length || row === "rotation" || row === "opacity")).map(prop => [prop, tidy(prop, shownAt(item, prop, model))]));
  tryTo(() => {
    const model = motionModel(item);
    for (const own of model.entries) for (const prop of props) if (own.tracks[prop]?.length) { ownTracks(model, own); own.tracks[prop] = []; }
    const motion = motionJson(model);
    return [...motionWrites(item, motion.length ? motion : undefined, row === "place" || row === "size"), ...(["blur", "cut", "drawn"].includes(row) ? [] : stillOps(item, row === "place" && !isFreeItem(item) ? {} : values))];
  }, "Take the keyframes away", () => S.keys.clear()).then(seq => seq && toast(`${rowAt(row)[0]} of ${item.id} no longer moves. It keeps the value from ${short(S.t)}.`, undoStep(seq), "info"));
}
const isFreeItem = item => { const parent = barsTo(item).length > 1 && elementOf({ ...item, id: barsTo(item).at(-2).id }); return !(parent?.row || parent?.column); };

// ---------- Which layers are open on the lanes

const laneState = item => S.openLanes.get(barKey(item)) ?? (isSame(item, S.pick) ? S.anim ? "all" : "keys" : null);
function toggleLane(item) {
  const key = barKey(item), isOpen = S.openLanes.get(key) === "all" || !S.openLanes.has(key) && laneState(item) === "all";
  S.openLanes.set(key, isOpen ? "shut" : "all");
  render();
}
/** Shows only what moves: of the selected layers, or of all of them. Again closes them. */
function showMoves() {
  const own = allPicked().length ? allPicked() : [...S.line.elements.map(bar => ofFilm(bar.id)), ...list(lineScene(sceneNow())?.elements).flatMap(function each(bar) { return [bar, ...list(bar.inside).flatMap(each)]; }).filter(bar => !/\//.test(bar.id)).map(bar => ofScene(sceneNow(), bar.id, bar.source))].filter(item => list(barsTo(item).at(-1)?.tweens).length);
  if (!own.length) return toast("Nothing moves here yet.");
  const isOpen = own.every(item => S.openLanes.get(barKey(item)) === "keys");
  for (const item of own) {
    S.openLanes.set(barKey(item), isOpen ? "shut" : "keys");
    // The groups around it have to be open to see it.
    if (!isOpen) for (const bar of barsTo(item).slice(0, -1)) { const key = barKey({ ...item, id: bar.id }); if ([undefined, "shut"].includes(S.openLanes.get(key))) S.openLanes.set(key, "kids"); }
  }
  render();
}

// ---------- The graph: values or speed over time, with the handles of every curve

const HUES = { x: "var(--g-x)", y: "var(--g-y)", w: "var(--g-x)", h: "var(--g-y)", scale: "var(--g-scale)", scaleX: "var(--g-scale)", scaleY: "var(--g-scale)", rotation: "var(--g-turn)", opacity: "var(--g-opacity)", blur: "var(--g-blur)", radius: "var(--g-scale)", drawn: "var(--move)", clipRight: "var(--soft)", clipBottom: "var(--soft)" };
const PROP_NAME = { x: "Position x", y: "Position y", w: "Width", h: "Height", scale: "Scale", scaleX: "Stretched across", scaleY: "Stretched down", clipRight: "Cut right", clipBottom: "Cut bottom" };
const propName = prop => PROP_NAME[prop] ?? rowAt(rowOf(prop))[0];
const hueOf = prop => HUES[prop] ?? ["var(--g-blur)", "var(--g-turn)", "var(--g-opacity)", "var(--g-scale)"][[...prop].reduce((sum, c) => sum + c.charCodeAt(0), 0) % 4];
const isDashed = prop => ["w", "h", "radius"].includes(prop) || isOfEffect(prop);
function toggleGraph() {
  if (wideRate()) return closeRate();
  if (!S.graph && ["clip", "audio"].includes(S.pick?.kind)) return openRate(S.pick);
  if (!S.graph && S.pick?.kind !== "element") return toast("Select a layer that moves first. The graph shows its values over time.");
  if (S.graph) { S.zoom = S.graph.zoom; S.graph = null; return render(); }
  S.graph = { kind: "value", off: new Set(), zoom: S.zoom };
  // The curves get the whole width; closing the graph brings the old zoom back.
  const { from, to } = windowOf(S.pick), pad = (to - from) * 0.06 + 0.1;
  S.zoom = clamp(room() / (to - from + pad * 2), fitZoom(), LARGEST_ZOOM);
  draw();
  const lanes = $("lanes");
  lanes.scrollTop = 0;
  lanes.scrollLeft = Math.max(0, (from - pad) * zoom());
  S.view.x = lanes.scrollLeft;
  render();
}
/** The curve of one property, sampled for the screen. */
function graphLine(model, prop, isSpeed) {
  const { from, to } = model.win, dt = Math.max(1 / fps(), 2 / zoom()), n = clamp(Math.ceil((to - from) / dt), 2, 900), all = Array.from({ length: n + 1 }, (_, i) => ({ t: from + (to - from) * i / n, v: 0 }));
  for (const point of all) point.v = valueAt(model, prop, point.t);
  if (!isSpeed) return all;
  const e = 0.5 / fps();
  return all.map(({ t }) => ({ t, v: (valueAt(model, prop, Math.min(to, t + e)) - valueAt(model, prop, Math.max(from, t - e))) / (Math.min(to, t + e) - Math.max(from, t - e) || 1) }));
}
/** The stretches of one property with their curve as two handles. */
const curvesOf = (model, prop) => tracksOf(model, prop).flatMap(({ own, keys }) => keys.slice(1).map((b, i) => ({ own, a: keys[i], b, handles: easeHandles(b.ease) })));

function graphScale(points, height) {
  const low = Math.min(...points), high = Math.max(...points), span = high - low || Math.max(Math.abs(high) * 0.2, 1), pad = 26;
  return { low, high, y: v => height - pad - (v - low + (high === low ? span / 2 : 0)) / span * (height - pad * 2), back: y => low - (high === low ? span / 2 : 0) + (height - pad - y) / (height - pad * 2) * span };
}
/** Tries a change of the keyframes with the pointer, and writes it at the end. */
function followGraph(e, item, label, change) {
  const base = S.film.revision;
  e.preventDefault();
  e.stopPropagation();
  if (!isSame(item, S.pick)) choose(item);
  follow(e, {
    scroller: null,
    click: () => {}, cancel: () => { S.trialBend = S.graphFixed = null; S.live = null; endLive(false); },
    move: held => { const told = change(held); S.trialBend = told.make; S.live = { tip: told.tip, guide: told.guide ?? null }; tryLive(() => trialOps(item)); paint(); },
    end: () => { const make = S.trialBend; S.live = null; if (!make) { S.graphFixed = null; return; } editKeys(item, label, make, { base }).then(() => { S.trialBend = S.graphFixed = null; render(); }); },
  });
}
const rowMates = prop => rowAt(rowOf(prop))[1];
function dragGraphKey(e, item, prop, own, key, scale, isSpeed) {
  const { least = -Infinity, most = Infinity } = prop === "opacity" ? { least: 0, most: 1 } : limitsOf(item, prop), sticky = edges(), others = momentsOf(motionModel(item)).filter(at => Math.abs(at - key.at) > 2e-3), y0 = scale.y(key.v), from = e;
  S.graphFixed = S.graphNow;
  S.keys = new Set(e.shiftKey ? [...S.keys, keyId(rowOf(prop), own, key.at)] : [keyId(rowOf(prop), own, key.at)]);
  followGraph(e, item, "Change a keyframe", ({ dx, dy, e }) => {
    if (e.shiftKey) Math.abs(dx) > Math.abs(dy) ? dy = 0 : dx = 0;
    const stuck = stick([key.at + dx / zoom()], [...sticky, ...others], e), by = Math.abs(dx) < 3 && Math.abs(from.clientX - e.clientX) < 3 ? 0 : dx / zoom() + stuck.by, v = isSpeed ? key.v : tidy(prop, clamp(scale.back(y0 + dy), least, most));
    return { tip: `${propName(prop)} ${tellNumber(prop, v)} at ${short(key.at + by)}`, guide: by ? stuck.guide : null, make: model => {
      const entry = ownOf(model, own.id);
      ownTracks(model, entry);
      if (rowOf(prop) === "place") pairUp(model, entry);
      model.props.add(prop);
      const mine = keyAt(entry.tracks[prop], key.at);
      if (mine) mine.v = v;
      if (by) for (const mate of rowMates(prop)) { const keys = entry.tracks[mate], one = keyAt(keys, key.at); if (one) { one.at = clamp(key.at + by, model.win.from, model.win.to); keys.sort((a, b) => a.at - b.at); } }
      untangle(model, entry);
    } };
  });
}
/** Drags the handle at the start (0) or the end (1) of a stretch: its curve becomes an own one. */
function dragGraphHandle(e, item, prop, { own, a, b, handles }, side, scale, isSpeed) {
  const dt = b.at - a.at, dv = b.v - a.v, x0 = handles[side * 2], y0 = handles[side * 2 + 1], slope = dv / dt, speed0 = side ? (1 - y0) / (1 - x0 || 1e-3) * slope : y0 / (x0 || 1e-3) * slope, top = isSpeed ? scale.y(speed0) : scale.y(a.v + y0 * dv);
  S.graphFixed = S.graphNow;
  followGraph(e, item, "Change the curve", ({ dx, dy, e }) => {
    const x = clamp(x0 + dx / zoom() / dt, isSpeed && !side ? 0.02 : 0, isSpeed && side ? 0.98 : 1);
    let y = isSpeed ? side ? 1 - scale.back(top + dy) / slope * (1 - x) : scale.back(top + dy) / slope * x : dv ? (scale.back(top + dy) - a.v) / dv : y0;
    if (!Number.isFinite(y)) y = y0;
    // Shift keeps a handle level: the move starts or ends at rest.
    if (e.shiftKey) y = side;
    const next = [...handles];
    next[side * 2] = Math.round(x * 100) / 100;
    next[side * 2 + 1] = Math.round(clamp(y, -3, 4) * 100) / 100;
    const name = `bezier(${next})`;
    return { tip: `${propName(prop)}: ${next.join(", ")}`, make: model => { const entry = ownOf(model, own.id); ownTracks(model, entry); model.props.add(prop); for (const mate of rowMates(prop)) { const key = keyAt(entry.tracks[mate], b.at); if (key) key.ease = name; } } };
  });
}
const tellNumber = (prop, v, item = S.pick) => typeof v === "string" ? prop === "d" ? "another shape" : v : isOfEffect(prop) ? `${+v.toFixed(2)}${paramOf(item, prop)?.unit ?? ""}` : ({ rotation: `${tidy("rotation", v)}°` })[prop] ?? (["x", "y", "w", "h", "radius", "blur", "clipRight", "clipBottom"].includes(prop) ? `${tidy(prop, v)} px` : `${Math.round(v * 100)}%`);

/** Colours and shapes have no height, so they lie below the curves as bands with their keyframes. */
function viewGraphBands(item, model, props, height) {
  const pps = zoom(), x = at => (at * pps).toFixed(1);
  return props.map((prop, n) => {
    const top = height - (props.length - n) * BAND - 4, row = rowOf(prop), isPath = prop === "d", tracks = tracksOf(model, prop);
    return h("div", { key: `band-${prop}`, class: "gband", style: `top:${top}px;height:${BAND - 4}px` }, h("span", { key: "name", class: "gend", style: `left:${(Math.max(model.win.from * pps, S.view.x) + 4).toFixed(0)}px;top:50%` }, propName(prop)), tracks.map(({ own, keys }) => [keys.length > 1 && h("i", { key: `b-${own.id}`, class: "kband", "data-path": isPath, style: `left:${x(keys[0].at)}px;width:${((keys.at(-1).at - keys[0].at) * pps).toFixed(1)}px;background:${colorsOver(own, prop, keys[0].at, keys.at(-1).at)}` }),
      keys.map(key => { const id = keyId(row, own, key.at), by = S.live?.keys?.ids.has(id) ? S.live.keys.by : 0; return h("b", { key: `k-${id}`, class: "kf", role: "button", tabindex: "0", "data-word": !isPath, "aria-pressed": String(S.keys.has(id)), "aria-label": `${propName(prop)} ${tellNumber(prop, key.v)} at ${short(key.at)}`, title: S.isDragging ? null : `${propName(prop)} ${tellNumber(prop, key.v)} at ${short(key.at)}`, style: `left:${x(key.at + by)}px${isPath ? "" : `;--paint:${paintOf(key.v) ?? "transparent"}`}`,
        onpointerdown: e => { e.stopPropagation(); if (!e.button) own.preset ? openPop({ kind: "preset", id: own.id }, e.currentTarget.getBoundingClientRect()) : dragKeys(e, item, id, [id]); }, ondblclick: isPath ? null : e => { e.stopPropagation(); openPop({ kind: "color", label: propName(prop), how: colorHow(item, prop, {}, key.at) }, e.currentTarget.getBoundingClientRect()); } }); })]));
  });
}
const BAND = 24;
function viewGraph(item, height) {
  const model = trialModel(item, true), isSpeed = S.graph.kind === "speed", pps = zoom(), props = propsOf(model), isWord = prop => typeof tracksOf(model, prop)[0].keys[0].v === "string", words = props.filter(prop => isWord(prop) && !S.graph.off.has(prop)), shown = props.filter(prop => !isWord(prop) && !S.graph.off.has(prop)), whole = height, x = t => (t * pps).toFixed(1), now = S.graphNow = {};
  height -= words.length * BAND;
  const kids = shown.flatMap(prop => {
    const line = graphLine(model, prop, isSpeed), curves = curvesOf(model, prop), ends = isSpeed ? [0] : curves.filter(({ handles }) => handles).flatMap(({ a, b, handles }) => [a.v + handles[1] * (b.v - a.v), a.v + handles[3] * (b.v - a.v)]), scale = now[prop] = S.graphFixed?.[prop] ?? graphScale([...line.map(point => point.v), ...ends.filter(v => Math.abs(v) < 1e5)], height);
    const hue = hueOf(prop), dash = isDashed(prop) ? ";stroke-dasharray:7 4" : "", keys = tracksOf(model, prop).flatMap(({ own, keys }) => keys.map(key => ({ own, key }))), d = line.map(({ t, v }, i) => `${i ? "L" : "M"}${x(t)} ${scale.y(v).toFixed(1)}`).join("");
    const arms = curves.filter(({ own, a, b, handles }) => handles && !own.preset && b.at - a.at > 1e-3 && (isSpeed ? Math.abs(b.v - a.v) > 1e-6 : true)).flatMap(piece => [0, 1].map(side => {
      const { own, a, b, handles } = piece, key = side ? b : a, hx = handles[side * 2], hy = handles[side * 2 + 1], slope = (b.v - a.v) / (b.at - a.at), v = isSpeed ? side ? (1 - hy) / (1 - hx || 1e-3) * slope : hy / (hx || 1e-3) * slope : a.v + hy * (b.v - a.v), p = { x: a.at + hx * (b.at - a.at), y: scale.y(clamp(v, scale.low - 1e4, scale.high + 1e4)) }, from = { x: key.at, y: isSpeed ? p.y : scale.y(key.v) }, id = `${prop}-${own.id}-${Math.round(b.at * 1000)}-${side}`;
      return { id, line: h("path", { key: `a-${id}`, class: "garm", style: `stroke:${hue}`, d: `M${x(from.x)} ${from.y.toFixed(1)}L${x(p.x)} ${p.y.toFixed(1)}` }), grip: h("b", { key: `h-${id}`, class: "ghandle", style: `left:${x(p.x)}px;top:${clamp(p.y, 4, height - 4).toFixed(1)}px;border-color:${hue}`, title: S.isDragging ? null : "Drag to shape the curve. Shift keeps it level.", onpointerdown: e => e.button || dragGraphHandle(e, item, prop, piece, side, scale, isSpeed) }) };
    }));
    const zero = isSpeed && h("path", { key: `z-${prop}`, class: "gzero", d: `M${x(model.win.from)} ${scale.y(0).toFixed(1)}H${x(model.win.to)}` });
    const ends_ = !isSpeed && shown.length < 4 && scale.high > scale.low ? [scale.high, scale.low].map((v, i) => h("span", { key: `e-${prop}-${i}`, class: "gend num", style: `left:${(Math.max(model.win.from * pps, S.view.x) + 4 + shown.indexOf(prop) * 66).toFixed(0)}px;top:${scale.y(v).toFixed(1)}px;color:${hue}` }, tellNumber(prop, v))) : null;
    return [ends_, h("svg", { key: `g-${prop}`, class: "gline", "aria-hidden": "true" }, zero, h("path", { d, style: `stroke:${hue}${dash}` }), arms.map(arm => arm.line)), arms.map(arm => arm.grip),
      // Two handles cannot hold a curve that swings, bounces or goes in steps: there a click opens the list.
      curves.filter(({ own, a, b, handles }) => !handles && !own.preset && (b.at - a.at) * pps > 40).map(({ own, a, b }) => h("button", { key: `n-${prop}-${own.id}-${Math.round(b.at * 1000)}`, class: "gname", style: `left:${x((a.at + b.at) / 2)}px;top:${clamp(scale.y(isSpeed ? 0 : (a.v + b.v) / 2), 14, height - 14).toFixed(1)}px;color:${hue}`, title: "Choose another curve", onpointerdown: e => e.stopPropagation(), onclick: e => { const rect = e.currentTarget.getBoundingClientRect(); if (!isSame(item, S.pick)) choose(item); openPop({ kind: "ease", ids: [keyId(rowOf(prop), own, b.at)] }, rect); } }, easeName(b.ease))),
      keys.map(({ own, key }) => { const id = keyId(rowOf(prop), own, key.at), v = isSpeed ? 0 : key.v; return h("b", { key: `k-${prop}-${id}`, class: "gkey", role: "button", tabindex: "0", "data-fixed": !!own.preset, "aria-pressed": String(S.keys.has(id)), "aria-label": `${propName(prop)} ${tellNumber(prop, key.v)} at ${short(key.at)}`, title: S.isDragging ? null : `${propName(prop)} ${tellNumber(prop, key.v)} at ${short(key.at)}`, style: `left:${x(key.at)}px;top:${scale.y(v).toFixed(1)}px;--hue:${hue}`,
        onpointerdown: e => { if (e.button) return; if (own.preset) { e.stopPropagation(); return openPop({ kind: "preset", id: own.id }, e.currentTarget.getBoundingClientRect()); } dragGraphKey(e, item, prop, own, key, scale, isSpeed); }, ondblclick: e => { e.stopPropagation(); seek(key.at, true); } }); })];
  });
  const label = h("div", { class: "glabel" }, h("div", { class: "ghead" }, h("b", { class: "cut grow", translate: "no" }, item.id), h("span", { class: "switch" }, [["value", "Value"], ["speed", "Speed"]].map(([kind, name]) => h("button", { key: kind, "aria-pressed": String(S.graph.kind === kind), onclick: () => { S.graph.kind = kind; render(); } }, name)))),
    props.length ? h("ul", null, props.map(prop => { const range = now[prop]; return h("li", { key: prop }, h("label", null, h("input", { type: "checkbox", checked: !S.graph.off.has(prop), onchange: () => { S.graph.off.has(prop) ? S.graph.off.delete(prop) : S.graph.off.add(prop); render(); } }), h("i", { style: isWord(prop) ? `background:${paintOf(valueAt(model, prop, S.t)) ?? "var(--move)"}` : isDashed(prop) ? `background:repeating-linear-gradient(90deg,${hueOf(prop)} 0 4px,transparent 4px 6px)` : `background:${hueOf(prop)}` }), h("span", { class: "grow cut" }, propName(prop))), h("span", { class: "soft num", title: range ? `From ${tellNumber(prop, range.low)} to ${tellNumber(prop, range.high)}` : null }, isSpeed || prop === "d" ? "" : tellNumber(prop, valueAt(model, prop, S.t)))); })) : h("p", { class: "soft" }, "Nothing moves yet. Turn on Animate (A) and move it on the picture."));
  return lane("keys", "graph", whole, label, [h("i", { key: "win", class: "kwin", style: `left:${x(model.win.from)}px;width:${((model.win.to - model.win.from) * pps).toFixed(1)}px` }), kids, viewGraphBands(item, model, words, whole)], { class: "lane curves" });
}

// ---------- The work area: playing stays inside it and goes round

function setArea(from, to) {
  S.area = from == null || to - from < 2 / fps() || from < 1 / fps() && to > total() - 1 / fps() ? null : { from: onFrame(clamp(from, 0, total())), to: onFrame(clamp(to, 0, total())) };
  try { S.area ? localStorage.setItem(`${memory()}:area`, JSON.stringify(S.area)) : localStorage.removeItem(`${memory()}:area`); } catch { /* private window */ }
  render();
}
/** Begins or ends the work area at the playhead. */
function areaHere(edge) {
  const now = S.area ?? { from: 0, to: total() };
  if (edge === "from") setArea(S.t, now.to > S.t + 2 / fps() ? now.to : total()); else setArea(now.from < S.t ? now.from : 0, S.t + 1 / fps());
}
const areaOf = () => S.area && S.area.from < total() - 1 / fps() ? { from: S.area.from, to: Math.min(S.area.to, total()) } : null;
function dragArea(e, edge) {
  const area = areaOf(), pps = zoom(), sticky = edges(), size = area.to - area.from;
  e.stopPropagation();
  follow(e, {
    scroller: $("lanes"), click: () => {}, cancel: () => { S.area = area; S.live = null; },
    move: ({ dx, e }) => {
      const stuck = stick(edge ? [area[edge] + dx / pps] : [area.from + dx / pps, area.to + dx / pps], sticky, e), by = dx / pps + stuck.by;
      S.area = !edge ? { from: clamp(area.from + by, 0, total() - size), to: clamp(area.from + by, 0, total() - size) + size } : edge === "from" ? { from: clamp(area.from + by, 0, area.to - 2 / fps()), to: area.to } : { from: area.from, to: clamp(area.to + by, area.from + 2 / fps(), total()) };
      S.live = { guide: stuck.guide, tip: `Work area ${short(S.area.from)} – ${short(S.area.to)}, ${(S.area.to - S.area.from).toFixed(2)} s` };
      paint();
    },
    end: () => { S.live = null; setArea(S.area.from, S.area.to); },
  });
}
function viewArea(pps) {
  const area = areaOf();
  return area && h("div", { key: "area", class: "area", title: S.isDragging ? null : "Work area: playing goes round in it. Drag it or its ends; double click takes it away.", style: `left:${(area.from * pps).toFixed(1)}px;width:${((area.to - area.from) * pps).toFixed(1)}px`, onpointerdown: e => e.button || dragArea(e, e.target.dataset.edge), ondblclick: e => { e.stopPropagation(); setArea(null); } }, h("b", { "data-edge": "from" }), h("b", { "data-edge": "to" }));
}

// ---------- Changing the order by the names of the lanes

function dragLane(e, item) {
  if (e.button || e.target.closest("button, input")) return;
  const base = S.film.revision;
  let spot = null;
  follow(e, {
    scroller: $("lanes"),
    click: () => e.shiftKey || e.ctrlKey || e.metaKey ? toggleMore(item) : choose(item),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ e }) => {
      spot = spotAt(clamp(e.clientX, $("lanes").getBoundingClientRect().left + 1, innerWidth), e.clientY, S.t);
      if (!["film", "scene"].includes(spot?.section) || barsTo(item).length > 1) spot = null;
      const isAway = spot && (spot.section === "film") !== (item.source === "film");
      S.live = { layer: spot && { y: spot.y }, tip: !spot ? "Drop it above or below another layer" : isAway ? spot.section === "film" ? `${item.id} over the film` : `${item.id} into scene ${spot.scene}` : `${item.id} ${spot.above ? `above ${spot.above}` : "at the bottom"}` };
      if (spot && !isAway && spot.above !== item.id) tryLive(() => layerOps(item, spot.above ?? null)); else endLive(false);
      paint();
    },
    end: () => {
      S.live = null;
      if (!spot || spot.above === item.id) return endLive(false);
      if (spot.section === "film" && item.source === "scene") return tryTo(() => toFilm(item, { above: spot.above }), "Show it over the film", () => choose(ofFilm(item.id)), base);
      if (spot.section === "scene" && item.source === "film") return tryTo(() => toScene(item, spot.scene, { above: spot.above }), "Put it into a scene", () => choose(ofScene(spot.scene, item.id)), base);
      tryTo(() => layerOps(item, spot.above ?? null), "Change the order", () => choose(item), base);
    },
  });
}

// ---------- Heights: as much as the lanes need, so that the picture gets the rest

/** The rows that somebody opened on purpose. Those that open with a selection scroll, or every click would resize the picture. */
function openedRows() {
  let sum = 0;
  for (const [key, state] of S.openLanes) {
    const [scene, , ...rest] = key.split("/"), id = rest.join("/"), bars = scene ? lineScene(scene)?.elements : S.line.elements, item = scene ? ofScene(scene, id) : ofFilm(id);
    if (state === "shut" || !barsTo(item).length || !bars) continue;
    if (state !== "kids") sum += fxRowCount(item) * LOW;
    if (state === "all") sum += rowsOf(item, true).length * ROW + list(barsTo(item).at(-1).inside).filter(kid => !kid.id.includes("/")).length * LOW;
    else if (state === "keys") sum += rowsOf(item).length * ROW;
  }
  return sum;
}
/** The height of the timeline while nobody has set it: what its lanes need, and not more than two fifths of the window. */
function fitHeight() {
  if (wideRate()) return Math.round(clamp(Math.max(S.height, innerHeight * 0.44), 270, Math.max(270, innerHeight - 250)));
  if (S.sized || !S.line) return S.height;
  const packs = S.line.scenes.map(scene => packBars(scene.elements)), layers = Math.max(0, ...packs.map(all => all.length)), isTall = bars => bars.some(bar => isTallKind(bar?.kind));
  let sum = RULER + TALL + 2 + 44 + 14 + noteLaneHeight() + cameraLaneHeight();
  for (const bars of packBars(S.line.elements)) sum += isTall(bars) ? TALL : LOW;
  if (!S.line.elements.length) sum += LOW;
  for (let n = 0; n < layers; n++) sum += packs.some(all => all[n] && isTall(all[n])) ? TALL : LOW;
  sum += Math.max(0, ...S.line.scenes.map(scene => slotsOf(scene).length)) * (TALL + 2) + TALL - 6 + Math.max(LOW, packBars(S.line.audio, true).length * TALL);
  return S.height = Math.round(clamp(sum + openedRows(), 200, innerHeight * 0.4));
}
