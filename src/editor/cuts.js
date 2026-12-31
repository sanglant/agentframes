"use strict";

// ---------- Transitions on the cuts between scenes and clips, and between two layers that follow each other

/** Those that move and fade layers come first. All of them, with their values, are in the server's table. */
const OLD_JOINS = ["cut", "crossfade", "slide", "wipe", "morph"];
const allJoins = () => S.kit ? kitOf("transitions") : OLD_JOINS.map(name => ({ name, about: "", length: 0.5, params: [] }));
const joinSpec = kind => allJoins().find(spec => spec.name === kind);
/** Cuts whose picture changes at once. In a J-cut the strip lies before the cut, because the new sound comes early. */
const isPlainCut = kind => ["cut", "j-cut", "l-cut"].includes(kind);
/** How it moves unless the film says otherwise. */
const usualEase = kind => kind === "punch-in" ? "power3Out" : "power2InOut";
const joinStart = join => join.kind === "j-cut" ? join.at - join.length : join.at;
const WAYS = { left: "to the left", right: "to the right", up: "up", down: "down" };
const usualWay = kind => joinSpec(kind)?.params.find(param => param.name === "direction")?.usual ?? (kind === "slide" ? "left" : "right");
const joinName = join => `${nameOf(join.kind)}${["slide", "wipe"].includes(join.kind) ? ` ${WAYS[join.values.direction ?? usualWay(join.kind)] ?? ""}` : ""}`;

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
  const { kind = "cut", length, ease, ...values } = resolve(joinPath(item)).value ?? {}, isOn = kind !== "cut", most = kind === "j-cut" ? Math.min(at, 30) : kind === "l-cut" ? Math.min(total() - at, 30) : seconds;
  return { at, before, most, kind, length: isOn ? Math.min(length ?? joinSpec(kind)?.length ?? 0.5, most) : 0, values, ease: ease ?? usualEase(kind) };
}

function setJoin(item, change) {
  if (item.of === "layer") return setLayerJoin(item, change);
  const now = joinOf(item);
  if (!now) return;
  const kind = change.kind ?? now.kind, isNew = now.kind === "cut", isOther = kind !== now.kind;
  if (kind === "cut" && isNew) return;
  if (kind === "morph" && item.of !== "scene") return toast("Morph works between scenes only, because it follows their elements.");
  // A length that nobody has chosen changes with the kind.
  const isUsual = isNew || isOther && Math.abs(now.length - (joinSpec(now.kind)?.length ?? 0.5)) < 1e-3, length = change.length ?? (isUsual ? joinSpec(kind)?.length ?? 0.5 : now.length);
  return act(() => write(joinPath(item), kind === "cut" ? undefined : joinValue(kind, { length: clamp(length, 1 / fps(), now.most), ease: change.ease ?? (isOther && now.ease === usualEase(now.kind) ? undefined : now.ease), values: { ...(isOther ? {} : now.values), ...change.values } })), kind === "cut" ? "Remove the transition" : isNew ? "Add a transition" : "Change the transition", () => { choose({ ...item }); if (change.kind) lookAt(item); });
}
/** A transition as the film keeps it: without what is usual anyway. */
const joinValue = (kind, { length, ease, values }) => ({ kind, length: ms(length), ...(ease && ease !== usualEase(kind) && { ease }), ...Object.fromEntries(Object.entries(values ?? {}).filter(([, value]) => value !== undefined)) });
/** Puts the playhead into the middle of a transition, where it can be judged. */
function lookAt(item) {
  const join = joinOf(item);
  if (!join) return;
  S.t = snap(joinStart(join) + join.length / 2);
  S.hold = false;
}

// ---------- Two layers on one lane

/** Layers that follow each other share a lane: bottom first, each lane in the order of time. */
function packBars(bars, isSound) {
  const lanes = [];
  for (const bar of list(bars)) {
    // Layers of effects share a lane as long as none of them overlap, whatever is between them.
    if (bar.kind === "adjust" && lanes.at(-1)?.every(other => other.kind === "adjust" && other.source === bar.source && (other.to <= bar.from + 1e-3 || other.from >= bar.to - 1e-3))) { const lane = lanes.at(-1), n = lane.findIndex(other => other.from > bar.from); lane.splice(n < 0 ? lane.length : n, 0, bar); continue; }
    const lane = lanes.at(-1), first = lane?.[0], last = lane?.at(-1), isLike = lane && ![first.kind, bar.kind].includes("adjust") && isTallKind(first.kind) === isTallKind(bar.kind) && first.source === bar.source && (!isSound || first.src === bar.src);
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
  return { at: b.from, before: item.before, most: b.to - b.from, kind: isOn ? "crossfade" : "cut", length: isOn ? length : 0, values: {}, ease: tween?.ease ?? "power2InOut" };
}
function setLayerJoin(item, change) {
  if (!["cut", "crossfade", undefined].includes(change.kind)) return toast("Two layers can only crossfade. The other transitions work between scenes, and most of them between clips.");
  const now = joinOf(item), isOn = (change.kind ?? now.kind) !== "cut";
  if (!isOn && now.kind === "cut") return;
  return tryTo(() => layerJoinOps(item, change), isOn ? "Crossfade" : "Remove the crossfade", () => { choose({ ...item }); if (change.kind) lookAt(item); });
}
/** The operations for a crossfade between two layers, or for none. */
function layerJoinOps(item, change) {
  const now = joinOf(item), isOn = (change.kind ?? now.kind) !== "cut", a = besideOf(item), b = asLayer(item), length = isOn ? onFrame(clamp(change.length ?? (now.length || 0.5), 1 / fps(), now.most)) : 0, ease = change.ease ?? now.ease;
  const stack = stackOf(b), isAbove = stack.indexOf(b.id) > stack.indexOf(a.id), over = isAbove ? b : a, home = timesOfItem(a), until = now.at + length, isVideo = read(a, "kind") === "video";
  if (isVideo && until > home.begin + leftIn(read(a, "src"), read(a, "in") ?? 0, speedAt(a)) + 1e-3) throw new Error(`${a.id} has no more film for ${length.toFixed(2)} s after the cut. Trim its end first, or make the crossfade shorter.`);
  if (until > home.end + 1e-3) throw new Error("The crossfade would last longer than the scene.");
  const model = motionModel(over), end = isAbove ? valueAt(model, "opacity", now.at + Math.max(now.length, length)) : 0, begin = isAbove ? 0 : now.kind === "cut" ? valueAt(model, "opacity", now.at - near()) : valueAt(model, "opacity", now.at);
  if (now.kind !== "cut") for (const own of model.entries) if (own.tracks.opacity && !own.preset) { const kept = own.tracks.opacity.filter(key => key.at < now.at - near() || key.at > now.at + now.length + near()); if (kept.length < own.tracks.opacity.length) { ownTracks(model, own); own.tracks.opacity = kept; } }
  if (isOn) { putKeys(model, now.at, { opacity: begin }); putKeys(model, until, { opacity: isAbove ? end || 1 : 0 }, { ease }); }
  const motion = motionJson(model);
  return [...writes(a, { to: ms(until - home.start) }), ...motionWrites(over, motion.length ? motion : undefined)];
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
    "data-early": join.kind === "j-cut", style: isOn ? `left:${(join.kind === "j-cut" ? join.at * pps - Math.max(20, length * pps) : join.at * pps).toFixed(1)}px;width:${Math.max(20, length * pps).toFixed(1)}px` : `left:${(join.at * pps - 10).toFixed(1)}px;width:20px`,
    onpointerdown: e => { e.stopPropagation(); if (e.button) return; isOn ? dragJoin(e, item, key, join) : openJoin(e.currentTarget, item); },
    onkeydown: e => {
      const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
      if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); openJoin(e.currentTarget, item); }
      else if (by && isOn && !S.busy) { e.preventDefault(); e.stopPropagation(); setJoin(item, { length: join.length + by * (join.kind === "j-cut" ? -1 : 1) / fps() }); }
    } }, icon("join"), isOn && length * pps > 84 && h("span", { class: "cut" }, nameOf(join.kind)), isOn && h("b", { class: `edge ${join.kind === "j-cut" ? "from" : "to"}`, "data-edge": "to" }));
}
function openJoin(node, item) {
  const rect = node.getBoundingClientRect();
  const join = joinOf(item), at = joinStart(join), { length } = join;
  if (S.t < at || S.t > at + length) seek(at + length / 2, true);
  choose(item);
  setTimeout(() => { S.pick && openPop({ kind: "join" }, rect); });
}
function dragJoin(e, item, key, join) {
  const pps = zoom(), node = e.currentTarget, sticky = edges(), isEdge = !!e.target.dataset.edge || join.length * pps < 30, way = join.kind === "j-cut" ? -1 : 1;
  let length = join.length;
  follow(e, {
    scroller: $("lanes"),
    click: () => openJoin(node, item),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      if (!isEdge) { S.live = { tip: way < 0 ? "The sound begins here and the picture at the cut. Drag the start to change the length." : "A transition starts at the cut. Drag its end to change the length." }; return paint(); }
      const stuck = stick([join.at + way * join.length + dx / pps], sticky, e);
      length = clamp(join.length + way * (dx / pps + stuck.by), 1 / fps(), Math.min(join.most, 10));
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

// ---------- The choice, with a moving preview of each kind on the real cut

const kindsFor = item => allJoins().filter(({ name }) => item.of === "scene" || (item.of === "clip" ? name !== "morph" : ["cut", "crossfade"].includes(name)));

const JOIN_FRAMES = 10, JOIN_STILL = 4;
/** Both sides of the cut without the transition itself, so that a choice does not draw all the others again. */
function joinContext(item, join) {
  const own = `${S.film.revision}/${S.out}/${joinKey(item)}`;
  if (item.of === "layer") return own;
  if (S.joinLook?.own !== own) { const { transition, clips, ...rest } = sceneOf(item.scene ?? item.id) ?? {}; S.joinLook = { own, key: code(JSON.stringify([S.film.template, S.film.script.elements, item.of === "scene" ? sceneOf(join.before) : 0, rest, list(clips).map(({ transition, ...clip }) => clip), item.of === "clip" ? transition : 0])) }; }
  return `${S.joinLook.key}/${S.out}/${joinKey(item)}`;
}
const joinKey = item => `join-${item.of}-${item.scene ?? ""}-${item.id}`;
/** The cut with this transition at one of its moments, drawn by the engine. */
function joinPicture(key, item, spec, n) {
  const join = joinOf(item), isNow = spec.name === join.kind, length = spec.name === "cut" ? 0.5 : Math.min(isNow ? join.length : spec.length, join.most), share = (n + 0.5) / JOIN_FRAMES;
  // Where the picture jumps, the last one before the cut comes first, and a closer one is soon there.
  const isJump = ["punch-in", "match"].includes(spec.name), t = isPlainCut(spec.name) || isJump && share < 0.3 ? join.at + (share < 0.5 ? -1 : 0.5) / fps() : isJump ? join.at + length * (share - 0.3) / (spec.name === "match" ? 0.7 : 0.2) : join.at + length * share;
  return wish(`tile|${key}|${spec.name}|${n}${isNow ? code(JSON.stringify([join.values, join.length, join.ease])) : ""}`, async () => {
    const isFresh = () => { const now = joinOf(item); return !!now && joinContext(item, now) === key; };
    const blob = await draftPicture(() => isFresh() && { output: S.out, t: ms(t), w: Math.round(TILE[0] * Math.min(2, devicePixelRatio)), ops: isNow ? [] : item.of === "layer" ? layerJoinOps(item, { kind: spec.name, length }) : write(joinPath(item), spec.name === "cut" ? undefined : joinValue(spec.name, { length })) });
    return blob && URL.createObjectURL(blob);
  });
}
/** A kind of transition as a tile: still, and playing while the pointer or the focus is on it. */
function joinTile(item, join, key, spec, rest) {
  const { name } = spec, isPlaying = S.tilePlays?.id === name, seen = S.tilesSeen.has(name) || rest?.isSeen;
  if (isPlaying) for (let n = JOIN_FRAMES - 1; n >= 0; n--) joinPicture(key, item, spec, n);
  const n = isPlaying ? Math.min(S.tilePlays.n % (JOIN_FRAMES + 6), JOIN_FRAMES - 1) : JOIN_STILL;
  return { id: name, name: nameOf(name), about: spec.about, isOn: join.kind === name, picture: () => { const still = seen ? joinPicture(key, item, spec, JOIN_STILL) ?? small.get(`tile|${key}|${name}|${JOIN_STILL}`)?.value : null; return isPlaying ? joinPicture(key, item, spec, n) ?? still : still; }, enter: () => { if (S.tilePlays?.id !== name) playTile(name); }, leave: () => { if (S.tilePlays?.id === name) playTile(null); } };
}
const joinHow = item => ({
  key: `join/${item.of}/${item.scene ?? ""}/${item.id}`, get: name => { const { kind, values } = joinOf(item); return values[name] ?? joinSpec(kind)?.params.find(param => param.name === name)?.usual; }, path: name => `${joinPath(item)}/${name}`,
  ops: (name, value) => { const { kind, length, ease, values } = joinOf(item); return write(joinPath(item), joinValue(kind, { length, ease, values: { ...values, [name]: value } })); },
});
/** Two layers have a length of their own kind; every other one is a value like those of the table. */
function viewJoinLength(item, join) {
  if (item.of !== "layer") return numberControl({ name: "length", usual: joinSpec(join.kind)?.length || 0.5, least: ms(1 / fps()), most: ms(join.most), soft: [0.1, Math.min(3, join.most)], unit: "s", about: "how long it takes" }, { ...joinHow(item), get: () => ms(joinOf(item)?.length ?? 0), path: () => `${joinPath(item)}/length`, ops: (_, value) => value === undefined ? joinOps(item, { length: joinSpec(join.kind)?.length || 0.5 }) : joinOps(item, { length: value }) });
  const key = joinKey(item), length = S.live?.join?.key === key ? S.live.join.length : join.length, most = Math.min(3, Math.max(0.2, join.most)), at = n => ({ ...resolve(joinPath(item)).value, length: n });
  return h("label", { key: "length", class: "fxrow" }, h("span", null, "Length"), h("input", { type: "range", min: "0.1", max: String(most.toFixed(1)), step: "0.1", value: length.toFixed(1), "aria-label": "Length in seconds", oninput: e => { const n = Number(e.target.value); S.live = { join: { key, length: n } }; if (item.of !== "layer") tryLive(() => write(joinPath(item), at(n))); paint(); }, onchange: e => setJoin(item, { length: Number(e.target.value) }) }), h("b", { class: "num" }, `${length.toFixed(2)} s`));
}
/** What else the chosen kind takes, from the table. */
const viewJoinValues = (item, join) => item.of !== "layer" && paramControls(joinSpec(join.kind), joinHow(item));
const joinTitle = (item, join) => item.of === "scene" ? `From ${join.before} to ${item.id}` : item.of === "clip" ? `Clip ${join.before} to ${item.id}` : `${join.before} to ${item.id}`;
function viewJoinPop() {
  const { pop } = S, { item } = pop, join = item?.kind === "cut" && joinOf(item);
  if (!join) return null;
  pop.text ??= ""; pop.section ??= "";
  const key = joinContext(item, join), isOn = join.kind !== "cut", kinds = kindsFor(item), tiles = all => all.map(spec => ({ ...joinTile(item, join, key, spec), choose: () => setJoin(item, { kind: spec.name }) }));
  keepTiles(key);
  return [h("header", { key: "head", class: "pophead" }, h("b", { class: "cut" }, joinTitle(item, join)), h("button", { class: "bare", title: "Play the cut over and over (Shift Space)", onclick: loopMove }, icon(S.loop ? "pause" : "loop"), S.loop ? "Stop" : "Loop"), iconButton("x", "Close", { onclick: closePop })),
    viewGalleryBody(pop, [["all", "Transitions", tiles(kinds)]], { placeholder: kinds.length > 6 ? "Search transitions…" : null, about: isOn ? [h("b", { key: "now", style: "color:var(--ink)" }, joinName(join)), " ", joinSpec(join.kind)?.about ?? ""] : "Point at one to see it on this cut." }),
    isOn && h("div", { key: "values", class: "joinvalues" }, viewJoinLength(item, join), viewJoinValues(item, join),
      ["match", "cutout"].includes(join.kind) && h("p", { key: "marks", class: "soft" }, `It goes by ${join.kind === "match" ? "a face" : "a person"}, unless you mark a thing in the properties on the right.`),
      join.kind === "morph" && h("p", { key: "morph", class: "soft" }, (n => n ? `${plural(n, "element")} will travel. The properties on the right show which.` : "Nothing is in both scenes yet. The properties on the right show how to match things.")(matchesOf(item).travels.length)))];
}

function viewCut(item) {
  const join = joinOf(item), what = { scene: "Cut between two scenes", clip: `Cut between two clips in ${item.scene}`, layer: "Where one layer follows another" }[item.of], isOn = join.kind !== "cut", spec = joinSpec(join.kind);
  const spot = item.of !== "layer" && resolve(joinPath(item)), key = joinContext(item, join);
  if (!isGallery(S.pop)) keepTiles(key);
  const now = joinTile(item, join, key, spec ?? { name: join.kind, about: "", length: join.length, params: [] }, { isSeen: true });
  const change = e => openPop({ kind: "join" }, (document.querySelector('.join[aria-pressed="true"]') ?? e.currentTarget).getBoundingClientRect());
  return h("div", { key: `cut-${item.id}`, class: "body tight" }, viewTitle("join", `${join.before} to ${item.id}`, what),
    h("section", { key: "kind" }, h("div", { class: "joinnow" }, viewTileOf({ ...now, url: now.picture(), picture: null, isOn: null, name: isOn ? nameOf(join.kind) : "Cut", id: "now", "aria-haspopup": "dialog", choose: change }), h("div", { class: "f" }, h("p", { class: "soft" }, spec?.about ?? (S.kit ? `There is no transition called “${join.kind}”.` : "")), h("button", { "aria-haspopup": "dialog", class: isOn ? null : "main", onclick: change }, isOn ? "Change…" : "Choose…"))),
      isOn && h("div", { key: "values", class: "fxvalues" }, viewJoinValues(item, join)), viewJoinFaults(item, join), viewJoinSound(item, join), viewJoinMarks(item, join),
      isOn && h("div", { class: "pair" }, numberField("Length", { path: `join/${item.of}/${item.scene ?? ""}/${item.id}`, value: ms(join.length), look: () => ms(joinOf(item)?.length ?? 0), ops: value => joinOps(item, { length: value }), unit: "s", least: ms(1 / fps()), step: 0.1 })),
      isOn && h("p", { class: "soft" }, item.of === "layer" ? `${join.before} goes on below for that time.` : join.kind === "j-cut" ? "The picture cuts here, and the new sound begins that much earlier. The new video needs a sound, and something before its start in the file." : join.kind === "l-cut" ? "The picture cuts here, and the old sound goes on for that long. The old video needs a sound." : join.kind === "punch-in" ? "It stays closer until the next cut." : "It starts at the cut and moves nothing in time: the scene, voice and music after it stay where they are."),
      spot && spot.shared.length > 0 && isOn && h("p", { class: "soft" }, `Also in ${spot.shared.map(out => out.name).join(", ")}.`),
      h("div", { class: "acts" }, h("button", { onclick: loopMove }, icon("loop"), S.loop ? "Stop" : "Play in a loop"), isOn && h("button", { onclick: () => setJoin(item, { kind: "cut" }) }, icon("bin"), "Remove"))),
    join.kind === "morph" && viewMatches(item, join),
    isOn && !isPlainCut(join.kind) && h("section", { key: "ease" }, h("h3", { class: "lab" }, "How it moves"), viewEases(join.ease, ease => setJoin(item, { ease }))),
    back(item.of === "scene" ? item.id : item.scene ?? S.sel));
}
/** Only the length, for a field that saves while someone types. */
function joinOps(item, { length }) {
  if (item.of !== "layer") return write(joinPath(item), { ...resolve(joinPath(item)).value, length: ms(Math.min(length, joinOf(item).most)) });
  setTimeout(() => setLayerJoin(item, { length }));
  return [];
}

/** The kinds to drag onto a cut, shown on the cut that is selected or closest to the playhead. */
function viewJoinSide(text = "") {
  const cut = S.pick?.kind === "cut" ? S.pick : cutNear()?.cut, join = cut && joinOf(cut), all = (cut ? kindsFor(cut) : allJoins()).filter(({ name, about }) => name !== "cut" && (!text || `${name} ${about} transitions`.toLowerCase().includes(text)));
  const key = cut && joinContext(cut, join), seen = all.slice(0, S.isAllJoins || text ? Infinity : 6);
  if (cut && !isGallery(S.pop)) keepTiles(key);
  return [h("div", { key: "how", class: "mediabar" }, h("p", { class: "soft" }, S.line?.scenes.length > 1 ? "Drag one onto a cut in the timeline, or click it for the selected cut or the one next to the playhead." : "A film needs two scenes, or two clips in one place, for a transition.")),
    h("div", { key: "kinds", class: "gtiles" }, h("section", null, h("div", null, seen.map(spec => { const { isOn, picture, ...tile } = cut ? joinTile(cut, join, key, spec, { isSeen: true }) : { id: spec.name, name: nameOf(spec.name), about: spec.about }; return viewTileOf({ ...tile, url: picture?.(), draggable: "true", choose: () => cut ? setJoin(cut, { kind: spec.name }) : toast("There is no cut near the playhead."),
      ondragstart: e => { playTile(null); S.carry = { kind: "join", join: { kind: spec.name } }; e.dataTransfer.effectAllowed = "copy"; e.dataTransfer.setData("text/plain", tile.name); }, ondragend: endCarry }); })))),
    seen.length < all.length && h("button", { key: "all", class: "link", onclick: () => { S.isAllJoins = true; render(); } }, `Show all ${all.length}`)];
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
  shiftFx(element, -(element.from ?? 0));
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
