"use strict";

// ---------- Effects over time. A layer of effects changes everything that lies below it for a while, and has a bar among the other
// layers. An effect of one element or clip has its bar below that of the element. Both have the same handles.

/** The effect whose bar is selected, by the key of its element. */
S.fxPick = null;

const LAYER_SECONDS = 3;
const isLayer = item => item?.kind === "element" && read(item, "kind") === "adjust";
/** Changes a value, or every one of its variants. */
const eachOf = (value, make) => isChoice(value) ? Object.fromEntries(Object.entries(value).map(([key, one]) => [key, one == null ? one : make(one)])) : value == null ? value : make(value);

/** The element that holds the effects of what is selected. A clip has those of its place in the scene. */
function fxItemOf(item = S.pick) {
  if (item?.kind !== "clip") return canHaveEffects(item) ? item : null;
  const slot = clipBar(item)?.slot, find = bars => { for (const bar of list(bars)) { const own = bar.id === slot ? bar : find(bar.inside); if (own) return own; } }, bar = slot && find(lineScene(item.scene)?.elements);
  return bar ? { ...ofScene(item.scene, slot, bar.source), isHere: true } : null;
}
function pickedFx() {
  const item = S.fxPick && !S.more.length ? fxItemOf() : null;
  return item && barKey(item) === S.fxPick.key && takenFx(item).has(S.fxPick.id) ? { item, id: S.fxPick.id } : null;
}
function chooseFx(item, id) {
  if (!isSame(fxItemOf(), item) || S.more.length) choose(item);
  S.fxPick = { key: barKey(item), id };
  S.keys = new Set();
  S.tab = "props";
  S.shut.delete("effects");
  for (const own of effectsOf(item)) S.fxOpen.set(fxKey(item, own.id), own.id === id);
  S.fxActive = fxKey(item, id);
  render();
  setTimeout(() => document.querySelector(`[data-fx="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest" }));
}

// ---------- When an effect is seen

/** Fades that do not fit into the time share it, as in the film. */
function fitFades(room, fadeIn, fadeOut) { const share = fadeIn + fadeOut > room && room > 0 ? room / (fadeIn + fadeOut) : 1; return { fadeIn: fadeIn * share, fadeOut: fadeOut * share }; }
/** The time of an effect in seconds of the film, as `during` in nodes.rs works it out. `first` and `last` are those of its element. */
function fxTimes(item, effect) {
  const { live } = S;
  if (live?.fx?.key === fxKey(item, effect.id)) return live.fx.times;
  const { start, begin, stop } = timesOfItem(item), [own, end] = ["from", "to"].map(name => pick(effect[name])), moved = live?.bars?.[barKey(item)], by = moved && live.lift ? moved.from - begin : 0, first = moved?.from ?? begin, last = moved?.to ?? stop;
  const from = own != null ? start + own + by : first, to = Math.min(end != null ? start + end + by : last, last);
  return { first, last, from, to, isFrom: own != null, isTo: end != null, ...fitFades(to - from, pick(effect.fade_in) ?? 0, pick(effect.fade_out) ?? 0) };
}
const isTimed = effect => pick(effect.from) != null || pick(effect.to) != null;
/** Changes values of several effects at once. `make` tells those of one, and `undefined` takes a value away. */
function fxSetAll(item, make) {
  const changes = effectsOf(item).map(effect => [effect, make(effect)]);
  if (Array.isArray(at(fxHome(item)))) return changes.flatMap(([effect, change]) => Object.entries(change).flatMap(([name, value]) => fxValueOps(item, effect.id, name, value)));
  return writes(item, { effects: changes.map(([effect, change]) => Object.fromEntries(Object.entries({ ...effect, ...change }).filter(([, value]) => value !== undefined))) });
}
const fxSet = (item, id, values) => fxSetAll(item, effect => effect.id === id ? values : {});
const fadeValue = seconds => seconds > 1e-3 ? ms(seconds) : undefined;
/** Values for a time in seconds of the film. What begins or ends with its element has no time of its own. */
function fxValues(item, { from, to, fadeIn, fadeOut }) {
  const { start, begin, stop } = timesOfItem(item);
  return { ...(from !== undefined && { from: from < begin + 1e-3 ? undefined : ms(from - start) }), ...(to !== undefined && { to: to > stop - 1e-3 ? undefined : ms(to - start) }), ...(fadeIn !== undefined && { fade_in: fadeValue(fadeIn) }), ...(fadeOut !== undefined && { fade_out: fadeValue(fadeOut) }) };
}

/** The same effects for something that lies this much later: their times count from the scene, as those of their element do. */
const laterFx = (effects, by) => eachOf(effects, all => list(all).map(effect => ({ ...effect, ...Object.fromEntries(["from", "to"].filter(name => effect[name] != null).map(name => [name, eachOf(effect[name], t => ms(t + by))])) })));
/** For a move of an element: what has to be written of its effects. */
function movedFx(item, by) { const now = effectsOf(item), next = laterFx(now, by); return same(now, next) ? {} : { effects: next }; }
function shiftFx(element, by) { if (element.effects && Math.abs(by) > 1e-6) element.effects = laterFx(element.effects, by); return element; }

/** The effects of both parts of something that is cut. One that is over stays in the first part, and a fade goes with its end. */
function cutFx(effects, cut) {
  const without = (effect, names) => Object.fromEntries(Object.entries(effect).filter(([name]) => !names.includes(name))), part = make => eachOf(effects, all => list(all).flatMap(effect => make(effect, pick(effect.from) ?? -Infinity, pick(effect.to) ?? Infinity)));
  return [part((effect, from, to) => from >= cut ? [] : [to > cut ? without(effect, ["to", "fade_out"]) : effect]), part((effect, from, to) => to <= cut ? [] : [from < cut ? without(effect, ["from", "fade_in"]) : effect])];
}
/** A part of an element that was cut, with its share of the effects and without the keyframes of the others. */
function withFx(element, effects) {
  if (!element.effects) return element;
  const kept = new Set(eachEffect(effects).map(effect => effect.id)), next = { ...element, effects };
  if (Array.isArray(element.motion)) next.motion = eachEffect(element.effects).filter(effect => !kept.has(effect.id)).reduce((motion, { id }) => { const rest = motionWith(motion, id); return rest === null ? motion : list(rest); }, element.motion);
  if (Array.isArray(effects) && !effects.length) delete next.effects;
  if (Array.isArray(next.motion) && !next.motion.length) delete next.motion;
  return next;
}
const eachEffect = effects => isChoice(effects) ? Object.values(effects).flatMap(list) : list(effects);
/** What a scene changes in the elements of its layout, for both parts of the scene. */
function cutOverrides(overrides, cut) {
  const halves = [{}, {}];
  for (const [id, change] of Object.entries(overrides ?? {})) {
    if (!change?.effects) { for (const half of halves) half[id] = change; continue; }
    // An empty list stays: without it the effects of the template would come back.
    cutFx(change.effects, cut).forEach((effects, i) => { const own = withFx(change, effects); halves[i][id] = { ...own, effects: i ? laterFx(effects, -cut) : effects }; });
  }
  return halves;
}

// ---------- A new layer of effects

/** The part that something new gets: the work area, or three seconds from the playhead on, within these bounds. */
function spanIn(from, to) {
  const area = areaOf(), a = clamp(area ? area.from : onFrame(S.t), from, to), b = Math.min(area ? area.to : a + LAYER_SECONDS, to);
  if (b - a >= Math.min(0.2, to - from)) return { from: a, to: b, isArea: !!area };
  const begin = clamp(onFrame(S.t), from, Math.max(from, to - LAYER_SECONDS));
  return { from: begin, to: Math.min(begin + LAYER_SECONDS, to), isArea: false };
}
/** Where and when an effect from the gallery comes, in seconds of the film. */
function fxPlan({ to: place, span, item, clip }) {
  const home = lineScene(sceneNow()), bar = clip && clipBar(clip), own = place === "item" ? timesOfItem(item) : null, [first, last] = place === "film" ? [0, total()] : place === "scene" ? [home.from, home.to] : bar ? [bar.from, bar.to] : [own.begin, own.stop];
  return { isNew: place !== "item", scene: place === "scene" ? home : null, first, last, ...(span === "all" ? { from: first, to: last } : spanIn(first, last)) };
}
/** Inserts a layer with one effect above all others. Without times it is for trying. */
function layerWith(kind, { scene, first, last, from, to } = {}, values, id = freeElement(kind)) {
  const start = scene?.from ?? 0, element = { id, kind: "adjust", ...(from > first + 1e-3 && { from: ms(from - start) }), ...(to < last - 1e-3 && { to: ms(to - start) }), effects: [{ id: freeId(kind, new Set()), kind, ...values }] };
  return [{ op: "insert", path: scene ? `script/scenes/${scene.id}/elements` : "script/elements", value: scene ? { element } : element }];
}
function addLayer(kind, plan, values = {}) {
  const id = freeElement(kind), item = plan.scene ? ofScene(plan.scene.id, id) : ofFilm(id);
  return tryTo(() => layerWith(kind, plan, values, id), `Add ${kitName(kind).toLowerCase()}`, () => { choose(item); if (S.t < plan.from - 1e-3 || S.t >= plan.to - 1e-3) S.t = snap(plan.from); })
    .then(seq => { if (!seq) return seq; toast(`${kitName(kind)} is over ${plan.scene ? `scene ${plan.scene.id}` : "everything"} from ${clock(plan.from)} to ${clock(plan.to)}. Drag its bar or its ends.`, undoStep(seq), "info"); setTimeout(() => document.querySelector('.bar[data-kind=adjust][data-on="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" })); return seq; });
}
function openLayerGallery() {
  if (!S.film || !S.line || !total()) return toast(scenes().length ? "Fix the errors of the film first." : "Add a scene first.");
  if (S.playing) stop();
  openGallery("effects", fxItemOf(), { to: "film", span: "part", clip: S.pick?.kind === "clip" ? S.pick : null, back: "fx-new" });
}
/** Where the new effect goes and for how long, above the tiles. */
function viewFxPlaces(pop) {
  const { item, clip } = pop, scene = sceneNow(), plan = fxPlan(pop), isArea = !!areaOf(), set = values => { Object.assign(pop, values); S.tilesSeen.clear(); if (S.isTrying) { S.isTrying = false; endLive(false); } render(); };
  return h("div", { key: "places", class: "fxplaces" },
    switchField("Changes", pop.to, [["film", "Everything", "All that lies below it, in every scene that it lasts over"], ["scene", `Scene ${cutText(scene, 14)}`, "All that lies below it in this scene, and it moves along with the scene"], item && ["item", cutText(clip?.id ?? item.id, 14), isLayer(item) ? "One more effect in this layer" : `Nothing but ${clip?.id ?? item.id}`]].filter(Boolean), to => set({ to })),
    switchField("For", pop.span, [["part", plan.isArea || isArea && pop.span === "all" ? "The work area" : `${LAYER_SECONDS} s from here`, "Its bar can be made longer or shorter afterwards"], ["all", { film: "The whole film", scene: "The whole scene" }[pop.to] ?? "All its time"]], span => set({ span })),
    h("p", { class: "soft num" }, `${short(plan.from)} – ${short(plan.to)}`));
}

// ---------- Handles

const roomOf = ({ from, to }, other) => Math.max(0, to - from - other);
/** The time after a drag of one of its parts: `from`, `to`, `in`, `out`, or all of it. */
function draggedTime(now, part, d, sticky, e) {
  const frame = 1 / fps(), { from, to, first, last, fadeIn, fadeOut } = now, one = { from, to, in: from + fadeIn, out: to - fadeOut }[part], stuck = stick(part ? [one + d] : [from + d, to + d], sticky, e), t = (one ?? from) + d + stuck.by;
  const next = part === "from" ? { from: clamp(t, first, to - frame) } : part === "to" ? { to: clamp(t, from + frame, last) } : part === "in" ? { fadeIn: clamp(t - from, 0, roomOf(now, fadeOut)) } : part === "out" ? { fadeOut: clamp(to - t, 0, roomOf(now, fadeIn)) } : { from: clamp(t, first, last - (to - from)) };
  if (!part) next.to = next.from + to - from;
  const reached = { from: next.from, to: next.to, in: from + next.fadeIn, out: to - next.fadeOut }[part ?? "from"];
  return { change: next, guide: stuck.guide != null && Math.abs(reached - t) < 1e-6 ? stuck.guide : null };
}
/** Where the handle of a fade is drawn, in pixels from its end of the bar: a short fade has it a little further in. */
const fadeSpot = (seconds, wide) => clamp(seconds * zoom(), 16, wide - 16);
/** How much later than its fade the handle of one stands. A drag begins there, so that the handle stays under the pointer. */
function fadeAhead(part, { from, to, fadeIn, fadeOut }) {
  const pps = zoom(), wide = (to - from) * pps;
  return part === "in" ? fadeSpot(fadeIn, wide) / pps - fadeIn : part === "out" ? fadeOut - fadeSpot(fadeOut, wide) / pps : 0;
}
const tellTime = (part, { from, to, fadeIn, fadeOut }) => part === "in" ? fadeIn > 1e-3 ? `comes in over ${fadeIn.toFixed(2)} s` : "is there at once" : part === "out" ? fadeOut > 1e-3 ? `goes away over ${fadeOut.toFixed(2)} s` : "ends at once" : `${short(from)} – ${short(to)}, ${(to - from).toFixed(2)} s`;
const FX_DRAGS = { from: "Change when the effect starts", to: "Change when the effect ends", in: "Change how the effect comes in", out: "Change how the effect goes away" };

function dragFx(e, item, id, part) {
  const effect = effectsOf(item).find(own => own.id === id), now = fxTimes(item, effect), pps = zoom(), base = S.film.revision, isWhole = !part && !now.isFrom && !now.isTo, ahead = fadeAhead(part, now);
  const sticky = [...edges(), now.first, now.last, ...effectsOf(item).filter(own => own.id !== id && isTimed(own)).flatMap(own => { const { from, to } = fxTimes(item, own); return [from, to]; })];
  let change = null;
  follow(e, {
    scroller: $("lanes"),
    click: () => chooseFx(item, id),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      if (isWhole) { S.live = { tip: `${id} lasts as long as ${item.id}. Drag one of its ends.` }; return paint(); }
      const found = draggedTime(now, part, dx / pps + ahead, sticky, e), times = { ...now, ...found.change };
      change = found.change;
      if (part === "from" || part === "to") Object.assign(times, fitFades(times.to - times.from, now.fadeIn, now.fadeOut));
      S.live = { fx: { key: fxKey(item, id), times }, guide: found.guide, tip: tellTime(part, times) };
      const values = fxValues(item, change);
      tryLive(() => fxSet(item, id, values));
      paint();
    },
    end: () => {
      chooseFx(item, id);
      if (S.live) { delete S.live.guide; delete S.live.tip; }
      if (!change || Object.entries(change).every(([name, value]) => Math.abs(value - now[name]) < 1e-3)) { S.live = null; return endLive(false); }
      const values = fxValues(item, change);
      tryTo(() => fxSet(item, id, values), FX_DRAGS[part] ?? "Move the effect", null, base);
    },
  });
}

/** The fades of a layer are those of its effects that come and go with it. */
function layerTimes(item) {
  const all = effectsOf(item).filter(effect => pick(effect.on) !== false), { live } = S, { begin, stop } = timesOfItem(item), moved = live?.bars?.[barKey(item)], from = moved?.from ?? begin, to = moved?.to ?? stop;
  const longest = (name, edge) => Math.max(0, ...all.filter(effect => pick(effect[edge]) == null).map(effect => pick(effect[name]) ?? 0)), fades = live?.fades?.key === barKey(item) ? live.fades : fitFades(to - from, longest("fade_in", "from"), longest("fade_out", "to"));
  return { from, to, first: begin, last: stop, fadeIn: fades.fadeIn, fadeOut: fades.fadeOut, hasIn: all.some(effect => pick(effect.from) == null), hasOut: all.some(effect => pick(effect.to) == null) };
}
const layerFadeOps = (item, { fadeIn, fadeOut }) => fxSetAll(item, effect => ({ ...(fadeIn !== undefined && pick(effect.from) == null && { fade_in: fadeValue(fadeIn) }), ...(fadeOut !== undefined && pick(effect.to) == null && { fade_out: fadeValue(fadeOut) }) }));
function dragLayerFade(e, item, part) {
  const now = layerTimes(item), pps = zoom(), ahead = fadeAhead(part, now), base = S.film.revision, sticky = edges(barKey(item));
  let change = null;
  follow(e, {
    scroller: $("lanes"),
    click: () => choose(item),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const found = draggedTime(now, part, dx / pps + ahead, sticky, e), times = { ...now, ...found.change }, own = change = found.change;
      S.live = { fades: { key: barKey(item), fadeIn: times.fadeIn, fadeOut: times.fadeOut }, guide: found.guide, tip: tellTime(part, times) };
      tryLive(() => layerFadeOps(item, own));
      paint();
    },
    end: () => {
      choose(item);
      if (S.live) { delete S.live.guide; delete S.live.tip; }
      if (change) tryTo(() => layerFadeOps(item, change), FX_DRAGS[part], null, base); else { S.live = null; endLive(false); }
    },
  });
}
/** The fades of a bar with their handles in its upper corners, beside its ends: those are what one takes hold of first. */
function viewFades({ from, to, fadeIn, fadeOut, hasIn = true, hasOut = true }, drag) {
  const pps = zoom(), wide = Math.max(3, (to - from) * pps), a = fadeIn * pps, b = fadeOut * pps, grip = (side, seconds) => h("b", { key: `fade-${side}`, class: `fadegrip ${side}`, "data-has": seconds > 1e-3, title: S.isDragging ? null : `Fade ${side}${seconds > 1e-3 ? `, ${seconds.toFixed(2)} s` : ""}. Drag it along the bar.`, "aria-hidden": "true", style: `${side === "in" ? "left" : "right"}:${fadeSpot(seconds, wide).toFixed(1)}px`, onpointerdown: e => { if (e.button) return; e.stopPropagation(); e.preventDefault(); drag(e, side); } });
  return [(a > 0.5 || b > 0.5) && h("svg", { key: "fades", class: "fades", viewBox: `0 0 ${wide.toFixed(1)} 100`, preserveAspectRatio: "none", "aria-hidden": "true" }, h("path", { d: `M0 0H${a.toFixed(1)}L0 100ZM${wide.toFixed(1)} 0H${(wide - b).toFixed(1)}L${wide.toFixed(1)} 100Z` })),
    wide > 44 && hasIn && grip("in", fadeIn), wide > 44 && hasOut && grip("out", fadeOut)];
}

// ---------- The rows below a selected element

/** How many rows its effects need. One effect that lasts as long as its layer is that layer's bar already. */
const fxRowCount = item => { const all = effectsOf(item); return !canHaveEffects(item) || isLayer(item) && all.length < 2 && !all.some(isTimed) ? 0 : all.length; };
function viewFxRows(item, cuts, depth = 1) {
  if (!fxRowCount(item)) return [];
  const pps = zoom(), all = effectsOf(item), drag = S.fxDrag, chosen = pickedFx();
  return all.map((effect, i) => {
    const { id, kind } = effect, times = fxTimes(item, effect), { from, to } = times, isOff = pick(effect.on) === false, isOn = chosen?.id === id && barKey(chosen.item) === barKey(item), isWhole = !times.isFrom && !times.isTo, wide = Math.max(3, (to - from) * pps), title = `${kitName(kind)}${kind === id ? "" : ` (${id})`} on ${item.id}. ${isWhole ? `As long as ${item.id}; drag an end to limit it to a part` : `${short(from)} – ${short(to)}`}`;
    const menu = e => { e.preventDefault(); e.stopPropagation(); chooseFx(item, id); openMenu(fxEntries(item, id), e.clientX, e.clientY); };
    return lane("keys", `fx-${fxKey(item, id)}`, LOW, [h("i", { class: "twisty" }), icon("effect"), h("span", { class: "cut grow", translate: "no" }, id, kind !== id && h("span", { class: "soft" }, ` ${kitName(kind)}`)),
      h("button", { class: "icon bare eye", "aria-pressed": String(!isOff), "aria-label": isOff ? `Turn ${id} on` : `Turn ${id} off`, title: isOff ? "Turn it on" : "Turn it off", onclick: e => { e.stopPropagation(); toggleEffect(item, id); } }, icon(isOff ? "closed" : "eye"))],
    [cuts, h("i", { key: "win", class: "kwin", style: `left:${(times.first * pps).toFixed(1)}px;width:${((times.last - times.first) * pps).toFixed(1)}px` }), to > from && h("div", {
      key: "bar", class: "bar", role: "button", tabindex: "0", "data-kind": "effect", "data-on": isOn, "data-whole": isWhole, "data-off": isOff, "aria-pressed": String(isOn), "aria-label": title, title: S.isDragging ? null : title, style: `left:${(from * pps).toFixed(1)}px;width:${wide.toFixed(1)}px`,
      onpointerdown: e => { if (e.button) return; e.stopPropagation(); dragFx(e, item, id, e.target.dataset.edge); }, onkeydown: e => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); chooseFx(item, id); } }, oncontextmenu: menu,
    }, wide > 34 && h("span", { key: "name", class: "name", translate: "no" }, h("span", { style: `left:${Math.max(0, S.view.x - from * pps).toFixed(0)}px` }, kitName(kind))), wide > 14 && ["from", "to"].map(edge => h("b", { key: edge, class: `edge ${edge}`, "data-edge": edge })), viewFades(times, (e, side) => dragFx(e, item, id, side)))],
    { class: "lane inner fxlane", style: `height:${LOW}px;--depth:${depth}`, "data-drop": drag?.line === i ? "before" : drag?.line === all.length && i === all.length - 1 ? "after" : null, labelProps: { "data-on": isOn, title: `${effectSpec(kind)?.about ?? ""} Drag it up or down to change the order: the upper one runs first.`, onpointerdown: e => dragFxLane(e, item, id), oncontextmenu: menu } });
  });
}
/** Drags the name of an effect to another place of the order. */
function dragFxLane(e, item, id) {
  if (e.button || e.target.closest("button")) return;
  const all = effectsOf(item), i = all.findIndex(own => own.id === id);
  let to = null;
  follow(e, {
    scroller: $("lanes"), click: () => chooseFx(item, id), cancel: () => { S.fxDrag = null; },
    move: ({ dy }) => { const next = clamp(i + Math.round(dy / LOW), 0, all.length - 1); to = next === i ? null : next; S.fxDrag = { id, line: to == null ? null : to > i ? to + 1 : to }; render(); },
    end: () => { S.fxDrag = null; if (to != null) moveEffect(item, id, to); },
  });
}
const toggleEffect = (item, id) => { const isOn = pick(effectsOf(item).find(own => own.id === id)?.on) !== false; return act(() => fxValueOps(item, id, "on", isOn ? false : undefined), isOn ? "Turn the effect off" : "Turn the effect on"); };
function fxEntries(item, id) {
  const all = effectsOf(item), i = all.findIndex(own => own.id === id), effect = all[i];
  return [["Split at the playhead", () => splitFx(item, id), "S"], ["Duplicate", () => copyEffect(item, id), "Ctrl D"], ["Remove", () => removeEffect(item, id), "Del"], null,
    ["Start at the playhead", () => trimFx(item, id, "from"), "["], ["End at the playhead", () => trimFx(item, id, "to"), "]"], ["All the time", () => tryTo(() => fxSet(item, id, { from: undefined, to: undefined }), "Show the effect all the time"), null, !isTimed(effect)], null,
    ["Run earlier", () => moveEffect(item, id, i - 1), null, i === 0], ["Run later", () => moveEffect(item, id, i + 1), null, i === all.length - 1], [pick(effect.on) === false ? "Turn on" : "Turn off", () => toggleEffect(item, id)]];
}
function trimFx(item, id, edge, t = S.t) {
  const now = fxTimes(item, effectsOf(item).find(own => own.id === id));
  if (edge === "from" ? t < now.first || t >= now.to : t <= now.from || t > now.last) return toast(`${id} cannot ${edge === "from" ? "start" : "end"} here.`);
  return tryTo(() => fxSet(item, id, fxValues(item, { [edge]: t })), FX_DRAGS[edge]);
}
function splitFx(item, id, t = S.t) {
  const all = effectsOf(item), i = all.findIndex(own => own.id === id), { from, to } = fxTimes(item, all[i]), next = freeId(id, takenFx(item));
  if (!isInside(t, from, to)) return toast(TOO_NEAR);
  return tryTo(() => {
    const cut = ms(t - timesOfItem(item).start), [[first], [second]] = cutFx([all[i]], cut), before = all[i + 1]?.id, motion = motionWith(list(read(item, "motion")), id, next, true);
    const one = { ...first, to: cut }, two = { ...structuredClone(second), id: next, from: cut };
    return [...fxListOps(item, all.toSpliced(i, 1, one, two), [...fxSet(item, id, { to: cut, fade_out: undefined }), { op: "insert", path: fxHome(item), value: two, ...(before && { before }) }]), ...(motion ? writes(item, { motion }) : [])];
  }, "Split the effect", () => chooseFx(item, next));
}

// ---------- In the properties

/** The time of one effect: always, or from one moment to another, and how it comes and goes. */
function viewFxTime(item, effect) {
  const { id } = effect, now = fxTimes(item, effect), base = `${fxHome(item)}/${id}`, isPart = isTimed(effect), about = item.source === "film" ? "Seconds of the film" : "Seconds of the scene", { start } = timesOfItem(item);
  if (isLayer(item) && effectsOf(item).length < 2 && !isPart) return null;
  const field = (name, label, rest) => numberField(label, { path: `${base}/${name}`, value: pick(effect[name]), look: () => pick(effectsOf(item).find(own => own.id === id)?.[name]), ops: value => fxSet(item, id, { [name]: name.startsWith("fade") && value === 0 ? undefined : value }), unit: "s", isOptional: true, least: 0, step: 0.1, ...rest });
  const setPart = part => tryTo(() => { const { first, last } = now, span = spanIn(first, last); return fxSet(item, id, part === "all" ? { from: undefined, to: undefined } : fxValues(item, span.to - span.from > last - first - 1e-3 ? { from: first, to: (first + last) / 2 } : span)); }, part === "all" ? "Show the effect all the time" : "Show the effect for a part");
  return h("div", { key: "time", class: "fxtime" }, switchField("Seen", isPart ? "part" : "all", [["all", "All the time", `As long as ${item.id}`], ["part", "For a part", "From one moment to another"]], setPart),
    h("div", { class: "pair" }, isPart && field("from", "Starts at", { hint: "0", title: `${about}. Empty: from the beginning of ${item.id}.` }), isPart && field("to", "Ends at", { hint: String(+(now.last - start).toFixed(2)), title: `${about}. Empty: until the end of ${item.id}.` }),
      field("fade_in", "Fades in", { hint: "0", title: "Seconds in which it comes in" }), field("fade_out", "Fades out", { hint: "0", title: "Seconds in which it goes away" })));
}
/** For a clip: the effects of its place in the scene. */
function viewClipEffects(clip) {
  const item = fxItemOf(clip), others = list(lineScene(clip.scene)?.clips).filter(bar => bar.slot === item?.id && bar.id !== clip.id);
  return item && part("effects", effectsOf(item).length ? `Effects (${effectsOf(item).length})` : "Effects", [viewEffectList(item, clip), others.length > 0 && effectsOf(item).length > 0 && h("p", { key: "others", class: "soft" }, `They belong to “${item.id}”, the place of this clip, and to its time in the scene. ${others.map(bar => bar.id).join(", ")} ${others.length > 1 ? "lie" : "lies"} there too.`)]);
}

/** The properties of a layer of effects. */
function viewLayer(item) {
  const { base, over } = homeOf(item), now = timesOfItem(item), times = layerTimes(item), all = effectsOf(item), box = boxForPick(), isBox = ["x", "y", "w", "h"].some(name => read(item, name) !== undefined), stack = stackOf(item), i = stack.indexOf(item.id), unit = item.source === "film" ? "Seconds of the film" : "Seconds of the scene", isInside = barsTo(item).length > 1;
  const above = i < 0 ? [] : [...stack.slice(i + 1), ...(item.source === "film" ? [] : list(S.line?.elements).map(bar => bar.id))].filter(id => !all.some(own => own.id === id)), fade = (name, side, label) => numberField(label, { path: `${base}/effects#${name}`, value: +times[side].toFixed(3) || undefined, look: () => +layerTimes(item)[side].toFixed(3) || undefined, ops: value => layerFadeOps(item, { [side]: value ?? 0 }), unit: "s", hint: "0", isOptional: true, least: 0, step: 0.1 });
  // A box for every format at once, or for this output alone.
  const half = (w, h) => ({ x: Math.round(w * 0.25), y: Math.round(h * 0.25), w: Math.round(w * 0.5), h: Math.round(h * 0.5) }), newBox = () => S.only ? writes(item, half(output().w, output().h)) : Object.entries(boxFor(half)).map(([name, value]) => ({ op: "set", path: `${over && isOfScene(item) ? over : base}/${name}`, value }));
  const setBox = kind => tryTo(() => kind === "box" ? newBox() : writes(item, { x: undefined, y: undefined, w: undefined, h: undefined, radius: undefined, rotation: undefined }), kind === "box" ? "Change only a box" : "Change the whole picture");
  return h("div", { key: barKey(item), class: "body tight" },
    viewTitle("effect", item.id, `Effects on what lies below, ${isInside ? `in ${barsTo(item).at(-2).id}` : item.source === "film" ? "over the whole film" : over ? "from the template" : `only in scene ${item.scene}`}`, over ? null : base), viewReach(item),
    (S.anim || pickedKeys().size > 0) && viewMotionNow(item),
    part("effects", all.length > 1 ? `Effects (${all.length})` : "Effect", viewEffectList(item)),
    part("time", "Time", h("div", { class: "pair" }, elementNumber(item, "from", "Starts at", { unit: "s", hint: "0", least: 0, isOptional: true, step: 0.1, title: `${unit}. Empty: from the beginning.` }), elementNumber(item, "to", "Ends at", { unit: "s", hint: String(+(now.stop - now.start).toFixed(2)), least: 0, isOptional: true, step: 0.1, title: `${unit}. Empty: until the end.` }),
      times.hasIn && fade("fade_in", "fadeIn", "Fades in"), times.hasOut && fade("fade_out", "fadeOut", "Fades out"))),
    part("changes", "What it changes", [
      !over && !isInside && switchField("Lies over", item.source === "film" ? "film" : "scene", [["film", "Everything", "All scenes that it lasts over, also across their cuts"], ["scene", item.source === "film" ? "One scene" : `Scene ${cutText(item.scene, 14)}`, "Moves along with the scene, and is cut to its length"]], place => place === "film" ? makeFilm(item) : makeScene(item)),
      switchField("In", isBox ? "box" : "all", [["all", "The whole picture"], ["box", "A box", "Only what lies in a box. Drag it on the picture"]], setBox),
      h("div", { key: "numbers", class: "pair" }, isBox && !S.anim && [elementNumber(item, "x", "X", { hint: "0", isOptional: true }), elementNumber(item, "y", "Y", { hint: "0", isOptional: true })], isBox && [elementNumber(item, "w", "Width", { hint: box ? String(Math.round(box.w)) : "", isOptional: true }), elementNumber(item, "h", "Height", { hint: box ? String(Math.round(box.h)) : "", isOptional: true }), elementNumber(item, "radius", "Corner radius", { hint: "0", least: 0, isOptional: true })],
        !S.anim && elementNumber(item, "opacity", "Strength", { unit: "%", factor: 100, hint: "100", least: 0, most: 100, isOptional: true, title: "How much of the changed picture is seen" }), viewBlend(item)),
      h("p", { key: "above", class: "soft" }, above.length ? `Not changed, because ${above.length > 1 ? "they lie" : "it lies"} above: ${above.join(", ")}.` : "It lies above everything, so it changes all of it. Send it backward to keep a title clear.")]),
    part("mask", "Mask", viewShapeMask(item)),
    list(read(item, "motion")).length > 0 && part("motion", "Motion", viewMoveList(item)),
    part("layer", "Layer", h("div", { class: "acts" }, h("button", { disabled: i < 0 || i >= stack.length - 1, title: "Page up", onclick: () => shiftLayer(item, 1) }, icon("up"), "Forward"), h("button", { disabled: i <= 0, title: "Page down", onclick: () => shiftLayer(item, -1) }, icon("down"), "Backward"), h("button", { title: "Changes on the picture and of the values become keyframes (A)", "aria-pressed": String(!!S.anim), onclick: toggleAnimate }, icon("key"), "Animate"), h("button", { onclick: () => deleteItem(item) }, icon("bin"), "Delete"))),
    back(item.scene ?? S.sel));
}

// ---------- On the picture

/** The layers of effects that work at the playhead. They show nothing themselves, so they are taken here instead of on the picture. */
function viewFxHere() {
  if (S.playing || !S.boxes.all.length || S.boxes.key !== wantedBoxes().key && !S.isDragging) return null;
  const all = S.boxes.all.filter(box => box.kind === "adjust" && (box.seen && list(box.effects).some(({ weight }) => weight > 0) || isSame(itemOfBox(box), S.pick) && box.seen)).toReversed();
  if (!all.length) return null;
  return h("div", { key: "fxhere", class: "fxhere", role: "group", "aria-label": "Effects on the picture here" }, all.map(box => {
    const item = itemOfBox(box), kinds = effectsOf(item).filter(own => pick(own.on) !== false).map(own => kitName(own.kind)).join(", ");
    return h("button", { key: barKey(item), "aria-pressed": String(isPicked(item)), title: `${kinds}: changes all that lies below. Click to select it.`, onclick: e => e.shiftKey ? toggleMore(item) : choose(item), oncontextmenu: e => { e.preventDefault(); if (!isPicked(item)) choose(item); openMenu(layerEntries(item), e.clientX, e.clientY); }, onpointerenter: () => { S.hover = box; paint(); }, onpointerleave: () => { S.hover = null; paint(); } }, icon("effect"), h("span", { class: "cut", translate: "no" }, item.id));
  }));
}

/** A copy of a layer comes behind it, where there is room for it. */
function copyLayer(item) {
  const id = freeElement(item.id), { start, end, begin, stop } = timesOfItem(item), room = end - stop, isBehind = room > Math.min(0.5, stop - begin) - 1e-3, by = isBehind ? stop - begin : 0;
  return tryTo(() => { const element = shiftFx({ ...structuredClone(elementOf(item)), id }, by); if (by) { element.from = ms(stop - start); element.to = ms(Math.min(stop + by, end) - start); } return insertAbove(item, element); }, "Duplicate", () => choose({ ...item, id })).then(seq => { if (seq && !isBehind) toast(`${id} lies at the same time as ${item.id}, because nothing is free behind it.`, undoStep(seq), "info"); });
}
/** Pastes layers of effects at the playhead: over the film if they were there, or else into the scene. */
function pasteLayers(all, home) {
  const first = Math.min(...all.map(({ from }) => from ?? 0)), start = home?.from ?? 0, end = home?.to ?? total(), taken = takenElements(), ids = [];
  tryTo(() => all.map(({ element: given, from, to, motion }) => {
    const element = { ...structuredClone(given), id: freeId(given.id, taken) }, begin = ms(onFrame(S.t) - start + (from ?? 0) - first), stop = to == null ? null : begin + to - (from ?? 0);
    taken.add(element.id); ids.push(element.id);
    if (begin > 1e-3) element.from = begin;
    if (stop != null && stop < end - start - 1e-3) element.to = ms(stop);
    if (motion) element.motion = structuredClone(motion);
    shiftFx(element, begin);
    return home ? { op: "insert", path: `script/scenes/${home.id}/elements`, value: { element } } : { op: "insert", path: "script/elements", value: element };
  }), "Paste", () => { const items = ids.map(id => home ? ofScene(home.id, id) : ofFilm(id)); choose(items.at(-1)); S.more = items.slice(0, -1); }).then(seq => seq && toast(`Pasted ${ids.join(", ")} at ${clock(S.t)}`, undoStep(seq), "info"));
}
/** Keeps an effect for pasting: onto what is selected then, or over everything. */
function copyFx({ item, id }) {
  const effect = effectsOf(item).find(own => own.id === id), { from, to } = fxTimes(item, effect), tracks = list(read(item, "motion")).flatMap(entry => entry.tracks && Object.keys(pick(entry.tracks)).some(track => track.startsWith(`${id}.`)) ? [entry] : []);
  S.clip = { kind: "effect", effect: structuredClone(effect), seconds: isTimed(effect) ? to - from : null };
  toast(`Copied ${id}${tracks.length ? " without its keyframes" : ""}. Select a layer or a clip and press Ctrl V.`, null, "info");
}
function pasteFx() {
  const { effect, seconds } = S.clip, item = fxItemOf(), { id: _, kind, from: __, to: ___, ...values } = effect;
  if (!item) { const from = onFrame(S.t); return addLayer(kind, { scene: null, first: 0, last: total(), from, to: Math.min(total(), from + (seconds ?? LAYER_SECONDS)) }, values); }
  const { begin, stop } = timesOfItem(item), from = onFrame(S.t), times = seconds == null || from < begin || from >= stop ? {} : fxValues(item, { from, to: Math.min(stop, from + seconds) });
  return addEffect(item, kind, { ...values, ...times });
}
