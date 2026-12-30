"use strict";

// ---------- While something is dragged, the page puts the picture together itself: what lies below, the thing alone, what
// lies above. Three pictures are fetched once; after that every frame of the screen costs nothing but drawing.

let gesture = 0;
const easel = $("layers").getContext("2d", { alpha: false });
/** The path that hides an element for a trial. */
const hidePath = box => { const item = itemOfBox(box), { base, over } = homeOf(item); return `${over ?? base}/hidden`; };
/** Whether the page can move these boxes by itself: only whole layers beside each other, with nothing that depends on what is below. */
function canCompose(boxes) {
  const tops = S.boxes.all.filter(box => box.parent == null), order = boxes.map(box => tops.indexOf(box)).sort((a, b) => a - b), time = lineScene(S.boxes.scene), out = output();
  if (S.boxes.key !== wantedBoxes().key || order[0] < 0 || order.some((n, i) => i && n !== order[i - 1] + 1) || sharpArea()) return null;
  if (S.boxes.all.some(box => box.seen && (box.kind === "cover" || read(itemOfBox(box), "blend") != null))) return null;
  // During a transition a scene is drawn as a whole.
  const join = time && joinOf(sceneCut(time.id));
  if (join && S.t < join.at + join.length + 1e-6) return null;
  // What hangs out of the picture is cut off, so its rest would be missing when it comes in.
  const { l, t, r, b } = boundsOf(boxes.flatMap(box => cornersOf(lookOf(box))));
  if (l < -1 || t < -1 || r > out.w + 1 || b > out.h + 1) return null;
  return { below: tops.slice(0, order[0]), own: order.map(n => tops[n]), above: tops.slice(order.at(-1) + 1) };
}
/** Fetches the three pictures for a drag. Until they are there, the server draws as before. */
async function beginCompose(boxes) {
  const parts = canCompose(boxes), comp = S.comp = { gesture, isReady: false, from: boxes.map(box => new DOMMatrix(box.matrix)), boxes };
  if (!parts) return;
  const hide = boxes => boxes.map(box => ({ op: "set", path: hidePath(box), value: true })), w = liveWidth(), body = { output: S.out, t: S.t, w };
  const get = async (ops, clear) => { const answer = await fetch("/api/draft", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ ...body, ops, ...(clear && { clear }) }) }); if (!answer.ok) throw new Error("no picture"); return createImageBitmap(await answer.blob()); };
  try {
    const [below, own, above] = await Promise.all([get(hide([...parts.own, ...parts.above])), get(hide([...parts.below, ...parts.above]), true), parts.above.some(box => box.seen) ? get(hide([...parts.below, ...parts.own]), true) : null]);
    if (S.comp !== comp || !S.isDragging) return;
    Object.assign(comp, { below, own, above, isReady: true });
    if (comp.last) paint();
  } catch { /* the server goes on drawing */ }
}
/** Draws the thing at its new place, or says that the server has to do it. */
function composeAt(to) {
  const { comp } = S, box = comp?.boxes[0];
  if (!comp?.isReady || comp.gesture !== gesture) return false;
  const kx = to.w / (box.w || 1), ky = to.h / (box.h || 1), isSized = Math.abs(kx - 1) > 1e-3 || Math.abs(ky - 1) > 1e-3;
  // A box that gets another size is laid out anew; only a picture that keeps its shape is the same picture, larger.
  if (isSized && (comp.boxes.length > 1 || !["image", "svg", "video"].includes(box.kind) || Math.abs(kx - ky) > 0.02 || (read(itemOfBox(box), "radius") ?? 0) > 0)) { hideCompose(); return false; }
  const size = isSized ? new DOMMatrix().translate(to.x, to.y).scale(kx, ky).translate(-box.x, -box.y) : new DOMMatrix();
  comp.last = to.matrix.multiply(size).multiply(comp.from[0].inverse());
  drawCompose();
  return true;
}
function drawCompose() {
  const { comp } = S, { below, own, above, last } = comp, canvas = easel.canvas, k = below.width / output().w;
  if (canvas.width !== below.width || canvas.height !== below.height) { canvas.width = below.width; canvas.height = below.height; }
  easel.setTransform(1, 0, 0, 1, 0, 0);
  easel.drawImage(below, 0, 0);
  easel.setTransform(new DOMMatrix().scale(k).multiply(last).scale(1 / k));
  easel.imageSmoothingQuality = "high";
  easel.drawImage(own, 0, 0);
  easel.setTransform(1, 0, 0, 1, 0, 0);
  if (above) easel.drawImage(above, 0, 0);
  comp.count = (comp.count ?? 0) + 1;
  if (canvas.hidden) { canvas.hidden = false; comp.isShown = true; wantedOps = null; }
}
const hideCompose = () => { $("layers").hidden = true; if (S.comp) S.comp.isShown = false; };
/** The real picture is there, or the drag was given up. */
function endCompose() {
  hideCompose();
  for (const picture of [S.comp?.below, S.comp?.own, S.comp?.above]) picture?.close();
  S.comp = null;
}
/** Shows a change while something is dragged: put together here if possible, or else drawn by the server. */
function showLiveAt(boxes, to, make) {
  if (!S.isDragging) return tryLive(make);
  if (S.comp?.gesture !== gesture) { if (S.comp) endCompose(); beginCompose(boxes); }
  if (composeAt(to)) { S.isLive = true; S.hold = false; return; }
  tryLive(make);
}
