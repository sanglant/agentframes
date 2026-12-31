"use strict";

// ---------- The camera of a scene: it goes to an element or a box at one moment, and to the next place at another. A move is selected
// as `{kind: "view", id, scene}`, where `id` is its place in the list, because moves have no names.

Object.assign(S, {
  /** While a place for the camera is pointed out: `{scene, i}`, with `at` for a move that is new, the box that is drawn, and the moment
   *  for which the picture stands there without the camera. */
  aim: null,
});

const viewItem = (scene, i) => ({ kind: "view", id: String(i), scene });
const cameraPath = scene => `script/scenes/${scene}/camera`;
const viewsIn = scene => list(resolve(cameraPath(scene)).value);
/** One move with its usual values, as this output has it. */
function viewOf(view) {
  const own = key => pick(view?.[key]);
  return { at: own("at") ?? 0, look_at: own("look_at"), box: own("box"), size: own("size") ?? 0.7, length: own("length") ?? 0.8, ease: own("ease") ?? "power2InOut" };
}
const USUAL_VIEW = { size: 0.7, length: 0.8, ease: "power2InOut" };
const isWhole = view => { const { look_at, box } = viewOf(view); return look_at == null && box == null; };
const viewName = view => { const { look_at, box } = viewOf(view); return look_at ?? (box ? "A box" : "Whole picture"); };
/** The moment at which the camera has arrived, in seconds of the scene: it has to be there when it leaves again. */
const viewStop = (views, i) => { const { at, length } = viewOf(views[i]), next = views[i + 1]; return at + Math.min(length, next ? Math.max(0, viewOf(next).at - at) : Infinity); };

/** Changes the moves. `change` gets a copy and says which of them is worked on; they stay in the order of their times. */
function viewOps(scene, change) {
  const views = structuredClone(viewsIn(scene)), own = change(views), sorted = views.toSorted((a, b) => viewOf(a).at - viewOf(b).at);
  return { ops: own || views.length < viewsIn(scene).length ? write(cameraPath(scene), sorted.length ? sorted : undefined) : null, i: sorted.indexOf(own) };
}
/** Values of one move. What is as usual is left out, and what an output has for itself stays its own. */
function putView(view, values) {
  // Somebody else may have taken it away.
  if (!view) return;
  for (const [key, value] of Object.entries(values)) {
    if (value === undefined || same(value, USUAL_VIEW[key])) delete view[key];
    else view[key] = isChoice(view[key]) && !isChoice(value) ? { ...view[key], [chosenKey(view[key], output())]: value } : value;
  }
  return view;
}
/** It is selected afterwards; one that keys have moved only if nothing else was selected meanwhile. */
function setView(scene, i, values, label = "Change the camera", isKept) {
  let told = null;
  return act(() => { told = viewOps(scene, views => putView(views[i], values)); return told.ops; }, label, () => { if (!isKept || isSame(S.pick, viewItem(scene, i))) choose(viewItem(scene, told.i)); });
}
const tryView = (scene, i, values) => tryLive(() => viewOps(scene, views => putView(views[i], values)).ops);
/** Another move from the playhead on; one that leaves at the same moment gets the new target. */
function addView(scene, target, at = sceneSecond(scene), label = "Move the camera") {
  let told = null;
  return act(() => {
    told = viewOps(scene, views => {
      const here = views.find(view => Math.abs(viewOf(view).at - at) < 0.5 / fps()), view = here ?? { at };
      if (!here) views.push(view);
      return putView(view, { look_at: undefined, box: undefined, ...target });
    });
    return told.ops;
  }, label, () => choose(viewItem(scene, told.i))).then(seq => {
    // At the moment when it leaves, nothing of the move can be seen yet.
    if (seq && isSame(S.pick, viewItem(scene, told.i))) seekView(scene, told.i);
    return seq;
  });
}
const sceneSecond = scene => { const home = lineScene(scene); return home ? ms(clamp(S.t - home.from, 0, home.to - home.from - 1 / fps())) : 0; };
function removeView({ scene, id }) {
  return act(() => viewOps(scene, views => { views.splice(Number(id), 1); }).ops, "Remove the camera move", () => { S.pick = null; S.sel = scene; });
}
const namesIn = element => [idOf(element), ...insides(element).flatMap(namesIn)];
/** Moves without those that go to one of these elements, or to a row in it. */
const viewsWithout = (views, names) => views.filter(view => !names.some(name => Object.values(isObject(view.look_at) ? view.look_at : { any: view.look_at }).some(to => to === name || String(to).startsWith(`${name}/`))));
/** The moves of a scene after a change, also where outputs have their own. */
const everyCamera = (camera, change) => isChoice(camera) ? Object.fromEntries(Object.entries(camera).map(([key, views]) => [key, change(list(views))])) : change(list(camera));
/** What leaves a scene takes the moves to it along, or it could not go. */
function forgetViews(items) {
  const lost = new Map(), add = (scene, names) => lost.set(scene, [...(lost.get(scene) ?? []), ...names]);
  for (const item of items) if (item.kind === "element" && item.source !== "film") {
    const isShared = homeOf(item).over && S.scope === "template", names = namesIn(elementOf(item)), layout = sceneOf(item.scene)?.layout;
    for (const scene of isShared ? scenes().filter(scene => same(scene.layout, layout)) : [sceneOf(item.scene)]) add(scene.id, names);
  }
  // In every output, also in those that are not shown.
  return [...lost].flatMap(([scene, names]) => {
    const path = cameraPath(scene), all = at(path), kept = everyCamera(all, views => viewsWithout(views, names));
    return all === undefined || same(kept, all) ? [] : [kept.length === 0 ? { op: "remove", path } : { op: "set", path, value: kept }];
  });
}
/** Moves are counted, so the selection follows its own one when others come before it, as after an undo. `was` is what it was. */
function keepView(was) {
  const views = viewsIn(S.pick.scene), isIt = view => same(view.look_at, was.look_at) && same(view.box, was.box), here = views[Number(S.pick.id)];
  if (here && isIt(here)) return;
  const i = views.findIndex(isIt);
  if (i >= 0) S.pick = viewItem(S.pick.scene, i);
}
/** Shows the place where the camera has arrived. */
const seekView = (scene, i) => { const home = lineScene(scene); if (home) seek(Math.min(home.from + viewStop(viewsIn(scene), i), home.to - 1 / fps()), true); };

// ---------- Pointing out where it goes: a click on an element, or a box that is drawn

function beginAim(scene, i = null) {
  const home = lineScene(scene), at = i == null ? sceneSecond(scene) : undefined;
  if (!home) return;
  S.aim = { scene, i, at, shown: null };
  if (S.t < home.from - 1e-6 || S.t > home.to - 1e-6) seek(home.from + viewOf(viewsIn(scene)[i]).at, true);
  setTool("aim");
}
/** Keeps the picture without the camera while somebody points, and brings the real one back afterwards. */
function settleAim() {
  const { aim } = S;
  if (!aim) return;
  // An undo or a delete can take away what it was for.
  const isGone = !lineScene(aim.scene) || aim.i != null && !viewsIn(aim.scene)[aim.i];
  if (S.tool !== "aim" || S.mode !== "montage" || S.playing || isGone) {
    S.aim = null;
    if (S.tool === "aim") setTool("select");
    S.boxes.key = null;
    if (!S.busy) { endLive(false); wantBoxes(); }
    return;
  }
  const key = wantedBoxes().key;
  if (aim.shown === key || S.busy || S.boxes.key !== key || S.picture.key !== wantedPicture().key || !viewsIn(aim.scene).length) return;
  aim.shown = key;
  const ops = () => write(cameraPath(aim.scene), undefined);
  tryLive(ops);
  askDraft({ output: S.out, t: S.t, ops: ops(), boxes: true }).then(answer => answer?.json()).then(told => { if (told && S.aim === aim && S.boxes.key === key) { S.boxes = { ...S.boxes, camera: told.camera, all: told.elements.map(box => markEnded(box, told.scene)) }; render(); } }, () => {});
}
/** What a click means: the thing itself, but nothing that fills the picture, because the camera would stay where it is. */
const aimedAt = place => S.boxes.all.findLast(box => box.seen && box.source !== "film" && box.kind !== "captions" && !box.id.includes("captions/") && !["group", "repeat"].includes(box.kind) && !coversAll(box) && isWithin(box, place));
function pressAim(e) {
  const { aim } = S, from = inFilm(e), back = cameraNow().inverse(), out = output();
  e.preventDefault();
  if (S.boxes.scene !== aim.scene) return toast(`This is another scene. Move the playhead into ${aim.scene}.`, null, "aim");
  const done = target => { const { i, at, scene } = aim; setTool("select"); return i == null ? addView(scene, target, at) : setView(scene, i, { look_at: undefined, box: undefined, ...target }, "Point the camera"); };
  follow(e, {
    move: ({ e }) => { const to = inFilm(e), x = clamp(Math.min(from.x, to.x), 0, out.w), y = clamp(Math.min(from.y, to.y), 0, out.h); aim.box = { x, y, w: clamp(Math.max(from.x, to.x), 0, out.w) - x, h: clamp(Math.max(from.y, to.y), 0, out.h) - y }; S.hover = null; paint(); },
    cancel: () => { aim.box = null; },
    click: () => { const box = aimedAt(from); if (box) done({ look_at: box.id }); else toast("There is nothing here that is smaller than the picture. Draw a box around what it should go to.", null, "aim"); },
    end: () => {
      const { x, y, w, h: high } = aim.box, a = point(back, x, y), b = point(back, x + w, y + high);
      aim.box = null;
      if (w < 8 || high < 8) return;
      done({ box: boxForCamera({ x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y }, aim) });
    },
  });
}
/** A box as numbers, and in every format at the same share of the picture, unless another one has its own already. */
function boxForCamera(drawn, { scene, i }) {
  const box = drawnBox(drawn), sides = ["x", "y", "w", "h"], old = i != null ? viewsIn(scene)[i]?.box : null;
  if (sides.every(key => !isObject(box[key]))) return sides.map(key => box[key]);
  const all = Object.fromEntries(formats().map(format => [format, sides.map(key => isObject(box[key]) ? box[key][format] : box[key])]));
  return isChoice(old) ? { ...all, ...old, [output().format]: all[output().format] } : all;
}

/** Where the scene stands on the picture at the playhead. */
const cameraNow = () => new DOMMatrix(S.boxes.camera ?? undefined);
/** On the picture: the box that is drawn, and where the selected move goes. */
function viewCameraMarks(k) {
  const item = S.pick, rect = ({ x, y, w, h: high }, matrix = new DOMMatrix()) => pathOf(cornersOf({ matrix, x, y, w, h: high }), k);
  if (S.aim?.box) return [h("svg", { key: "aim", class: "lines", "aria-hidden": "true" }, h("path", { class: "on", d: rect(S.aim.box) }))];
  if (item?.kind !== "view" || S.boxes.scene !== item.scene || S.aim) return [];
  const { look_at, box } = viewOf(viewsIn(item.scene)[Number(item.id)]), seen = look_at != null && S.boxes.all.find(own => own.id === look_at && own.source !== "film");
  const d = box ? rect({ x: box[0], y: box[1], w: box[2], h: box[3] }, cameraNow()) : seen ? pathOf(cornersOf(shapeOf(seen)), k) : null;
  return d ? [h("svg", { key: "camera", class: "lines", "aria-hidden": "true" }, h("path", { class: "open", d }))] : [];
}
const viewAiming = () => S.aim && h("span", { key: "aim", class: "badge act" }, icon("aim"), "Click what the camera should go to, or draw a box around it.", h("button", { onclick: () => setTool("select") }, "Cancel"));

// ---------- In the properties

/** Everything in a scene that it can go to, with the rows of lists. */
function targetsIn(scene) {
  const found = [], walk = bars => { for (const bar of list(bars)) { if (bar.kind === "captions") continue; found.push(bar); walk(bar.inside); } };
  walk(lineScene(scene)?.elements);
  return found;
}
function viewViewList(scene, open = -1) {
  const views = viewsIn(scene);
  return views.length > 0 && h("ol", { key: "views", class: "shots", "aria-label": "Moves of the camera, one after the other" }, views.map((view, i) => h("li", { key: i },
    h("button", { "aria-pressed": String(i === open), title: "Seconds of the scene", onclick: () => { choose(viewItem(scene, i)); seekView(scene, i); } }, h("b", { class: "cut" }, viewName(view)), h("span", { class: "soft num" }, `at ${secondsText(viewOf(view).at)}`)),
    iconButton("x", `Remove the move to ${viewName(view)}`, { onclick: () => removeView(viewItem(scene, i)) }))));
}
function viewAddView(scene) {
  const views = viewsIn(scene), t = sceneSecond(scene), before = views.findLast(view => viewOf(view).at <= t + 1e-3), isHere = sceneAt(S.t) === scene;
  return h("div", { key: "add", class: "acts" }, h("button", { disabled: !isHere, title: isHere ? "It leaves at the playhead. Then click an element or draw a box." : "Move the playhead into this scene first", onclick: () => beginAim(scene) }, icon("aim"), "Go closer from here…"),
    before && !isWhole(before) && isHere && h("button", { onclick: () => addView(scene, {}, undefined, "Back to the whole picture") }, "Back to the whole picture"));
}
/** The camera among the properties of a scene. */
const viewSceneCamera = scene => lineScene(scene) && part("views", "Camera", [viewViewList(scene), !viewsIn(scene).length && h("p", { key: "none", class: "soft" }, "It shows the whole picture. It can go to an element or a place, and back."), viewAddView(scene)]);

function viewCameraMove(item) {
  const { scene } = item, i = Number(item.id), views = viewsIn(scene), view = viewOf(views[i]), path = `${cameraPath(scene)}#${i}`, home = lineScene(scene), targets = targetsIn(scene), whole = isWhole(views[i]);
  const known = name => viewOf(viewsIn(scene)[i])[name], number = (label, name, rest) => numberField(label, { path: `${path}/${name}`, value: view[name], look: () => known(name), ops: value => viewOps(scene, views => putView(views[i], { [name]: value })).ops, unit: "s", step: 0.1, least: 0, ...rest });
  const setTarget = value => value === "*box" ? view.box || beginAim(scene, i) : setView(scene, i, { box: undefined, look_at: value }, "Point the camera");
  return h("div", { key: `view-${scene}`, class: "body tight" }, viewTitle("camera", `Camera of ${scene}`, `Move ${i + 1} of ${views.length}`),
    h("section", { key: "all" }, viewViewList(scene, i), viewAddView(scene)),
    h("section", { key: "where" }, h("h3", { class: "lab" }, "Where it goes"),
      choiceField("Goes to", view.look_at ?? (view.box ? "*box" : ""), [["", "The whole picture"], ["*box", view.box ? "A box" : "A box, to be drawn…"], ...targets.map(bar => [bar.id, bar.text ? `${bar.id}, ${quoted(bar.text, 24)}` : bar.id])], setTarget),
      h("button", { key: "aim", onclick: () => beginAim(scene, i) }, icon("aim"), "Point it out on the picture…"),
      !whole && h("div", { key: "size", class: "sizeline" }, shareSlider(`${path}/size`, "Fills", { value: view.size, look: () => viewsIn(scene)[i] && viewOf(viewsIn(scene)[i]).size, ops: size => viewOps(scene, views => putView(views[i], { size })).ops, usual: USUAL_VIEW.size, text: size => `${percent(size)}%`, least: 5, about: "How much of the picture's height or width it fills, whichever comes first. Double click for the usual 70%." })),
      h("div", { key: "times", class: "pair" }, number("Leaves at", "at", { most: home ? ms(home.to - home.from) : undefined, title: "Second of the scene at which it leaves" }), number("Takes", "length", { most: 600, title: "Seconds until it is there" }))),
    h("section", { key: "acts" }, h("div", { class: "acts" }, h("button", { onclick: loopMove }, icon("loop"), S.loop ? "Stop" : "Play in a loop"), h("button", { onclick: () => removeView(item) }, icon("bin"), "Remove"))),
    h("section", { key: "ease" }, h("h3", { class: "lab" }, "How it moves"), viewEases(view.ease, ease => setView(scene, i, { ease }), (ease, isGivenUp) => ease ? tryView(scene, i, { ease }) : isGivenUp && !S.busy && endLive(false), view.length)),
    back(scene));
}
/** For an element: the camera of its scene goes to it. */
const viewCameraHint = item => item.scene && item.source !== "film" && read(item, "kind") !== "captions" && !item.id.includes("captions/") && sceneAt(S.t) === item.scene && h("button", { key: "camera", title: "The camera of the scene goes closer to it, from the playhead on", onclick: () => addView(item.scene, { look_at: item.id }) }, icon("camera"), "Let the camera go to it");

// ---------- On the timeline

const hasViews = () => list(S.line?.scenes).some(scene => viewsIn(scene.id).length);
const cameraLaneHeight = () => hasViews() ? LOW : 0;
/** A lane with a strip for each move, as long as it takes; behind it, faint, how long the camera stays there. */
function viewCameraLane(pps, cuts, scenes) {
  if (!hasViews()) return null;
  return lane("views", "views", LOW, [icon("camera"), h("span", { class: "grow" }, "Camera")], [cuts, scenes.flatMap(home => { const views = shownViews(home.id); return views.map((view, i) => viewCameraStrip(home, views, i, pps)); })], { "data-first": true, labelProps: { title: "Where the camera goes in each scene" } });
}
/** The moves with the one that a pointer is dragging. */
function shownViews(scene) {
  const views = viewsIn(scene), live = S.live?.view;
  return live?.scene === scene ? views.map((view, i) => i === live.i ? { ...view, ...live.values } : view) : views;
}
function viewCameraStrip(home, views, i, pps) {
  const { scene, view } = { scene: home.id, view: viewOf(views[i]) }, item = viewItem(scene, i), from = Math.min(home.from + view.at, home.to), next = views[i + 1] ? Math.max(home.from + viewOf(views[i + 1]).at, from) : home.to, stop = Math.min(home.from + viewStop(views, i), home.to), name = viewName(views[i]), wide = Math.max(14, (stop - from) * pps), isOn = isSame(S.pick, item), isInside_ = (next - from) * pps - wide <= 34 && wide > 44;
  return h("div", { key: `view-${scene}-${i}`, class: "viewmove", role: "button", tabindex: "0", "aria-pressed": String(isOn), "data-whole": isWhole(views[i]), "aria-label": `The camera goes to ${name}`, title: S.isDragging ? null : `To ${name}, from ${secondsText(view.at)} of ${scene} on, ${secondsText(view.length)}. Drag it, or its end for how long it takes.`,
    style: `left:${(from * pps).toFixed(1)}px;width:${Math.max(wide, (next - from) * pps - 2).toFixed(1)}px`, onpointerdown: e => { e.stopPropagation(); if (!e.button) dragView_(e, item, view, home); },
    onkeydown: e => { const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); choose(item); seekView(scene, i); } else if (by) {
      e.preventDefault(); e.stopPropagation();
      const values = { at: clamp(onFrame(view.at + by * (e.shiftKey ? 10 : 1) / fps()), 0, onFrame(home.to - home.from - 1 / fps())) };
      tryView(scene, i, values);
      S.live = { view: { scene, i, values } };
      restKeys(`${cameraPath(scene)}#${i}`, () => setView(scene, i, values, "Move the camera", true), S.live);
      render();
    } } },
    h("i", { style: `width:${wide.toFixed(1)}px` }, isInside_ && h("span", { class: "cut", translate: "no" }, name)), !isInside_ && (next - from) * pps - wide > 34 && h("span", { class: "cut", translate: "no" }, name), h("b", { class: "edge to", "data-edge": "to", style: `left:${(wide - 6).toFixed(1)}px;right:auto` }));
}
function dragView_(e, item, view, home) {
  const { scene } = item, i = Number(item.id), pps = zoom(), isEdge = !!e.target.dataset.edge, sticky = edges(), base = S.film.revision, long = home.to - home.from;
  let values = null;
  follow(e, {
    scroller: $("lanes"),
    click: () => { choose(item); seekView(scene, i); },
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const start = home.from + view.at + (isEdge ? view.length : 0), stuck = stick([start + dx / pps], sticky, e), t = start + dx / pps + stuck.by - home.from;
      values = isEdge ? { length: ms(clamp(t - view.at, 0, long)) } : { at: ms(clamp(t, 0, long - 1 / fps())) };
      tryView(scene, i, values);
      S.live = { view: { scene, i, values }, guide: stuck.guide, tip: isEdge ? `takes ${values.length.toFixed(2)} s` : `leaves at ${values.at.toFixed(2)} s of ${scene}` };
      paint();
    },
    end: () => { if (S.live) { delete S.live.guide; delete S.live.tip; } let told = null; act(() => { told = viewOps(scene, views => putView(views[i], values)); return told.ops; }, isEdge ? "Change how long the camera takes" : "Move the camera", () => choose(viewItem(scene, told.i)), base).then(seq => { if (!seq) { S.live = null; endLive(false); render(); } }); },
  });
}
