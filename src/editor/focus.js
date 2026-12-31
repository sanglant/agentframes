"use strict";

// ---------- What of a video shows in its box: a point, a face, a thing or a place, one after the other, and how still it is held.
// All times that are written are seconds of the file, and all places are shares of its picture.

Object.assign(S, {
  /** The entry that somebody opened, by the path of its list and as long as that has `n` of them. Without one it is the entry
   *  at the playhead. */
  shot: null,
  /** A kind that was chosen but has no box yet, and what a pointer or the arrow keys are marking until it is written. */
  shotWant: null, marking: null,
  /** What was sent and is not answered yet, by its path: the controls show it at once. */
  sentSteer: new Map(),
  /** The revision whose problems are still being looked for, because the videos in it take their time. */
  checking: null,
});

const MIDDLE = [0.5, 0.5], GLIDE = 0.8, STEADY = 0.5;
const USUAL_SHOT = { hold: "follow", place: MIDDLE, level: true, edges: "zoom", glide: GLIDE };
const share3 = n => Math.round(clamp(n, 0, 1) * 1000) / 1000;
const percent = n => +(n * 100).toFixed(1);

/** Everything that can be written as `focus`, as a list of entries. */
function shotsOf(value) {
  const whole = value === "face" ? [value] : Array.isArray(value) ? value.length === 2 && value.every(Number.isFinite) ? [{ on: { point: value } }] : value : isObject(value) ? [value] : [];
  const shots = whole.map(shot => shot === "face" ? { on: "face" } : shot).filter(shot => isObject(shot) && (shot.on === "face" || isObject(shot.on)));
  return shots.length ? shots : [{ on: { point: MIDDLE } }];
}
/** The shortest way to write them, `undefined` for the middle. What is as usual is left out. */
function focusFrom(shots) {
  const all = shots.map(shot => Object.fromEntries(Object.entries(shot).filter(([key, value]) => value != null && !same(value, USUAL_SHOT[key]))));
  const isBare = shot => Object.keys(shot).length === 1;
  if (all.length > 1) return all.map(shot => shot.on === "face" && isBare(shot) ? "face" : shot);
  const [shot] = all;
  if (!isBare(shot)) return shot;
  if (shot.on === "face") return "face";
  return !shot.on.point ? shot : same(shot.on.point, MIDDLE) ? undefined : shot.on.point;
}
const shotKind = ({ on }) => on === "face" || on.face ? "face" : on.box ? on.at != null ? "thing" : "place" : "point";
const SHOT_KINDS = [["point", "Point", "A point that stays visible when the edges are cut off"], ["face", "Face", "The picture goes along with a face"], ["thing", "Thing", "The picture goes along with something you mark"], ["place", "Place", "A part of the picture that stays where it is, such as a button in a recording of a screen"]];
const shotName = shot => shotKind(shot) === "point" && same(shot.on.point, MIDDLE) ? "Middle" : SHOT_KINDS.find(([kind]) => kind === shotKind(shot))[1];
const isFollowed = shot => ["face", "thing"].includes(shotKind(shot));
/** Whether the program has to look at the video for it. */
const isSteered = how => shotsOf(how.focus.shown()).some(isFollowed) || steadyOf(how.stabilize.shown()) > 0;

const steadyOf = value => value === "lock" ? Infinity : value === true ? STEADY : Number.isFinite(value) ? value : 0;
const steadyFrom = share => share === Infinity ? "lock" : !share ? undefined : share === STEADY ? true : share;

// ---------- Where it is written

/** A property of a video, also where other outputs have their own value: then the usual one is written and not left out. */
function steerProp(path, get, make, usual) {
  const isOwn = () => S.only && S.film.outputs.length > 1 || isChoice(at(path));
  const shown = () => S.sentSteer.has(path) ? S.sentSteer.get(path).value : get();
  return { path, get, shown, ops: value => value === undefined && get() !== undefined && isOwn() ? make(usual) : make(value) };
}
function steerOfElement(item) {
  const { base, over } = homeOf(item), home = over && S.scope === "scene" ? over : base, now = timesOfItem(item), from = read(item, "in") ?? 0, box = boxForPick();
  const prop = (name, usual) => steerProp(`${home}/${name}`, () => read(item, name), value => writes(item, { [name]: value }), usual);
  const field = read(item, "field"), src = read(item, "src") ?? (field && item.scene ? resolve(`script/scenes/${item.scene}/fields/${field}`).value : undefined);
  return { src, focus: prop("focus", MIDDLE), stabilize: prop("stabilize", false), cutout: prop("cutout", null), speed: speedAt(item), begin: now.begin, stop: now.stop, from, box,
    told: item.source === "film" ? `script/elements/${item.id}` : `script/scenes/${item.scene}/elements/${item.id}` };
}
function steerOfClip(item, path, clip) {
  const bar = clipBar(item), home = lineScene(item.scene), prop = (name, usual) => steerProp(`${path}/${name}`, () => resolve(`${path}/${name}`).value, value => write(`${path}/${name}`, value), usual);
  return { src: resolve(`${path}/src`).value, focus: prop("focus", MIDDLE), stabilize: prop("stabilize", false), cutout: prop("cutout", null), speed: speedAt(item), begin: bar?.from ?? home?.from ?? 0, stop: bar?.to ?? home?.to ?? 0, from: bar?.in ?? resolve(`${path}/in`).value ?? 0, told: path,
    box: S.boxes.scene === item.scene ? S.boxes.all.find(box => box.id === pick(clip.slot)) : null };
}
/** The second of the file that shows at a moment of the film, and the other way round. */
const fileTime = (how, t = S.t) => ms(fileAfter(how.speed, how.from, clamp(t, how.begin, Math.max(how.begin, how.stop - 1 / fps())) - how.begin));
const filmTime = (how, t) => clamp(how.begin + lastsFor(how.speed, how.from, t), how.begin, Math.max(how.begin, how.stop - 1 / fps()));
const lastOf = how => ms(fileAfter(how.speed, how.from, how.stop - how.begin));

/** Changes the entries. `change` gets a copy of what the film says now, and returns the new list or changes it. */
const shotOps = (how, change) => how.focus.ops(changedShots(how.focus.get(), change));
const changedShots = (value, change) => { const shots = structuredClone(shotsOf(value)); return focusFrom(change(shots) ?? shots); };
/** Sends a change. The first answer about a video takes as long as looking at it, so the controls go on with what was sent. */
async function sendSteer({ path, shown, ops }, next, label) {
  const sent = S.sentSteer.get(path) ?? { n: 0 };
  sent.value = next(shown());
  sent.n++;
  sent.timer ??= setTimeout(() => { sent.isSlow = true; render(); }, 400);
  S.sentSteer.set(path, sent);
  render();
  const seq = await tryTo(() => ops(), label);
  if (!--sent.n) { clearTimeout(sent.timer); S.sentSteer.delete(path); }
  render();
  return seq;
}
const setShots = (how, change, label = "Change the focus") => sendSteer({ ...how.focus, ops: () => shotOps(how, change) }, value => changedShots(value, change), label);
const setSteady = (how, share) => sendSteer({ ...how.stabilize, ops: () => how.stabilize.ops(steadyFrom(share)) }, () => steadyFrom(share), "Change the stabilization");
const setShot = (how, i, values, label) => setShots(how, shots => { if (shots[i]) Object.assign(shots[i], values); }, label);

/** What an entry looks at. What only something that moves can have goes with it. */
function putOn(shot, on) {
  shot.on = on;
  if (isFollowed(shot)) return;
  delete shot.hold; delete shot.level; delete shot.edges;
  if (on.point) { delete shot.size; delete shot.place; }
}
const setOn = (how, i, on) => setShots(how, shots => { if (shots[i]) putOn(shots[i], on); });

function openShot(how) {
  const shots = shotsOf(how.focus.shown()), t = fileTime(how), here = shots.findLastIndex(shot => (shot.from ?? -Infinity) <= t + 1e-3);
  return S.shot?.key === how.focus.path && S.shot.n === shots.length ? S.shot.i : Math.max(0, here);
}
const keepShot = (how, i) => { S.shot = { key: how.focus.path, i, n: shotsOf(how.focus.shown()).length }; };
function chooseShot(how, i) {
  const { from, to, glide = GLIDE } = shotsOf(how.focus.shown())[i], t = fileTime(how), start = from == null ? how.from : from + glide;
  keepShot(how, i);
  S.shotWant = null;
  // To where the camera has arrived, unless the playhead is in it already.
  if (t < (from ?? -Infinity) || t >= (to ?? shotsOf(how.focus.shown())[i + 1]?.from ?? Infinity)) seek(filmTime(how, Math.min(start, to != null ? Math.max(from ?? how.from, to - 1 / fps()) : start)), true);
  render();
}
/** Another entry from the playhead on. It begins with the middle, which is always there. */
function addShot(how) {
  const t = fileTime(how), shots = shotsOf(how.focus.shown()), i = shots.findLastIndex(shot => (shot.from ?? -Infinity) <= t + 1e-3), least = 1 / fps() - 1e-3;
  if (t - Math.max(how.from, shots[i]?.from ?? -Infinity) < least) return toast("Move the playhead to where something else should show.");
  setShots(how, shots => {
    const before = shots[i], next = shots[i + 1], isInside = before && (before.to == null || before.to > t), to = isInside && before.to != null ? before.to : next?.from;
    if (isInside) before.to = t;
    shots.splice(i + 1, 0, { on: { point: MIDDLE }, from: t, to });
  }, "Focus on something else");
  keepShot(how, i + 1);
  S.shotWant = null;
}
/** Its time goes to the one that touches it. */
function removeShot(how, i) {
  setShots(how, shots => {
    const [gone] = shots.splice(i, 1), before = shots[i - 1], next = shots[i];
    if (before && before.to != null && before.to === gone.from) before.to = gone.to; else if (!before && next && gone.to != null && next.from === gone.to) next.from = gone.from;
  }, "Remove from the focus");
  keepShot(how, Math.max(0, i - 1));
  setTimeout(() => (document.querySelector(".shots button[aria-pressed=true]") ?? $("focus-stage"))?.focus());
}
/** A neighbour that touches this end goes along. */
function moveShot(shots, i, end, t) {
  const own = shots[i], other = shots[end === "from" ? i - 1 : i + 1], side = end === "from" ? "to" : "from";
  if (t != null && other && own[end] != null && other[side] === own[end]) other[side] = t;
  own[end] = t;
}

// ---------- A frame of the file to mark something on: for a focus, a cutout, and a transition

/** What each stage shows and wants to show, by its key, so that two of them can show two files. */
const stages = new Map();
/** Asks for a frame once the playhead rests, one at a time, and for the faces in it if they are needed. What was there stays until then. */
function wantFrame(key, src, t, isFaced) {
  const asset = assetOf(src), at = ms(clamp(t, 0, Math.max(0, (asset?.seconds ?? Infinity) - 0.05))), wish = `${src}|${asset?.bytes}|${at}`, own = stages.get(key) ?? {};
  // The ones that were used last stay.
  stages.delete(key);
  stages.set(key, own);
  if (stages.size > 8) { const [[old, { wish, seen }]] = stages; clearTimeout(wish?.timer); if (seen?.url) URL.revokeObjectURL(seen.url); stages.delete(old); }
  if (own.wish?.name === wish || S.playing || S.isDragging) return;
  const isFirst = own.seen?.src !== src;
  clearTimeout(own.wish?.timer);
  own.wish = { name: wish, src, t: at, isFaced, timer: setTimeout(readFrames, isFirst ? 0 : 200) };
}
let isReadingFrame = false;
async function readFrames() {
  const own = [...stages.values()].findLast(({ wish, seen }) => wish && wish.name !== seen?.name);
  if (isReadingFrame || !own) return;
  isReadingFrame = true;
  const { wish } = own, { src, t, name } = wish, query = `src=${encodeURIComponent(src)}&t=${t.toFixed(3)}`, old = own.seen, next = { name, src, t, url: null, faces: null, error: null };
  try {
    const answer = await fetch(`/api/thumb?${query}&w=640`);
    if (!answer.ok) throw new Error((await answer.json()).message);
    next.url = URL.createObjectURL(await answer.blob());
    // Decoded first, or the old one would go before the new one is there.
    await Object.assign(new Image(), { src: next.url }).decode();
  } catch (e) { next.error = `This frame could not be read: ${e.message}`; }
  own.seen = next;
  if (old?.url) setTimeout(URL.revokeObjectURL, 1000, old.url);
  render();
  if (next.url && wish.isFaced && own.wish === wish) {
    try { next.faces = (await api(`/api/look?${query}`)).faces; } catch (e) { next.faces = []; next.error = `Faces could not be looked for: ${reason(e)}`; }
    render();
  }
  isReadingFrame = false;
  readFrames();
}
/** The frame that a stage shows, if it is of this file. */
const seenOn = (key, src) => { const seen = stages.get(key)?.seen; return seen?.src === src ? seen : null; };

const boxText = ([x, y, w, high]) => `${percent(x)} % across, ${percent(y)} % down, ${percent(w)} by ${percent(high)} %`;
const pointText = ([x, y]) => `${percent(x)} % across, ${percent(y)} % down`;
const middleOf = ([x, y, w, high]) => [share3(x + w / 2), share3(y + high / 2)];
/** A box from two corners, inside of the picture and never empty. */
function boxBetween(a, b) {
  const x = share3(Math.min(a[0], b[0])), y = share3(Math.min(a[1], b[1])), w = Math.max(0.01, ms(share3(Math.max(a[0], b[0])) - x)), high = Math.max(0.01, ms(share3(Math.max(a[1], b[1])) - y));
  return [Math.min(x, 0.99), Math.min(y, 0.99), w, high];
}
const FIRST_BOX = [0.35, 0.35, 0.3, 0.3], ARROWS = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
const shiftedBox = ([x, y, w, high], [dx, dy], isResize) => isResize ? [x, y, ms(clamp(w + dx, 0.01, 1 - x)), ms(clamp(high + dy, 0.01, 1 - y))] : [ms(clamp(x + dx, 0, 1 - w)), ms(clamp(y + dy, 0, 1 - high)), w, high];

/** Writes what is marked. */
function endMarking() {
  const mark = S.marking;
  if (!mark) return;
  clearTimeout(mark.timer);
  S.marking = null;
  mark.end(mark.on);
}
/** What the arrow keys do is written once they rest, or every step would make the program look at the video. */
function markLater({ key, end, live }, on) {
  clearTimeout(S.marking?.timer);
  S.marking = { key, on, end, timer: setTimeout(endMarking, 700) };
  if (!on.box || on.at == null) tryLive(() => live(on));
  render();
}

/** A frame of a file with what is marked on it: a `point`, a `face`, a `thing` at that second, or a `place` that stays.
 *
 *  `on` is what the film says, `kind` what is chosen; they differ until something is marked. `t` is the second of the file, `end` writes
 *  what was marked, `live` has the operations that try it, and `goTo` leads to another second. */
function viewStage({ key, id, label, src, t: wanted, kind, on: written, isWanted, hasSecond = kind === "thing", isAnyFace, end, live, goTo, words = {} }) {
  const asset = assetOf(src), aspect = (asset?.size?.[0] ?? 16) / (asset?.size?.[1] ?? 9);
  if (src) wantFrame(key, src, wanted, kind === "face" || kind === "point");
  const seen = seenOn(key, src), mark = S.marking?.key === key ? S.marking : null, on = mark?.on ?? written, isBoxed = kind === "thing" || kind === "place", isEmpty = isWanted && !mark, spot = { key, end, live };
  const t = seen?.t ?? wanted, box = isBoxed ? isEmpty ? null : on.box : null, isElsewhere = on.at != null && Math.abs(on.at - t) > 0.6 / fps(), make = box => ({ box, ...(hasSecond && { at: t }) });
  const shareAt = (stage, e) => { const area = stage.getBoundingClientRect(); return [share3((e.clientX - area.left) / area.width), share3((e.clientY - area.top) / area.height)]; };
  const press = e => {
    if (e.button || kind === "face") return;
    const stage = e.currentTarget, from = shareAt(stage, e), put = on => { S.marking = { key, on, end }; render(); };
    e.preventDefault();
    stage.focus({ preventScroll: true });
    endMarking();
    if (isBoxed) return follow(e, { move: ({ e }) => put(make(boxBetween(from, shareAt(stage, e)))), end: endMarking, cancel: () => { S.marking = null; } });
    const try_ = point => { put({ point }); tryLive(() => live({ point })); };
    follow(e, { move: ({ e }) => try_(shareAt(stage, e).map(n => Math.round(n * 100) / 100)), end: endMarking, click: () => { put({ point: from.map(n => Math.round(n * 100) / 100) }); endMarking(); }, cancel: () => { S.marking = null; endLive(false); } });
  };
  const keys = e => {
    const by = ARROWS[e.key];
    if (kind === "face" || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "Enter" && isBoxed) { e.preventDefault(); if (!mark && !box) markLater(spot, make(FIRST_BOX)); return endMarking(); }
    if (!by) return;
    e.preventDefault(); e.stopPropagation();
    if (isBoxed) return markLater(spot, make(shiftedBox(box ?? FIRST_BOX, by.map(n => n * 0.01), e.shiftKey)));
    markLater(spot, { point: on.point.map((n, axis) => share3(n + by[axis] * (e.shiftKey ? 0.1 : 0.01))) });
  };
  const own = kind === "face" ? { role: "group", "aria-label": `Faces at second ${t.toFixed(2)} of the file` } : { role: "slider", tabindex: "0", onkeydown: keys, onblur: () => S.marking?.timer && endMarking(), "aria-describedby": `${id}-how`,
    "aria-label": label ?? (kind === "point" ? "Point that stays visible" : kind === "thing" ? "Box around the thing" : "Box around the place"), "aria-valuetext": kind === "point" ? pointText(on.point ?? MIDDLE) : box ? boxText(box) : "Nothing is marked yet", "aria-valuenow": String(percent((kind === "point" ? on.point ?? MIDDLE : box ?? FIRST_BOX)[0])), "aria-valuemin": "0", "aria-valuemax": "100" };
  const spotOf = ([x, y, w, high]) => `left:${x * 100}%;top:${y * 100}%;width:${w * 100}%;height:${high * 100}%`, faces = kind === "face" ? list(seen?.faces) : [];
  const near = kind === "face" && on.face && !isElsewhere && faces.length ? faces.map(face => Math.hypot(...middleOf(face.box).map((n, axis) => n - on.face[axis]))).reduce((best, far, n, all) => far < all[best] ? n : best, 0) : -1;
  const told = kind === "point" ? "Click the part that must stay visible when the edges are cut off." : kind === "place" ? box ? words.again ?? "Draw a new box to change it." : words.first ?? "Draw a box around the place." : kind === "thing" ? box ? words.again ?? "Draw a new box to mark it again." : words.first ?? "Draw a box tightly around the thing, where it is sharp and whole."
    : !seen?.faces ? "Looking for faces…" : faces.length ? "Click a face to stay with that one." : "No face at this moment. Move the playhead to where one is seen.";
  return [h("div", { key: "stage", id, class: "stageframe", "data-kind": kind, style: `aspect-ratio:${aspect};max-width:${Math.round(260 * aspect)}px;${seen?.url ? `background-image:url(${seen.url})` : ""}`, onpointerdown: press, ...own },
      !seen && h("span", { key: "wait", class: "soft", role: "status" }, src ? "Reading the frame…" : "It has no file yet."),
      faces.map((face, n) => h("button", { key: `f${n}`, class: "facebox", style: spotOf(face.box), "aria-pressed": String(n === near), "aria-label": `Face ${n + 1}, ${pointText(middleOf(face.box))}`, title: "Focus on this face", onclick: () => end({ face: middleOf(face.box), at: t }) })),
      box && h("i", { key: "box", class: "markbox", "data-far": isElsewhere, style: spotOf(box) }), isBoxed && !box && h("i", { key: "first", class: "markbox", "data-far": "true", style: spotOf(FIRST_BOX) }),
      kind === "point" && h("i", { key: "point", class: "markpoint", style: `left:${(on.point ?? MIDDLE)[0] * 100}%;top:${(on.point ?? MIDDLE)[1] * 100}%` })),
    h("div", { key: "how", class: "stagehow soft" }, h("p", { id: `${id}-how` }, seen?.error ? h("span", { class: "fault" }, seen.error) : told),
      asset?.kind !== "image" && h("span", { class: "num", title: words.second ?? "Second of the file that is shown. It follows the playhead." }, `${t.toFixed(2)} s`)),
    on.at != null && isElsewhere && !isEmpty && h("p", { key: "at", class: "soft" }, `Marked at ${+on.at.toFixed(2)} s of the file. `, goTo?.(on.at)),
    kind === "face" && h("button", { key: "most", class: "most", "aria-pressed": String(!!isAnyFace), onclick: () => end("face") }, "The one seen most")];
}
/** The way to a second of the file, if that shows. */
const goToSecond = how => at => at >= how.from - 1e-3 && at < lastOf(how) && h("button", { class: "link", onclick: () => seek(filmTime(how, at), true) }, "Go there");
/** The stage for an entry of a focus. */
function viewShotStage(how, shots, i, kind) {
  const shot = shots[i];
  return viewStage({ key: `${how.focus.path}#${i}`, id: "focus-stage", src: how.src, t: fileTime(how), kind, on: shot.on, isWanted: shotKind(shot) !== kind, isAnyFace: shot.on === "face", goTo: goToSecond(how),
    live: on => shotOps(how, shots => putOn(shots[i], on)), end: on => { keepShot(how, i); S.shotWant = null; setOn(how, i, on); } });
}

// ---------- The controls

const switchField = (label, value, options, set) => h("div", { key: label, class: "switchline", role: "group", "aria-label": label }, h("span", { class: "soft" }, label), h("div", { class: "switch" }, options.map(([name, text, about]) => h("button", { key: name, "aria-pressed": String(value === name), title: about, onclick: () => value !== name && set(name) }, text))));
/** A slider that shows its value on the picture while it is dragged. */
function shareSlider(key, label, { value, start, make, set, usual, text, least = 1, about }) {
  const now = S.scrub?.key === key ? S.scrub.value : value, live = n => { S.scrub = { key, value: n }; tryLive(() => make(n)); render(); };
  const done = n => { S.scrub = null; return set(n); };
  return h("label", { key, class: "slide", title: about }, h("span", null, label), h("input", { type: "range", min: String(least), max: "100", step: "1", value: String(Math.round((now ?? start) * 100)), "data-auto": now == null, "aria-valuetext": text(now), oninput: e => live(Number(e.target.value) / 100), onchange: e => done(Number(e.target.value) / 100), ondblclick: () => done(usual) }), h("b", { class: "num" }, text(now)));
}

function viewSteady(how) {
  const { path, shown, ops } = how.stabilize, now = steadyOf(shown());
  return h("div", { key: "steady", class: "f" }, switchField("Stabilize", now === Infinity ? "lock" : now ? "on" : "off", [["off", "Off", "As it was recorded"], ["on", "On", "Takes the shaking of the camera out"], ["lock", "Tripod", "Takes every move of the camera out. Only for a camera that was meant to stand still."]], name => setSteady(how, { off: 0, on: STEADY, lock: Infinity }[name])),
    now > 0 && now < Infinity && h("div", { key: "size", class: "sizeline" }, shareSlider(path, "Strength", { value: now, make: n => ops(steadyFrom(n)), set: n => setSteady(how, n), usual: STEADY, text: n => `${percent(n)}%`, about: "How much of the shaking is taken out. Double click for the usual half." })));
}

/** Where in the box the middle of the thing is. */
function viewPlacePad(how, i, place) {
  const key = `${how.focus.path}#${i}/place`, now = S.scrub?.key === key ? S.scrub.value : place, out = output(), aspect = clamp((how.box?.w || out?.w || 16) / (how.box?.h || out?.h || 9), 0.3, 4), wide = Math.min(112, 84 * aspect), change = place => shots => { if (shots[i]) shots[i].place = place; };
  const live = place => { S.scrub = { key, value: place }; tryLive(() => shotOps(how, change(place))); render(); }, done = place => { S.scrub = null; setShots(how, change(place), "Change the place in the box"); };
  const put = (pad, e, act) => { const area = pad.getBoundingClientRect(); act([[e.clientX, area.left, area.width], [e.clientY, area.top, area.height]].map(([at, from, size]) => { const n = share3((at - from) / size); return !e.altKey && Math.abs(n - 0.5) < 0.03 ? 0.5 : Math.round(n * 100) / 100; })); };
  return h("div", { key: "place", class: "placeline" }, h("span", { class: "soft" }, "Where in the box"), h("div", { class: "placepad", role: "slider", tabindex: "0", "aria-label": "Where in the box its middle is", "aria-valuetext": pointText(now), "aria-valuenow": String(percent(now[0])), "aria-valuemin": "0", "aria-valuemax": "100", title: "Drag the point. Double click puts it into the middle.", style: `width:${wide}px;height:${wide / aspect}px`,
    onpointerdown: e => { if (e.button) return; const pad = e.currentTarget; e.preventDefault(); pad.focus({ preventScroll: true }); follow(e, { move: ({ e }) => put(pad, e, live), end: () => S.scrub && done(S.scrub.value), cancel: () => { S.scrub = null; endLive(false); } }); },
    ondblclick: () => done(MIDDLE), onkeydown: e => { const by = ARROWS[e.key]; if (!by || e.ctrlKey || e.metaKey || e.altKey) return; e.preventDefault(); e.stopPropagation(); done(now.map((n, axis) => share3(n + by[axis] * (e.shiftKey ? 0.1 : 0.01)))); } }, h("i", { style: `left:${now[0] * 100}%;top:${now[1] * 100}%` })),
    h("b", { class: "num" }, `${percent(now[0])} / ${percent(now[1])}`));
}

const secondsText = t => `${+t.toFixed(2)} s`;
const whenText = ({ from, to }) => from == null && to == null ? "all the time" : from == null ? `until ${secondsText(to)}` : to == null ? `from ${secondsText(from)}` : `${+from.toFixed(2)} to ${secondsText(to)}`;
function viewShotList(how, shots, open) {
  return h("ol", { key: "shots", class: "shots", "aria-label": "One after the other" }, shots.map((shot, i) => h("li", { key: i }, h("button", { "aria-pressed": String(i === open), title: "Seconds of the file", onclick: () => chooseShot(how, i) }, h("b", null, shotName(shot)), h("span", { class: "soft num cut" }, whenText(shot))), iconButton("x", `Remove ${shotName(shot).toLowerCase()}, ${whenText(shot)}`, { onclick: () => removeShot(how, i) }))));
}
function viewShotTimes(how, shots, i) {
  const { path } = how.focus, shot = shots[i], before = shots[i - 1], next = shots[i + 1], end = assetOf(how.src)?.seconds ?? lastOf(how), gap = ms(1 / fps()), touches = next && shot.to != null && next.from === shot.to;
  const now = key => shotsOf(how.focus.get())[i]?.[key], time = (name, label, rest) => numberField(label, { path: `${path}#${i}/${name}`, value: shot[name], look: () => now(name), ops: t => shotOps(how, shots => { if (shots[i]) moveShot(shots, i, name, t); }), unit: "s", step: 0.1, ...rest });
  return h("div", { key: "times", class: "pair" },
    time("from", "From", { hint: String(+how.from.toFixed(2)), least: before ? ms((before.from ?? 0) + gap) : 0, most: ms((shot.to ?? next?.from ?? end) - gap), isOptional: !before, title: "Second of the file from which on it holds. Empty: from the beginning." }),
    time("to", "Until", { hint: String(+(next?.from ?? lastOf(how)).toFixed(2)), least: ms((shot.from ?? 0) + gap), most: touches ? ms((next.to ?? end) - gap) : ms(Math.max(end, shot.to ?? 0)), isOptional: true, title: "Second of the file at which it ends. Empty: until the end, or until the next one." }),
    numberField("Glide", { path: `${path}#${i}/glide`, value: shot.glide ?? GLIDE, look: () => now("glide") ?? GLIDE, ops: glide => shotOps(how, shots => { if (shots[i]) shots[i].glide = glide; }), unit: "s", least: 0, most: 60, step: 0.1, title: "Seconds that the camera takes to get there, and back" }));
}

/** A finding says in its message where it is written. */
const lostOf = how => S.findings.filter(finding => finding.code === "focus-lost" && finding.message.startsWith(`${how.told}: `) && (!finding.outputs.length || finding.outputs.includes(S.out)));
/** Whether the server is still looking at the videos of the film that is shown. */
const isLooking = () => S.checking != null && S.checking === S.film?.revision || [...S.sentSteer.values()].some(sent => sent.isSlow);

/** Everything about what of a video shows, for a clip and for an element. */
function viewSteer(how) {
  const { path } = how.focus, shots = shotsOf(how.focus.shown()), i = openShot(how), shot = shots[i], isList = shots.length > 1, key = `${path}#${i}`;
  const kind = S.shotWant?.key === key ? S.shotWant.kind : S.marking?.key === key ? shotKind(S.marking) : shotKind(shot), isMine = kind === shotKind(shot);
  const setKind = kind => {
    const { box } = shot.on;
    S.marking = null;
    if ((kind === "thing" || kind === "place") && !box) S.shotWant = { key, kind };
    else { S.shotWant = null; if (kind !== shotKind(shot)) setOn(how, i, kind === "point" ? { point: MIDDLE } : kind === "face" ? "face" : { box, ...(kind === "thing" && { at: seenOn(key, how.src)?.t ?? fileTime(how) }) }); }
    // An entry that is worked on stays open, wherever the playhead goes.
    keepShot(how, i);
    render();
  };
  const isLocked = shot.hold === "lock", isTimed = isList || shot.from != null || shot.to != null, isPoint = shotKind(shot) === "point", lost = lostOf(how), usualSize = shotKind(shot) === "place" ? 0.8 : 0.5;
  return part("camera", "Focus and stabilization", [viewSteady(how),
    isLooking() && isSteered(how) ? h("p", { key: "looking", class: "lookingat soft", role: "status" }, h("progress", { "aria-hidden": "true" }), "Looking at the video…") : lost.map((finding, n) => h("p", { key: `lost${n}`, class: "lostnote", role: "status", title: finding.fix }, icon("warn"), h("span", null, nameOf(bare(finding.message)).trim() + "."))),
    isList && viewShotList(how, shots, i),
    switchField("Focus on", kind, SHOT_KINDS, setKind),
    h("div", { key: "frame", class: "f" }, viewShotStage(how, shots, i, kind)),
    isMine && isFollowed(shot) && switchField("Hold it", isLocked ? "lock" : "follow", [["follow", "Go along", "A calm camera goes along with it"], ["lock", "Lock", "It stays in one place and in one size, and the world moves around it"]], hold => setShots(how, shots => { shots[i].hold = hold; if (hold === "follow") { delete shots[i].level; delete shots[i].edges; } })),
    isMine && isFollowed(shot) && isLocked && check("Keep upright", shot.level !== false, isOn => setShot(how, i, { level: isOn }), "also when it leans"),
    isMine && isFollowed(shot) && (isLocked || shot.edges === "mirror") && switchField("At the edges", shot.edges ?? "zoom", [["zoom", "Go closer", "The picture gets closer where the recording would end"], ["mirror", "Mirror", "The size stays, and what is missing is mirrored"]], edges => setShot(how, i, { edges })),
    isMine && !isPoint && h("div", { key: "size", class: "sizeline" }, shareSlider(`${key}/size`, "Size", { value: shot.size, start: usualSize, make: size => shotOps(how, shots => { shots[i].size = size; }), set: size => setShot(how, i, { size }), usual: undefined, text: size => size == null ? "Automatic" : `${percent(size)}%`, about: "Its height as a share of the height of the box. Double click for automatic." }),
      shot.size != null && h("button", { class: "link", "aria-label": "Automatic size", onclick: () => { setShot(how, i, { size: undefined }); setTimeout(() => document.querySelector(".sizeline input")?.focus()); } }, "Automatic")),
    isMine && (!isPoint || shot.place) && viewPlacePad(how, i, shot.place ?? MIDDLE),
    isMine && (isTimed || !isPoint) && viewShotTimes(how, shots, i),
    h("button", { key: "more", class: "thenbutton", disabled: S.t < how.begin - 1e-3 || S.t >= how.stop - 1e-3, title: "From the playhead on. The camera glides there.", onclick: () => addShot(how) }, "Then focus on something else from here")]);
}
