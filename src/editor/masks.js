"use strict";

// ---------- Masks in shapes: of a layer only what lies in the shape is seen. Which shapes there are and what they take comes from the
// server's table; its place on the picture from `mask` of the boxes.

Object.assign(S, {
  /** The element whose mask has the handles on the picture, in place of the element itself. */
  maskOn: null,
  /** Path data that somebody typed and that cannot be drawn, by the path of the mask. */
  badPath: null,
});

const maskOf = item => read(item, "mask");
const shapeSpec = name => kitOf("masks").find(spec => spec.name === name);
const canHaveShape = item => canHaveEffects(item);
const maskKey = item => `${barKey(item)}/mask`;
/** The mask as the picture shows it at the playhead, also while it is dragged. */
function maskThere(item, box = isSame(item, S.pick) ? boxForPick() : null) {
  const key = maskKey(item), { scrub } = S;
  return scrub?.key === key ? { ...box?.mask, ...scrub.values } : box?.mask && scrub?.key?.startsWith(`${key}/`) ? { ...box.mask, [scrub.key.slice(key.length + 1)]: scrub.value } : box?.mask;
}

const SHAPE_ICONS = {
  line: "M1.500 9.500h13M4 5.500h.1M8 5.500h.1M12 5.500h.1M6 2.500h.1M10 2.500h.1", band: "M2 5.500h12M2 10.500h12", circle: "M13.500 8a5.500 5.500 0 11-11 0 5.500 5.500 0 0111 0z", rectangle: "M2 4h12v8H2z", heart: "M8 13.500C3 10 2 7.800 2 6a3 3 0 016-1 3 3 0 016 1c0 1.800-1 4-6 7.500z",
  star: "M8 1.800l1.900 4 4.300.500-3.200 3 .900 4.300L8 11.500l-3.900 2.100.900-4.300-3.200-3 4.300-.500z", diamond: "M8 1.800L14.200 8 8 14.200 1.800 8z", hexagon: "M8 1.800l5.400 3.100v6.200L8 14.200l-5.400-3.100V4.900z", triangle: "M8 2.500l6 10.500H2z", path: "M2.500 11.500C4 3 8 13 9.500 6S14 5 13.500 9.500 8 14.500 2.500 11.500z",
};
/** A shape to begin with, until somebody has one of their own. */
const FIRST_SHAPE = { d: "M50 2C74 -4 98 16 97 44S84 98 53 97 4 86 3 53 26 8 50 2Z", view: [100, 100] };

/** Its place and size are shares of the element, in words; a slider goes a little beyond it. */
const MASK_WORDS = { x: ["Across", [-0.5, 1.5]], y: ["Down", [-0.5, 1.5]], w: ["Width", [0, 2]], h: ["Height", [0, 2]] };
/** A value of the table for this mask: the height of a shape with proportions of its own follows from its width. */
function maskParam(item, name) {
  const { shape } = maskOf(item) ?? {}, own = shapeSpec(shape)?.params.find(param => param.name === name), [label, soft] = MASK_WORDS[name] ?? [], param = own && label ? { ...own, label, soft, isPart: true } : own;
  return param && (param.usual == null ? { ...param, usual: ms(clamp(maskThere(item)?.h ?? maskThere(item)?.w ?? 0.5, param.least, param.most)) } : param);
}
/** What is written, or as usual. */
const maskStill = (item, name) => pick(maskOf(item)?.[name]) ?? maskParam(item, name)?.usual ?? 0;
const maskNow = (item, name) => { const track = `mask.${name}`; return tracksOf(motionModel(item), track).length ? valueAt(motionModel(item), track, S.t) : maskStill(item, name); };
/** Values of the mask in one edit: those that move belong to their moment, the others to the mask. `undefined` is as usual. */
function maskOps(item, values) {
  const isMoved = ([name, value]) => typeof value === "number" && isKeyed(item, `mask.${name}`), moved = Object.entries(values).filter(isMoved), rest = Object.entries(values).filter(entry => !isMoved(entry)), next = { ...structuredClone(maskOf(item)) };
  for (const [name, value] of rest) if (value === undefined) delete next[name]; else next[name] = isChoice(next[name]) ? { ...next[name], [chosenKey(next[name], output())]: value } : value;
  return [...(rest.length ? writes(item, { mask: next }) : []), ...(moved.length ? keyOps(item, Object.fromEntries(moved.map(([name, value]) => [`mask.${name}`, value]))) : [])];
}
const maskHow = item => {
  const { base, over } = homeOf(item), home = over && S.scope === "scene" ? over : base;
  return { key: maskKey(item), of: "the mask", item, track: name => `mask.${name}`, get: name => name === "invert" ? pick(maskOf(item)?.invert) === true : maskThere(item) && S.scrub?.key === maskKey(item) ? maskThere(item)[name] : maskNow(item, name),
    path: name => `${home}/mask/${name}${isKeyed(item, `mask.${name}`) ? `@${Math.round(S.t * fps())}` : ""}`, ops: (name, value) => maskOps(item, { [name]: name === "invert" && !value ? undefined : value }) };
};

/** Another shape keeps the place, the size and the edge. Only a path has data of its own. */
function setShape(item, shape) {
  const old = maskOf(item);
  S.badPath = null;
  if ((old?.shape ?? null) === shape) return;
  return tryTo(() => {
    if (!shape) { const motion = motionAfter(item, "mask"); return [...(motion === null ? [] : writes(item, { motion })), ...writes(item, { mask: undefined })]; }
    const { d, view, ...kept } = old?.shape ? structuredClone(old) : {};
    return writes(item, { mask: { ...kept, shape, ...(shape === "path" && FIRST_SHAPE) } });
  }, shape ? old?.shape ? "Change the shape of the mask" : "Set the mask" : "Take the mask away", () => { S.maskOn = shape ? barKey(item) : null; });
}
/** The paths of the film, whose shape a mask can take. */
function pathsAround(item) {
  const found = [], walk = (bars, make) => { for (const bar of list(bars)) { const own = make(bar); if (bar.kind === "path" && !isSame(own, item)) found.push(own); walk(bar.inside, make); } };
  walk(S.line?.elements, bar => ofFilm(bar.id));
  walk(lineScene(item.scene ?? sceneNow())?.elements, bar => ofScene(item.scene ?? sceneNow(), bar.id, bar.source));
  return found.filter(own => typeof read(own, "d") === "string");
}
function takePath(item, own) {
  const box = boxOf(own), view = read(own, "view") ?? (box ? [Math.round(box.w), Math.round(box.h)] : undefined);
  return act(() => maskOps(item, { d: read(own, "d"), view }), `Take the shape of ${own.id}`);
}

/** Data that cannot be drawn would hide the whole element, so they wait in the field. */
function setPath(item, d) {
  S.badPath = d && !CSS.supports("clip-path", `path("${d.replace(/["\\\n]/g, " ")}")`) ? { key: maskKey(item), d } : null;
  render();
  if (d && !S.badPath && d !== pick(maskOf(item)?.d)) act(() => maskOps(item, { d }), "Change the shape of the mask");
}

/** The shapes and the values of the one that is chosen, for the section of the mask. */
function viewShapeMask(item) {
  const mask = maskOf(item), { shape } = mask ?? {}, spec = shapeSpec(shape), isOn = S.maskOn === barKey(item), paths = shape === "path" ? pathsAround(item) : [], bad = S.badPath?.key === maskKey(item) ? S.badPath.d : null;
  return [h("div", { key: "shapes", class: "maskshapes", role: "group", "aria-label": "Shape of the mask" }, [{ name: null, about: "All of it is seen" }, ...kitOf("masks")].map(({ name, about }) => h("button", { key: name ?? "none", class: "icon", "aria-pressed": String((shape ?? null) === name && !mask?.child), "aria-label": name ? kitName(name) : "No mask", title: name ? `${kitName(name)}. ${about}` : "No mask", disabled: !S.kit, onclick: () => name || !mask?.child ? setShape(item, name) : act(() => writes(item, { mask: undefined }), "Take the mask away") },
      name ? SHAPE_ICONS[name] ? h("svg", { class: "i", viewBox: "0 0 16 16", "aria-hidden": "true" }, h("path", { d: SHAPE_ICONS[name] })) : icon("mask") : icon("x")))),
    shape && !spec && S.kit && h("p", { key: "lost", class: "fault" }, `There is no shape called “${shape}”.`),
    spec && [h("div", { key: "on", class: "acts" }, h("button", { "aria-pressed": String(isOn), title: "Its middle, size and angle by handles on the picture (Esc ends it)", onclick: () => { S.maskOn = isOn ? null : barKey(item); render(); } }, icon("mask"), isOn ? "Done on the picture" : "Change it on the picture")),
      shape === "path" && h("div", { key: "path", class: "f" }, h("label", { for: "mask-d" }, "Path data"), h("input", { id: "mask-d", class: "mono", spellcheck: "false", autocomplete: "off", value: bad ?? mask.d ?? "", title: "As in an SVG file, such as M0 0H100V60Z", "aria-invalid": bad != null ? "true" : null, onchange: e => setPath(item, e.target.value.trim()), onkeydown: e => { if (e.key === "Enter") e.target.blur(); } }), bad != null && h("p", { key: "bad", class: "fault", role: "alert" }, "This cannot be drawn. Path data starts with M, as in M0 0H100V60Z."),
        paths.length > 0 && h("select", { value: "", "aria-label": "Take the shape of a layer", onchange: e => { const own = paths.find(own => own.id === e.target.value); e.target.value = ""; if (own) takePath(item, own); } }, h("option", { key: "", value: "" }, "Take the shape of…"), paths.map(own => h("option", { key: own.id, value: own.id }, own.id)))),
      h("div", { key: "values", class: "fxvalues" }, spec.params.map(param => paramControl(param.takes === "number" ? maskParam(item, param.name) : param, maskHow(item))))]];
}

// ---------- On the picture

/** The box of the mask in the pixels of its element, with its middle, and where it lies on the picture. */
function maskShape(box, mask) {
  const { matrix, x, y, w, h: high } = shapeOf(box), middle = { x: x + mask.x * w, y: y + mask.y * high }, isLong = ["line", "band"].includes(mask.shape), long = Math.hypot(w, high);
  // A line and a band go on beyond the element; the handles stand where it is.
  const wide = isLong ? long : mask.w * w, tall = mask.shape === "line" ? 0 : mask.h * high;
  return { own: { w, h: high }, middle, matrix: matrix.multiply(new DOMMatrix().translate(middle.x, middle.y).rotate(mask.angle)), x: -wide / 2, y: -tall / 2, w: wide, h: tall };
}
const isMasking = box => !!box?.seen && !!box.mask && S.maskOn === barKey(S.pick) && !S.more.length && !S.writing && !S.move && S.tool === "select";
function viewMaskHandles(k, box) {
  const item = S.pick, mask = maskThere(item, box), shape = maskShape(box, mask), { shape: kind } = mask, at_ = (x, y) => { const p = point(shape.matrix, x, y); return `left:${p.x * k}px;top:${p.y * k}px`; }, isLong = ["line", "band"].includes(kind);
  const handles = kind === "line" ? [] : HANDLES.filter(([name]) => kind !== "band" || name === "n" || name === "s"), along = turnOnly(shape.matrix, 0, -1), long = Math.hypot(along.x, along.y) || 1, top = point(shape.matrix, 0, shape.y), off = 26;
  const keys = e => { const by = ARROWS[e.key]; if (!by || e.ctrlKey || e.metaKey || e.altKey) return; e.preventDefault(); e.stopPropagation(); const step = e.shiftKey ? 0.1 : 0.01, values = { x: ms(mask.x + by[0] * step), y: ms(mask.y + by[1] * step) }, scrub = { key: maskKey(item), tip: `${Math.round(values.x * 100)}%, ${Math.round(values.y * 100)}%`, values };
    S.scrub = scrub; tryLive(() => maskOps(item, values)); render();
    restKeys(maskKey(item), () => act(() => maskOps(item, values), "Move the mask").then(() => { if (S.scrub === scrub) S.scrub = null; render(); })); };
  const d = kind === "line" ? `M${[[shape.x, 0], [-shape.x, 0]].map(([x, y]) => { const p = point(shape.matrix, x, y); return `${(p.x * k).toFixed(1)} ${(p.y * k).toFixed(1)}`; }).join("L")}` : pathOf(cornersOf(shape), k);
  return [h("svg", { key: "mask", class: "lines", "aria-hidden": "true" }, h("path", { key: "own", class: "open", d: pathOf(cornersOf(shapeOf(box)), k) }), h("path", { key: "grab", class: `maskgrab${kind === "line" ? " thin" : ""}`, d, onpointerdown: e => dragMask(e, box, "move") }), h("path", { key: "shape", class: "on", d })),
    h("b", { key: "mask-middle", class: "fxpoint", role: "slider", tabindex: "0", "aria-label": "Middle of the mask", "aria-valuetext": `${Math.round(mask.x * 100)} % across, ${Math.round(mask.y * 100)} % down`, title: S.isDragging ? null : "Drag the mask", style: at_(0, 0), onkeydown: keys, onpointerdown: e => dragMask(e, box, "move") }),
    handles.map(([name, hx, hy]) => h("b", { key: `mask-${name}`, class: "handle", "data-handle": name, "aria-hidden": "true", title: S.isDragging ? null : "Changes its size around its middle", style: `${at_(shape.x + hx * shape.w, shape.y + hy * shape.h)};cursor:${cursorFor(hx, hy, shape.matrix)}`, onpointerdown: e => dragMask(e, box, "size", hx, hy) })),
    h("b", { key: "mask-turn", class: "turn", title: "Turn the mask", "aria-hidden": "true", style: `left:${top.x * k + along.x / long * off}px;top:${top.y * k + along.y / long * off}px`, onpointerdown: e => dragMask(e, box, "turn") }, icon("turn")),
    S.scrub?.key === maskKey(item) && h("span", { key: "size", class: "size num", style: `left:${point(shape.matrix, 0, 0).x * k}px;top:${boundsOf(isLong ? [point(shape.matrix, 0, 0)] : cornersOf(shape)).b * k + 14}px` }, S.scrub.tip)];
}
function dragMask(e, box, way, hx, hy) {
  if (e.button) return;
  e.stopPropagation(); e.preventDefault();
  const item = S.pick, base = S.film.revision, key = maskKey(item), mask = box.mask, shape = maskShape(box, mask), { own } = shape, back = shape.matrix.inverse(), from = inFilm(e), start = point(back, from.x, from.y), isFormed = shapeSpec(mask.shape)?.params.some(param => param.name === "h" && param.usual == null), isFree = pick(maskOf(item)?.h) == null && !tracksOf(motionModel(item), "mask.h").length;
  const home = shapeOf(box).matrix.inverse(), first = point(home, from.x, from.y), side = [shape.x + hx * shape.w, shape.y + hy * shape.h], near = (v, e, lines, reach) => S.isSnapping && !e.altKey ? lines.find(line => Math.abs(line - v) < reach) ?? v : v, share = n => `${Math.round(n * 100)}%`;
  let values = null, last = 0, turned = 0;
  const angle = p => Math.atan2(p.y, p.x) * 180 / Math.PI;
  follow(e, {
    click: () => {}, cancel: () => { S.scrub = null; endLive(false); },
    move: ({ e }) => {
      const now = inFilm(e), p = point(back, now.x, now.y);
      let tip;
      if (way === "move") {
        const q = point(home, now.x, now.y);
        let x = mask.x + (q.x - first.x) / own.w, y = mask.y + (q.y - first.y) / own.h;
        if (e.shiftKey) Math.abs(q.x - first.x) > Math.abs(q.y - first.y) ? y = mask.y : x = mask.x;
        values = { x: ms(near(x, e, [0, 0.5, 1], 0.015)), y: ms(near(y, e, [0, 0.5, 1], 0.015)) };
        tip = `${share(values.x)}, ${share(values.y)}`;
      } else if (way === "turn") {
        // Counted on over half a turn, so that it can go round more than once.
        const next = angle(p) - angle(start);
        turned += ((next - last + 180) % 360 + 360) % 360 - 180;
        last = next;
        const whole = mask.angle + turned;
        values = { angle: e.shiftKey ? Math.round(whole / 15) * 15 : near(Math.round(whole * 10) / 10, e, [Math.round(whole / 90) * 90], 3) };
        tip = `${values.angle}°`;
      } else {
        let w = Math.max(0.01, Math.abs(side[0] + p.x - start.x) * 2 / own.w), high = Math.max(0.01, Math.abs(side[1] + p.y - start.y) * 2 / own.h);
        const isCorner = hx !== 0.5 && hy !== 0.5;
        // A shape with proportions of its own keeps them at its corners, any other one with Shift.
        if (isCorner && isFormed !== e.shiftKey) { const more = Math.max(w / (mask.w || 0.01), high / (mask.h || 0.01)); w = mask.w * more; high = mask.h * more; }
        const isKept = isCorner && isFormed && isFree && !e.shiftKey;
        values = { ...(hx !== 0.5 && { w: ms(near(w, e, [1], 0.015)) }), ...(hy !== 0.5 && !isKept && { h: ms(near(high, e, [1], 0.015)) }) };
        // One side alone changes the proportions, so both are written.
        if (!isCorner && isFormed && isFree && hx !== 0.5) values.h = ms(mask.h);
        tip = [values.w ?? mask.w, isKept ? high : values.h ?? mask.h].map(share).join(" × ");
        S.scrub = { key, tip, values: { ...values, ...(isKept && { h: high }) } };
      }
      if (way !== "size") S.scrub = { key, tip, values };
      const now_ = values;
      tryLive(() => maskOps(item, now_));
      render();
    },
    end: () => act(() => maskOps(item, values), { move: "Move the mask", turn: "Turn the mask", size: "Resize the mask" }[way], null, base).then(() => { S.scrub = null; render(); }),
  });
}
