"use strict";

// ---------- Tools: what the pointer does on the picture. A tool draws one thing, then the arrow is back.

const TOOLS = [
  ["select", "Select", "V", "M4 2.500l8.500 5.300-3.700.900L7 12.500z"], ["hand", "Move the view", "H", "M5 8V4a1 1 0 012 0v3-4.500a1 1 0 012 0V7 3.500a1 1 0 012 0V9c0 3-1.500 4.500-3.500 4.500S5 12.500 4 11L2.800 8.800a.9.9 0 011.500-1z"], null,
  ["text", "Text", "T", "M3 4.500V3h10v1.500M8 3v10M6 13h4"], ["rect", "Rectangle", "R", "M2.500 4h11v8h-11z"], ["ellipse", "Ellipse", "O", "M8 3.500c3.300 0 5.500 2 5.500 4.500S11.300 12.500 8 12.500 2.500 10.500 2.500 8 4.700 3.500 8 3.500z"],
  ["line", "Line", "L", "M3 13L13 3"], ["arrow", "Arrow", "Shift L", "M3 13L13 3M7.500 3H13v5.500"], ["pen", "Pen", "P", "M3 13l1-4 6.500-6.500 3 3L7 12zM9 4l3 3"], null,
  ["note", "Note to the agent", "C", "M2.500 3h11v8H7.500l-3 2.700V11h-2z"],
];
const toolName = id => TOOLS.find(tool => tool?.[0] === id)?.[1] ?? "";
function setTool(id) {
  if (S.pen) endPen(false);
  S.tool = id;
  $("view").dataset.tool = id;
  document.body.dataset.tool = id;
  if (id !== "select") { S.hover = null; S.inside = null; }
  // Enter then means what is selected, and not the button that was pressed.
  if (id === "note") $("lanes")?.focus({ preventScroll: true, focusVisible: false });
  render();
}
function viewToolbar_() {
  if (!S.film || !total() || S.playing) return [];
  return TOOLS.map((tool, i) => tool === null ? h("i", { key: i, class: "split" }) : h("button", { key: tool[0], class: "icon", "aria-pressed": String(S.tool === tool[0]), "aria-label": `${tool[1]} (${tool[2]})`, title: `${tool[1]} (${tool[2]})`, disabled: ["ellipse", "line", "arrow", "pen"].includes(tool[0]) && !HAS_SHAPES, onclick: () => setTool(S.tool === tool[0] ? "select" : tool[0]) },
    h("svg", { class: "i", viewBox: "0 0 16 16", "aria-hidden": "true" }, h("path", { d: tool[3] })))).concat(h("i", { key: "s", class: "split" }), h("button", { key: "more", class: "bare", title: "Shapes, callouts, titles and more to add", onclick: () => { S.side = "insert"; S.isBare = false; applyWidths(); remember(); render(); setTimeout(() => $("insert-text")?.focus()); } }, icon("plus"), "Insert"));
}

/** The same box in every format: as drawn in the shown one, in the others at the same place and share. */
function drawnBox(box) {
  const out = output();
  return boxFor((w, h, isShown) => {
    if (isShown) return Object.fromEntries(Object.entries(box).map(([key, value]) => [key, Math.round(value)]));
    const share = Math.min(w / out.w, h / out.h, 1), size = { w: box.w * share, h: (box.h ?? 0) * share }, middle = { x: (box.x + box.w / 2) / out.w * w, y: (box.y + (box.h ?? 0) / 2) / out.h * h };
    return { x: Math.round(middle.x - size.w / 2), y: Math.round(middle.y - size.h / 2), w: Math.round(size.w), ...(box.h != null && { h: Math.round(size.h) }) };
  });
}
/** Puts a thing into the scene for as long as the scene lasts, and takes it into the hand. */
function putThing(element, { isFilm, after } = {}) {
  const home = lineSceneAt(S.t);
  if (!home) return toast("Add a scene first.");
  const item = isFilm ? ofFilm(element.id) : ofScene(home.id, element.id);
  return tryTo(() => isFilm ? [{ op: "insert", path: "script/elements", value: element }] : [{ op: "insert", path: `script/scenes/${home.id}/elements`, value: { element } }], `Add ${element.kind === "text" ? "a text" : element.id}`, () => { choose(item); after?.(item); }).then(seq => seq && item);
}

const stickTo = (p, lines, e) => { if (!S.isSnapping || e.altKey) return { p, marks: [] }; const x = nearest([p.x], lines.xs), y = nearest([p.y], lines.ys); return { p: { x: p.x + x.by, y: p.y + y.by }, marks: [x.line != null && { x: x.line }, y.line != null && { y: y.line }].filter(Boolean) }; };
/** A press with a tool in the hand. */
function useTool(e) {
  const tool = S.tool;
  if (tool === "hand") return dragView(e);
  if (tool === "note") return pressForNote(e);
  if (tool === "aim") return S.aim ? pressAim(e) : setTool("select");
  e.preventDefault();
  if (S.writing) return;
  if (tool === "pen") return pressPen(e);
  const lines = linesFor({}), start = stickTo(inFilm(e), lines, e).p, isLine = tool === "line" || tool === "arrow";
  let to = null;
  follow(e, {
    cancel: () => { S.drawing = null; S.guides = []; },
    move: ({ e }) => {
      const found = stickTo(inFilm(e), lines, e);
      to = found.p;
      // Shift keeps a square and a circle, and turns a line in steps of 45°.
      if (e.shiftKey && isLine) { const long = Math.hypot(to.x - start.x, to.y - start.y), angle = Math.round(Math.atan2(to.y - start.y, to.x - start.x) / (Math.PI / 4)) * Math.PI / 4; to = { x: start.x + Math.cos(angle) * long, y: start.y + Math.sin(angle) * long }; }
      else if (e.shiftKey && tool !== "text") { const side = Math.max(Math.abs(to.x - start.x), Math.abs(to.y - start.y)); to = { x: start.x + Math.sign(to.x - start.x || 1) * side, y: start.y + Math.sign(to.y - start.y || 1) * side }; }
      S.guides = e.shiftKey ? [] : found.marks;
      S.drawing = { tool, a: start, b: to };
      paint();
    },
    click: () => finishTool(tool, start, null),
    end: () => { S.guides = []; finishTool(tool, start, to); },
  });
}
function finishTool(tool, a, b) {
  S.drawing = null;
  setTool("select");
  const box = b ? { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.max(4, Math.abs(b.x - a.x)), h: Math.max(4, Math.abs(b.y - a.y)) } : null;
  if (tool === "text") {
    const style = oneOf(stylesOf(), ["heading", "title", "body"]), size = pick(S.film.template.tokens?.text?.[style]?.size) ?? 48, { h: _, ...place } = drawnBox(box ? { ...box, h: size * 1.2 } : { x: a.x, y: a.y - size * 0.6, w: 1, h: size * 1.2 });
    const element = { id: freeElement("text"), kind: "text", ...place, content: [{ text: "Text" }], style };
    if (!box) element.w = "hug";
    return putThing(element).then(async item => { if (!item) return; await wantBoxes(); writeOnPicture(item); });
  }
  const make = DRAWS[tool];
  if (!make) return;
  const { w, h } = output(), usual = Math.round(Math.min(w, h) * 0.22);
  putThing(make(a, b, box ?? { x: a.x - usual / 2, y: a.y - usual / 2, w: usual, h: usual }));
}
/** The outline of what is being drawn. */
function viewDrawing(k) {
  if (S.pen) return viewPen(k);
  if (!S.drawing) return null;
  const { tool, a, b } = S.drawing, at = p => `${(p.x * k).toFixed(1)} ${(p.y * k).toFixed(1)}`, w = Math.round(Math.abs(b.x - a.x)), high = Math.round(Math.abs(b.y - a.y)), isLine = tool === "line" || tool === "arrow";
  const d = isLine ? `M${at(a)}L${at(b)}` : tool === "ellipse" ? `M${at({ x: a.x, y: (a.y + b.y) / 2 })}A${w / 2 * k} ${high / 2 * k} 0 1 1 ${at({ x: b.x, y: (a.y + b.y) / 2 })}A${w / 2 * k} ${high / 2 * k} 0 1 1 ${at({ x: a.x, y: (a.y + b.y) / 2 })}Z` : `M${at(a)}L${at({ x: b.x, y: a.y })}L${at(b)}L${at({ x: a.x, y: b.y })}Z`;
  return [h("svg", { key: "drawing", class: "lines", "aria-hidden": "true" }, h("path", { class: "on", d })), h("span", { key: "size", class: "size num", style: `left:${Math.max(a.x, b.x) * k + 8}px;top:${Math.max(a.y, b.y) * k + 8}px;transform:none` }, isLine ? `${Math.round(Math.hypot(b.x - a.x, b.y - a.y))} px, ${Math.round(Math.atan2(b.y - a.y, b.x - a.x) * 180 / Math.PI)}°` : `${w} × ${high}`)];
}

// ---------- The pen: a click sets a corner, a drag a round point; Enter ends the line, a click on the first point closes it

function pressPen(e) {
  const lines = linesFor({}), pen = S.pen ??= { points: [], at: null }, first = pen.points[0], k = scaleOfFrame(), raw = inFilm(e);
  if (first && pen.points.length > 1 && Math.hypot(raw.x - first.x, raw.y - first.y) * k < 9) { pen.isClosed = true; return endPen(true); }
  const p = stickTo(raw, lines, e).p, own = { ...p, out: null, into: null };
  pen.points.push(own);
  follow(e, {
    click: () => {}, cancel: () => { pen.points.pop(); if (!pen.points.length) S.pen = null; },
    move: ({ e }) => { const to = inFilm(e), by = { x: to.x - p.x, y: to.y - p.y }; own.out = by; own.into = { x: -by.x, y: -by.y }; paint(); },
    end: () => {},
  });
  render();
}
const penPath = (points, isClosed, map) => { const at = p => { const q = map(p); return `${+q.x.toFixed(1)} ${+q.y.toFixed(1)}`; }, plus = (p, by) => by ? { x: p.x + by.x, y: p.y + by.y } : p, all = isClosed ? [...points, points[0]] : points; return all.map((p, i) => { if (!i) return `M${at(p)}`; const before = all[i - 1]; return before.out || p.into ? `C${at(plus(before, before.out))} ${at(plus(p, p.into))} ${at(p)}` : `L${at(p)}`; }).join("") + (isClosed ? "Z" : ""); };
function endPen(isKept) {
  const pen = S.pen;
  S.pen = null;
  S.tool = "select";
  $("view").dataset.tool = "select";
  if (!isKept || !pen || pen.points.length < 2) return render();
  const make = DRAWS.pen;
  if (make) putThing(make(pen.points, pen.isClosed));
}
function viewPen(k) {
  const { points, at } = S.pen, last = points.at(-1), d = penPath(points, false, p => ({ x: p.x * k, y: p.y * k })), arm = p => p.out && `M${(p.x + p.into.x) * k} ${(p.y + p.into.y) * k}L${(p.x + p.out.x) * k} ${(p.y + p.out.y) * k}`;
  return [h("svg", { key: "pen", class: "lines", "aria-hidden": "true" }, h("path", { key: "line", class: "on", d }), at && last && h("path", { key: "next", class: "open", d: `M${last.x * k} ${last.y * k}L${at.x * k} ${at.y * k}` }), points.map((p, i) => arm(p) && h("path", { key: `a${i}`, class: "wayarm", d: arm(p) }))),
    points.map((p, i) => h("i", { key: `p${i}`, class: "penpoint", style: `left:${p.x * k}px;top:${p.y * k}px` }))];
}

// ---------- The shapes that tools draw. Colours come from the template, so that they fit the film.

/** Whether the engine knows ellipses, stroked paths and lines that draw themselves. */
let HAS_SHAPES = false;
const accent = () => oneOf(colorsOf().filter(name => name === "accent"), ["accent"], "#5b5bd6");
const DRAWS = {
  rect: (a, b, box) => ({ id: freeElement("box"), kind: "rect", ...drawnBox(box), fill: accent() }),
};
HAS_SHAPES = true;
const lineWidth = () => Math.max(2, Math.round(Math.min(output().w, output().h) / 135));
Object.assign(DRAWS, {
  ellipse: (a, b, box) => ({ id: freeElement("ellipse"), kind: "ellipse", ...drawnBox(box), fill: accent() }),
  line: (a, b, box) => lineElement("line", a, b ?? { x: a.x + box.w, y: a.y }),
  arrow: (a, b, box) => lineElement("arrow", a, b ?? { x: a.x + box.w, y: a.y }, { line: { end: "arrow" } }),
  pen: (points, isClosed) => {
    // The box is as large as the curve, found by walking along it.
    const all = isClosed ? [...points, points[0]] : points, seen = [];
    all.slice(1).forEach((p, i) => { const q = all[i], way = axis => [q[axis], q[axis] + (q.out?.[axis] ?? 0), p[axis] + (p.into?.[axis] ?? 0), p[axis]]; for (let n = 0; n <= 24; n++) seen.push({ x: cubic(way("x"), n / 24), y: cubic(way("y"), n / 24) }); });
    const { l, t, r, b } = boundsOf(seen), w = Math.max(2, Math.round(r - l)), h = Math.max(2, Math.round(b - t));
    return { id: freeElement(isClosed ? "shape" : "line"), kind: "path", ...drawnBox({ x: l, y: t, w, h }), view: [w, h], d: penPath(points, isClosed, p => ({ x: p.x - l, y: p.y - t })), ...(isClosed ? { fill: accent() } : { stroke: { width: lineWidth(), color: accent() } }) };
  },
});
function lineElement(name, a, b, more) { const { box, view, d } = lineFrom(a, b); return { id: freeElement(name), kind: "path", ...drawnBox(box), view, d, stroke: { width: lineWidth(), color: accent() }, ...more }; }

// ---------- Whether the pointer meets a shape, and not only its box

const pencil = document.createElement("canvas").getContext("2d");
function meetsShape(box, p) {
  const item = itemOfBox(box);
  if (box.kind === "ellipse") { const x = (p.x - box.x) / box.w * 2 - 1, y = (p.y - box.y) / box.h * 2 - 1, far = Math.hypot(x, y); return far <= 1.04 && (read(item, "fill") != null || far > 1 - Math.max(2 * ((read(item, "stroke")?.width ?? 0) + 12 / scaleOfFrame()) / Math.min(box.w, box.h), 0.1)); }
  if (box.kind !== "path") return true;
  const view = read(item, "view"), d = read(item, "d"), k = view ? [box.w / view[0], box.h / view[1]] : [1, 1];
  if (!d) return true;
  const path = new Path2D();
  path.addPath(new Path2D(d), new DOMMatrix([k[0], 0, 0, k[1], 0, 0]));
  pencil.lineWidth = (read(item, "stroke")?.width ?? 0) + 14 / scaleOfFrame();
  return read(item, "fill") != null && pencil.isPointInPath(path, p.x - box.x, p.y - box.y) || pencil.isPointInStroke(path, p.x - box.x, p.y - box.y);
}
