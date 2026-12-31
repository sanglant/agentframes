"use strict";

// ---------- The camera: how much of the picture is seen, and from where. Without one the whole picture fits.

const LEAST_ZOOM = 0.03, MOST_ZOOM = 16;
function fitCamera(around) {
  const view = $("view"), w = view.clientWidth || 960, high = view.clientHeight || 540, out = output(), all = around ?? { l: 0, t: 0, r: out?.w || 1920, b: out?.h || 1080 }, wide = Math.max(1, all.r - all.l), tall = Math.max(1, all.b - all.t);
  const k = clamp(Math.min((w - 72) / wide, (high - (around ? 76 : 88)) / tall), LEAST_ZOOM, around ? 4 : MOST_ZOOM);
  return { k, x: (w - wide * k) / 2 - all.l * k, y: (high - tall * k) / 2 - all.t * k + (around ? 0 : -4) };
}
const camera = () => S.cam ?? fitCamera();
function placeFrame() {
  const { k, x, y } = camera(), out = output(), style = $("frame").style;
  style.width = `${(out?.w || 1920) * k}px`;
  style.height = `${(out?.h || 1080) * k}px`;
  style.translate = `${x}px ${y}px`;
}
let sharpTimer = 0;
function setCamera(next) {
  const view = $("view"), out = output();
  if (next) {
    // Some of the picture always stays in sight.
    const w = out.w * next.k, high = out.h * next.k;
    next = { k: next.k, x: clamp(next.x, 80 - w, view.clientWidth - 80), y: clamp(next.y, 60 - high, view.clientHeight - 60) };
  }
  S.cam = next;
  placeFrame();
  render();
  clearTimeout(sharpTimer);
  sharpTimer = setTimeout(wantPicture, 120);
}
/** Zooms so that the place below the pointer stays where it is. */
function zoomView(k, clientX, clientY) {
  const box = $("view").getBoundingClientRect(), now = camera(), px = (clientX ?? box.left + box.width / 2) - box.left, py = (clientY ?? box.top + box.height / 2) - box.top, next = clamp(k, LEAST_ZOOM, MOST_ZOOM);
  setCamera({ k: next, x: px - (px - now.x) * next / now.k, y: py - (py - now.y) * next / now.k });
}
const zoomFit = () => setCamera(null);
const zoomFull = () => zoomView(1);
function zoomToPick() {
  const boxes = (S.more.length ? pickedBoxes() : [boxForPick()]).filter(Boolean);
  if (!boxes.length) return zoomFit();
  setCamera(fitCamera(boundsOf(boxes.flatMap(box => cornersOf(lookOf(box))))));
}
/** Drags the view: with the middle button, or while Space is held. */
function dragView(e) {
  const from = camera(), x = e.clientX, y = e.clientY;
  e.preventDefault();
  e.stopPropagation();
  document.documentElement.classList.add("panning");
  const move = e => setCamera({ k: from.k, x: from.x + e.clientX - x, y: from.y + e.clientY - y }), up = () => { removeEventListener("pointermove", move); removeEventListener("pointerup", up); removeEventListener("pointercancel", up); document.documentElement.classList.remove("panning"); };
  addEventListener("pointermove", move);
  addEventListener("pointerup", up);
  addEventListener("pointercancel", up);
  if (S.space) S.space.isUsed = true;
}
function viewZoom() {
  if (!S.film || !total()) return null;
  return h("button", { key: "zoom", class: "zoomat num", title: "How large the picture is shown. Ctrl wheel zooms at the pointer, Space drags the view.", onclick: e => openMenu([
    ["Whole picture", zoomFit, "Shift 1"], ["To the selection", zoomToPick, "Shift 2", !S.pick], ["100%", zoomFull, "Shift 0"], null, ["50%", () => zoomView(0.5)], ["200%", () => zoomView(2)], ["400%", () => zoomView(4)], null, ["Zoom in", () => zoomView(camera().k * 1.4), "Ctrl +"], ["Zoom out", () => zoomView(camera().k / 1.4), "Ctrl −"],
  ], e.clientX, e.clientY) }, `${Math.round(camera().k * 100)}%`);
}

/** The part of the film that is seen when it is shown larger than it is, to be drawn in the pixels of the screen. */
function sharpArea() {
  const out = output(), { k, x, y } = camera(), view = $("view");
  if (!S.cam || !out?.w || k * devicePixelRatio <= 1.02) return null;
  const l = clamp(Math.floor(-x / k), 0, out.w), t = clamp(Math.floor(-y / k), 0, out.h), right = clamp(Math.ceil((view.clientWidth - x) / k), 0, out.w), bottom = clamp(Math.ceil((view.clientHeight - y) / k), 0, out.h);
  if (right - l < 2 || bottom - t < 2) return null;
  return { x: l, y: t, w: right - l, h: bottom - t, px: Math.min(3840, Math.round((right - l) * k * devicePixelRatio)) };
}
const areaText = area => [area.x, area.y, area.w, area.h].join(",");
/** Lays a sharp part over the whole picture. */
async function showSharp(url, area) {
  const img = $("sharp"), out = output(), old = img.getAttribute("src");
  img.src = url;
  await img.decode().catch(() => {});
  Object.assign(img.style, { left: `${area.x / out.w * 100}%`, top: `${area.y / out.h * 100}%`, width: `${area.w / out.w * 100}%`, height: `${area.h / out.h * 100}%` });
  S.isSharp = true;
  img.hidden = S.playing;
  if (old) URL.revokeObjectURL(old);
}
function hideSharp() { S.isSharp = false; S.sharpKey = null; $("sharp").hidden = true; }

// ---------- What a group looks like: as large as what it shows

const isLoose = kind => ["group", "repeat", "captions"].includes(kind);
/** The shape of an element, for a group the one around everything seen in it, in the group's own direction. */
function lookOf(box) {
  const own = shapeOf(box);
  if (!isLoose(box.kind)) return own;
  const inside = S.boxes.all.filter(one => one.seen && !isLoose(one.kind) && aroundOf(one).includes(box));
  if (!inside.length) return own;
  const back = own.matrix.inverse(), { l, r, t, b } = boundsOf(inside.flatMap(one => cornersOf(shapeOf(one))).map(p => point(back, p.x, p.y)));
  return { matrix: own.matrix, x: l, y: t, w: r - l, h: b - t };
}
/** The same shape while the element is being changed. */
function lookNow(box, to) {
  if (!isLoose(box.kind) || Math.abs(to.w - box.w) > 0.5 || Math.abs(to.h - box.h) > 0.5) return to;
  const { x, y, w, h: high } = lookOf(box);
  return { matrix: to.matrix, x, y, w, h: high };
}
const isOn = (shape, { x, y }) => { const p = point(shape.matrix.inverse(), x, y); return p.x >= shape.x && p.x <= shape.x + shape.w && p.y >= shape.y && p.y <= shape.y + shape.h; };

// ---------- Smart guides: edges and middles of everything around, and equal spaces

/** What a moved thing can stick to: the bounds of everything that does not move along. */
function neighbours(moving) {
  const own = new Set(moving);
  return S.boxes.all.filter(other => other.seen && !isLoose(other.kind) && other.kind !== "adjust" && !own.has(other) && !coversAll(other) && !aroundOf(other).some(one => own.has(one)) && !moving.some(box => aroundOf(box).includes(other)))
    .map(other => boundsOf(cornersOf(shapeOf(other))));
}
/** How far to move so that something lines up, with the lines and spaces to show for it. */
function smart(bounds, others, { isX = true, isY = true } = {}) {
  const out = output(), reach = 6 / scaleOfFrame(), page = { l: 0, r: out.w, t: 0, b: out.h, isPage: true }, marks = [], by = { x: 0, y: 0 };
  const axis = (is, [a, b], [c, d], name) => {
    if (!is) return;
    const own = [bounds[a], (bounds[a] + bounds[b]) / 2, bounds[b]], found = [];
    for (const other of [page, ...others]) for (const line of [other[a], (other[a] + other[b]) / 2, other[b]]) for (const value of own) if (Math.abs(line - value) <= reach) found.push({ by: line - value, far: Math.abs(line - value), line });
    // Between two others, or as far from one as that one is from the next.
    const beside = others.filter(other => other[c] < bounds[d] && other[d] > bounds[c]).sort((p, q) => p[a] - q[a]), before = beside.filter(other => other[b] <= bounds[a] + reach), after = beside.filter(other => other[a] >= bounds[b] - reach), near = before.at(-1), next = after[0];
    const space = (by, gap) => Math.abs(by) <= reach && gap > 0 && found.push({ by, far: Math.abs(by) + 0.01, gap });
    if (near && next) { const size = bounds[b] - bounds[a], gap = (next[a] - near[b] - size) / 2; space(near[b] + gap - bounds[a], gap); }
    if (before.length > 1) { const gap = near[a] - before.at(-2)[b]; space(near[b] + gap - bounds[a], gap); }
    if (after.length > 1) { const gap = after[1][a] - next[b]; space(next[a] - gap - bounds[b], gap); }
    const best = found.sort((p, q) => p.far - q.far)[0];
    if (!best) return;
    by[name] = best.by;
    const now = { ...bounds, [a]: bounds[a] + best.by, [b]: bounds[b] + best.by };
    // Every line that fits now is shown, from one thing to the other.
    for (const line of [now[a], (now[a] + now[b]) / 2, now[b]]) {
      const same = [page, ...others].filter(other => [other[a], (other[a] + other[b]) / 2, other[b]].some(own => Math.abs(own - line) < 0.6));
      if (same.length) marks.push({ [name]: line, from: Math.min(now[c], ...same.map(other => other[c])), to: Math.max(now[d], ...same.map(other => other[d])) });
    }
    const gaps = [], middle = other => (Math.max(now[c], other[c]) + Math.min(now[d], other[d])) / 2, add = (from, to, at) => to - from > 0.5 && gaps.push({ from, to, at });
    if (near) add(near[b], now[a], middle(near));
    if (next) add(now[b], next[a], middle(next));
    if (before.length > 1) add(before.at(-2)[b], near[a], middle(near));
    if (after.length > 1) add(next[b], after[1][a], middle(next));
    for (const gap of gaps) if (gaps.some(other => other !== gap && Math.abs(other.to - other.from - gap.to + gap.from) < 0.8)) marks.push({ gap: name, ...gap, size: Math.round(gap.to - gap.from) });
  };
  axis(isX, ["l", "r"], ["t", "b"], "x");
  axis(isY, ["t", "b"], ["l", "r"], "y");
  return { ...by, marks };
}
/** The distances from one thing to another, or to the sides of the picture around it. */
function distances(a, b) {
  const all = [], add = (gap, from, to, at) => to - from > 0.5 && all.push({ gap, from, to, at, size: Math.round(to - from) }), mx = (Math.max(a.l, b.l) + Math.min(a.r, b.r)) / 2, my = (Math.max(a.t, b.t) + Math.min(a.b, b.b)) / 2, isIn = b.l <= a.l && b.r >= a.r && b.t <= a.t && b.b >= a.b;
  const cx = a.l < b.r && a.r > b.l ? mx : (a.l + a.r) / 2, cy = a.t < b.b && a.b > b.t ? my : (a.t + a.b) / 2;
  if (isIn) { add("x", b.l, a.l, cy); add("x", a.r, b.r, cy); add("y", b.t, a.t, cx); add("y", a.b, b.b, cx); return all; }
  if (b.l >= a.r) add("x", a.r, b.l, cy); else if (b.r <= a.l) add("x", b.r, a.l, cy); else { add("x", Math.min(a.l, b.l), Math.max(a.l, b.l), cy); add("x", Math.min(a.r, b.r), Math.max(a.r, b.r), cy); }
  if (b.t >= a.b) add("y", a.b, b.t, cx); else if (b.b <= a.t) add("y", b.b, a.t, cx); else { add("y", Math.min(a.t, b.t), Math.max(a.t, b.t), cx); add("y", Math.min(a.b, b.b), Math.max(a.b, b.b), cx); }
  return all;
}
/** Lines and numbers of guides, in pixels of the screen. */
function viewGuides(k) {
  let marks = S.guides;
  if (S.isAlt && !S.isDragging && !S.writing && S.pick?.kind === "element") {
    const own = boxForPick(), other = S.hover && S.hover !== own && !(own && aroundOf(own).includes(S.hover) && isLoose(S.hover.kind)) && !coversAll(S.hover) ? S.hover : null, out = output();
    if (own?.seen) marks = distances(boundsOf(cornersOf(lookOf(own))), other ? boundsOf(cornersOf(lookOf(other))) : { l: 0, t: 0, r: out.w, b: out.h });
  }
  const line = ({ x, y, from, to }) => x != null ? `M${x * k} ${from == null ? -4000 : from * k}V${to == null ? 8000 : to * k}` : `M${from == null ? -4000 : from * k} ${y * k}H${to == null ? 8000 : to * k}`;
  const space = ({ gap, from, to, at }) => gap === "x" ? `M${from * k} ${at * k}H${to * k}M${from * k} ${at * k - 4}v8M${to * k} ${at * k - 4}v8` : `M${at * k} ${from * k}V${to * k}M${at * k - 4} ${from * k}h8M${at * k - 4} ${to * k}h8`;
  return { lines: marks.map((mark, i) => h("path", { key: `g${i}`, class: "guideline", d: mark.gap ? space(mark) : line(mark) })),
    kids: marks.filter(mark => mark.gap).map((mark, i) => { const middle = (mark.from + mark.to) / 2; return h("span", { key: `d${i}`, class: "distance num", style: mark.gap === "x" ? `left:${middle * k}px;top:${mark.at * k}px` : `left:${mark.at * k}px;top:${middle * k}px` }, mark.size); }) };
}

// ---------- Menus

/** A menu at the pointer. Each entry is `[name, work, keys, isOff]`, `null` for a line, or `{title}`. */
function openMenu(entries, x, y) {
  const all = entries.filter(entry => entry !== undefined && entry !== false).filter((entry, i, all) => entry !== null || i && all[i - 1] !== null && all.slice(i + 1).some(Boolean));
  S.pop = { kind: "menu", entries: all, x, y, item: S.pick };
  render();
  setTimeout(() => $("pop").querySelector("button:not(:disabled)")?.focus({ preventScroll: true }));
}
function viewMenu() {
  const move = e => { const by = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (!by) return; e.preventDefault(); e.stopPropagation(); const all = [...$("pop").querySelectorAll("button:not(:disabled)")]; all[(all.indexOf(e.target) + by + all.length) % all.length]?.focus(); };
  return [h("div", { key: "menu", class: "menu", role: "menu", onkeydown: move, oncontextmenu: e => e.preventDefault() }, S.pop.entries.map((entry, i) => entry === null ? h("hr", { key: i }) : entry.title ? h("p", { key: i, class: "soft" }, entry.title) : h("button", { key: i, role: "menuitem", disabled: !!entry[3], onclick: () => { S.pop = null; entry[1](); render(); } }, h("span", { class: "grow cut" }, entry[0]), entry[2] && h("span", { class: "soft keys-of" }, entry[2]))))];
}

const layerEntries = (item, point) => {
  const { over } = homeOf(item), stack = stackOf(item), i = stack.indexOf(item.id), many = allPicked().length > 1, isIn = barsTo(item).length > 1;
  return [["Copy", copyAny, "Ctrl C"], ["Duplicate", () => copyItem(), "Ctrl D", !!over && !many], ["Copy the look", () => copyLook(), "Ctrl Alt C", many], ["Paste the look", () => pasteLook(), "Ctrl Alt V", !S.copiedLook], !many && list(read(item, "motion")).length > 0 && ["Copy the moves", () => copyLook(true)], S.copiedMove && ["Paste the moves", () => pasteLook(true)], [many ? "Delete them" : over && S.scope === "scene" ? "Hide in this scene" : "Delete", () => deleteItem(), "Del"], null,
    !many && i >= 0 && ["Bring forward", () => shiftLayer(item, 1), "PgUp", i >= stack.length - 1], !many && i >= 0 && ["Send backward", () => shiftLayer(item, -1), "PgDn", i <= 0], null,
    ["Animate", () => { S.anim || toggleAnimate(); }, "A", many], !many && ["Add a keyframe here", () => keyHere(item), "K"], !many && momentsOf(motionModel(item)).length > 0 && ["Play the move in a loop", loopMove, "Shift Space"], null,
    !many && ["Split at the playhead", () => split(), "S", !!over || isIn], !many && item.source !== "film" && !over && !isIn && ["Show it over the film", () => makeFilm(item)], !many && item.source === "film" && ["Put it into a scene", () => makeScene(item)], !many && item.scene && S.line?.scenes.at(-1)?.id !== item.scene && !isLayer(item) && ["Take to the next scene", () => takeAlong(item)], null,
    ["Group", groupPicked, "Ctrl G"], many && allPicked().length === 2 && ["Use the upper one as the mask", maskPicked], !many && parentGroupOf(item) && !isMaskOf(item, parentGroupOf(item)) && !isLayer(item) && !item.id.includes("/") && [`Use it as the mask of ${parentGroupOf(item).id}`, () => maskGroupWith(item)], !many && canHaveEffects(item) && ["Add an effect…", () => { S.tab = "props"; openGallery("effects", item); }], !many && read(item, "kind") === "group" && ["Ungroup", ungroupPicked, "Ctrl Shift G"], !many && !item.id.includes("/") && ["Rename", () => { S.side = "layers"; S.renaming = item; for (const bar of barsTo(item).slice(0, -1)) S.openLayers.add(lockKey({ ...item, id: bar.id })); render(); setTimeout(() => { $("rename")?.focus(); $("rename")?.select(); }); }],
    [allPicked().every(one => S.locked.has(lockKey(one))) ? "Unlock" : "Lock", () => toggleLock(), "Ctrl Shift L"], !many && [read(item, "hidden") === true ? "Show" : "Hide", () => toggleHidden(item), "Ctrl Shift H"], null,
    ["Zoom to it", zoomToPick, "Shift 2"], !many && ["Note to the agent", () => noteOn(item, point), "C"]];
};
/** The menu on the picture: what lies below the pointer, and what can be done with it. */
function pictureMenu(e) {
  if (S.playing || !S.film || !total() || S.mode !== "montage") return;
  e.preventDefault();
  const place = inFilm(e), under = S.boxes.all.filter(box => box.seen && !isLoose(box.kind) && isWithin(box, place)).toReversed(), box = pickAt(place), at = { t: S.t, ...place };
  if (box && !isPicked(itemOfBox(box)) && !coversAll(box)) choose(itemOfBox(box), { isKept: aroundOf(box).some(one => one.id === S.inside) });
  const item = S.pick?.kind === "element" && (box && !coversAll(box) || !box) && box ? S.pick : null;
  openMenu([...(item ? layerEntries(item, shareOfFrame(place)) : []), null, S.clip && ["Paste", pasteAny, "Ctrl V"], ...(item ? [] : [["Add a text", () => addText(), "T"], ["Add a rectangle", () => addRect(), "R"], ["Select everything", chooseAll, "Ctrl A"], null, ["Note to the agent", () => beginNote(placeAt({ t: S.t, point: shareOfFrame(place) }), { x: e.clientX, y: e.clientY }), "C"]]),
    ...(under.length > 1 ? [null, { title: "Select below the pointer" }, ...under.slice(0, 8).map(one => [one.text ? `${one.id} “${cutText(one.text, 24)}”` : one.id, () => { S.inside = parentOf(one)?.id ?? null; choose(itemOfBox(one), { isKept: true }); }])] : []),
    null, ["Whole picture", zoomFit, "Shift 1"]], e.clientX, e.clientY);
}
/** Selects everything of the scene that can be moved. */
function chooseAll() {
  const all = S.boxes.all.filter(box => box.seen && !coversAll(box) && !isLocked(itemOfBox(box)) && (S.inside ? parentOf(box)?.id === S.inside : box.parent == null)).map(itemOfBox);
  S.keys = new Set();
  S.pick = all.at(-1) ?? null;
  S.more = all.slice(0, -1);
  render();
}

// ---------- The pointer on the picture and around it

$("view").onpointerdown = e => {
  S.over = "view";
  if (e.target.closest("button, textarea, .blank")) return;
  if (e.button === 1 || S.space && !e.button) return dragView(e);
  if (S.tool !== "select" && !S.playing) return useTool(e);
  pressPicture(e);
};
$("view").onpointermove = e => {
  S.over = "view";
  if (S.isDragging || S.playing || !S.film) return;
  if (S.pen) { S.pen.at = inFilm(e); return paint(); }
  if (S.tool === "note") { const next = noteBoxAt(inFilm(e)); if (next !== S.hover) { S.hover = next; paint(); } return; }
  if (S.aim) { const next = aimedAt(inFilm(e)) ?? null; if (next !== S.hover) { S.hover = next; paint(); } return; }
  if (S.tool !== "select") return;
  const next = (e.ctrlKey || e.metaKey ? hitAt(inFilm(e)) : pickAt(inFilm(e))) ?? null, isAlt = e.altKey;
  if (next !== S.hover || isAlt !== S.isAlt) { S.hover = next; S.isAlt = isAlt; paint(); }
};
$("view").onpointerleave = () => { S.over = null; if (S.hover) { S.hover = null; paint(); } };
$("view").oncontextmenu = pictureMenu;
$("view").addEventListener("wheel", e => {
  if (!S.film || !total()) return;
  e.preventDefault();
  const unit = e.deltaMode === 1 ? 16 : 1, now = camera();
  if (e.ctrlKey || e.metaKey) return zoomView(now.k * Math.exp(-clamp(e.deltaY * unit, -80, 80) * 0.006), e.clientX, e.clientY);
  const [dx, dy] = e.shiftKey && !e.deltaX ? [e.deltaY, 0] : [e.deltaX, e.deltaY];
  setCamera({ k: now.k, x: now.x - dx * unit, y: now.y - dy * unit });
}, { passive: false });
for (const [name, isAlt] of [["keydown", true], ["keyup", false]]) addEventListener(name, e => { if (e.key === "Alt" && S.isAlt !== isAlt) { S.isAlt = isAlt; if (S.over === "view" && isAlt) e.preventDefault(); paint(); } });
addEventListener("blur", () => { S.space = null; S.isAlt = false; document.documentElement.classList.remove("spaced"); });
