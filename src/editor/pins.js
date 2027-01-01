"use strict";

// ---------- On a surface: an element that lies on a billboard, a screen or a wall in a video, and goes along with it in perspective.
// Its corners are marked once, in a frame of the file; the program follows them from there. Without corners it hangs in the room
// where it stands itself, and goes along with the background.

Object.assign(S, {
  /** A video that was chosen and has no corners yet: the element, and the video as `clip/id` or `video/id`. */
  pinWant: null,
  /** What a pointer or the arrow keys are changing: the element, the corners, and which of them. */
  pinDrag: null,
});

/** Inside of a group the group is pinned, and what holds clips or blurs what lies below has nothing to be pinned with. */
const canBePinned = item => canHaveEffects(item) && !["clip", "captions"].includes(read(item, "kind")) && !(boxOf(item) && parentOf(boxOf(item))) && (isObject(read(item, "pin")) || pinTargets(item).length > 0);

/** The videos on which an element can lie, each with its name in `pin`. */
function pinTargets(item) {
  const found = [], isFilm = item.source === "film", home = lineScene(item.scene);
  if (!isFilm) for (const clip of list(home?.clips)) found.push({ key: "clip", id: clip.id });
  const walk = bars => { for (const bar of list(bars)) { if (bar.kind === "video" && bar.id !== item.id) found.push({ key: "video", id: bar.id, source: bar.source }); walk(bar.inside); } };
  walk(isFilm ? S.line?.elements : home?.elements);
  return found;
}
/** The video as a focus has it: its file, and which second of it shows when. */
function pinVideo(item, { key, id, source }) {
  if (key === "video") return steerOfElement(item.source === "film" ? ofFilm(id) : ofScene(item.scene, id, source));
  const path = `script/scenes/${item.scene}/clips/${id}`, clip = pick(at(path));
  return isObject(clip) ? steerOfClip({ kind: "clip", id, scene: item.scene }, path, clip) : null;
}
const isSquare = ([a, b, c, d]) => [[a, b, c], [b, c, d], [c, d, a], [d, a, b]].every(([p, q, r]) => (q[0] - p[0]) * (r[1] - q[1]) - (q[1] - p[1]) * (r[0] - q[0]) > 1e-6);
const cornersOfBox = ([x, y, w, high]) => [[x, y], [ms(x + w), y], [ms(x + w), ms(y + high)], [x, ms(y + high)]];
const CORNER_NAMES = ["Top left", "Top right", "Bottom right", "Bottom left"];
/** Finer than the other marks: an edge that is a little off is seen at once. */
const share4 = n => Math.round(clamp(n, 0, 1) * 10000) / 10000;

function viewPinPart(item) {
  const own = read(item, "pin"), pin = isObject(own) ? own : null, targets = pinTargets(item), name = barKey(item), nameOn = on => `${on.key}/${on.id}`;
  const written = pin && (pin.clip != null ? { key: "clip", id: pin.clip } : { key: "video", id: pin.video }), wanted = S.pinWant?.item === name ? targets.find(on => nameOn(on) === S.pinWant.on) : null;
  const target = wanted ?? (written && (targets.find(on => nameOn(on) === nameOn(written)) ?? written)), how = target && pinVideo(item, target);
  const prop = steerProp(`${homeOf(item).over && S.scope === "scene" ? homeOf(item).over : homeOf(item).base}/pin`, () => read(item, "pin"), value => writes(item, { pin: value }), null);
  const send = (change, label, base) => sendSteer({ ...prop, ops: () => prop.ops(change(prop.get())) }, change, label, base);
  const choose = on => {
    S.pinWant = on && on !== (written && nameOn(written)) ? { item: name, on } : null;
    if (!on && pin) send(() => undefined, "Take it out of the video");
    render();
  };
  const kind = read(item, "kind"), usual = kind === "text" ? "contain" : "fill", told = item.source === "film" ? `script/elements/${item.id}` : `script/scenes/${item.scene}/elements/${item.id}`, isLaid = pin && !wanted, isHung = isLaid && !pin.corners, t = how && ms(fileTime(how));
  const hang = () => { S.pinWant = null; send(() => ({ [target.key]: target.id, ...(isHung && pin.by && { by: pin.by }), at: t }), "Hang it in the room"); };
  return part("pin", "In a video", [
    choiceField("Lies on", target ? nameOn(target) : "", [["", "Nothing"], ...targets.map(on => [nameOn(on), `${on.key === "clip" ? "Clip" : "Video"} ${on.id}`])], choose),
    how && switchField("How", isHung ? "room" : "surface", [["surface", "On a surface", "It lies on something flat and takes its perspective"], ["room", "In the room", "It hangs where it stands now, and goes along with the background while the camera moves"]], way => { if (way === "room") return hang(); S.pinWant = { item: name, on: nameOn(target) }; render(); }),
    isHung && h("p", { key: "hung", class: "soft" }, `It stands in its own place at ${+pin.at.toFixed(2)} s of the file, and goes along with the room from there. `, Math.abs(pin.at - t) > 0.6 / fps() && h("button", { class: "link", title: "It stands in its own place at the moment under the playhead instead", onclick: hang }, "Hang it here instead")),
    how && !isHung && viewPinStage(item, name, how, isLaid ? pin : null, (corners, at, base) => {
      S.pinWant = null;
      const { clip, video, by, ...rest } = pin ?? {};
      return send(now => ({ ...rest, ...(isLaid && !isHung && isObject(now) && now), [target.key]: target.id, corners, at }), "Mark the surface", base);
    }),
    isLaid && !isHung && switchField("Shape", pin.fit ?? usual, [["fill", "Covers it", "Stretched until it covers the whole surface"], ["contain", "Keeps its shape", "As large as fits, without being stretched"]], fit => send(now => { const { fit: _, ...rest } = now; return fit === usual ? rest : { ...rest, fit }; }, "Change how it lies there")),
    isLaid && !isHung && h("div", { key: "size", class: "sizeline" }, shareSlider(`${prop.path}#size`, "Size", { value: pin.size, start: 1, look: () => prop.get()?.size, ops: size => { const { size: _, ...rest } = prop.get(); return prop.ops(size == null || size === 1 ? rest : { ...rest, size }); }, usual: undefined, text: size => `${percent(size ?? 1)}%`, about: "How much of the surface it takes. Double click for all of it." })),
    isLaid && !isHung && typedFault(`${prop.path}#size`),
    pin && viewFaults(({ message, code }) => code === "surface-lost" && message.startsWith(`${told}: `)),
    isLooking() && pin && h("p", { key: "looking", class: "lookingat soft", role: "status" }, h("progress", { "aria-hidden": "true" }), isHung ? "Following the room…" : "Following the surface…")],
  target && h("span", { class: "soft" }, target.id));
}

/** A frame of the file with the corners of the surface on it. */
function viewPinStage(item, name, how, pin, end) {
  const key = `${name}/pin`, asset = assetOf(how.src), aspect = (asset?.size?.[0] ?? 16) / (asset?.size?.[1] ?? 9), wanted = fileTime(how);
  if (how.src) wantFrame(key, how.src, wanted, false, true);
  const seen = seenOn(key, how.src), t = seen?.t ?? wanted, drag = S.pinDrag?.item === name ? S.pinDrag : null, corners = drag?.corners ?? pin?.corners ?? null, isElsewhere = !drag && pin != null && Math.abs(pin.at - t) > 0.6 / fps();
  const shareAt = (stage, e) => { const area = stage.getBoundingClientRect(); return [share4((e.clientX - area.left) / area.width), share4((e.clientY - area.top) / area.height)]; };
  const put = (corners, i, base, timer) => { S.pinDrag = { item: name, corners, i, base, timer }; render(); };
  const done = () => {
    const now = S.pinDrag;
    if (!now) return;
    clearTimeout(now.timer);
    S.pinDrag = null;
    if (isSquare(now.corners)) return end(now.corners, t, now.base);
    toast("The corners have to keep their order: top left, top right, bottom right, bottom left.");
    render();
  };
  const cancel = () => { clearTimeout(S.pinDrag?.timer); S.pinDrag = null; render(); };
  // A box to begin with, whose corners are then drawn to those of the surface.
  const press = e => {
    if (e.button || !seen?.url || corners) return;
    const stage = e.currentTarget, from = shareAt(stage, e), base = S.film.revision;
    e.preventDefault();
    follow(e, { isFree: true, move: ({ e }) => put(cornersOfBox(boxBetween(from, shareAt(stage, e))), null, base), end: done, cancel });
  };
  const pressCorner = i => e => {
    if (e.button || isElsewhere) return;
    const stage = e.currentTarget.parentNode, base = S.film.revision, before = corners;
    e.preventDefault(); e.stopPropagation();
    e.currentTarget.focus({ preventScroll: true });
    follow(e, { isFree: true, move: ({ e }) => put(before.map((corner, n) => n === i ? shareAt(stage, e) : corner), i, base), end: done, cancel });
  };
  const keysOf = i => e => {
    const by = ARROWS[e.key];
    if (e.ctrlKey || e.metaKey || e.altKey || isElsewhere) return;
    if (e.key === "Escape" && drag?.timer) { e.preventDefault(); e.stopPropagation(); return cancel(); }
    if (!by) return;
    e.preventDefault(); e.stopPropagation();
    clearTimeout(drag?.timer);
    const step = e.shiftKey ? 0.01 : 0.001, next = corners.map((corner, n) => n === i ? corner.map((n, axis) => share4(n + by[axis] * step * (axis ? aspect : 1))) : corner);
    put(next, i, drag?.base ?? S.film.revision, setTimeout(done, 700));
  };
  const lens = drag?.i != null && !drag.timer && corners[drag.i];
  return [h("div", { key: "stage", id: "pin-stage", class: "stageframe", role: "group", "aria-label": "Corners of the surface", "data-far": isElsewhere, "aria-describedby": "pin-stage-how", style: `aspect-ratio:${aspect};max-width:${Math.round(260 * aspect)}px;${seen?.url ? `background-image:url(${seen.url})` : ""}`, onpointerdown: press },
      !seen && h("span", { key: "wait", class: "soft", role: "status" }, how.src ? "Reading the frame…" : "It has no file yet."),
      corners && h("svg", { key: "quad", viewBox: "0 0 1 1", preserveAspectRatio: "none", "aria-hidden": "true" }, h("polygon", { points: corners.map(([x, y]) => `${x},${y}`).join(" ") })),
      corners && !isElsewhere && corners.map(([x, y], i) => h("button", { key: `c${i}`, class: "pincorner", role: "slider", "aria-label": CORNER_NAMES[i], "aria-valuetext": pointText([x, y]), "aria-valuenow": String(percent(x)), "aria-valuemin": "0", "aria-valuemax": "100", title: `${CORNER_NAMES[i]}. Arrow keys move it a little.`, style: `left:${x * 100}%;top:${y * 100}%`, onpointerdown: pressCorner(i), onkeydown: keysOf(i), onblur: () => S.pinDrag?.timer && done() })),
      lens && seen?.url && h("i", { key: "lens", class: "pinlens", "aria-hidden": "true", style: `${lens[0] < 0.5 ? "right" : "left"}:6px;${lens[1] < 0.5 ? "bottom" : "top"}:6px;background-image:url(${seen.url});background-size:${640}px ${Math.round(640 / aspect)}px;background-position:${40 - lens[0] * 640}px ${40 - lens[1] * 640 / aspect}px` })),
    h("div", { key: "how", class: "stagehow soft" }, h("p", { id: "pin-stage-how" }, seen?.error ? h("span", { class: "fault" }, seen.error) : !corners ? "Draw a box over the surface, where all of it is seen and sharp." : isElsewhere ? "The corners were marked at another moment." : "Drag each corner exactly onto that of the surface."),
      h("span", { class: "num", title: "Second of the file that is shown. It follows the playhead." }, `${t.toFixed(2)} s`)),
    isElsewhere && h("p", { key: "at", class: "soft" }, `Marked at ${+pin.at.toFixed(2)} s of the file. `, goToSecond(how)(pin.at), " ", h("button", { class: "link", title: "Then draw the corners to where they are now", onclick: () => put(pin.corners, null, S.film.revision) }, "Mark them here instead"))];
}
