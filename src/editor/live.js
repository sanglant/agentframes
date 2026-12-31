"use strict";

// ---------- The real picture while something is being changed. The server draws the film as it would be; nothing is written.

/** The film with operations that are not written, as a picture or as boxes. `base` is the revision they were made for: if it has
 *  changed since and they no longer fit, nothing comes back. */
async function askDraft(body) {
  const answer = await fetch("/api/draft", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ base: S.film.revision, ...body }) });
  return answer.status === 200 ? answer : null;
}
let isAsking_ = false, wantedOps = null, liveRound = 0, liveUrl = null, triedCount = 0;
/** Shows the film with these operations. One request at a time, always with the newest values. */
function tryLive(make) {
  if (S.mode !== "montage" || S.playing || !S.film || !total() || S.broken) return;
  let ops = null;
  // Values that cannot be written yet, such as half a number, leave the picture as it is.
  try { ops = make(); } catch { return; }
  if (!ops) return;
  S.isLive = true;
  S.hold = false;
  triedCount++;
  wantedOps = { ops, base: S.film.revision };
  askLive();
}
const liveWidth = () => Math.min(output()?.w || 1920, 1280, Math.ceil(($("frame").clientWidth || 960) * devicePixelRatio / 160) * 160);
async function askLive() {
  if (isAsking_ || !wantedOps) return;
  isAsking_ = true;
  const round = liveRound, body = { output: S.out, t: S.t, ...wantedOps }, send = more => askDraft({ ...body, ...more });
  wantedOps = null;
  try {
    const area = sharpArea(), answer = await send(area ? { w: area.px, area: areaText(area) } : { w: liveWidth() });
    if (answer) {
      const url = URL.createObjectURL(await answer.blob());
      if (round === liveRound) await (area ? showSharp(url, area) : showLive(url)); else URL.revokeObjectURL(url);
    }
    // A text changes its own height, and in a column the place of others.
    if (round === liveRound && (S.writing || S.ghost?.isText) && !S.trial) {
      const told = await send({ boxes: true });
      if (told && round === liveRound) followBoxes((await told.json()).elements);
    }
  } catch { /* the last picture stays */ }
  isAsking_ = false;
  askLive();
}
async function showLive(url) {
  const old = liveUrl;
  $("still").src = liveUrl = url;
  await $("still").decode().catch(() => {});
  if (old) URL.revokeObjectURL(old);
  if ($("still").hidden) render();
}
function followBoxes(all) {
  if (S.writing) { S.boxes = { ...S.boxes, all: all.map(box => markEnded(box, S.boxes.scene)) }; return render(); }
  const own = S.ghost && all.find(box => barKey(itemOfBox(box)) === S.ghost.key);
  if (own && !S.ghost.isDone) { S.ghost.to = { ...S.ghost.to, h: own.h }; paint(); }
}
/** Ends the trial: `isKept` leaves the picture until the server has drawn the film with the change. */
function endLive(isKept) {
  if (!S.isLive || isKept) return;
  endCompose();
  S.isLive = false;
  wantedOps = null;
  liveRound++;
  if (S.isSharp) { hideSharp(); setTimeout(wantPicture); }
  if (stillUrl) $("still").src = stillUrl;
  if (liveUrl) { const old = liveUrl; liveUrl = null; setTimeout(URL.revokeObjectURL, 1000, old); }
}
/** The picture of the written film has come. */
function closeLive() {
  endCompose();
  S.isLive = false;
  wantedOps = null;
  liveRound++;
  if (liveUrl) { const old = liveUrl; liveUrl = null; setTimeout(URL.revokeObjectURL, 1000, old); }
}
/** After an edit that was refused the picture of the film that is there comes back. */
const settleLive = () => { if (S.isLive && !S.busy && !S.isDragging && !S.writing && ![...S.drafts.values()].some(draft => draft.state !== "refused" && draft.state !== "clash") && S.picture.key === wantedPicture().key) endLive(false); };

/** The operations of everything that is typed but not saved yet. */
const draftOps = () => [...S.drafts.values()].filter(draft => draft.value !== INVALID && !draft.isGone && draft.state !== "clash").flatMap(draft => draft.ops ? draft.ops(draft.value) : [draft.value === undefined ? { op: "remove", path: draft.path } : { op: "set", path: draft.path, value: draft.value }]);
/** The operations of the move that is being tried on the picture. */
const trialOps = item => { const model = trialModel(item); return motionWrites(item, motionJson(model), isPlaced(model)); };

// ---------- Writing on the picture in the letters of the film

const fonts = new Map();
/** Loads a font of the film for the page. */
function fontFor(name) {
  const token = pick(S.film.template.tokens?.fonts?.[name]), src = typeof token === "string" ? token : token?.src, key = `${src}|${assetOf(src)?.bytes ?? ""}`;
  if (!src) return null;
  if (!fonts.has(key)) {
    const family = `film-${fonts.size + 1}`, face = new FontFace(family, `url("/api/font?name=${encodeURIComponent(name)}")`, { weight: "1 1000" }), own = { family, state: "loading" };
    fonts.set(key, own);
    face.load().then(() => { document.fonts.add(face); own.state = "ready"; render(); }, () => { own.state = "missing"; render(); });
  }
  const own = fonts.get(key);
  return { ...own, weight: token?.wght };
}
/** How the letters of a text element look, in CSS for a scale of the picture. */
function lettersOf(item, k) {
  const style = S.film.template.tokens?.text?.[read(item, "style")] ?? {}, font = fontFor(pick(style.font)), tokens = S.film.template.tokens?.colors ?? {}, name = read(item, "color") ?? pick(style.color), paint = typeof name === "string" ? HEX.test(name) ? name : pick(tokens[name]) : null;
  if (font?.state !== "ready") return null;
  return `font:${font.weight ?? 400} ${(pick(style.size) ?? 40) * k}px/${pick(style.line_height) ?? 1.2} "${font.family}";${font.weight ? `font-variation-settings:"wght" ${font.weight};` : ""}letter-spacing:${(pick(style.spacing) ?? 0) * k}px;text-transform:${pick(style.case) === "upper" ? "uppercase" : "none"};text-align:${read(item, "align") ?? "left"};color:${paint ?? "inherit"}`;
}
/** While someone writes, the film shows everything but this text; the field stands in its place. */
function writeLive() {
  const { item, now, text } = S.writing;
  tryLive(() => { const words = wordsOf(item), typed = now ?? text; return [...(words && typed !== text ? [{ op: "set", path: words.path, value: words.make(typed) }] : []), ...writes(item, { color: "#00000000" })]; });
}
