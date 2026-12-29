"use strict";

// ---------- Transitions on the cuts between scenes and clips, and between two layers that follow each other

const JOINS = [["cut", "Cut", "The next one is there at once"], ["crossfade", "Crossfade", "The next one fades in over this one"], ["slide", "Slide", "Both move, one pushes the other away"], ["wipe", "Wipe", "An edge uncovers the next one"], ["morph", "Morph", "What is in both scenes travels to its new place, the rest fades"]];
const WAYS = [["left", "←", "to the left"], ["right", "→", "to the right"], ["up", "↑", "up"], ["down", "↓", "down"]];
const usualWay = kind => kind === "slide" ? "left" : "right";
const joinName = join => `${JOINS.find(([kind]) => kind === join.kind)?.[1] ?? join.kind}${["slide", "wipe"].includes(join.kind) ? ` ${WAYS.find(([way]) => way === join.direction)?.[2] ?? ""}` : ""}`;

/** A cut is selected as `{kind: "cut", of, id, scene}`: `id` is the scene, the clip or the layer that comes. */
const sceneCut = id => ({ kind: "cut", of: "scene", id, scene: null });
const clipCut = (scene, id) => ({ kind: "cut", of: "clip", id, scene });
const layerCut = (item, before) => ({ kind: "cut", of: "layer", id: item.id, scene: item.scene, source: item.source, before });
const joinPath = item => item.of === "scene" ? `script/scenes/${item.id}/transition` : `script/scenes/${item.scene}/clips/${item.id}/transition`;

/** What is on both sides of a cut, when it is, and how one replaces the other. */
function joinOf(item) {
  if (item.of === "layer") return layerJoin(item);
  let at, before, seconds;
  if (item.of === "scene") {
    const all = list(S.line?.scenes), i = all.findIndex(scene => scene.id === item.id);
    if (i < 1) return null;
    [at, before, seconds] = [all[i].from, all[i - 1].id, all[i].to - all[i].from];
  } else {
    const home = lineScene(item.scene), bar = home?.clips.find(clip => clip.id === item.id), queue = list(home?.clips).filter(clip => clip.slot === bar?.slot), i = queue.indexOf(bar);
    if (i < 1) return null;
    [at, before, seconds] = [bar.from, queue[i - 1].id, bar.to - bar.from];
  }
  const own = resolve(joinPath(item)).value, kind = own?.kind ?? "cut", isOn = kind !== "cut";
  return { at, before, most: seconds, kind, length: isOn ? Math.min(own.length ?? 0.5, seconds) : 0, direction: own?.direction ?? usualWay(kind), ease: own?.ease ?? "power2InOut" };
}

function setJoin(item, change) {
  if (item.of === "layer") return setLayerJoin(item, change);
  const now = joinOf(item), kind = change.kind ?? now.kind, isNew = now.kind === "cut", other = kind !== now.kind;
  if (!now) return;
  if (kind === "cut" && isNew) return;
  if (kind === "morph" && item.of !== "scene") return toast("Morph works between scenes only, because it follows their elements.");
  const next = { kind, length: ms(clamp(change.length ?? (isNew ? 0.5 : now.length), 1 / fps(), now.most)) };
  if (["slide", "wipe"].includes(kind)) next.direction = change.direction ?? (other ? usualWay(kind) : now.direction);
  const ease = change.ease ?? now.ease;
  if (ease !== "power2InOut") next.ease = ease;
  return act(() => write(joinPath(item), kind === "cut" ? undefined : next), kind === "cut" ? "Remove the transition" : isNew ? "Add a transition" : "Change the transition", () => { choose({ ...item }); if (change.kind) lookAt(item); });
}
/** Puts the playhead into the middle of a transition, where it can be judged. */
function lookAt(item) {
  const join = joinOf(item);
  if (!join) return;
  S.t = snap(join.at + join.length / 2);
  S.hold = false;
}

// ---------- Two layers on one lane

/** Layers that follow each other share a lane: bottom first, each lane in the order of time. */
function packBars(bars, isSound) {
  const lanes = [];
  for (const bar of list(bars)) {
    const lane = lanes.at(-1), first = lane?.[0], last = lane?.at(-1), isLike = lane && isTallKind(first.kind) === isTallKind(bar.kind) && first.source === bar.source && (!isSound || first.src === bar.src);
    const joins = (a, b) => a.from != null && b.from != null && !a.loop && Math.abs(b.from - a.to) <= (isSound ? Infinity : 1.5 / fps()) && b.from >= a.to - 1e-3 || !isSound && b.from > a.from && b.to > a.to && a.to > b.from && a.to - b.from <= Math.min(3, (b.to - b.from) / 2, (a.to - a.from) / 2) && isFading(a, b);
    if (isLike && joins(last, bar)) lane.push(bar); else if (isLike && joins(bar, first)) lane.unshift(bar); else lanes.push([bar]);
  }
  return lanes;
}
const isTallKind = kind => ["image", "svg", "video"].includes(kind);
/** Whether two bars that overlap do so for a crossfade: the upper one fades where they do. */
const isFading = (a, b) => [a, b].some(bar => list(bar.tweens).some(tween => tween.prop === "opacity" && (bar === b ? tween.from === 0 : tween.to === 0) && Math.abs(tween.start - b.from) < 0.02 && Math.abs(tween.end - a.to) < 0.02));

const besideOf = item => ({ kind: "element", id: item.before, scene: item.scene, source: item.source });
const asLayer = item => ({ kind: "element", id: item.id, scene: item.scene, source: item.source });
function layerJoin(item) {
  const a = barsTo(besideOf(item)).at(-1), b = barsTo(asLayer(item)).at(-1);
  if (!a || !b || a.from == null || b.from == null) return null;
  const length = Math.max(0, a.to - b.from), isOn = length > 0.5 / fps(), tween = isOn && [...list(b.tweens), ...list(a.tweens)].find(tween => tween.prop === "opacity" && Math.abs(tween.start - b.from) < 0.02);
  return { at: b.from, before: item.before, most: b.to - b.from, kind: isOn ? "crossfade" : "cut", length: isOn ? length : 0, direction: null, ease: tween?.ease ?? "power2InOut" };
}
function setLayerJoin(item, change) {
  if (!["cut", "crossfade", undefined].includes(change.kind)) return toast("Two layers can only crossfade. Slide, wipe and morph work between scenes, the first two also between clips.");
  const now = joinOf(item), kind = change.kind ?? now.kind, isOn = kind !== "cut", a = besideOf(item), b = asLayer(item);
  if (!isOn && now.kind === "cut") return;
  const length = isOn ? onFrame(clamp(change.length ?? (now.length || 0.5), 1 / fps(), now.most)) : 0, ease = change.ease ?? now.ease;
  return tryTo(() => {
    const stack = stackOf(b), isAbove = stack.indexOf(b.id) > stack.indexOf(a.id), over = isAbove ? b : a, home = timesOfItem(a), until = now.at + length, isVideo = read(a, "kind") === "video";
    if (isVideo && until > home.begin + leftIn(read(a, "src"), read(a, "in") ?? 0) + 1e-3) throw new Error(`${a.id} has no more film for ${length.toFixed(2)} s after the cut. Trim its end first, or make the crossfade shorter.`);
    if (until > home.end + 1e-3) throw new Error("The crossfade would last longer than the scene.");
    const model = motionModel(over), end = isAbove ? valueAt(model, "opacity", now.at + Math.max(now.length, length)) : 0, begin = isAbove ? 0 : now.kind === "cut" ? valueAt(model, "opacity", now.at - near()) : valueAt(model, "opacity", now.at);
    if (now.kind !== "cut") for (const own of model.entries) if (own.tracks.opacity && !own.preset) { const kept = own.tracks.opacity.filter(key => key.at < now.at - near() || key.at > now.at + now.length + near()); if (kept.length < own.tracks.opacity.length) { ownTracks(model, own); own.tracks.opacity = kept; } }
    if (isOn) { putKeys(model, now.at, { opacity: begin }); putKeys(model, until, { opacity: isAbove ? end || 1 : 0 }, { ease }); }
    const motion = motionJson(model);
    return [...writes(a, { to: ms(until - home.start) }), ...motionWrites(over, motion.length ? motion : undefined)];
  }, isOn ? "Crossfade" : "Remove the crossfade", () => { choose({ ...item }); if (change.kind) lookAt(item); });
}

// ---------- On the timeline

/** A handle on the cut; with a transition a strip as long as it lasts. */
function viewJoin(item, wide) {
  const join = joinOf(item);
  if (!join) return null;
  const key = `join-${item.of}-${item.scene ?? ""}-${item.id}`, pps = zoom(), length = S.live?.join?.key === key ? S.live.join.length : join.length, isOn = join.kind !== "cut", isPicked = isSame(S.pick, item), isTarget = S.spot?.cut && isSame(S.spot.cut, item);
  if (!isOn && wide < 26 && !isPicked) return null;
  const label = isOn ? `${joinName(join)}, ${join.length.toFixed(2)} s, into ${item.id}` : `Cut to ${item.id}. Choose a transition.`;
  return h("div", { key, class: "join", role: "button", tabindex: "0", "aria-pressed": String(isPicked), "aria-label": label, title: S.isDragging ? null : isOn ? `${label}. Click to change it, drag its end for the length.` : label, "data-on": isOn, "data-target": !!isTarget, "data-drag": !!S.carry && S.carry.kind === "join",
    style: isOn ? `left:${(join.at * pps).toFixed(1)}px;width:${Math.max(20, length * pps).toFixed(1)}px` : `left:${(join.at * pps - 10).toFixed(1)}px;width:20px`,
    onpointerdown: e => { e.stopPropagation(); if (e.button) return; isOn ? dragJoin(e, item, key, join) : openJoin(e.currentTarget, item); },
    onkeydown: e => {
      const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
      if (e.key === "Enter" || e.key === " ") { e.preventDefault(); e.stopPropagation(); openJoin(e.currentTarget, item); }
      else if (by && isOn && !S.busy) { e.preventDefault(); e.stopPropagation(); setJoin(item, { length: join.length + by / fps() }); }
    } }, icon("join"), isOn && length * pps > 84 && h("span", { class: "cut" }, JOINS.find(([kind]) => kind === join.kind)[1]), isOn && h("b", { class: "edge to", "data-edge": "to" }));
}
function openJoin(node, item) {
  const rect = node.getBoundingClientRect();
  const { at, length } = joinOf(item);
  if (S.t < at || S.t > at + length) seek(at + length / 2, true);
  choose(item);
  setTimeout(() => { S.pick && openPop({ kind: "join" }, rect); });
}
function dragJoin(e, item, key, join) {
  const pps = zoom(), node = e.currentTarget, sticky = edges(), isEdge = !!e.target.dataset.edge || join.length * pps < 30;
  let length = join.length;
  follow(e, {
    scroller: $("lanes"),
    click: () => openJoin(node, item),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      if (!isEdge) { S.live = { tip: "A transition starts at the cut. Drag its end to change the length." }; return paint(); }
      const stuck = stick([join.at + join.length + dx / pps], sticky, e);
      length = clamp(join.length + dx / pps + stuck.by, 1 / fps(), Math.min(join.most, 10));
      if (item.of !== "layer") tryLive(() => write(joinPath(item), { ...resolve(joinPath(item)).value, length: ms(length) }));
      S.live = { join: { key, length }, guide: stuck.guide, tip: `${joinName(join)}, ${length.toFixed(2)} s` };
      paint();
    },
    end: () => {
      if (!isEdge || Math.abs(length - join.length) < 1e-3) { S.live = null; return; }
      delete S.live.guide; delete S.live.tip;
      Promise.resolve(setJoin(item, { length })).then(seq => { if (!seq) { S.live = null; render(); } });
    },
  });
}

/** The cut that is closest to a place on the timeline. */
function cutNear(clientX, clientY) {
  const spot = clientX == null ? { t: S.t, section: "scenes" } : spotAt(clientX, clientY);
  if (!spot || !S.line) return null;
  const all = spot.section === "clips" ? list(lineScene(spot.scene)?.clips).filter(clip => clip.slot === spot.slot).slice(1).map(clip => [clip.from, clipCut(spot.scene, clip.id)]) : S.line.scenes.slice(1).map(scene => [scene.from, sceneCut(scene.id)]);
  const [best] = all.sort((a, b) => Math.abs(a[0] - spot.t) - Math.abs(b[0] - spot.t));
  return best && (clientX == null || Math.abs(best[0] - spot.t) * zoom() < 80) ? { cut: best[1], at: best[0] } : null;
}

// ---------- The choice, with a moving preview of each kind

/** Small pictures of both sides. */
function sidesOf(item) {
  const join = joinOf(item);
  if (item.of === "scene") return [join?.before, item.id].map(id => S.thumbs.get(`${S.out}/${id}`)?.url);
  if (item.of === "clip") { const clips = lineScene(item.scene).clips, a = clips.find(clip => clip.id === join?.before), b = clips.find(clip => clip.id === item.id); return [a && thumbOf(a.src, a.in + a.to - a.from - 0.1), b && thumbOf(b.src, b.in)]; }
  return [besideOf(item), asLayer(item)].map(one => { const src = read(one, "src"); return src && thumbOf(src, read(one, "in") ?? 0); });
}
function viewTile([kind, name, about], sides, { way, isOn, onclick, ...rest }) {
  const side = (which, url) => h("i", { class: `side ${which}`, style: url ? `background-image:url(${url})` : null });
  return h("button", { key: `${kind}-${way ?? ""}`, class: "kind", "aria-pressed": isOn == null ? null : String(isOn), title: about, onclick, ...rest },
    h("span", { class: "scenelet", "data-kind": kind, "data-way": way ?? usualWay(kind), "aria-hidden": "true" }, side("a", sides[0]), kind === "wipe" ? h("i", { class: "window" }, side("b", sides[1])) : side("b", sides[1]), kind === "morph" && h("i", { class: "traveller" })), h("span", null, name));
}
const kindsFor = item => JOINS.filter(([kind]) => item.of === "scene" || (item.of === "clip" ? kind !== "morph" : ["cut", "crossfade"].includes(kind)));

function viewWays(item, join) {
  return ["slide", "wipe"].includes(join.kind) && h("div", { key: "ways", class: "ways", role: "group", "aria-label": "Direction" }, h("span", null, "Direction"), WAYS.map(([way, sign, name]) => h("button", { key: way, class: "icon", "aria-pressed": String(join.direction === way), "aria-label": `${nameOf(join.kind)} ${name}`, title: `${nameOf(join.kind)} ${name}`, onclick: () => setJoin(item, { direction: way }) }, sign)));
}
function viewJoinPop() {
  const { item } = S.pop, join = item && joinOf(item);
  if (!join) return null;
  const sides = sidesOf(item), key = `join-${item.of}-${item.scene ?? ""}-${item.id}`, length = S.live?.join?.key === key ? S.live.join.length : join.length;
  return [h("header", { key: "head", class: "pophead" }, h("b", null, item.of === "scene" ? `From ${join.before} to ${item.id}` : item.of === "clip" ? `Clip ${join.before} to ${item.id}` : `${join.before} to ${item.id}`), h("button", { class: "bare", title: "Play the cut over and over (L)", onclick: loopMove }, icon(S.loop ? "pause" : "loop"), S.loop ? "Stop" : "Loop"), iconButton("x", "Close", { onclick: closePop })),
    h("div", { key: "kinds", class: "kinds" }, kindsFor(item).map(one => viewTile(one, sides, { way: one[0] === join.kind ? join.direction : null, isOn: one[0] === join.kind, onclick: () => setJoin(item, { kind: one[0] }) }))),
    viewWays(item, join),
    join.kind !== "cut" && h("label", { key: "length", class: "slide" }, h("span", null, "Length"), h("input", { type: "range", min: "0.1", max: String(Math.min(3, Math.max(0.2, join.most)).toFixed(1)), step: "0.1", value: length.toFixed(1), oninput: e => { S.live = { join: { key, length: Number(e.target.value) } }; if (item.of !== "layer") tryLive(() => write(joinPath(item), { ...resolve(joinPath(item)).value, length: Number(e.target.value) })); paint(); }, onchange: e => setJoin(item, { length: Number(e.target.value) }) }), h("b", { class: "num" }, `${length.toFixed(2)} s`)),
    join.kind === "morph" && h("p", { key: "morph", class: "soft" }, (n => n ? `${plural(n, "element")} will travel. The properties on the right show which.` : "Nothing is in both scenes yet. The properties on the right show how to match things.")(matchesOf(item).travels.length))];
}

function viewCut(item) {
  const join = joinOf(item), what = { scene: "Cut between two scenes", clip: `Cut between two clips in ${item.scene}`, layer: "Where one layer follows another" }[item.of];
  const spot = item.of !== "layer" && resolve(joinPath(item));
  return h("div", { key: `cut-${item.id}`, class: "body" }, viewTitle("join", `${join.before} to ${item.id}`, what),
    h("section", { key: "kind" }, h("div", { class: "kinds small" }, kindsFor(item).map(one => viewTile(one, sidesOf(item), { way: one[0] === join.kind ? join.direction : null, isOn: one[0] === join.kind, onclick: () => setJoin(item, { kind: one[0] }) }))), viewWays(item, join),
      join.kind !== "cut" && h("div", { class: "pair" }, numberField("Length", { path: `join/${item.of}/${item.scene ?? ""}/${item.id}`, value: ms(join.length), look: () => ms(joinOf(item)?.length ?? 0), ops: value => joinOps(item, { length: value }), unit: "s", least: ms(1 / fps()), step: 0.1 })),
      join.kind !== "cut" && h("p", { class: "soft" }, item.of === "layer" ? `${join.before} goes on below for that time.` : "It starts at the cut and moves nothing in time: the scene, voice and music after it stay where they are."),
      spot && spot.shared.length > 0 && join.kind !== "cut" && h("p", { class: "soft" }, `Also in ${spot.shared.map(out => out.name).join(", ")}.`),
      h("div", { class: "acts" }, h("button", { onclick: loopMove }, icon("loop"), S.loop ? "Stop" : "Play in a loop"), join.kind !== "cut" && h("button", { onclick: () => setJoin(item, { kind: "cut" }) }, icon("bin"), "Remove"))),
    join.kind === "morph" && viewMatches(item, join),
    join.kind !== "cut" && h("section", { key: "ease" }, h("h3", { class: "lab" }, "How it moves"), viewEases(join.ease, ease => setJoin(item, { ease }))),
    back(item.of === "scene" ? item.id : item.scene ?? S.sel));
}
/** Only the length, for a field that saves while someone types. */
function joinOps(item, { length }) {
  if (item.of !== "layer") return write(joinPath(item), { ...resolve(joinPath(item)).value, length: ms(Math.min(length, joinOf(item).most)) });
  setTimeout(() => setLayerJoin(item, { length }));
  return [];
}

/** The kinds to drag onto a cut. */
function viewJoinSide() {
  const near = S.pick?.kind === "cut" ? { cut: S.pick } : cutNear(), sides = near ? sidesOf(near.cut) : [];
  const all = JOINS.slice(1).flatMap(one => ["slide", "wipe"].includes(one[0]) ? WAYS.map(([way, , name]) => [[one[0], `${one[1]} ${name}`, one[2]], way]) : [[one, null]]);
  return [h("div", { key: "how", class: "mediabar" }, h("p", { class: "soft" }, S.line?.scenes.length > 1 ? "Drag one onto a cut in the timeline, or click it for the selected cut or the one next to the playhead." : "A film needs two scenes, or two clips in one place, for a transition.")),
    h("div", { key: "kinds", class: "scroll kinds side" }, all.map(([one, way]) => viewTile(one, sides, { way, draggable: "true", onclick: () => { const own = S.pick?.kind === "cut" ? { cut: S.pick } : cutNear(); own ? setJoin(own.cut, { kind: one[0], ...(way && { direction: way }) }) : toast("There is no cut near the playhead."); },
      ondragstart: e => { S.carry = { kind: "join", join: { kind: one[0], ...(way && { direction: way }) } }; e.dataTransfer.effectAllowed = "copy"; e.dataTransfer.setData("text/plain", one[1]); }, ondragend: endCarry })))];
}

// ---------- Morph: what is in both scenes

/** The elements that move on their own, as the engine takes a scene apart (`units` in transition.rs). */
function unitsOf(scene) {
  const all = [], walk = bars => {
    for (const bar of list(bars)) {
      const item = ofScene(scene, bar.id, bar.source), is = prop => read(item, prop);
      const isPlain = !bar.moves && !bar.timed && (is("opacity") ?? 1) >= 1 && !is("rotation") && (is("scale") ?? 1) === 1 && is("clip") == null && (is("shadow") == null || bar.kind === "rect");
      if (["group", "repeat"].includes(bar.kind) && isPlain) { walk(bar.inside); continue; }
      all.push({ id: bar.id, kind: bar.kind, text: bar.text, item });
      if (bar.kind === "rect" && isPlain) walk(bar.inside);
    }
  };
  walk(lineScene(scene)?.elements);
  return all;
}
function matchesOf(item) {
  const join = joinOf(item), before = unitsOf(join.before), after = unitsOf(item.id), isIn = (all, one) => all.some(other => other.id === one.id && other.kind === one.kind);
  return { travels: after.filter(one => isIn(before, one)), leaves: before.filter(one => !isIn(after, one)), comes: after.filter(one => !isIn(before, one)) };
}
function viewMatches(item, join) {
  const { travels, leaves, comes } = matchesOf(item), sign = one => icon(KIND_ICON[one.kind] ?? "rect"), named = one => h("span", { class: "grow cut", title: one.text ?? one.id }, h("b", { translate: "no" }, one.id), one.text && h("span", { class: "soft" }, ` ${one.text}`));
  return h("section", { key: "matches", class: "matches" }, h("h3", { class: "lab" }, travels.length ? `${plural(travels.length, "element")} travel${travels.length === 1 ? "s" : ""}` : "Nothing travels yet"),
    travels.length ? h("ul", null, travels.map(one => h("li", { key: one.id }, sign(one), named(one)))) : h("p", { class: "soft" }, "A morph moves what has the same name and kind in both scenes."),
    leaves.length > 0 && h("h3", { class: "lab" }, `Only in ${join.before}, fades out`),
    leaves.length > 0 && h("ul", null, leaves.map(one => {
      const fits = comes.filter(other => other.kind === one.kind);
      return h("li", { key: one.id, class: "two" }, h("div", null, sign(one), named(one)), h("div", { class: "acts" }, h("button", { class: "link", title: `Puts a copy into ${item.id}, so that it goes on there`, onclick: () => takeAlong(one.item, item.id) }, `Take to ${cutText(item.id, 12)}`),
        fits.length > 0 && h("select", { value: "", "aria-label": `Match ${one.id} with an element of ${item.id}`, onchange: e => { const other = fits.find(other => other.id === e.target.value); e.target.value = ""; if (other) matchUp(one, other, join.before, item.id); } }, h("option", { key: "", value: "" }, "Match with…"), fits.map(other => h("option", { key: other.id, value: other.id }, other.id)))));
    })),
    comes.length > 0 && h("h3", { class: "lab" }, `Only in ${item.id}, fades in`), comes.length > 0 && h("ul", null, comes.map(one => h("li", { key: one.id }, sign(one), named(one)))));
}

/** Gives two elements one name, so that a morph takes them for the same thing. An element of a scene is renamed rather than
 *  one of the template. */
function matchUp(before, after, from, to) {
  const isOwn = one => one.item.source === "scene", [other, name] = isOwn(after) || !isOwn(before) ? [after, before.id] : [before, after.id], home = other === after ? to : from;
  if (elementIn(sceneOf(home).elements, name) || elementIn(S.film.template.layouts?.[pick(sceneOf(home).layout)]?.elements, name)) return toast(`Scene ${home} has another element called ${name} already. Rename that one first.`);
  const { base } = homeOf(other.item);
  tryTo(() => [{ op: "rename", path: base, id: name }], "Match", () => {}).then(seq => seq && toast(`${other.id} is called ${name} now${base.startsWith("template/") ? `, in every scene with the layout ${pick(sceneOf(home).layout)}` : ""}. It travels with the morph.`, ["Undo", () => takeBack(steps().find(step => step.active.includes(seq)))]));
}

/** An element as one that could stand in any scene: with its words, and with the place that the picture shows it at. */
async function asOwn(item) {
  const kind = read(item, "kind"), { over } = homeOf(item), isFree = !over && barsTo(item).length < 2, changes = over ? at(over) : null;
  if (item.id.includes("/")) { toast("A row of a list belongs to its list and cannot be taken by itself."); return null; }
  const element = withWords({ ...structuredClone(elementOf(item)), ...Object.fromEntries(Object.entries(structuredClone(changes ?? {})).filter(([, value]) => value != null)) }, item.scene ?? S.sel);
  for (const key of ["from", "to", "motion", "hidden"]) delete element[key];
  if (isFree) return element;
  // Every format has it at another place.
  const boxes = {};
  for (const format of formats()) {
    const out = S.film.outputs.find(out => out.format === format && out.language === output().language) ?? S.film.outputs.find(out => out.format === format), time = S.film.scenes.find(scene => scene.id === item.scene)?.times?.[out.name];
    if (!time) continue;
    const told = await api(`/api/boxes?output=${encodeURIComponent(out.name)}&t=${(time.start + time.seconds - 1 / fps()).toFixed(4)}`).catch(() => null);
    const box = told?.elements.find(box => box.id === item.id && box.source !== "film");
    if (box) boxes[format] = Object.fromEntries(["x", "y", "w", "h"].map(key => [key, Math.round(box[key])]));
  }
  const all = Object.entries(boxes);
  if (!all.length) { toast(`${item.id} could not be found on the picture.`); return null; }
  for (const key of kind === "text" ? ["x", "y", "w"] : ["x", "y", "w", "h"]) { const values = all.map(([format, box]) => [format, box[key]]); element[key] = values.every(([, value]) => value === values[0][1]) ? values[0][1] : Object.fromEntries(values); }
  return element;
}

/** Copies an element with its name into the next scene, to the place where it is at the end of this one. */
async function takeAlong(item, to) {
  const next = to ?? S.line.scenes[S.line.scenes.findIndex(scene => scene.id === item.scene) + 1]?.id, kind = read(item, "kind");
  if (!next) return toast("There is no scene after this one.");
  if (["repeat", "captions", "clip"].includes(kind)) return toast(`${KIND_NAME[kind]} cannot be copied to another scene.`);
  if (elementIn(sceneOf(next).elements, item.id) || elementIn(S.film.template.layouts?.[pick(sceneOf(next).layout)]?.elements, item.id)) return toast(`${item.id} is in ${next} already.`);
  const element = await asOwn(item);
  if (!element) return;
  const cut = sceneCut(next), join = joinOf(cut), isMorph = join?.kind === "morph";
  const seq = await tryTo(() => [...(isMorph ? [] : write(joinPath(cut), { kind: "morph", length: join?.length || 0.6 })), { op: "insert", path: `script/scenes/${next}/elements`, value: { element } }], "Take to the next scene", () => { choose(ofScene(next, item.id)); S.t = snap((joinOf(cut)?.at ?? S.t) + (joinOf(cut)?.length ?? 0) + 0.1); });
  if (seq) toast(`${item.id} is in ${next} too. Move it to where it should arrive: the morph takes it there.`, ["Play the cut", () => { const { at, length } = joinOf(cut); loopRange(at - 0.7, at + length + 0.7); }]);
}
