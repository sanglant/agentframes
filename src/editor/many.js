"use strict";

// ---------- Several elements at once. `S.pick` is the one the properties show, `S.more` are the others.

const allPicked = () => S.pick?.kind === "element" ? [S.pick, ...S.more.filter(isThere)] : [];
const isPicked = item => isSame(item, S.pick) || S.pick?.kind === "element" && S.more.some(other => isSame(other, item));
function toggleMore(item) {
  if (S.pick?.kind !== "element") return choose(item);
  S.keys = new Set();
  if (isSame(item, S.pick)) S.pick = S.more.pop() ?? null;
  else if (S.more.some(other => isSame(other, item))) S.more = S.more.filter(other => !isSame(other, item));
  else { S.more = [...S.more, S.pick]; S.pick = item; }
  render();
}
/** The boxes of what is selected, without those that move along with another one. */
function pickedBoxes() {
  const boxes = allPicked().map(item => item.source === "film" || item.scene === S.boxes.scene ? boxOf(item) : null).filter(Boolean);
  return boxes.filter(box => !aroundOf(box).some(other => boxes.includes(other)));
}
const undoStep = seq => ["Undo", () => takeBack(steps().find(step => step.active.includes(seq)))];

/** Operations that shift every box by its own way, in pixels of the film. */
function shiftBoxes(boxes, ways) {
  return boxes.flatMap((box, i) => {
    const item = itemOfBox(box), own = turnOnly(outerOf(box).inverse(), ways[i].x, ways[i].y);
    if (Math.abs(own.x) < 0.5 && Math.abs(own.y) < 0.5) return [];
    if (isAnimating(item)) { const model = motionModel(item); putKeys(model, S.t, { x: box.state.x + own.x, y: box.state.y + own.y }, { anchor: anchorFor(item) }); return motionWrites(item, motionJson(model), true); }
    return writes(item, { ...(Math.abs(own.x) >= 0.5 && { x: Math.round((read(item, "x") ?? 0) + own.x) }), ...(Math.abs(own.y) >= 0.5 && { y: Math.round((read(item, "y") ?? 0) + own.y) }) });
  });
}
/** What a row or column places stays where it is. */
function freeOnes(boxes) {
  const free = boxes.filter(box => box.free || isAnimating(itemOfBox(box)));
  if (free.length < boxes.length) toast(`${boxes.filter(box => !free.includes(box)).map(box => box.id).join(", ")} stay${boxes.length - free.length === 1 ? "s" : ""}: a group places ${boxes.length - free.length === 1 ? "it" : "them"}.`, null, "fixed");
  return free;
}

function dragMany(boxes) {
  const base = S.film.revision, all = boxes.filter(box => box.free || isAnimating(itemOfBox(box))), corners = all.flatMap(box => cornersOf(shapeOf(box)));
  if (!all.length) return { end: () => freeOnes(boxes), move: () => {} };
  const bounds = boundsOf(corners), out = output(), own = new Set(all), xs = [0, out.w / 2, out.w], ys = [0, out.h / 2, out.h];
  for (const other of S.boxes.all) if (other.seen && !own.has(other) && !aroundOf(other).some(one => own.has(one)) && !coversAll(other) && !["group", "repeat", "captions"].includes(other.kind)) { const { l, r, t, b } = boundsOf(cornersOf(shapeOf(other))); xs.push(l, (l + r) / 2, r); ys.push(t, (t + b) / 2, b); }
  let way = null;
  return {
    cancel: () => { S.ghosts = null; cancelChange(); },
    move: ({ dx, dy, e }) => {
      const k = scaleOfFrame(), guides = [];
      let x = dx / k, y = dy / k;
      if (e.shiftKey) Math.abs(x) > Math.abs(y) ? y = 0 : x = 0;
      if (S.isSnapping && !e.altKey) {
        const nx = nearest([bounds.l + x, (bounds.l + bounds.r) / 2 + x, bounds.r + x], xs), ny = nearest([bounds.t + y, (bounds.t + bounds.b) / 2 + y, bounds.b + y], ys);
        if (nx.line != null && !(e.shiftKey && x === 0)) { x += nx.by; guides.push({ x: nx.line }); }
        if (ny.line != null && !(e.shiftKey && y === 0)) { y += ny.by; guides.push({ y: ny.line }); }
      }
      way = { x: Math.round(x), y: Math.round(y) };
      S.ghosts = { items: all.map(box => ({ box, to: { ...shapeOf(box), matrix: new DOMMatrix().translate(way.x, way.y).multiply(shapeOf(box).matrix) } })) };
      tryLive(() => shiftBoxes(all, all.map(() => way)));
      S.guides = guides;
      S.move = { tip: `${signed(way.x)}, ${signed(way.y)}`, isMany: true };
      paint();
    },
    end: () => {
      S.guides = [];
      S.move = null;
      if (!way || !way.x && !way.y) { S.ghosts = null; endLive(false); return; }
      S.ghosts.isDone = true;
      freeOnes(boxes);
      tryTo(() => shiftBoxes(all, all.map(() => way)), `Move ${all.length} elements`, null, base).then(seq => { if (!seq) { S.ghosts = null; render(); } });
    },
  };
}

/** A frame drawn over the picture selects what it touches. */
function dragFrame(e) {
  const from = inFilm(e), before = e.shiftKey ? allPicked() : [];
  return {
    cancel: () => { S.band = null; },
    move: ({ e }) => {
      const to = inFilm(e);
      S.band = { l: Math.min(from.x, to.x), r: Math.max(from.x, to.x), t: Math.min(from.y, to.y), b: Math.max(from.y, to.y) };
      paint();
    },
    end: () => {
      const { l, r, t, b } = S.band;
      S.band = null;
      const inside = S.inside, touched = S.boxes.all.filter(box => {
        if (!box.seen || coversAll(box)) return false;
        const around = aroundOf(box), isTop = inside ? parentOf(box)?.id === inside : !around.length;
        const own = boundsOf(["group", "repeat"].includes(box.kind) ? insidePoints(box) : cornersOf(shapeOf(box)));
        return isTop && own.l < r && own.r > l && own.t < b && own.b > t;
      }).map(itemOfBox);
      const all = [...before, ...touched.filter(item => !before.some(other => isSame(other, item)))];
      S.keys = new Set();
      S.pick = all.at(-1) ?? null;
      S.more = all.slice(0, -1);
      if (S.pick && S.tab !== "props") S.tab = "props";
    },
  };
}
/** The corners of everything that a group shows, because its own box can be much larger. */
function insidePoints(group) {
  const all = S.boxes.all.filter(box => box.seen && aroundOf(box).includes(group) && !["group", "repeat", "captions"].includes(box.kind)).flatMap(box => cornersOf(shapeOf(box)));
  return all.length ? all : cornersOf(shapeOf(group));
}

const LINES = [["l", "Left edges"], ["cx", "Centres, side by side"], ["r", "Right edges"], ["t", "Top edges"], ["cy", "Middles, one above the other"], ["b", "Bottom edges"]];
function alignTo(line) {
  const boxes = freeOnes(pickedBoxes()), each = boxes.map(box => boundsOf(cornersOf(shapeOf(box)))), out = output(), isAlone = boxes.length === 1;
  const all = isAlone ? { l: 0, r: out.w, t: 0, b: out.h } : { l: Math.min(...each.map(own => own.l)), r: Math.max(...each.map(own => own.r)), t: Math.min(...each.map(own => own.t)), b: Math.max(...each.map(own => own.b)) };
  const at = (own, line) => line === "cx" ? (own.l + own.r) / 2 : line === "cy" ? (own.t + own.b) / 2 : own[line], isAcross = ["l", "cx", "r"].includes(line);
  tryTo(() => shiftBoxes(boxes, each.map(own => { const by = at(all, line) - at(own, line); return isAcross ? { x: by, y: 0 } : { x: 0, y: by }; })), "Align");
}
/** The same space between all of them; the outer two stay. */
function spread(isAcross) {
  const boxes = freeOnes(pickedBoxes()).map(box => ({ box, own: boundsOf(cornersOf(shapeOf(box))) })).sort((a, b) => isAcross ? a.own.l - b.own.l : a.own.t - b.own.t), size = ({ own }) => isAcross ? own.r - own.l : own.b - own.t;
  if (boxes.length < 3) return toast("Select at least three elements to give them the same space.");
  const start = isAcross ? boxes[0].own.l : boxes[0].own.t, end = isAcross ? boxes.at(-1).own.r : boxes.at(-1).own.b, gap = (end - start - boxes.reduce((sum, one) => sum + size(one), 0)) / (boxes.length - 1);
  let at = start;
  const ways = boxes.map(one => { const by = at - (isAcross ? one.own.l : one.own.t); at += size(one) + gap; return isAcross ? { x: by, y: 0 } : { x: 0, y: by }; });
  tryTo(() => shiftBoxes(boxes.map(one => one.box), ways), "Distribute");
}

/** Takes elements away; one of a layout is only hidden in this scene. */
function deleteOps(item) {
  const { base, over } = homeOf(item);
  if (over && S.scope === "scene") return [{ op: "set", path: `${over}/hidden`, value: true }];
  if (over) return [...scenes().filter(scene => scene.overrides?.[item.id] && scene.layout === sceneOf(item.scene).layout).map(scene => ({ op: "remove", path: `script/scenes/${scene.id}/overrides/${item.id}` })), { op: "remove", path: base }];
  return [...(item.source === "film" ? [] : unfollow(item.scene, item.id)), { op: "remove", path: base }];
}
function deleteMany() {
  const all = allPicked().filter(item => !barsTo(item).slice(0, -1).some(bar => allPicked().some(other => other.id === bar.id && other.scene === item.scene)));
  act(() => all.flatMap(deleteOps), `Delete ${all.length} elements`, () => { S.pick = null; S.more = []; }).then(seq => seq && toast(`Deleted ${plural(all.length, "element")}`, undoStep(seq), "info"));
}

// ---------- The clipboard: elements between scenes

async function copyElements() {
  const items = allPicked(), all = [];
  for (const item of items) { const element = await asOwn(item); if (element) all.push({ element, from: read(item, "from"), to: read(item, "to"), motion: structuredClone(read(item, "motion")) }); }
  if (!all.length) return;
  S.clip = { kind: "elements", all, scene: items[0].scene, isFilm: items.every(item => item.source === "film") };
  toast(`Copied ${all.length > 1 ? plural(all.length, "element") : all[0].element.id}. Go to another scene and press Ctrl V.`, null, "info");
}
function pasteElements() {
  const { all, scene } = S.clip, home = lineSceneAt(S.t);
  if (!home) return;
  const taken = takenElements(), isSameScene = home.id === scene, long = home.to - home.from, ids = [];
  const fresh = element => { element.id = freeId(element.id, taken); taken.add(element.id); insides(element).forEach(fresh); };
  tryTo(() => all.map(({ element: given, from, to, motion }) => {
    const element = structuredClone(given);
    fresh(element);
    ids.push(element.id);
    // Times that do not fit the other scene are left out, so that nothing is pasted where it cannot be seen.
    if (from != null && from < long - 0.1) element.from = from;
    if (to != null && to < long && (element.from ?? 0) < to) element.to = to;
    if (motion) element.motion = structuredClone(motion);
    if (isSameScene) for (const prop of ["x", "y"]) element[prop] = isChoice(element[prop]) ? Object.fromEntries(Object.entries(element[prop]).map(([key, n]) => [key, (n ?? 0) + 32])) : (element[prop] ?? 0) + 32;
    return { op: "insert", path: `script/scenes/${home.id}/elements`, value: { element } };
  }), "Paste", () => { const items = ids.map(id => ofScene(home.id, id)); choose(items.at(-1)); S.more = items.slice(0, -1); }).then(seq => seq && toast(`Pasted ${all.length > 1 ? plural(all.length, "element") : ids[0]} into ${home.id}`, undoStep(seq), "info"));
}
const copyAny = () => pickedKeys().size ? copyKeys() : allPicked().length ? copyElements() : toast("Select a layer to copy first.");
const pasteAny = () => S.clip.kind === "keys" ? pasteKeys() : pasteElements();

function viewMany() {
  const all = allPicked(), n = pickedBoxes().length;
  return h("div", { key: "many", class: "body" }, viewTitle("layers", `${all.length} elements`, "Drag one of them to move all"),
    h("section", { key: "which" }, h("ul", { class: "picked" }, all.map(item => h("li", { key: barKey(item) }, icon(KIND_ICON[read(item, "kind")] ?? "rect"), h("span", { class: "grow cut", translate: "no" }, item.id), iconButton("x", `Leave out ${item.id}`, { onclick: () => toggleMore(item) }))))),
    viewAlign(n),
    h("section", { key: "do" }, h("div", { class: "acts" }, h("button", { onclick: copyElements }, icon("copy"), "Copy"), h("button", { onclick: deleteMany }, icon("bin"), "Delete"))));
}
function viewAlign(n) {
  return h("section", { key: "align" }, h("h3", { class: "lab" }, n > 1 ? "Align with each other" : "Align with the picture"),
    h("div", { class: "aligns" }, LINES.map(([line, name]) => h("button", { key: line, class: "icon", title: name, "aria-label": name, onclick: () => alignTo(line) }, h("svg", { class: "i", viewBox: "0 0 16 16", "aria-hidden": "true" }, h("path", { d: ALIGN[line] })))),
      n > 2 && [["x", true, "Same space side by side"], ["y", false, "Same space one above the other"]].map(([key, isAcross, name]) => h("button", { key: `s${key}`, class: "icon", title: name, "aria-label": name, onclick: () => spread(isAcross) }, h("svg", { class: "i", viewBox: "0 0 16 16", "aria-hidden": "true" }, h("path", { d: isAcross ? "M2 2v12M14 2v12M6.500 5h3v6h-3z" : "M2 2h12M2 14h12M5 6.500h6v3H5z" }))))));
}
const ALIGN = { l: "M2.500 2v12M5 4h8v3H5zM5 9h5v3H5z", cx: "M8 2v2M8 7v2M8 12v2M3.500 4h9v3h-9zM5 9h6v3H5z", r: "M13.500 2v12M3 4h8v3H3zM6 9h5v3H6z", t: "M2 2.500h12M4 5v8h3V5zM9 5v5h3V5z", cy: "M2 8h2M7 8h2M12 8h2M4 3.500v9h3v-9zM9 5v6h3V5z", b: "M2 13.500h12M4 3v8h3V3zM9 6v5h3V6z" };

// ---------- Several pictures as scenes

function addAsScenes(isFull) {
  const files = S.files.map(assetOf).filter(asset => asset && asset.kind !== "sound"), all = scenes(), next = all[all.findIndex(scene => scene.id === S.sel) + 1]?.id, taken = new Set(all.map(scene => scene.id)), seconds = S.each ?? 3;
  let first = null;
  act(() => {
    const blank = layoutFor("blank"), recording = files.some(asset => asset.kind === "video") ? layoutFor("recording") : null, elements = takenElements();
    return [...blank.ops, ...(recording?.ops ?? []), ...files.map(asset => {
      const stem = fileName(asset.src).toLowerCase().replace(/\.[^.]*$/, "").replace(/[^\p{L}\p{N}_-]+/gu, "-").replace(/^-+|-+$/g, "") || "scene", id = freeId(stem, taken);
      taken.add(id);
      first ??= id;
      const value = { id, layout: asset.kind === "video" ? recording.name : blank.name, length: asset.kind === "video" ? wholeFrames(asset.seconds ?? seconds) : seconds };
      if (asset.kind === "video") value.clips = [{ id: "c1", slot: slotIn(recording.name) ?? "recording", src: asset.src }];
      else { const name = freeId(stem, elements); elements.add(name); value.elements = [{ element: { id: name, kind: asset.kind, src: asset.src, ...fitBox(asset, isFull) } }]; }
      return { op: "insert", path: "script/scenes", value, ...(next && { before: next }) };
    })];
  }, "Add as scenes", () => { S.sel = first; S.pick = null; S.files = []; S.jump = true; }).then(seq => { land(); if (seq) toast(`Added ${plural(files.length, "scene")}, in the order you selected them`, undoStep(seq), "info"); });
}
/** A box in the shape of a file: all of it in sight, or so large that it fills the picture. */
function fitBox(asset, isFull) {
  const [w0, h0] = asset.size ?? [1600, 900];
  return boxFor((w, h) => { const scale = isFull ? Math.max(w / w0, h / h0) : Math.min(w / w0, h / h0), size = [Math.round(w0 * scale), Math.round(h0 * scale)]; return { x: Math.round((w - size[0]) / 2), y: Math.round((h - size[1]) / 2), w: size[0], h: size[1] }; });
}

// ---------- Markers: moments to cut at

const markers = () => [...list(S.film?.script?.markers), ...S.taps].sort((a, b) => a.at - b.at);
/** While the film plays, taps are collected and written when it stops. */
function addMarker() {
  const at = onFrame(clamp(S.playing ? S.t : S.t, 0, total()));
  if (markers().some(marker => Math.abs(marker.at - at) < near())) return S.playing || toast("There is a marker here already.", null, "marker");
  if (S.playing) { S.taps.push({ at: ms(at) }); return paint(); }
  setMarkers(all => [...all, { at: ms(at) }], "Add a marker").then(seq => seq && choose({ kind: "marker", id: String(ms(at)) }));
}
function writeTaps() {
  if (!S.taps.length) return;
  const taps = S.taps;
  setMarkers(all => [...all, ...taps], `Add ${plural(taps.length, "marker")}`).then(() => { S.taps = S.taps.filter(tap => !taps.includes(tap)); render(); });
}
function setMarkers(change, label, base) {
  const was = S.film.revision, ready = Object.entries(S.previews).filter(([, revision]) => revision === was).map(([out]) => out), kept = parts.filter(isFresh);
  return act(() => { const next = change(list(S.film.script.markers)).sort((a, b) => a.at - b.at); return next.length ? [{ op: "set", path: "script/markers", value: next }] : [{ op: "remove", path: "script/markers" }]; }, label, () => {
    // Markers show nothing, so what is rendered already still holds.
    for (const out of ready) S.previews[out] = S.film.revision;
    for (const part of kept) part.revision = S.film.revision;
  }, base);
}
const markerAt = id => list(S.film.script.markers).find(marker => String(marker.at) === id);
function dragMarker(e, marker) {
  const id = String(marker.at), pps = zoom(), base = S.film.revision, sticky = edges().filter(t => Math.abs(t - marker.at) > 1e-3);
  let at = marker.at;
  follow(e, {
    scroller: $("lanes"),
    click: () => { choose({ kind: "marker", id }); seek(marker.at, true); },
    cancel: () => { S.live = null; },
    move: ({ dx, e }) => { const stuck = stick([marker.at + dx / pps], sticky, e); at = clamp(marker.at + dx / pps + stuck.by, 0, total()); S.live = { marker: { id, at }, guide: stuck.guide ?? at, tip: `marker at ${short(at)}` }; paint(); },
    end: () => { if (Math.abs(at - marker.at) < 1e-3) { S.live = null; return; } setMarkers(all => all.map(one => String(one.at) === id ? { ...one, at: ms(at) } : one), "Move the marker", base).then(seq => seq && choose({ kind: "marker", id: String(ms(at)) })); },
  });
}
const deleteMarker = id => setMarkers(all => all.filter(marker => String(marker.at) !== id), "Delete the marker").then(seq => { S.pick = null; render(); return seq; });
function toMarker(by) {
  const all = markers().map(marker => marker.at), next = by < 0 ? all.findLast(at => at < S.t - near()) : all.find(at => at > S.t + near());
  if (next == null) return toast(all.length ? "There is no marker further on." : "There are no markers yet. Press M to add one, also while the film plays.", null, "marker");
  seek(next, true);
}
function viewMarkers(pps) {
  return markers().map(marker => {
    const id = String(marker.at), at = S.live?.marker?.id === id ? S.live.marker.at : marker.at, isOn = isSame(S.pick, { kind: "marker", id });
    return h("b", { key: `m${id}`, class: "marker", role: "button", tabindex: "0", "aria-pressed": String(isOn), "aria-label": `Marker at ${short(at)}${marker.text ? `, ${marker.text}` : ""}`, title: S.isDragging ? null : `Marker at ${short(at)}${marker.text ? `: ${marker.text}` : ""}. Drag to move it.`, style: `left:${(at * pps).toFixed(1)}px`,
      onpointerdown: e => { e.stopPropagation(); if (!e.button && !S.playing) dragMarker(e, marker); }, onkeydown: e => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); choose({ kind: "marker", id }); seek(marker.at, true); } } }, marker.text && h("span", null, marker.text));
  });
}
function viewMarker(item) {
  const marker = markerAt(item.id);
  return h("div", { key: "marker", class: "body" }, viewTitle("mark", `Marker at ${short(marker.at)}`, "A moment to cut at. It shows nothing in the film."),
    h("section", { key: "what" }, h("div", { class: "f" }, h("label", { for: "mark-text" }, "Name"), h("input", { id: "mark-text", value: marker.text ?? "", placeholder: "Such as: drop", onchange: e => { const text = e.target.value.trim(); setMarkers(all => all.map(one => String(one.at) === item.id ? { at: one.at, ...(text && { text }) } : one), "Name the marker"); }, onkeydown: e => { if (e.key === "Enter") e.target.blur(); } })),
      h("p", { class: "soft" }, "Bars, clips and cuts stick to markers while you drag them."),
      h("div", { class: "acts" }, h("button", { onclick: () => toMarker(-1) }, icon("back"), "Before"), h("button", { onclick: () => toMarker(1) }, "Next", icon("next")), h("button", { onclick: () => deleteMarker(item.id) }, icon("bin"), "Delete"))));
}

// ---------- Deleting without leaving a gap

/** Takes a clip away and makes its scene shorter by what it showed, so that the others show nothing new. */
function closeGap(item = S.pick) {
  if (item?.kind === "clip") {
    const bar = clipBar(item), home = lineScene(item.scene), length = resolve(`script/scenes/${item.scene}/length`), seconds = ms(home.to - home.from - (bar.to - bar.from));
    if (seconds < 1 / fps()) return toast("It is the only thing in this scene. Delete the scene instead.");
    return tryTo(() => {
      if (length.value === "voice") throw new Error(`${item.scene} is as long as its voice. Set its length in seconds first.`);
      return [{ op: "remove", path: `script/scenes/${item.scene}/clips/${item.id}` }, ...write(`script/scenes/${item.scene}/length`, seconds)];
    }, "Delete and close the gap", () => { S.pick = null; }).then(seq => seq && toast(`Deleted clip ${item.id}. ${item.scene} is ${(bar.to - bar.from).toFixed(2)} s shorter.`, undoStep(seq), "info"));
  }
  if (item?.kind !== "element") return deleteItem(item);
  const { begin, stop } = timesOfItem(item), by = stop - begin, all = item.source === "film" ? list(S.line.elements).map(bar => [ofFilm(bar.id), bar]) : lineScene(item.scene).elements.filter(bar => bar.source === "scene").map(bar => [ofScene(item.scene, bar.id), bar]);
  const later = all.filter(([other, bar]) => bar.timed && bar.from >= stop - 1e-3 && !isSame(other, item)).map(([other]) => other);
  if (homeOf(item).over) return deleteItem(item);
  tryTo(() => [...deleteOps(item), ...later.flatMap(other => { const now = timesOfItem(other); return moveOps(other, { from: now.begin - by, to: now.stop - by }, now); })], "Delete and close the gap", () => { S.pick = null; })
    .then(seq => seq && toast(`Deleted ${item.id}. ${later.length ? `${plural(later.length, "later layer")} of ${item.source === "film" ? "the film" : item.scene} start${later.length === 1 ? "s" : ""} ${by.toFixed(2)} s earlier.` : "Nothing came after it."}`, undoStep(seq), "info"));
}
const wholeFrames = seconds => ms(Math.floor(seconds * fps() + 1e-3) / fps());
