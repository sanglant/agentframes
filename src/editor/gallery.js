"use strict";

// ---------- Galleries: a search, sections and tiles with pictures of the film itself. Effects and blend modes open over the
// right column, so that the picture stays free to try them on; transitions open at their cut.

Object.assign(S, {
  /** Tiles that can be seen now; the one that plays; effects that show nothing at their usual values; what the pictures belong to. */
  tilesSeen: new Set(), tilePlays: null, tileDemos: new Set(), tileKey: null, isTrying: false,
});

const isGallery = pop => pop?.kind === "gallery" || pop?.kind === "join";
/** `to` tells what a new effect changes: `film`, `scene` or this `item`, which may stand for a `clip`; `span` for how long. */
function openGallery(of, item, given = {}) {
  S.pop = { kind: "gallery", of, item, to: "item", span: "all", text: "", section: "", x: 0, y: 0, back: of === "effects" ? "fx-add" : "fx-blend", ...given };
  S.tilesSeen.clear();
  render();
  setTimeout(() => (of === "blend" ? $("pop").querySelector(".tile[aria-pressed=true]") ?? $("gallery-text") : $("gallery-text"))?.focus({ preventScroll: true }));
}
function closeGallery() {
  const back = S.pop?.back;
  closePop();
  setTimeout(() => (back ? $(back) : $("lanes"))?.focus({ preventScroll: true }));
}
/** After a gallery has closed in whatever way, what was only tried goes. */
function settleGallery() {
  if (S.pop?.kind === "gallery") return;
  if (S.isTrying) { S.isTrying = false; endLive(false); }
  if (S.pop?.kind !== "join" && S.tilePlays) playTile(null);
}
/** The right column and what is free beside the picture, or the room above the cut. */
function placeGallery(own) {
  const { style } = own;
  if (S.pop.kind === "gallery") {
    const panel = $("panel").getBoundingClientRect(), top = $("stage").getBoundingClientRect().top, free = innerWidth - $("frame").getBoundingClientRect().right - 12, wide = Math.min(innerWidth - 16, Math.max(panel.width || 320, Math.min(free, 430)));
    return Object.assign(style, { left: `${innerWidth - wide}px`, top: `${top}px`, bottom: "", width: `${wide}px`, height: `${innerHeight - top}px`, maxHeight: "none" });
  }
  const y = Math.min(S.pop.y, innerHeight - 4), wide = Math.min(600, innerWidth - 16), above = y - 18, isAbove = above >= 380;
  Object.assign(style, { left: `${clamp(S.pop.x - wide / 2, 8, innerWidth - wide - 8)}px`, width: `${wide}px`, height: "", maxHeight: `${isAbove ? Math.min(above, 640) : innerHeight - 16}px`, top: isAbove ? "auto" : "8px", bottom: isAbove ? `${innerHeight - y + 10}px` : "" });
}
const unplaceGallery = own => { if (own.style.maxHeight || own.style.width) Object.assign(own.style, { width: "", height: "", maxHeight: "", bottom: "" }); };

// ---------- Tiles

let tileWatch = null, tileTimer = 0;
/** Tells which tiles are in sight, because only those ask for pictures. */
function watchTiles() {
  const root = $("tiles");
  if (!root) { tileWatch?.disconnect(); tileWatch = null; return; }
  if (tileWatch?.root !== root) { tileWatch?.disconnect(); tileWatch = new IntersectionObserver(all => { for (const { target, isIntersecting } of all) isIntersecting ? S.tilesSeen.add(target.key) : S.tilesSeen.delete(target.key); render(); }, { root, rootMargin: "80px" }); }
  for (const tile of root.querySelectorAll(".tile")) if (tile.watch !== tileWatch) { tile.watch = tileWatch; tileWatch.observe(tile); }
}
/** Pictures of another moment or of a film that has changed are not needed again. */
function keepTiles(key) {
  if (S.tileKey === key) return;
  S.tileKey = key;
  for (const [name, { value }] of [...small]) if (name.startsWith("tile|") && !name.startsWith(`tile|${key}|`)) { small.delete(name); if (typeof value === "string") setTimeout(URL.revokeObjectURL, 1000, value); }
}
/** The large picture comes before the small ones. */
async function stageFirst() { for (let n = 0; n < 40 && S.mode === "montage" && !S.playing && (S.busy || S.picture.key !== wantedPicture().key); n++) await new Promise(done => setTimeout(done, 40)); }
/** Draws the film with some operations. `make` is asked at the last moment, and answers nothing if the film has moved on. */
const draftPicture = async make => { await stageFirst(); const body = make(); if (!body) return null; const answer = await askDraft(body); return answer && answer.blob(); };

const calm = matchMedia("(prefers-reduced-motion: reduce)");
function playTile(id) {
  clearInterval(tileTimer);
  S.tilePlays = id == null || calm.matches ? null : { id, n: 0 };
  if (S.tilePlays) tileTimer = setInterval(() => { if (!S.tilePlays) return clearInterval(tileTimer); S.tilePlays.n++; render(); }, 1000 / 12);
  render();
}
/** One thing to choose: `{id, name, about, url, isOn, choose}`, with `enter` for the pointer or the focus on it. In a gallery
 *  `picture` finds the `url`. */
const viewTileOf = ({ id, name, about, url, isOn, isEmpty, choose, enter, leave, ...rest }) => h("button", { key: id, class: "tile", "aria-pressed": isOn == null ? null : String(isOn), title: about, onclick: choose, onpointerenter: enter, onpointerleave: leave, onfocus: e => { if (e.target.matches(":focus-visible")) enter?.(); }, onblur: leave, ...rest },
  h("i", { "data-empty": !url, style: url ? `background-image:url(${url})` : null }, isEmpty && icon("effect")), h("span", null, name));
/** Arrow keys go through the tiles as they stand on the screen. */
function tileKeys(e) {
  const all = [...$("tiles").querySelectorAll(".tile")], i = all.indexOf(e.target.closest(".tile"));
  if (i < 0 || !e.key.startsWith("Arrow")) return;
  const own = all[i].getBoundingClientRect(), x = own.left + own.width / 2, isDown = e.key === "ArrowDown", away = tile => { const box = tile.getBoundingClientRect(); return { tile, y: box.top - own.top, x: Math.abs(box.left + box.width / 2 - x) }; };
  const next = e.key === "ArrowLeft" ? all[i - 1] : e.key === "ArrowRight" ? all[i + 1] : all.map(away).filter(({ y }) => isDown ? y > 4 : y < -4).sort((a, b) => Math.abs(a.y) - Math.abs(b.y) || a.x - b.x)[0]?.tile ?? (isDown ? null : $("gallery-text"));
  e.preventDefault();
  e.stopPropagation();
  next?.focus();
}
/** The search, the sections and the tiles. `groups` are `[id, title, tiles]`. */
function viewGalleryBody(pop, groups, { placeholder, about, none }) {
  const text = pop.text.trim().toLowerCase(), words = text.split(/\s+/).filter(Boolean), fits = tile => { const all = `${tile.name} ${tile.id} ${tile.about ?? ""} ${tile.group ?? ""}`.toLowerCase(); return words.every(word => all.includes(word)); }, rank = tile => tile.name.toLowerCase().startsWith(text) ? 0 : tile.name.toLowerCase().includes(text) ? 1 : 2;
  const seen = groups.filter(([id]) => !pop.section || text || id === pop.section).map(([id, title, tiles]) => [id, title, text ? tiles.filter(fits).sort((a, b) => rank(a) - rank(b)) : tiles]).filter(([, , tiles]) => tiles.length), first = text ? seen.flatMap(([, , tiles]) => tiles).sort((a, b) => rank(a) - rank(b))[0] : null, now = groups.flatMap(([, , tiles]) => tiles).find(tile => tile.id === pop.at);
  queueMicrotask(watchTiles);
  // The newest wish is granted first, so the tiles at the top ask last.
  for (const tile of seen.flatMap(([, , tiles]) => tiles).reverse()) tile.url = tile.picture?.();
  return [placeholder && h("input", { key: "text", id: "gallery-text", type: "search", value: pop.text, placeholder, "aria-label": placeholder, autocomplete: "off", spellcheck: "false", oninput: e => { pop.text = e.target.value; pop.at = null; render(); }, onkeydown: e => { if (e.key === "Enter" && first) { e.preventDefault(); first.choose(); } else if (e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); $("tiles").querySelector(".tile")?.focus(); } } }),
    groups.length > 1 && !text && h("div", { key: "sections", class: "sections", role: "group", "aria-label": "Sections" }, [["", "All"], ...groups].map(([id, title]) => h("button", { key: id || "all", "aria-pressed": String(pop.section === id), onclick: () => { pop.section = id; pop.at = null; const tiles = $("tiles"); if (tiles) tiles.scrollTop = 0; render(); } }, title))),
    h("div", { key: "tiles", id: "tiles", class: "gtiles", onkeydown: tileKeys }, seen.map(([id, title, tiles]) => h("section", { key: id, "aria-label": title }, seen.length > 1 && h("h3", null, title), h("div", null, tiles.map(tile => { const { group, picture, ...own } = tile, enter = () => { pop.at = tile.id; tile.enter?.(); render(); }; return viewTileOf({ ...own, enter }); })))),
      !seen.length && h("p", { key: "none", class: "none soft" }, text ? "Nothing has that name." : none ?? "")),
    h("p", { key: "about", class: "tileabout" }, now ? [h("b", null, now.name), " ", h("span", { class: "soft" }, now.about)] : h("span", { class: "soft" }, about))];
}

// ---------- Pictures of an element with an effect or a blend mode

const TILE = [152, 95];
const boxForTile = item => item && isSame(item, fxItemOf()) && (item.source === "film" || item.scene === S.boxes.scene) ? boxOf(item) : null;
/** The part of the film around an element that a tile shows: near enough to see its colours, or all of it to see its shape. */
function tileArea(item, isWhole) {
  const out = output(), box = boxForTile(item), ratio = TILE[0] / TILE[1];
  if (!box?.seen) return [0, 0, out.w, out.h];
  const { l, t, r, b } = boundsOf(cornersOf(lookOf(box))), w = r - l, high = b - t, isWide = !isWhole && w > high * ratio * 1.6;
  let wide = Math.max(high * 1.3 * ratio, isWide ? Math.min(w * 1.2, w / 2.6) : w * 1.2, out.w / 7), tall = wide / ratio;
  if (wide > out.w || tall > out.h) { const less = Math.min(out.w / wide, out.h / tall); wide *= less; tall *= less; }
  const align = read(item, "align") ?? "left", isText = read(item, "kind") === "text" || isLoose(box.kind), middle = isWide && wide < w && isText && align !== "center" ? align === "right" ? r - wide * 0.46 : l + wide * 0.46 : (l + r) / 2;
  return [clamp(middle - wide / 2, 0, out.w - wide), clamp((t + b) / 2 - tall / 2, 0, out.h - tall), wide, tall].map(Math.round);
}
const tileContext = (pop, item) => [S.film.revision, S.out, Math.round(S.t * fps()), pop.of, pop.to, item ? barKey(item) : "", S.scope].join("/");
/** Values that show what an effect does if its usual ones change nothing, such as four corners that stay where they are. */
function demoOf(spec) {
  const numbers = spec.params.filter(param => param.takes === "number"), signs = [1, -0.6, -0.5, 0.8, 0.6, -0.9];
  return Object.fromEntries(numbers.map((param, i) => { const { usual, least, most } = param, reach = slideOf(param, usual), from = reach.value(0), to = reach.value(1), sign = signs[i % signs.length], by = Math.min((sign > 0 ? to - usual : usual - from) * 0.35, param.unit ? Infinity : 0.3) * sign; return [param.name, clamp(+(usual + (by || (to - from) * 0.2 * (usual >= most ? -1 : 1))).toFixed(3), least, most)]; }));
}
const triedEffect = (item, spec, values = S.tileDemos.has(spec.name) && demoOf(spec)) => { const value = { id: freeId(spec.name, takenFx(item)), kind: spec.name, ...values }; return fxListOps(item, [...effectsOf(item), value], { op: "insert", path: fxHome(item), value }); };
/** An effect as it would be added, but without its time, so that the moment at the playhead shows it. */
const triedIn = (pop, spec, values = S.tileDemos.has(spec.name) && demoOf(spec)) => pop.to === "item" ? triedEffect(pop.item, spec, values) : layerWith(spec.name, { scene: fxPlan(pop).scene }, values);
/** A picture as few enough pixels to tell whether one would see a difference to another. */
async function glanceAt(blob) { const image = await createImageBitmap(blob), look = new OffscreenCanvas(76, 48).getContext("2d", { willReadFrequently: true }); look.drawImage(image, 0, 0, 76, 48); image.close(); return look.getImageData(0, 0, 76, 48).data; }
const looksSame = (a, b) => { let most = 0; for (let i = 0; i < a.length; i++) most = Math.max(most, Math.abs(a[i] - b[i])); return most < 14; };
/** The film with an effect of no strength: any effect draws an element as a picture of its own, a part of a pixel beside its place. */
function withNothing(pop) { const weak = kitOf("effects").find(({ params }) => params.some(({ name, unit, least, most }) => name === "amount" && !unit && least === 0 && most === 1)); return weak ? triedIn(pop, weak, { amount: 0 }) : []; }
function effectPicture(key, pop, spec) {
  const isWhole = ["transform", "distort", "motion"].includes(spec.section), { item } = pop, area = tileArea(pop.to === "item" ? item : null, isWhole).join(","), body = { output: S.out, t: S.t, w: Math.round(TILE[0] * Math.min(2, devicePixelRatio)), area };
  return wish(`tile|${key}|${spec.name}`, async () => {
    const tried = () => key.startsWith(`${S.film.revision}/`) && (pop.to !== "item" || isThere(item)) ? { ...body, ops: triedIn(pop, spec) } : null;
    if (S.tilePlain?.key !== key) S.tilePlain = { key };
    S.tilePlain[area] ??= draftPicture(() => ({ ...body, ops: withNothing(pop) })).then(blob => blob && glanceAt(blob));
    let blob = await draftPicture(tried);
    const plain = await S.tilePlain[area];
    if (blob && plain && !S.tileDemos.has(spec.name) && looksSame(await glanceAt(blob), plain)) { S.tileDemos.add(spec.name); blob = await draftPicture(tried); }
    return blob && URL.createObjectURL(blob);
  });
}
const blendPicture = (key, item, blend) => { const area = tileArea(item).join(","); return wish(`tile|${key}|${blend ?? "normal"}`, async () => { const blob = await draftPicture(() => key.startsWith(`${S.film.revision}/`) && isThere(item) ? { output: S.out, t: S.t, w: Math.round(TILE[0] * Math.min(2, devicePixelRatio)), area, ops: writes(item, { blend }) } : null); return blob && URL.createObjectURL(blob); }); };
const tryOn = make => { if (S.busy) return; S.isTrying = true; tryLive(make); };

const FX_SECTIONS = [["color", "Colour"], ["blur", "Blur"], ["transform", "Transform"], ["distort", "Distort"], ["noise", "Noise"], ["motion", "Motion"], ["style", "Style"]];
function viewGallery() {
  const { pop } = S, { item } = pop, isNew = pop.to !== "item";
  if (item && !isThere(item) || !item && !isNew || !S.line) return null;
  const key = tileContext(pop, item), hasPicture = !!S.line && !errorsIn(S.out).length, picture = (id, get) => hasPicture && S.tilesSeen.has(id) ? get() : hasPicture ? small.get(`tile|${key}|${id}`)?.value : null, box = boxForTile(item), isUnseen = !isNew && hasPicture && S.boxes.key === wantedBoxes().key && !box?.seen;
  keepTiles(key);
  const leaveAll = () => { if (S.isTrying && !S.busy) { S.isTrying = false; endLive(false); } }, done = work => { S.isTrying = false; S.pop = null; Promise.resolve(work()).then(seq => { if (!seq) endLive(false); }); };
  let groups;
  if (pop.of === "blend") {
    const now = read(item, "blend") ?? "normal";
    groups = [["blends", "Blend modes", [null, ...kitOf("blends").map(({ name }) => name)].map(blend => ({ id: blend ?? "normal", name: blend ? kitName(blend) : "Normal", about: BLEND_ABOUT[blend ?? "normal"] ?? "", isOn: now === (blend ?? "normal"), isEmpty: !hasPicture, picture: () => picture(blend ?? "normal", () => blendPicture(key, item, blend ?? undefined)), enter: () => tryOn(() => writes(item, { blend: blend ?? undefined })), choose: () => done(() => act(() => writes(item, { blend: blend ?? undefined }), "Change how it blends")) }))]];
  } else {
    const tile = spec => ({ id: spec.name, group: spec.section, name: kitName(spec.name), about: spec.about, isEmpty: !hasPicture, picture: () => picture(spec.name, () => effectPicture(key, pop, spec)), enter: () => tryOn(() => triedIn(pop, spec)), choose: () => done(() => { const plan = fxPlan(pop); return isNew ? addLayer(spec.name, plan) : addEffect(item, spec.name, fxValues(item, plan)); }) });
    const known = new Set(FX_SECTIONS.map(([id]) => id)), others = [...new Set(kitOf("effects").map(spec => spec.section))].filter(id => !known.has(id)).map(id => [id, nameOf(id)]);
    groups = [...FX_SECTIONS, ...others].map(([id, title]) => [id, title, kitOf("effects").filter(spec => spec.section === id).map(tile)]).filter(([, , all]) => all.length);
  }
  const isBlend = pop.of === "blend", around = isBlend && parentGroupOf(item);
  return [h("div", { key: "gallery", class: "gallery", role: "dialog", "aria-label": isBlend ? "Blend modes" : "Effects to add", onpointerleave: leaveAll, onfocusin: e => { if (!e.target.closest(".tile")) leaveAll(); }, onkeydown: e => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeGallery(); } } },
    h("header", { class: "pophead" }, h("b", { class: "cut" }, isBlend ? "Blend modes for " : isNew ? "Add an effect" : "Add an effect to ", (isBlend || !isNew) && h("span", { translate: "no" }, pop.clip?.id ?? item.id)), iconButton("x", "Close (Esc)", { onclick: closeGallery })),
    !isBlend && viewFxPlaces(pop),
    !hasPicture ? h("p", { key: "why", class: "note" }, "The film has errors, so there are no pictures to try things on. You can still choose.") : isUnseen && h("p", { key: "why", class: "note" }, `${item.id} does not show at the playhead. `, h("button", { class: "link", onclick: () => { const { begin, stop } = timesOfItem(item); seek((begin + stop) / 2, true); } }, "Go to where it does")),
    around && h("p", { key: "around", class: "note" }, `${item.id} is inside `, h("b", { translate: "no" }, around.id), ", so it mixes only with what lies below it in there."),
    viewGalleryBody(pop, groups, { placeholder: isBlend ? null : "Search effects…", about: isBlend ? "Point at one to see it on the picture." : "Point at one to see it on the picture, click it to add it.", none: "The list of effects is not there yet." }))];
}
const BLEND_ABOUT = {
  normal: "Covers what lies below.", multiply: "Darkens, as two slides on one lamp. White disappears.", screen: "Brightens, as two lamps on one wall. Black disappears.", overlay: "Makes dark parts darker and light ones lighter.", darken: "Keeps whichever is darker.", lighten: "Keeps whichever is lighter.",
  "color-dodge": "Brightens strongly, up to white.", "color-burn": "Darkens strongly, up to black.", "hard-light": "As a hard lamp in the colours of this layer.", "soft-light": "As a soft lamp in the colours of this layer.", difference: "Shows how far apart the colours are.", exclusion: "As difference, but softer.",
  hue: "Takes only the hue of this layer.", saturation: "Takes only how strong its colours are.", color: "Takes hue and strength, and keeps the light below.", luminosity: "Takes only how light it is.", add: "Adds the light of both. Good for glows and sparks.",
};
