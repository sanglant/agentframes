"use strict";

// ---------- The picture as a place to work: selecting, moving, resizing, turning, and writing. While a pointer is down an
// outline and a cut-out of the last picture move here in the page; the server draws the real picture afterwards.

let isAsking = false;
const wantedBoxes = () => ({ key: [S.film.revision, S.out, Math.round(S.t * fps())].join("|"), url: `/api/boxes?output=${encodeURIComponent(S.out)}&t=${S.t.toFixed(4)}` });
async function wantBoxes() {
  if (isAsking || !S.film || !total() || S.broken || S.busy || S.playing || S.mode !== "montage") return;
  const { key, url } = wantedBoxes();
  if (S.boxes.key === key) return;
  isAsking = true;
  try {
    const told = await api(url);
    S.boxes = { key, scene: told.scene, camera: told.camera, all: told.elements.map(box => markEnded(box, told.scene)) };
  } catch {
    S.boxes = { key, scene: null, all: [] };
  }
  isAsking = false;
  render();
  wantBoxes();
}

/** A video shows nothing once its file is over. */
function markEnded(box, scene) {
  if (box.kind !== "video" || !box.seen) return box;
  const item = box.source === "film" ? ofFilm(box.id) : ofScene(scene, box.id, box.source);
  return S.t < timesOfItem(item).stop - 1e-6 ? box : { ...box, seen: false };
}
const itemOfBox = box => box.source === "film" ? ofFilm(box.id) : ofScene(S.boxes.scene, box.id, box.source);
const boxOf = item => item?.kind === "element" ? S.boxes.all.find(box => box.id === item.id && (box.source === "film") === (item.source === "film")) : null;
/** What lies on a surface in a video is not where it stands itself, and nor is what it holds, so it has no box to work on. */
const isLaid = box => !!box && [box, ...aroundOf(box)].some(one => isObject(read(itemOfBox(one), "pin")));
const boxForPick = () => { const box = S.pick && (S.pick.source === "film" || S.pick.scene === S.boxes.scene) ? boxOf(S.pick) : null; return isLaid(box) ? null : box; };
const parentOf = box => box.parent == null ? null : S.boxes.all[box.parent];
const aroundOf = box => { const chain = []; for (let next = parentOf(box); next; next = parentOf(next)) chain.push(next); return chain; };

const scaleOfFrame = () => $("frame").clientWidth / (output()?.w || 1920);
const point = (matrix, x, y) => ({ x: matrix.a * x + matrix.c * y + matrix.e, y: matrix.b * x + matrix.d * y + matrix.f });
const turnOnly = (matrix, x, y) => ({ x: matrix.a * x + matrix.c * y, y: matrix.b * x + matrix.d * y });
const cornersOf = ({ matrix, x, y, w, h }) => [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(([x, y]) => point(matrix, x, y));
const shapeOf = box => ({ matrix: new DOMMatrix(box.matrix), x: box.x, y: box.y, w: box.state?.w ?? box.w, h: box.state?.h ?? box.h });
const boundsOf = points => ({ l: Math.min(...points.map(p => p.x)), r: Math.max(...points.map(p => p.x)), t: Math.min(...points.map(p => p.y)), b: Math.max(...points.map(p => p.y)) });
const coversAll = box => { const { l, r, t, b } = boundsOf(cornersOf(shapeOf(box))), out = output(); return l <= 1 && t <= 1 && r >= out.w - 1 && b >= out.h - 1; };

/** Where the pointer is, in pixels of the film. */
const inFilm = e => { const box = $("frame").getBoundingClientRect(), k = scaleOfFrame(); return { x: (e.clientX - box.left) / k, y: (e.clientY - box.top) / k }; };

function isWithin(box, { x, y }) {
  const p = point(new DOMMatrix(box.matrix).inverse(), x, y), more = box.w < 8 || box.h < 8 ? 4 / scaleOfFrame() : 0;
  return p.x >= box.x - more && p.x <= box.x + box.w + more && p.y >= box.y - more && p.y <= box.y + box.h + more;
}
/** The uppermost thing at a place; a group is only met through what it shows. */
const hitAt = place => S.boxes.all.findLast(box => box.seen && !isLocked(itemOfBox(box)) && !["group", "repeat", "captions"].includes(box.kind) && isWithin(box, place) && meetsShape(box, point(new DOMMatrix(box.matrix).inverse(), place.x, place.y)));
/** What a click there selects: the outermost element, or a part of the group that is open. */
function pickAt(place) {
  const box = hitAt(place);
  if (!box) return null;
  const chain = [box, ...aroundOf(box)].reverse(), open = chain.findIndex(one => one.id === S.inside);
  return chain[Math.min(open + 1, chain.length - 1)];
}

function pressPicture(e) {
  if (e.button || S.playing) return S.playing && stop();
  e.preventDefault();
  if (S.writing) return;
  document.activeElement?.blur?.();
  const place = inFilm(e), isDeep = e.ctrlKey || e.metaKey, box = isDeep ? hitAt(place) : pickAt(place), item = box && itemOfBox(box), chosen = boxForPick();
  // What fills the whole picture is never moved by a drag, or every slip would shift the background.
  const inChosen = chosen?.seen && !coversAll(chosen) && !isLocked(S.pick) && (box === chosen || !isDeep && isOn(lookOf(chosen), place)) ? chosen : null;
  const held = inChosen ?? (box && !coversAll(box) ? box : null), all = S.more.length ? pickedBoxes() : [], isMany = all.length > 1 && all.some(one => isOn(lookOf(one), place));
  follow(e, {
    click: () => {
      const isAgain = S.lastPress && e.timeStamp - S.lastPress.at < 500 && Math.hypot(e.clientX - S.lastPress.x, e.clientY - S.lastPress.y) < 6;
      const way = isAgain && S.lastPress.way;
      S.lastPress = isAgain ? null : { at: e.timeStamp, x: e.clientX, y: e.clientY };
      if (way) return way();
      if (e.altKey && cornerHere(place)) return;
      if (isAgain) return enter(place);
      if (e.shiftKey && item && !coversAll(box)) return toggleMore(item);
      if (!item) { S.pick = S.inside = null; S.more = []; return; }
      if (isDeep) S.inside = parentOf(box)?.id ?? null;
      choose(item, { isKept: aroundOf(box).some(one => one.id === S.inside) });
    },
    ...(isMany ? dragMany(all) : held && !(e.shiftKey && S.pick && !inChosen) ? dragBox(held) : dragFrame(e)),
  });
}

/** A double click goes one group deeper, and opens a text for writing. */
function enter(place) {
  const box = hitAt(place);
  if (!box) return;
  if (box.kind === "text") { S.inside = parentOf(box)?.id ?? null; choose(itemOfBox(box), { isKept: true }); return writeOnPicture(itemOfBox(box)); }
  const chain = [box, ...aroundOf(box)].reverse(), i = chain.findIndex(one => isSame(itemOfBox(one), S.pick));
  const next = chain[Math.min(i + 1, chain.length - 1)];
  S.inside = parentOf(next)?.id ?? null;
  choose(itemOfBox(next), { isKept: true });
}

// ---------- Guides: the middle and the edges of the picture and of everything that shows

function linesFor(box) {
  const out = output(), xs = [0, out.w / 2, out.w], ys = [0, out.h / 2, out.h];
  for (const { l, r, t, b } of neighbours([box])) { xs.push(l, (l + r) / 2, r); ys.push(t, (t + b) / 2, b); }
  return { xs, ys };
}
function nearest(values, lines) {
  const reach = 6 / scaleOfFrame(), found = values.flatMap(value => lines.map(line => ({ by: line - value, line }))).filter(({ by }) => Math.abs(by) <= reach).sort((a, b) => Math.abs(a.by) - Math.abs(b.by))[0];
  return found ?? { by: 0, line: null };
}

// ---------- Moving, resizing, turning

/** What an element lies in: a group, or the scene, which its camera may have brought closer. */
const outerOf = box => { const parent = parentOf(box); return parent ? new DOMMatrix(parent.matrix) : box.source === "film" || box.kind === "captions" ? new DOMMatrix() : cameraNow(); };
/** The turn and scale of an element by itself, without what is around it. */
const ownTurn = box => outerOf(box).inverse().multiply(new DOMMatrix(box.matrix));

/** What the motion of an element does to it at this moment, without the turn it has anyway. */
const stateNow = box => ({ ...box.state, rotation: box.state.rotation - (read(itemOfBox(box), "rotation") ?? 0) });
/** While Animate is on, a change on the picture belongs to the moment. */
const tryKeys = (item, values) => { S.trial = { at: S.t, values, anchor: anchorFor(item) }; };

/** Shows the change, and keeps it on the page until the server has drawn it. */
function showChange(box, to, tip, guides = [], make) {
  if (make) showLiveAt([box], to, make);
  S.ghost = { key: barKey(itemOfBox(box)), box, to, isText: box.kind === "text" };
  S.guides = guides;
  S.move = { tip };
  paint();
}
function dropChange(box, values, label, base) {
  S.move = null;
  const isKeyed = !!S.trial;
  S.guides = [];
  if (!values) { S.ghost = S.trial = null; endLive(false); return render(); }
  S.ghost.isDone = true;
  choose(itemOfBox(box), { isKept: true });
  if (isKeyed) return keyValues(itemOfBox(box), values, label, base).then(seq => { S.trial = null; if (!seq) S.ghost = null; render(); });
  return tryTo(() => sizeOps(itemOfBox(box), values), label, null, base);
}
const cancelChange = () => { endLive(false); S.ghost = S.move = S.trial = null; S.guides = []; };
function tellFixed(box) {
  const parent = parentOf(box), item = itemOfBox(parent);
  toast(`${parent.id} places ${box.id} in a ${parent.kind === "repeat" ? "list" : read(item, "row") ? "row" : "column"}, so it cannot be moved by itself.`, [`Select ${parent.id}`, () => choose(item, { isKept: true })], "fixed");
}

function dragBox(box) {
  const start = shapeOf(box), item = itemOfBox(box), base = S.film.revision, turn = outerOf(box).inverse(), others = neighbours([box]), bounds = boundsOf(cornersOf(lookOf(box))), isKeyed = isAnimating(item), at0 = isKeyed ? { x: box.state.x, y: box.state.y } : { x: read(item, "x") ?? 0, y: read(item, "y") ?? 0 };
  const told = alsoIn(item, isKeyed ? ["motion"] : ["x", "y"]);
  let values = null;
  return {
    cancel: cancelChange,
    move: ({ dx, dy, e }) => {
      if (!box.free && !isKeyed) return;
      const k = scaleOfFrame();
      let x = dx / k, y = dy / k;
      if (e.shiftKey) Math.abs(x) > Math.abs(y) ? y = 0 : x = 0;
      let guides = [];
      if (S.isSnapping && !e.altKey) {
        const found = smart({ l: bounds.l + x, r: bounds.r + x, t: bounds.t + y, b: bounds.b + y }, others, { isX: !(e.shiftKey && x === 0), isY: !(e.shiftKey && y === 0) });
        x += found.x;
        y += found.y;
        guides = found.marks;
      }
      const own = turnOnly(turn, x, y), next = { x: Math.round(at0.x + own.x), y: Math.round(at0.y + own.y) }, back = turnOnly(outerOf(box), next.x - at0.x, next.y - at0.y);
      values = isKeyed ? next : { ...(next.x !== at0.x && { x: next.x }), ...(next.y !== at0.y && { y: next.y }) };
      if (isKeyed) tryKeys(item, next);
      showChange(box, { ...start, matrix: new DOMMatrix().translate(back.x, back.y).multiply(start.matrix) }, isKeyed ? `${signed(next.x)}, ${signed(next.y)} px at ${short(S.t)}${told}` : `x ${next.x}, y ${next.y}${told}`, guides, () => isKeyed ? trialOps(item) : writes(item, values));
    },
    end: () => box.free || isKeyed ? dropChange(box, values && Object.keys(values).length ? values : null, "Move", base) : tellFixed(box),
  };
}

const signed = n => n < 0 ? `−${-n}` : `+${n}`;

/** While Animate is on, the handles change the scale at this moment, around the middle. */
function dragScale(e, box, hx, hy) {
  const item = itemOfBox(box), base = S.film.revision, state = stateNow(box), back = shapeOf(box).matrix.inverse(), origin = read(item, "origin") ?? [box.w / 2, box.h / 2], middle = { x: box.x + origin[0], y: box.y + origin[1] };
  const c = { x: box.x + hx * box.w - middle.x, y: box.y + hy * box.h - middle.y }, grip = inFilm(e), corner = point(shapeOf(box).matrix, box.x + hx * box.w, box.y + hy * box.h), off = { x: corner.x - grip.x, y: corner.y - grip.y };
  let values = null;
  follow(e, {
    cancel: cancelChange, click: () => {},
    move: ({ e }) => {
      const place = inFilm(e), p = point(back, place.x + off.x, place.y + off.y), d = { x: p.x - middle.x, y: p.y - middle.y }, isSide = hx === 0.5 || hy === 0.5, full = f => S.isSnapping && !e.altKey && Math.abs(f - 1) < 0.02 ? 1 : f;
      const along = (d, c) => Math.max(0.02, Math.abs(c) < 1e-6 ? 1 : d / c);
      if (isSide || e.shiftKey) values = { ...(hx !== 0.5 && { scaleX: tidy("scaleX", full(state.scaleX * along(d.x, c.x))) }), ...(hy !== 0.5 && { scaleY: tidy("scaleY", full(state.scaleY * along(d.y, c.y))) }) };
      else values = { scale: tidy("scale", full(state.scale * along(d.x * c.x + d.y * c.y, c.x * c.x + c.y * c.y))) };
      tryKeys(item, values);
      const next = { ...state, ...values };
      showChange(box, { ...shapeOf(box), matrix: matrixIn(box, next) }, `${isSide || e.shiftKey ? `${Math.round(next.scaleX * next.scale * 100)} × ${Math.round(next.scaleY * next.scale * 100)}%` : `${Math.round(next.scale * 100)}%`} at ${short(S.t)}`, [], () => trialOps(item));
    },
    end: () => dropChange(box, values, "Scale", base),
  });
}

const HANDLES = [["nw", 0, 0], ["n", 0.5, 0], ["ne", 1, 0], ["e", 1, 0.5], ["se", 1, 1], ["s", 0.5, 1], ["sw", 0, 1], ["w", 0, 0.5]];
function dragHandle(e, box, [name, hx, hy]) {
  e.stopPropagation();
  e.preventDefault();
  if (isAnimating(itemOfBox(box))) return dragScale(e, box, hx, hy);
  box = { ...box, w: box.state.w ?? box.w, h: box.state.h ?? box.h };
  if (!box.free && ![typeof read(itemOfBox(box), "w"), typeof read(itemOfBox(box), "h")].includes("number")) return follow(e, { end: () => tellFixed(box), click: () => tellFixed(box) });
  const start = shapeOf(box), item = itemOfBox(box), base = S.film.revision, matrix = start.matrix, back = matrix.inverse(), own = ownTurn(box), outer = outerOf(box), lines = linesFor(box);
  const origin = read(item, "origin"), isTurned = Math.abs(matrix.b) > 1e-4 || Math.abs(matrix.c) > 1e-4, isKept = isPicture(box.kind), at0 = { x: read(item, "x") ?? 0, y: read(item, "y") ?? 0 };
  const radius = read(item, "radius"), isRound = radius != null && radius >= Math.min(box.w, box.h) / 2 - 1, isText = box.kind === "text", hasHeight = !isText || typeof read(item, "h") === "number";
  // Motion can hold the element away from its place.
  const o0 = origin ?? [box.w / 2, box.h / 2], middle = point(own, box.x + o0[0], box.y + o0[1]), shift = { x: middle.x - box.x - o0[0], y: middle.y - box.y - o0[1] };
  const corner = point(matrix, box.x + hx * box.w, box.y + hy * box.h), grip = inFilm(e), off = { x: corner.x - grip.x, y: corner.y - grip.y };
  const told = alsoIn(item, ["w", "h"]), style = isText && S.film.template.tokens?.text?.[read(item, "style")], letter = isText ? pick(style?.size) ?? 40 : 16, least = isText ? [Math.round(letter * 1.5), Math.round(letter * (pick(style?.line_height) ?? 1.2))] : [Math.min(16, box.w), Math.min(16, box.h)];
  let values = null;
  follow(e, {
    cancel: cancelChange,
    click: () => {},
    move: ({ e }) => {
      let place = inFilm(e);
      place = { x: place.x + off.x, y: place.y + off.y };
      const guides = [];
      if (S.isSnapping && !e.altKey && !isTurned) {
        const nx = hx !== 0.5 ? nearest([place.x], lines.xs) : { by: 0, line: null }, ny = hy !== 0.5 ? nearest([place.y], lines.ys) : { by: 0, line: null };
        place = { x: place.x + nx.by, y: place.y + ny.by };
        if (nx.line != null) guides.push({ x: nx.line });
        if (ny.line != null) guides.push({ y: ny.line });
      }
      const p = point(back, place.x, place.y);
      let w = hx === 1 ? p.x - box.x : hx === 0 ? box.x + box.w - p.x : box.w, high = hy === 1 ? p.y - box.y : hy === 0 ? box.y + box.h - p.y : box.h;
      if (isKept !== e.shiftKey && box.w > 0 && box.h > 0) {
        const f = hx === 0.5 ? high / box.h : hy === 0.5 ? w / box.w : Math.max(w / box.w, high / box.h);
        w = box.w * f;
        high = box.h * f;
        if (guides.length > 1) guides.pop();
      }
      // Never smaller than can be read or taken again.
      w = Math.max(least[0], Math.round(w));
      high = Math.max(least[1], Math.round(high));
      if (!hasHeight && hy === 0.5 || !hasHeight && hx !== 0.5) high = box.h;
      // The opposite corner stays where it is, also on a turned element, which turns around its origin.
      const fixed = [1 - hx, 1 - hy], o1 = origin ?? [w / 2, high / 2];
      const before = turnOnly(own, fixed[0] * box.w - o0[0], fixed[1] * box.h - o0[1]), after = turnOnly(own, fixed[0] * w - o1[0], fixed[1] * high - o1[1]);
      const step = { x: Math.round(o0[0] + before.x - o1[0] - after.x), y: Math.round(o0[1] + before.y - o1[1] - after.y) };
      const around = o => new DOMMatrix().translate(box.x + o[0], box.y + o[1]).multiply(new DOMMatrix([own.a, own.b, own.c, own.d, 0, 0])).translate(-box.x - o[0], -box.y - o[1]);
      const next = outer.multiply(new DOMMatrix().translate(step.x + shift.x, step.y + shift.y)).multiply(around(o1));
      values = { ...(step.x && box.free && { x: at0.x + step.x }), ...(step.y && box.free && { y: at0.y + step.y }), ...(w !== Math.round(box.w) && { w }), ...(hasHeight || hy !== 0.5 && hx === 0.5 ? high !== Math.round(box.h) && { h: high } : {}), ...(isRound && isKept && (w !== Math.round(box.w)) && { radius: Math.ceil(Math.min(w, high) / 2) }) };
      showChange(box, { matrix: next, x: box.x, y: box.y, w, h: high }, `${w} × ${high}${told}`, guides, () => sizeOps(item, values));
    },
    end: () => dropChange(box, values && Object.keys(values).length ? values : null, "Resize", base),
  });
}

function dragTurn(e, box) {
  e.stopPropagation();
  e.preventDefault();
  const start = shapeOf(box), item = itemOfBox(box), base = S.film.revision, origin = read(item, "origin") ?? [box.w / 2, box.h / 2], middle = point(start.matrix, box.x + origin[0], box.y + origin[1]);
  const angle = e => { const p = inFilm(e); return Math.atan2(p.y - middle.y, p.x - middle.x) * 180 / Math.PI; }, isKeyed = isAnimating(item), own = read(item, "rotation") ?? 0, was = isKeyed ? box.state.rotation : own;
  let value = was, last = angle(e), turned = 0;
  follow(e, {
    cancel: cancelChange,
    click: () => {},
    move: ({ e }) => {
      // Counted on over half a turn, so that a move can go round more than once.
      const now = angle(e);
      turned += ((now - last + 180) % 360 + 360) % 360 - 180;
      last = now;
      let next = was + turned;
      if (!isKeyed) next = ((next + 180) % 360 + 360) % 360 - 180;
      const right = Math.round(next / 90) * 90;
      if (e.shiftKey) next = Math.round(next / 15) * 15; else if (S.isSnapping && !e.altKey && Math.abs(next - right) < 3) next = right;
      value = Math.round(next * 10) / 10;
      const by = new DOMMatrix().translate(middle.x, middle.y).rotate(value - was).translate(-middle.x, -middle.y);
      if (isKeyed) tryKeys(item, { rotation: value - own });
      showChange(box, { ...start, matrix: by.multiply(start.matrix) }, isKeyed ? `${value}° at ${short(S.t)}` : `${value}°`, [], () => isKeyed ? trialOps(item) : writes(item, { rotation: value }));
    },
    end: () => isKeyed ? dropChange(box, value !== was ? { rotation: value - own } : null, "Turn", base) : dropChange(box, value !== was ? { rotation: value === 0 && !homeOf(item).over ? undefined : value } : null, "Turn", base),
  });
}

/** Arrow keys move by a pixel. Presses in a row become one step. */
let nudging = null;
function nudge(x, y) {
  const box = boxForPick();
  if (!box) return false;
  const item = itemOfBox(box), isKeyed = isAnimating(item);
  if (!box.free && !isKeyed) { tellFixed(box); return true; }
  if (!nudging && S.busy) return true;
  nudging ??= { box, x: 0, y: 0, base: S.film.revision, at0: isKeyed ? { x: Math.round(box.state.x), y: Math.round(box.state.y) } : { x: read(item, "x") ?? 0, y: read(item, "y") ?? 0 } };
  nudging.x += x;
  nudging.y += y;
  const { at0 } = nudging, start = shapeOf(nudging.box), by = turnOnly(outerOf(nudging.box), nudging.x, nudging.y), next = { x: at0.x + nudging.x, y: at0.y + nudging.y };
  if (isKeyed) tryKeys(item, next);
  showChange(nudging.box, { ...start, matrix: new DOMMatrix().translate(by.x, by.y).multiply(start.matrix) }, `x ${next.x}, y ${next.y}`, [], () => isKeyed ? trialOps(item) : writes(item, next));
  clearTimeout(nudging.timer);
  nudging.timer = setTimeout(endNudge, 450);
  return true;
}
function endNudge() {
  if (!nudging) return;
  const { box, x, y, at0, base, timer } = nudging;
  clearTimeout(timer);
  nudging = null;
  dropChange(box, S.trial ? S.trial.values : x || y ? { ...(x && { x: at0.x + x }), ...(y && { y: at0.y + y }) } : null, "Move", base);
}

// ---------- Writing on the picture

/** Where the words of a text element are kept: a field of the scene, a row of a list, or the element itself. */
function wordsOf(item) {
  const steps = item.id.split("/"), field = read(item, "field"), content = read(item, "content");
  const only = list(content).length === 1 ? pick(content[0]) : null, name = field ?? only?.field;
  if (steps.length > 1 && /^\d+$/.test(steps.at(-2)) && name) {
    const repeat = S.boxes.all.find(other => other.id === steps.slice(0, -2).join("/")), items = repeat && read(itemOfBox(repeat), "items");
    if (!items?.field) return null;
    const spot = resolve(`script/scenes/${S.boxes.scene}/fields/${items.field}`), rows = list(spot.value), i = Number(steps.at(-2)) - 1;
    return rows[i] && { path: spot.path, text: plain(rows[i][name]), make: text => rows.map((row, at) => at === i ? { ...row, [name]: isChoice(row[name]) ? { ...row[name], [chosenKey(row[name], output())]: text } : text } : row) };
  }
  if (name && name !== "caption") {
    const scene = item.source === "film" ? S.boxes.scene : item.scene, spot = resolve(`script/scenes/${scene}/fields/${name}`);
    return { path: spot.path, text: plain(spot.value), make: text => text };
  }
  if (only && "text" in only) {
    const home = homeOf(item), spot = resolve(`${home.over && at(`${home.over}/content`) !== undefined ? home.over : home.base}/content`);
    return { path: spot.path, text: plain(only.text), make: text => [{ ...only, text }], isTemplate: spot.path.startsWith("template/") };
  }
  return null;
}
function writeOnPicture(item) {
  const words = wordsOf(item);
  if (!words) return toast(read(item, "field") === "caption" ? "This shows what is spoken. Change the narration of the scene instead." : "This text has several parts. Change it in the properties.");
  S.writing = { item, text: words.text };
  writeLive();
  render();
}
/** The place to write appears once the server has told where the text is. */
function openWriting() {
  const area = S.writing && !S.writing.isOpen && $("writing");
  if (!area) return;
  S.writing.isOpen = true;
  area.focus();
  area.select();
}
/** Keeps what was written; an undo takes it back. Esc on an empty text leaves it as it was. */
function endWriting(isEsc) {
  const { item, text } = S.writing ?? {}, area = $("writing");
  if (!item) return;
  const next = area?.value ?? text;
  S.writing = null;
  S.boxes.key = null;
  if (next === text || isEsc && !next.trim()) { endLive(false); render(); wantBoxes(); return; }
  render();
  act(() => { const words = wordsOf(item); return words && [{ op: "set", path: words.path, value: words.make(next) }]; }, "Change the text");
}

// ---------- The view

const pathOf = (points, k) => `M${points.map(({ x, y }) => `${(x * k).toFixed(1)} ${(y * k).toFixed(1)}`).join("L")}Z`;
/** A CSS matrix that puts an element's box, given in screen pixels from its own corner, where it belongs. */
const cssOf = (shape, k) => new DOMMatrix([shape.matrix.a, shape.matrix.b, shape.matrix.c, shape.matrix.d, 0, 0]).preMultiplySelf(new DOMMatrix().translate(k * point(shape.matrix, shape.x, shape.y).x, k * point(shape.matrix, shape.x, shape.y).y));
const cursorFor = (hx, hy, matrix) => {
  const p = turnOnly(matrix, hx - 0.5, hy - 0.5), angle = ((Math.atan2(p.y, p.x) * 180 / Math.PI) % 180 + 180) % 180;
  return ["ew-resize", "nwse-resize", "ns-resize", "nesw-resize"][Math.round(angle / 45) % 4];
};

/** What the last picture shows of an element, put to another place. */
function viewCutout(key, name, box, to, k, opacity) {
  const from = shapeOf(box), frame = $("frame"), inner = cssOf(from, k).inverse(), fit = box.kind === "text" ? new DOMMatrix() : new DOMMatrix().scale(to.w / (from.w || 1), to.h / (from.h || 1));
  const radius = (read(itemOfBox(box), "radius") ?? read(itemOfBox(box), "clip") ?? 0) * k;
  return h("div", { key, class: name, style: `width:${to.w * k}px;height:${to.h * k}px;border-radius:${typeof radius === "number" ? radius : 0}px;transform:${cssOf(to, k)}${opacity == null ? "" : `;opacity:${opacity}`}` },
    h("img", { src: stillUrl, alt: "", draggable: "false", style: `width:${frame.clientWidth}px;height:${frame.clientHeight}px;transform:${fit.multiply(inner)}` }));
}

function viewMarks() {
  if (!S.film || !total() || S.playing || S.mode !== "montage") return [];
  const k = scaleOfFrame(), box = boxForPick(), key = box && barKey(S.pick), ghost = S.ghost, isBending = box && (S.trialBend || S.trialEase || S.trial && !ghost), shape = isBending ? { ...shapeOf(box), matrix: matrixIn(box, stateAt(trialModel(S.pick), S.t)) } : ghost && (!box || ghost.key === key) ? lookNow(ghost.box, ghost.to) : box && lookOf(box), points = shape && cornersOf(shape);
  const hover = !S.isDragging && !ghost && S.hover && S.hover !== box && S.boxes.all.includes(S.hover) ? S.hover : null, open = S.inside && !ghost && S.boxes.all.find(one => one.id === S.inside), kids = [];
  if (S.drawing || S.pen) return [viewDrawing(k), h("svg", { key: "lines", class: "lines", "aria-hidden": "true" }, viewGuides(k).lines)].flat();
  const guides = viewGuides(k), moves = viewMoves(k, box);
  kids.push(...moves.kids, ...viewPins(k), ...viewEffectPoints(k, box), ...viewCameraMarks(k));
  if (isMasking(box)) return [kids, viewMaskHandles(k, box)].flat(Infinity).filter(Boolean);
  kids.push(h("svg", { key: "lines", class: "lines", "aria-hidden": "true" }, moves.lines,
    hover && h("path", { key: "hover", class: "hover", d: pathOf(cornersOf(lookOf(hover)), k) }),
    open && h("path", { key: "open", class: "open", d: pathOf(cornersOf(lookOf(open)), k) }),
    points && !(box && !ghost && lineEnds(S.pick)) && h("path", { key: "on", class: box && !box.seen ? "on unseen" : "on", d: pathOf(points, k) }), guides.lines), guides.kids);
  if (S.more.length || S.ghosts || S.band) {
    const shapes = S.ghosts ? S.ghosts.items.map(one => lookNow(one.box, one.to)) : allPicked().map(item => item.source === "film" || item.scene === S.boxes.scene ? boxOf(item) : null).filter(one => one && one !== box).map(lookOf), band = S.band;
    kids.push(h("svg", { key: "more", class: "lines", "aria-hidden": "true" }, shapes.map((shape, i) => h("path", { key: i, class: "on", d: pathOf(cornersOf(shape), k) })), band && h("path", { key: "band", class: "band", d: `M${band.l * k} ${band.t * k}H${band.r * k}V${band.b * k}H${band.l * k}Z` })));
    if (S.move?.isMany && S.ghosts) { const all = boundsOf(shapes.flatMap(cornersOf)); kids.push(h("span", { key: "size", class: "size num", style: `left:${(all.l + all.r) / 2 * k}px;top:${all.b * k + 12}px` }, S.move.tip)); return kids; }
  }
  if (S.spot?.box) kids.push(S.spot.label && h("span", { key: "droptip", class: "size", style: `left:${(S.spot.box.x + S.spot.box.w / 2) * k}px;top:${(S.spot.box.y + S.spot.box.h) * k + 8}px` }, S.spot.label), h("div", { key: "drop", class: "dropbox", style: `left:${S.spot.box.x * k}px;top:${S.spot.box.y * k}px;width:${S.spot.box.w * k}px;height:${S.spot.box.h * k}px` }));
  if (points && box && !S.writing) {
    const middle = { x: (points[0].x + points[2].x) / 2, y: (points[0].y + points[2].y) / 2 }, bounds = boundsOf(points);
    if (!S.move) kids.push(h("span", { key: "tag", class: "tag", translate: "no", style: `left:${bounds.l * k}px;top:${bounds.t * k + camera().y < 26 ? bounds.t * k + 6 : bounds.t * k - 24}px` }, box.id, !box.free && !isAnimating(S.pick) && h("em", null, " placed by its group")));
    if (S.move) kids.push(h("span", { key: "size", class: "size num", style: `left:${middle.x * k}px;top:${bounds.b * k + 12}px` }, S.move.tip));
    if (S.move?.isPath) return kids;
    if (S.more.length) return kids;
    // A straight line is taken by its two ends.
    const ends = !S.move && !isAnimating(S.pick) && lineEnds(S.pick);
    if (ends) return [...kids, ...ends.map((p, n) => { const q = point(shape.matrix, box.x + p.x, box.y + p.y); return h("b", { key: `end-${n}`, class: "handle round", title: S.isDragging ? null : "Drag this end. Shift keeps to 45°.", style: `left:${q.x * k}px;top:${q.y * k}px;cursor:move`, onpointerdown: e => e.button || dragLineEnd(e, box, S.pick, n) }); })];
    // On something small the handles stand outside, so that it can still be taken in the middle. A text as high as its lines
    // has only one for the height, further out.
    const item = S.pick, isAuto = box.kind === "text" && !isAnimating(item) && typeof read(item, "h") !== "number", along = turnOnly(shape.matrix, 1, 0), down = turnOnly(shape.matrix, 0, 1), size = [shape.w * Math.hypot(along.x, along.y) * k, shape.h * Math.hypot(down.x, down.y) * k], unit = p => { const long = Math.hypot(p.x, p.y) || 1; return { x: p.x / long, y: p.y / long }; }, out = size.map(n => n < 64 ? 9 : 0);
    if (!S.move) for (const handle of HANDLES) {
      const [name, hx, hy] = handle, corner = point(shape.matrix, shape.x + hx * shape.w, shape.y + hy * shape.h), isHeight = hx === 0.5;
      if (isHeight && (size[0] < 44 || isAuto && name === "n") || hy === 0.5 && size[1] < 14) continue;
      const push = [(hx - 0.5) * 2 * out[0], (hy - 0.5) * 2 * (isAuto && isHeight ? 20 : out[1])], u = unit(along), v = unit(down), p = { x: corner.x + (u.x * push[0] + v.x * push[1]) / k, y: corner.y + (u.y * push[0] + v.y * push[1]) / k };
      kids.push(h("b", { key: name, class: `handle${out[1] || out[0] ? " tight" : ""}`, "data-handle": name, "data-auto": isAuto && isHeight, title: isAuto && isHeight && !S.isDragging ? "Gives the text a fixed height" : null, "aria-hidden": "true", style: `left:${p.x * k}px;top:${p.y * k}px;cursor:${cursorFor(hx, hy, shape.matrix)}`, onpointerdown: e => dragHandle(e, box, handle) }));
    }
    if (!S.move) {
      const top = point(shape.matrix, shape.x + shape.w / 2, shape.y), away = turnOnly(shape.matrix, 0, -1), long = Math.hypot(away.x, away.y) || 1, isTight = (top.y + away.y / long * 28 / k) * k + camera().y < 12;
      const base = isTight ? point(shape.matrix, shape.x + shape.w / 2, shape.y + shape.h) : top, sign = isTight ? -1 : 1;
      kids.push(h("b", { key: "turn", class: "turn", title: "Turn", "aria-hidden": "true", style: `left:${base.x * k + sign * away.x / long * 24}px;top:${base.y * k + sign * away.y / long * 24}px`, onpointerdown: e => dragTurn(e, box) }, icon("turn")));
    }
  }
  if (S.writing && box) {
    const letters = lettersOf(S.writing.item, k), style = S.film.template.tokens?.text?.[read(S.writing.item, "style")], size = Math.max(12, (pick(style?.size) ?? 40) * k), flat = boundsOf(points), own = shapeOf(box), side = { middle: "center", bottom: "end" }[read(S.writing.item, "valign")] ?? "start";
    kids.push(h("div", { key: "writing", class: `writing${letters ? " exact" : ""}`, style: letters ? `width:${own.w * k}px;height:${own.h * k}px;align-content:${side};transform:${cssOf(own, k)}` : `left:${flat.l * k}px;top:${flat.t * k}px;width:${Math.max(200, (flat.r - flat.l) * k)}px` },
      h("textarea", { id: "writing", raw: true, rows: "1", lang: output()?.language, "aria-label": `Text of ${S.writing.item.id}`, value: S.writing.now ?? S.writing.text, style: letters ?? `font-size:${size.toFixed(1)}px;line-height:${pick(style?.line_height) ?? 1.2};text-align:${read(S.writing.item, "align") ?? "left"}`,
        onpointerdown: e => e.stopPropagation(), onblur: () => endWriting(),
        oninput: e => { S.writing.now = e.target.value; writeLive(); },
        onkeydown: e => { e.stopPropagation(); if (e.key === "Escape" || e.key === "Enter" && !e.shiftKey) { e.preventDefault(); endWriting(e.key === "Escape"); } } }),
      wordsOf(S.writing.item)?.isTemplate && h("p", null, "In the template: changes every scene that uses it")));
  }
  return kids;
}

/** Says why the selected element cannot be seen, with the way there. */
function viewUnseen() {
  const item = S.pick;
  if (item?.kind !== "element" || S.playing || S.busy || S.ghost || S.boxes.key !== wantedBoxes().key) return null;
  const box = boxForPick();
  if (box?.seen) return null;
  const { begin, stop } = timesOfItem(item), isNow = S.t >= begin - 1e-6 && S.t < stop - 1e-6;
  if (isNow && isLaid(boxOf(item))) return null;
  if (read(item, "hidden") === true) return h("div", { key: "unseen", class: "badge act" }, `${item.id} is hidden.`, h("button", { onclick: () => act(() => writes(item, { hidden: undefined }), "Show") }, "Show it"));
  if (isNow || !(stop > begin)) return h("div", { key: "unseen", class: "badge" }, `${item.id} cannot be seen at this moment.`);
  return h("div", { key: "unseen", class: "badge act" }, `${item.id} shows from ${clock(begin)} to ${clock(stop)}.`, h("button", { onclick: () => seek(Math.min(begin + 0.5, (begin + stop) / 2), true) }, "Go there"));
}

function viewToolbar() {
  if (!S.film || !scenes().length) return [];
  const item = S.pick, isLayout = item?.kind === "element" && homeOf(item).over, layout = isLayout && pick(sceneOf(item.scene)?.layout), users = layout ? scenes().filter(scene => pick(scene.layout) === layout).length : 0;
  return [
    h("div", { key: "add", class: "tools" }, h("button", { class: "bare", onclick: addCaptions, title: "Add a line that shows what is spoken" }, icon("caption"), "Captions"), h("button", { class: "bare", onclick: () => { S.side = "media"; $("files").click(); render(); }, title: "Import pictures, videos and sounds (Ctrl+I)" }, icon("image"), "Media"), viewZonesButton(), h("i", { class: "split" }), h("button", { class: "bare animate", "aria-pressed": String(!!S.anim), title: S.anim ? "Stop writing keyframes (A)" : "Write a keyframe with every change on the picture (A)", onclick: toggleAnimate }, icon("key"), "Animate")),
    isLayout && h("div", { key: "scope", class: "tools right scope", role: "group", "aria-label": "Where changes go" }, h("span", { class: "soft" }, "Change in"),
      h("span", { class: "switch" }, h("button", { "aria-pressed": String(S.scope === "scene"), title: `Only scene ${item.scene} gets the change`, onclick: () => { S.scope = "scene"; render(); } }, "This scene"),
        h("button", { "aria-pressed": String(S.scope === "template"), title: `Changes the layout “${layout}”, used by ${plural(users, "scene")}`, onclick: () => { S.scope = "template"; render(); } }, `Whole template (${plural(users, "scene")})`))),
  ];
}
