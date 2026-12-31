"use strict";

// ---------- What can be done with the things in the film. Every function sends one edit, so one undo takes it back.

const onFrame = t => ms(Math.round(t * fps()) / fps());
const lineScene = id => S.line?.scenes.find(scene => scene.id === id);
const lineSceneAt = t => S.line?.scenes.find(scene => t >= scene.from - 1e-6 && t < scene.to - 1e-6) ?? S.line?.scenes.at(-1);

function choose(item, { isKept } = {}) {
  if (!isSame(item, S.pick)) S.keys = new Set();
  S.more = [];
  S.fxPick = null;
  S.pick = item;
  if (!isKept) S.inside = null;
  if (item?.scene) S.sel = item.scene;
  if (item && S.tab !== "props") S.tab = "props";
  render();
}

/** When an element shows, in seconds of the film. A video ends with its file at the latest. */
function timesOfItem(item) {
  const scene = item.source === "film" ? null : lineScene(item.scene), around = barsTo(item).at(-2), start = around?.from ?? scene?.from ?? 0, end = around?.to ?? scene?.to ?? total();
  const from = read(item, "from"), to = read(item, "to"), begin = start + (from ?? 0);
  const last = read(item, "kind") === "video" ? begin + leftIn(read(item, "src"), read(item, "in") ?? 0, speedAt(item)) : Infinity;
  return { start, end, from, to, begin, stop: Math.min(to != null ? start + to : end, last, end) };
}

// ---------- Layers. The later one in a list lies above.

/** Puts a film's element directly above another one, or below all of them. */
function filmPlace(id, above) {
  const others = list(S.film.script.elements).map(idOf).filter(other => other !== id);
  const before = others[above == null ? 0 : others.indexOf(above) + 1];
  return [{ op: "move", path: `script/elements/${id}`, ...(before && { before }) }];
}

/** The place for a scene's own element that comes directly above another one: the layout's element it follows, and its neighbour. */
function ownPlace(scene, id, above) {
  const own = list(sceneOf(scene)?.elements).filter(extra => idOf(extra) !== id), under = own.findIndex(extra => idOf(extra) === above);
  const after = under >= 0 ? own[under].after : above, from = under >= 0 ? under + 1 : 0;
  return { after, before: own.slice(from).find(extra => (extra.after ?? null) === (after ?? null) && idOf(extra) !== above)?.element.id };
}

function layerOps(item, above) {
  if (item.source === "film") return filmPlace(item.id, above);
  const own = ownElement(item.scene, item.id);
  if (own) {
    if (above == null) throw new Error("The lowest layer comes from the template. This one can go directly above it.");
    const path = `script/scenes/${item.scene}/elements/${item.id}`, { after, before } = ownPlace(item.scene, item.id, above);
    return [after == null ? own.after != null && { op: "remove", path: `${path}/after` } : after !== own.after && { op: "set", path: `${path}/after`, value: after },
      { op: "move", path, ...(before && { before }) }].filter(Boolean);
  }
  if (S.scope !== "template") throw new Error("The template decides the order of its elements. Switch to “Whole template” to change it for all scenes.");
  const base = homeOf(item).base, stack = lineScene(item.scene).elements, i = stack.findIndex(bar => bar.id === above);
  const under = stack.slice(0, i + 1).findLast(bar => bar.source === "layout" && bar.id !== item.id)?.id;
  const others = list(S.film.template.layouts[pick(sceneOf(item.scene).layout)].elements).map(idOf).filter(id => id !== item.id);
  const before = others[under == null ? 0 : others.indexOf(under) + 1];
  return [{ op: "move", path: base, ...(before && { before }) }];
}

/** The layers an element is among, lowest first. */
const stackOf = item => (item.source === "film" ? list(S.film.script.elements).map(idOf) : list(lineScene(item.scene)?.elements).map(bar => bar.id));
function shiftLayer(item, by) {
  const stack = stackOf(item), i = stack.indexOf(item.id);
  if (i < 0 || i + by < 0 || i + by >= stack.length) return;
  tryTo(() => layerOps(item, by > 0 ? stack[i + 1] : stack[i - 2]), "Change the layer");
}

/** Runs an edit whose making can fail with a sentence for the user. */
async function tryTo(make, label, after, base) {
  let problem = null;
  const seq = await act(() => { try { return make(); } catch (e) { problem = e.message; return null; } }, label, after, base);
  if (problem) toast(problem);
  return seq;
}

// ---------- Between one scene and the whole film

/** Names that follow an element have to follow what is below it once it is gone. */
function unfollow(scene, id) {
  const own = list(sceneOf(scene)?.elements), after = own.find(extra => idOf(extra) === id)?.after;
  return own.filter(extra => extra.after === id).map(extra => ({ path: `script/scenes/${scene}/elements/${idOf(extra)}/after` }))
    .map(({ path }) => after ? { op: "set", path, value: after } : { op: "remove", path });
}

/** A text that shows a field of its scene takes the words along. */
function withWords(element, scene) {
  if (element.kind !== "text" || typeof element.field !== "string") return element;
  const { field, ...rest } = element, words = sceneOf(scene)?.fields?.[field] ?? "";
  const part = text => [{ text: String(text) }];
  return { ...rest, content: isChoice(words) ? Object.fromEntries(Object.entries(words).map(([key, text]) => [key, part(text)])) : part(words) };
}

function toFilm(item, { from, to, above } = {}) {
  const now = timesOfItem(item), element = withWords(structuredClone(elementOf(item)), item.scene);
  element.from = ms(Math.max(0, from ?? now.begin));
  element.to = ms(Math.min(total(), to ?? now.stop));
  shiftFx(element, now.start + (from ?? now.begin) - now.begin);
  const others = list(S.film.script.elements).map(idOf), before = above === undefined ? null : others[above == null ? 0 : others.indexOf(above) + 1];
  return [...unfollow(item.scene, item.id), ...forgetViews([item]), { op: "remove", path: `script/scenes/${item.scene}/elements/${item.id}` },
    { op: "insert", path: "script/elements", value: element, ...(before && { before }) }];
}
function toScene(item, scene, { from, to, above } = {}) {
  const now = timesOfItem(item), home = lineScene(scene), element = structuredClone(elementOf(item)), begin = Math.max(from ?? now.begin, home.from), stop = Math.min(to ?? now.stop, home.to);
  if (begin > now.begin + 1e-3 && from == null && !isChoice(element.motion) && element.motion) element.motion = later(element.motion, begin - now.begin);
  if (begin > (from ?? now.begin) && element.kind === "video") element.in = ms(fileAfter(pick(element.speed), element.in ?? 0, begin - (from ?? now.begin)));
  if (begin - home.from > 1e-3) element.from = ms(begin - home.from); else delete element.from;
  if (home.to - stop > 1e-3) element.to = ms(stop - home.from); else delete element.to;
  shiftFx(element, (from ?? now.begin) - now.begin - home.from);
  const { after, before } = above === undefined ? {} : ownPlace(scene, item.id, above);
  return [{ op: "remove", path: `script/elements/${item.id}` }, { op: "insert", path: `script/scenes/${scene}/elements`, value: { ...(after && { after }), element }, ...(before && { before }) }];
}
const makeFilm = item => tryTo(() => toFilm(item), "Show it over the film", () => choose(ofFilm(item.id)))
  .then(seq => seq && toast(`${item.id} belongs to the film now. Drag its ends over as many scenes as you like.`));
function makeScene(item) {
  const now = timesOfItem(item), home = lineSceneAt((now.begin + now.stop) / 2);
  tryTo(() => toScene(item, home.id), "Put it into a scene", () => choose(ofScene(home.id, item.id)))
    .then(seq => seq && toast(`${item.id} belongs to scene ${home.id} now and moves along with it.`));
}

// ---------- Splitting

const TOO_NEAR = "Move the playhead into it first: a split needs at least one frame on both sides.";
const isInside = (t, from, to) => t > from + 0.5 / fps() && t < to - 0.5 / fps();
const atEnd = entry => isObject(entry?.at) && "end" in entry.at;

function split(item = S.pick, t = S.t) {
  const effect = item === S.pick && pickedFx();
  if (effect) return splitFx(effect.item, effect.id, t);
  if (!item || ["cut", "marker", "view"].includes(item.kind)) return splitScene(sceneAt(t) ?? S.sel, t);
  if (item.kind === "voice") return toast("A voice cannot be cut here. Split its text in the script view.");
  if (item.kind === "audio") return splitTrack(item, t);
  if (item.kind === "clip") return splitClip(item, t);
  if (homeOf(item).over) return toast(`${item.id} comes from the template, so it shows in one piece. Split the scene instead.`);
  const { start, begin, stop } = timesOfItem(item);
  if (!isInside(t, begin, stop)) return toast(TOO_NEAR);
  const id = freeElement(item.id);
  tryTo(() => {
    const { base } = homeOf(item), whole = elementOf(item), [first, rest] = cutFx(whole.effects, t - start).map(effects => withFx(whole, effects)), second = { ...structuredClone(rest), id, from: ms(t - start) };
    if (first.kind === "video") second.in = ms(fileAfter(speedAt(item), read(item, "in") ?? 0, t - begin));
    const ops = [{ op: "set", path: `${base}/to`, value: ms(t - start) }];
    if (!same(first.effects, whole.effects)) ops.push(first.effects ? { op: "set", path: `${base}/effects`, value: first.effects } : { op: "remove", path: `${base}/effects` });
    // What moves in stays with the first part, what moves out with the second.
    const motion = list(pick(whole.motion)), kept = list(pick(first.motion));
    if (motion.length) {
      // Own keyframes go on in both parts; they are only counted from another start.
      const isOwn = entry => entry.tracks && !atEnd(entry), ins = kept.filter(entry => !atEnd(entry)), moves = list(pick(rest.motion)), outs = [...later(moves.filter(isOwn), t - begin), ...moves.filter(atEnd)];
      if (!same(ins, motion)) ops.push(ins.length ? { op: "set", path: `${base}/motion`, value: ins } : { op: "remove", path: `${base}/motion` });
      if (outs.length) second.motion = structuredClone(outs); else delete second.motion;
    }
    return [...ops, ...insertAbove(item, second)];
  }, "Split", () => choose({ ...item, id }));
}

/** The same moves of something that starts this much later: they stay at their moments of the film. */
const later = (motion, by) => motion.map(entry => !entry.tracks || entry.fit || isObject(entry.at) && !("start" in entry.at) ? entry
  : { ...entry, tracks: Object.fromEntries(Object.entries(entry.tracks).map(([prop, keys]) => [prop, keys.map(([t, ...rest]) => [typeof t === "number" ? ms(t - by) : t, ...rest])])) });

/** Adds a copy directly above the element it was made from. */
function insertAbove(item, element) {
  if (item.source === "film") {
    const all = list(S.film.script.elements).map(idOf), before = all[all.indexOf(item.id) + 1];
    return [{ op: "insert", path: "script/elements", value: element, ...(before && { before }) }];
  }
  const { after, before } = ownPlace(item.scene, element.id, item.id);
  return [{ op: "insert", path: `script/scenes/${item.scene}/elements`, value: { ...(after && { after }), element }, ...(before && { before }) }];
}

/** Clips are counted: after `c1` and `c2` comes `c3`. */
function freeClip(clips) {
  const taken = new Set(clips.map(idOf));
  for (let n = clips.length + 1; ; n++) if (!taken.has(`c${n}`)) return `c${n}`;
}
const clipBar = item => lineScene(item.scene)?.clips.find(clip => clip.id === item.id);
function splitClip(item, t) {
  const bar = clipBar(item);
  if (!bar || !isInside(t, bar.from, bar.to)) return toast(TOO_NEAR);
  const path = `script/scenes/${item.scene}/clips`, clips = () => list(sceneOf(item.scene).clips), id = freeClip(clips());
  tryTo(() => {
    const clip = at(`${path}/${item.id}`), cut = ms(fileAfter(speedAt(item), clip.in ?? 0, t - bar.from)), next = clips()[clips().findIndex(other => other.id === item.id) + 1]?.id;
    // Only the first part follows the clip before.
    const { transition: _, ...second } = structuredClone(clip);
    return [{ op: "insert", path, value: { ...second, id, in: cut }, ...(next && { before: next }) }, { op: "set", path: `${path}/${item.id}/out`, value: cut }];
  }, "Split the clip", () => choose({ ...item, id }));
}
function splitTrack(item, t) {
  const bar = S.line.audio.find(track => track.id === item.id);
  if (bar?.loop) return toast("Music that repeats has no ends to cut. Turn off “Repeat” first.");
  if (!bar || !isInside(t, bar.from, bar.to)) return toast(TOO_NEAR);
  const id = freeId(item.id, new Set(list(S.film.script.audio).map(idOf)));
  tryTo(() => {
    const track = at(`script/audio/${item.id}`), cut = ms(fileAfter(speedAt(item), track.in ?? 0, t - bar.from)), all = list(S.film.script.audio).map(idOf), next = all[all.indexOf(item.id) + 1];
    const second = { ...structuredClone(track), id, in: cut, at: isObject(track.at) ? { ...track.at, offset: ms((track.at.offset ?? 0) + t - bar.from) } : ms(t) };
    return [{ op: "set", path: `script/audio/${item.id}/out`, value: cut }, { op: "insert", path: "script/audio", value: second, ...(next && { before: next }) }];
  }, "Split the sound", () => choose({ ...item, id }));
}

function cutClips(clips, cut) {
  const ends = {}, first = [], second = [];
  for (const clip of list(clips)) {
    const start = ends[clip.slot] ?? 0, from = clip.in ?? 0, speed = pick(clip.speed), end = clip.out != null ? start + lastsFor(speed, from, clip.out) : Infinity, there = ms(fileAfter(speed, from, cut - start));
    ends[clip.slot] = end;
    if (start < cut) first.push(end > cut ? { ...clip, out: there } : clip);
    if (end > cut) { const { transition: _, ...own } = clip; second.push(start < cut ? { ...own, in: there } : clip); }
  }
  return [first, second];
}
function cutElements(extras, cut) {
  const first = [], second = [];
  for (const extra of list(extras)) {
    const element = extra.element, from = element.from ?? 0, to = element.to ?? Infinity;
    const [one, two] = to > cut && from < cut ? cutFx(element.effects, cut).map(effects => withFx(element, effects)) : [element, element];
    if (from < cut) { const { to: _, ...rest } = one; first.push({ ...extra, element: to > cut ? rest : element }); }
    if (to > cut) {
      const { from: _, ...rest } = two, own = { ...rest, ...(from > cut && { from: ms(from - cut) }), ...(element.to != null && { to: ms(to - cut) }) };
      if (from < cut && Array.isArray(own.motion)) own.motion = later(own.motion, cut - from);
      if (element.kind === "video" && from < cut) own.in = ms(fileAfter(pick(element.speed), element.in ?? 0, cut - from));
      second.push({ ...extra, element: shiftFx(own, -cut) });
    }
  }
  return [first, second];
}

/** The moves of a camera in both parts of a scene. The second part begins where the camera is by then. */
function cutViews(views, cut) {
  const first = list(views).filter(view => viewOf(view).at < cut), last = first.at(-1), later = list(views).filter(view => !first.includes(view)).map(view => ({ ...view, at: ms(viewOf(view).at - cut) }));
  return [first, last && !isWhole(last) && !(later[0]?.at === 0) ? [{ ...structuredClone(last), at: 0, length: 0 }, ...later] : later];
}
/** Cuts a scene in two. `texts` are the two parts of a narration that is not recorded yet. */
function splitScene(id, t, texts) {
  const time = lineScene(id), scene = sceneOf(id);
  if (!time || !texts && !isInside(t, time.from, time.to)) return toast(TOO_NEAR);
  const cut = onFrame(t - time.from), voice = pick(scene.voice), isPlanned = voice && !voice.src;
  if (isPlanned && !texts && voice.text && time.voice && t < time.voice.to && t > time.voice.from) {
    const text = String(pick(voice.text)), near = Math.round(text.length * (t - time.voice.from) / (time.voice.to - time.voice.from));
    const gaps = [...text.matchAll(/\s+/g)].map(gap => gap.index), at = gaps.sort((a, b) => Math.abs(a - near) - Math.abs(b - near))[0];
    if (at != null) texts = [text.slice(0, at), text.slice(at).trim()];
  }
  if (voice?.src && time.voice && t < time.voice.to) return toast(`The recorded voice of ${id} runs over this moment and cannot be cut. Split after it, or split the recording first.`);
  const moves = viewsIn(id), isOnTheWay = moves.some((view, i) => viewOf(view).at < cut - 0.5 / fps() && viewStop(moves, i) > cut + 0.5 / fps());
  const next = freeId(id), isLed = texts && resolve(`script/scenes/${id}/length`).value === "voice";
  return tryTo(() => {
    const [clips, laterClips] = cutClips(scene.clips, cut), [elements, laterElements] = cutElements(scene.elements, cut);
    // An element that is only in one of the parts cannot be gone to in the other.
    const [views, laterViews] = [elements, laterElements].map((there, i) => everyCamera(scene.camera, all => viewsWithout(cutViews(all, cut)[i], list(scene.elements).filter(extra => !elementIn(there, idOf(extra))).flatMap(extra => namesIn(extra.element)))));
    const kept = (value, key) => value.length !== 0 ? { [key]: value } : {}, { clips: _, elements: __, camera: ___, ...rest } = structuredClone(scene), [changes, laterChanges] = cutOverrides(rest.overrides, cut);
    const first = { ...rest, length: isLed ? "voice" : cut, ...kept(clips, "clips"), ...kept(elements, "elements"), ...kept(views, "camera"), ...(rest.overrides && { overrides: changes }) };
    const second = { ...structuredClone(rest), id: next, length: isLed ? "voice" : ms(time.to - time.from - cut), ...kept(laterClips, "clips"), ...kept(laterElements, "elements"), ...kept(laterViews, "camera"), ...(rest.overrides && { overrides: laterChanges }) };
    delete second.transition;
    if (texts) { first.voice = { ...voice, text: texts[0] }; second.voice = { ...structuredClone(voice), text: texts[1] }; delete first.voice.captions; delete second.voice.captions; }
    else delete second.voice;
    const all = scenes(), before = all[all.findIndex(other => other.id === id) + 1]?.id;
    return [{ op: "set", path: `script/scenes/${id}`, value: first }, { op: "insert", path: "script/scenes", value: second, ...(before && { before }) }];
  }, "Split the scene", () => { S.sel = next; S.pick = null; }).then(seq => { if (seq && isOnTheWay) toast(`The camera was on its way here. In ${next} it has arrived from the start.`, undoStep(seq), "info"); return seq; });
}

// ---------- Copies, and taking things away

function copyItem(item = S.pick) {
  if (!item) return S.sel && duplicate(S.sel);
  if (["voice", "cut", "marker", "view"].includes(item.kind)) return;
  const effect = item === S.pick && pickedFx();
  if (effect) return copyEffect(effect.item, effect.id);
  if (item === S.pick && allPicked().length > 1) return copyElements().then(pasteElements);
  if (item.kind === "audio") {
    const id = freeId(item.id, new Set(list(S.film.script.audio).map(idOf))), bar = S.line?.audio.find(track => track.id === item.id);
    return tryTo(() => {
      const track = structuredClone(at(`script/audio/${item.id}`)), length = bar && !bar.loop ? bar.to - bar.from : 0;
      track.at = isObject(track.at) ? { ...track.at, offset: ms((track.at.offset ?? 0) + length) } : ms((track.at ?? 0) + length);
      return [{ op: "insert", path: "script/audio", value: { ...track, id } }];
    }, "Duplicate the sound", () => choose({ ...item, id }));
  }
  if (item.kind === "clip") {
    const path = `script/scenes/${item.scene}/clips`, bar = clipBar(item), id = freeClip(list(at(path)));
    return tryTo(() => {
      const clip = at(`${path}/${item.id}`), all = list(at(path)).map(idOf), next = all[all.indexOf(item.id) + 1];
      return [...(clip.out == null ? [{ op: "set", path: `${path}/${item.id}/out`, value: ms(fileAfter(speedAt(item), clip.in ?? 0, (bar.to - bar.from) / 2)) }] : []),
        { op: "insert", path, value: { ...structuredClone(clip), id }, ...(next && { before: next }) }];
    }, "Duplicate the clip", () => choose({ ...item, id }));
  }
  if (homeOf(item).over) return toast(`${item.id} comes from the template. Duplicate the scene, or add an element of your own.`);
  if (isLayer(item)) return copyLayer(item);
  const id = freeElement(item.id);
  tryTo(() => {
    const element = { ...structuredClone(elementOf(item)), id };
    for (const prop of ["x", "y"]) element[prop] = isChoice(element[prop]) ? Object.fromEntries(Object.entries(element[prop]).map(([key, n]) => [key, (n ?? 0) + 32])) : (element[prop] ?? 0) + 32;
    const each = element => insides(element).forEach(inner => { inner.id = freeId(inner.id, new Set([...takenElements(), id])); each(inner); });
    each(element);
    return insertAbove(item, element);
  }, "Duplicate", () => choose({ ...item, id }));
}

function deleteItem(item = S.pick) {
  if (item === S.pick && pickedKeys().size) return deleteKeys();
  const effect = item === S.pick && pickedFx();
  if (effect) return removeEffect(effect.item, effect.id);
  if (item === S.pick && allPicked().length > 1) return deleteMany();
  if (item?.kind === "marker") return deleteMarker(item.id);
  if (!item) return S.sel && remove(S.sel);
  if (item.kind === "cut") return setJoin(item, { kind: "cut" });
  if (item.kind === "view") return removeView(item).then(seq => seq && toast("Removed the camera move.", undoStep(seq), "info"));
  const undoable = text => seq => seq && toast(text, ["Undo", () => takeBack(steps().find(step => step.active.includes(seq)))], "info");
  const clear = () => { S.pick = null; };
  if (item.kind === "audio") return act(() => [{ op: "remove", path: `script/audio/${item.id}` }], "Delete the sound", clear).then(undoable(`Deleted ${item.id}`));
  if (item.kind === "clip") {
    // The last clip of a place runs on to the end of the scene, so it can show what was cut away before.
    const queue = lineScene(item.scene)?.clips.filter(clip => clip.slot === clipBar(item)?.slot) ?? [], last = queue.filter(clip => clip.id !== item.id).at(-1), before = last && last.to - last.from, whole = lineScene(item.scene).to - lineScene(item.scene).from, length = lengthWithout(item);
    return act(() => [{ op: "remove", path: `script/scenes/${item.scene}/clips/${item.id}` }, ...(length ? write(`script/scenes/${item.scene}/length`, length) : [])], "Delete the clip", clear).then(seq => {
      if (seq && length) return toast(`Deleted clip ${item.id}. ${item.scene} is ${(whole - length).toFixed(2)} s shorter.`, undoStep(seq), "info");
      const now = last && lineScene(item.scene)?.clips.find(clip => clip.id === last.id), more = now ? now.to - now.from - before : 0;
      if (seq) toast(`Deleted clip ${item.id}.${more > 0.02 ? ` ${last.id} shows ${more.toFixed(2)} s more of its file.` : ""}`, more > 0.02 ? ["Close the gap instead", () => takeBack(steps().find(step => step.active.includes(seq))).then(() => closeGap(item))] : undoStep(seq), "info");
    });
  }
  if (item.kind === "voice") return act(() => {
    const length = resolve(`script/scenes/${item.scene}/length`), time = timesOf(item.scene);
    return [...(length.value === "voice" ? [{ op: "set", path: length.path, value: time?.seconds ?? 3 }] : []), { op: "remove", path: `script/scenes/${item.scene}/voice` }];
  }, "Delete the voice", clear).then(undoable(`Deleted the voice of ${item.scene}`));
  const { base, over } = homeOf(item);
  if (over && S.scope === "scene") return act(() => [...forgetViews([item]), { op: "set", path: `${over}/hidden`, value: true }], "Hide", clear).then(undoable(`${item.id} is hidden in scene ${item.scene}. The other scenes keep it.`));
  if (over) return act(() => [...forgetViews([item]), ...scenes().filter(scene => scene.overrides?.[item.id] && scene.layout === sceneOf(item.scene).layout).map(scene => ({ op: "remove", path: `script/scenes/${scene.id}/overrides/${item.id}` })), { op: "remove", path: base }],
    "Delete from the template", clear).then(undoable(`Deleted ${item.id} from the layout and every scene that uses it`));
  act(() => [...(item.source === "film" ? [] : unfollow(item.scene, item.id)), ...forgetViews([item]), { op: "remove", path: base }], "Delete", clear).then(undoable(`Deleted ${item.id}`));
}

// ---------- Adding

const colorsOf = () => Object.keys(S.film.template.tokens?.colors || {});
const stylesOf = () => Object.keys(S.film.template.tokens?.text || {});
const oneOf = (known, wanted, other) => wanted.find(name => known.includes(name)) ?? known[0] ?? other;

/** A box for every format; `make` gets the width and height of the film. One set of numbers if they agree. */
function boxFor(make) {
  const each = formats().map(name => { const out = S.film.outputs.find(out => out.format === name); return [name, make(out.w ?? 1920, out.h ?? 1080, name === output().format)]; });
  const isOne = each.every(([, box]) => same(box, each[0][1]));
  return isOne ? each[0][1] : Object.fromEntries(Object.keys(each[0][1]).map(key => [key, Object.fromEntries(each.map(([name, box]) => [name, box[key]]))]));
}

/** Adds an element at a moment: to the scene there and not beyond it, or over the film if that was asked for. */
function addElement(element, { t = S.t, isFilm, above, scene, seconds } = {}) {
  const home = scene ? lineScene(scene) : lineSceneAt(t);
  if (!home) return toast(scenes().length ? "The film has errors that stop the picture. Fix them first; “Problems” lists them." : "Add a scene first.");
  const begin = onFrame(clamp(t, isFilm ? 0 : home.from, (isFilm ? total() : home.to) - 1 / fps()));
  const isLonger = !isFilm && element.kind === "video" && begin + (seconds ?? 0) > home.to + 0.05;
  const value = { ...element }, start = isFilm ? 0 : home.from;
  if (begin - start > 1e-3) value.from = ms(begin - start);
  if (isFilm) value.to = ms(Math.min(total(), begin + (seconds ?? 4)));
  else if (seconds != null && begin + seconds < home.to - 0.05) value.to = ms(begin + seconds - start);
  const item = isFilm ? ofFilm(value.id) : ofScene(home.id, value.id);
  return tryTo(() => {
    if (isFilm) {
      const others = list(S.film.script.elements).map(idOf), before = above === undefined ? null : others[above == null ? 0 : others.indexOf(above) + 1];
      return [{ op: "insert", path: "script/elements", value, ...(before && { before }) }];
    }
    const { after, before } = above == null ? {} : ownPlace(home.id, value.id, above);
    return [{ op: "insert", path: `script/scenes/${home.id}/elements`, value: { ...(after && { after }), element: value }, ...(before && { before }) }];
  }, "Add", () => { choose(item); if (sceneAt(S.t) !== home.id && !isFilm || S.t < begin) S.t = begin; }).then(seq => {
    if (seq) toast(`Added ${value.id} ${isFilm ? "over the film" : `to scene ${home.id}`}, from ${clock(begin)}.${isLonger ? " It ends with the scene." : ""}`, isLonger ? ["Show it over the film", () => tryTo(() => toFilm(item, { to: Math.min(total(), begin + seconds) }), "Show it over the film", () => choose(ofFilm(item.id)))] : null, "info");
    return seq && item;
  });
}

const addText = where => addElement({ id: freeElement("text"), kind: "text", ...boxFor((w, h) => ({ x: Math.round(w * 0.2), y: Math.round(h * 0.42), w: Math.round(w * 0.6) })),
  content: [{ text: "New text" }], style: oneOf(stylesOf(), ["heading", "title", "body"]), align: "center" }, where).then(item => item && !where && writeOnPicture(item));
const addRect = where => addElement({ id: freeElement("box"), kind: "rect", ...boxFor((w, h) => ({ x: Math.round(w * 0.375), y: Math.round(h * 0.375), w: Math.round(w * 0.25), h: Math.round(h * 0.25) })),
  fill: oneOf(colorsOf(), ["accent"], "#5b5bd6"), radius: 16 }, where);
function addCaptions() {
  const colors = colorsOf(), style = oneOf(stylesOf(), ["caption", "body"]), size = pick(S.film.template.tokens?.text?.[style]?.size) ?? 48;
  const [group, line, pill, words] = ["captions", "caption-lines", "caption-box", "caption-text"].map(freeElement);
  const element = {
    id: group, kind: "group", ...boxFor((w, h) => ({ x: Math.round(w * 0.08), y: Math.round(h * 0.94 - size * 2.6), w: Math.round(w * 0.84), h: Math.round(size * 2.6) })), column: { align: "center", justify: "end" },
    children: [{ id: line, kind: "captions", w: "hug", h: "hug", item: { id: pill, kind: "rect", w: "hug", h: "hug", fill: oneOf(colors.filter(name => name === "ink"), ["ink"], "#14182b"), radius: 18, row: { pad: [Math.round(size * 0.3), Math.round(size * 0.8)] },
      children: [{ id: words, kind: "text", w: "hug", field: "caption", style, color: colors.includes("paper") ? "paper" : "#ffffff" }] } }],
  };
  return act(() => [{ op: "insert", path: "script/elements", value: element }], "Add captions", () => choose(ofFilm(group)))
    .then(seq => seq && toast(scenes().some(scene => scene.voice) ? "Added a caption line. It shows what is spoken, in every scene with narration. A recording needs its word times for that." : "Added a caption line. It stays empty until a scene has narration.", null, "info"));
}

/** Brings a file into the film. `where` tells what the pointer was over; without it the playhead decides. */
function addAsset(asset, where = {}) {
  const { kind, src } = asset, name = fileName(src);
  if (kind === "font") return toast(`${name} is a font. Use it in template.json under tokens, fonts.`);
  if (kind === "sound") return where.section === "voice" ? setVoice(where.scene, asset) : addSound(asset, where.t ?? S.t);
  if (where.section === "voice" || where.section === "audio") return toast(`${name} is a picture. Drop it on the layers above.`);
  if (where.section === "clips" && where.slot && kind === "video") return addClip(asset, where);
  // A video on a scene that waits for a picture can become its recording: that is for the person to say.
  if (kind === "video" && ["scenes", undefined].includes(where.section)) { const home = where.scene ?? lineSceneAt(where.t ?? S.t)?.id; if (home && (where.section === "scenes" || isWaiting(home))) return askDrop(asset, { ...where, scene: home }); }
  const [w0, h0] = asset.size ?? [1600, 900];
  const box = boxFor((w, h, isShown) => {
    const scale = Math.min(w * 0.5 / w0, h * 0.6 / h0, kind === "svg" ? Infinity : 1), size = [Math.round(w0 * scale), Math.round(h0 * scale)];
    const middle = isShown && where.x != null ? [where.x, where.y] : [w / 2, h / 2];
    return { x: Math.round(middle[0] - size[0] / 2), y: Math.round(middle[1] - size[1] / 2), w: size[0], h: size[1] };
  });
  return addElement({ id: freeElement(name), kind, src, ...box }, { t: where.t, isFilm: where.section === "film" ? true : where.section === "scene" ? false : undefined, above: where.above, scene: where.scene, seconds: kind === "video" ? asset.seconds : undefined });
}
/** Whether a scene shows nothing yet but its background, or has a place for clips that is empty. */
function isWaiting(id) {
  const home = lineScene(id), shows = bars => list(bars).some(bar => !["rect", "clip"].includes(bar.kind) && !(["group", "repeat"].includes(bar.kind) && !shows(bar.inside)));
  return !!home && (freeSlot(id) != null || !home.clips.length && !shows(home.elements));
}
const freeSlot = id => { const home = lineScene(id); return slotsOf(home).find(slot => !home.clips.some(clip => clip.slot === slot)) ?? null; };
const isBare = id => { const home = lineScene(id), shows = bars => list(bars).some(bar => bar.kind !== "rect" || shows(bar.inside)); return !home.clips.length && !shows(home.elements); };
/** Makes a video the picture of a scene. `isFit` gives the scene the length of the video. */
function makeRecording(id, asset, isFit) {
  const home = lineScene(id), slot = freeSlot(id), length = asset.seconds != null && (isFit || asset.seconds < home.to - home.from - 0.02) ? wholeFrames(asset.seconds) : null, path = `script/scenes/${id}`;
  let picked = null;
  S.pop = null;
  return tryTo(() => {
    const time = length != null ? write(`${path}/length`, length) : [];
    if (slot || isBare(id)) {
      const { name, ops } = slot ? { ops: [] } : layoutFor("recording"), own = slot ?? slotIn(name) ?? "recording", clip = { id: freeClip(list(at(`${path}/clips`))), slot: own, src: asset.src };
      picked = { kind: "clip", id: clip.id, scene: id };
      return [...ops, ...(name ? [{ op: "set", path: `${path}/layout`, value: name }] : []), at(`${path}/clips`) ? { op: "insert", path: `${path}/clips`, value: clip } : { op: "set", path: `${path}/clips`, value: [clip] }, ...time];
    }
    // Behind the texts of the scene, directly above its background.
    const under = home.elements[0]?.kind === "rect" ? home.elements[0].id : null, element = { id: freeElement(fileName(asset.src)), kind: "video", src: asset.src, ...boxFor((w, h) => ({ x: 0, y: 0, w, h })) }, first = list(sceneOf(id).elements)[0];
    picked = ofScene(id, element.id);
    return [{ op: "insert", path: `${path}/elements`, value: { ...(under && { after: under }), element }, ...(first && { before: idOf(first) }) }, ...time];
  }, "Add the recording", () => choose(picked)).then(seq => seq && toast(`${fileName(asset.src)} fills the picture of ${id}${length != null ? `, which is ${length.toFixed(2)} s long now` : ""}.`, undoStep(seq), "info"));
}
function askDrop(asset, where) {
  const x = where.at?.x ?? innerWidth / 2, y = where.at?.y ?? innerHeight * 0.55;
  openPop({ kind: "drop", asset, where }, { left: x, width: 0, top: y, bottom: y });
}

function addSound(asset, t) {
  const id = freeId(freeElement(fileName(asset.src)), new Set(list(S.film.script.audio).map(idOf))), isMusic = asset.seconds > 20;
  return act(() => [{ op: "insert", path: "script/audio", value: { id, src: asset.src, role: isMusic ? "music" : "effect", at: onFrame(t) } }], "Add the sound", () => choose({ kind: "audio", id }))
    .then(seq => seq && toast(`Added ${id} as ${isMusic ? "music, which gets quieter while someone speaks" : "an effect"}, from ${clock(t)}`, null, "info"));
}
function setVoice(scene, asset) {
  const own = sceneOf(scene);
  let isLonger = false;
  if (!own) return;
  return act(() => {
    const { src, timings, made_from, captions, ...kept } = pick(own.voice) || {}, voice = { src: asset.src, ...kept }, pads = S.film.script.voice || {};
    const needs = (voice.lead ?? pads.lead ?? 0.5) + asset.seconds + (voice.tail ?? pads.tail ?? 0.7), time = timesOf(scene);
    return [{ op: "set", path: `script/scenes/${scene}/voice`, value: voice }, ...((isLonger = resolve(`script/scenes/${scene}/length`).value !== "voice" && !!time && time.seconds < needs - 0.02) ? [{ op: "set", path: resolve(`script/scenes/${scene}/length`).path, value: "voice" }] : [])];
  }, "Set the voice", () => choose({ kind: "voice", id: "voice", scene })).then(seq => seq && toast(`${fileName(asset.src)} is the voice of ${scene} now.${isLonger ? ` It is longer than the scene, so ${scene} lasts ${timesOf(scene)?.seconds.toFixed(1)} s and follows it.` : ""}`, ["Undo", () => takeBack(steps().find(step => step.active.includes(seq)))], "info"));
}
function addClip(asset, { scene, slot, t }) {
  const path = `script/scenes/${scene}/clips`, all = list(at(path)), id = freeClip(all), home = lineScene(scene);
  const own = home.clips.filter(clip => clip.slot === slot), next = own.find(clip => t < (clip.from + clip.to) / 2), last = own.at(-1);
  return act(() => {
    const value = { id, slot, src: asset.src, in: 0, ...(next && { out: ms(Math.min(asset.seconds ?? 3, 3)) }) }, ops = [];
    if (!next && last && last.out == null) ops.push({ op: "set", path: `${path}/${last.id}/out`, value: ms(fileAfter(speedAt({ kind: "clip", id: last.id, scene }), last.in ?? 0, Math.max(1 / fps(), clamp(onFrame(t), last.from, last.to) - last.from))) });
    return [...ops, all.length || at(path) ? { op: "insert", path, value, ...(next && { before: next.id }) } : { op: "set", path, value: [value] }];
  }, "Add the clip", () => choose({ kind: "clip", id, scene }));
}

// ---------- Moving in and out

const ready = (time, tracks) => ({ params: { time }, tracks });
const MOTIONS = {
  in: {
    fade_in: ready(0.4, { opacity: [[0, 0], ["$time", 1]] }),
    rise_in: ready(0.5, { opacity: [[0, 0], ["$time", 1]], y: [[0, 48], ["$time", 0, "power3Out"]] }),
    slide_in: ready(0.5, { opacity: [[0, 0], ["$time", 1]], x: [[0, -120], ["$time", 0, "power3Out"]] }),
    zoom_in: ready(0.5, { opacity: [[0, 0], ["$time", 1]], scale: [[0, 0.85], ["$time", 1, "power3Out"]] }),
  },
  out: {
    fade_out: ready(0.4, { opacity: [[0, 1], ["$time", 0]] }),
    sink_out: ready(0.4, { opacity: [[0, 1], ["$time", 0]], y: [[0, 0], ["$time", 48, "power2In"]] }),
    slide_out: ready(0.4, { opacity: [[0, 1], ["$time", 0]], x: [[0, 0], ["$time", 120, "power2In"]] }),
    zoom_out: ready(0.4, { opacity: [[0, 1], ["$time", 0]], scale: [[0, 1], ["$time", 0.85, "power2In"]] }),
  },
};
const isOut = preset => { const last = list(preset?.tracks?.opacity).at(-1); return !!last && last[1] === 0; };
/** The motions that can be chosen for one side: those of the template, then the usual ones it lacks. */
function motionsFor(side) {
  const known = S.film.template.presets || {}, own = Object.entries(known).filter(([, preset]) => isOut(preset) === (side === "out"));
  return { ...Object.fromEntries(own), ...Object.fromEntries(Object.entries(MOTIONS[side]).filter(([name]) => !(name in known))) };
}
const isHandMade = entry => !!entry.tracks && /^keys(-\d+)?$/.test(entry.id);
const motionOf = (item, side) => list(read(item, "motion")).find(entry => !isHandMade(entry) && atEnd(entry) === (side === "out"));
const motionTime = entry => entry?.with?.time ?? S.film.template.presets?.[entry?.preset]?.params?.time;

function setMotion(item, side, name, time) {
  return tryTo(() => {
    const all = list(read(item, "motion")), old = motionOf(item, side), i = all.indexOf(old), known = S.film.template.presets?.[name], preset = known ?? MOTIONS[side][name], rest = all.filter(entry => entry !== old), ops = [];
    if (name) {
      const usual = preset.params?.time, seconds = time ?? usual ?? 0.5, isOwn = usual != null && seconds !== usual;
      const entry = { id: old?.id ?? freeId(side, new Set(all.map(idOf))), at: side === "out" ? { end: ms(-seconds) } : typeof old?.at === "number" ? old.at : 0, preset: name, ...(isOwn && { with: { time: seconds } }) };
      rest.splice(i < 0 ? rest.length : i, 0, entry);
      if (!known) ops.push({ op: "set", path: `template/presets/${name}`, value: preset });
    }
    if (name) {
      const model = motionModel(item, rest, { [name]: preset }), hand = model.entries.find(own => isHandMade(own.entry)), own = model.entries.find(own => own.preset === name && atEnd(own.entry) === (side === "out"));
      const prop = hand && Object.keys(own.tracks).find(prop => hand.tracks[prop] && hand.tracks[prop][0].at < own.tracks[prop].at(-1).at - 1e-6 && hand.tracks[prop].at(-1).at > own.tracks[prop][0].at + 1e-6);
      if (prop) throw new Error(`${nameOf(name)} changes the ${rowAt(rowOf(prop))[0].toLowerCase()} while your own keyframes do. Move or delete those first, or choose a motion without it.`);
    }
    return [...ops, ...writes(item, { motion: rest.length ? rest : undefined })];
  }, name ? "Change the motion" : "Remove the motion");
}
