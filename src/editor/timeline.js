"use strict";

// ---------- Timeline: one lane per layer of the film, the layers of each scene in its stretch, then clips, voice and sounds.

let LABEL = 244;
const RULER = 24, TALL = 36, LOW = 24;
const KIND_ICON = { text: "text", image: "image", svg: "image", video: "video", rect: "rect", clip: "video", group: "group", repeat: "group", captions: "caption", path: "shape", radials: "rect", ellipse: "ellipse", cover: "cover", adjust: "effect" };

const room = () => Math.max(200, S.view.w - LABEL);
const fitZoom = () => (room() - 28) / Math.max(total(), 0.1);
const zoom = () => S.zoom == null ? fitZoom() : S.zoom;
const LARGEST_ZOOM = 400;

function setZoom(next, clientX) {
  const wide = wideRate();
  if (wide) return zoomRate(wide, next / zoom(), clientX);
  const lanes = $("lanes"), box = lanes?.getBoundingClientRect(), old = zoom(), least = Math.min(fitZoom(), LARGEST_ZOOM);
  const pin = clientX == null ? clamp(S.t * old - lanes.scrollLeft, 0, room()) : clientX - box.left - LABEL, t = (lanes.scrollLeft + pin) / old;
  S.zoom = next <= least * 1.001 ? null : Math.min(next, LARGEST_ZOOM);
  draw();
  lanes.scrollLeft = t * zoom() - pin;
  S.view.x = lanes.scrollLeft;
  paint();
}

const barKey = item => `${item.scene ?? ""}/${item.kind}/${item.id}`;

/** The clips of a scene one after the other, as they would be with these values. */
function layClips(scene, clips) {
  const ends = {};
  return clips.map(clip => {
    const start = ends[clip.slot] ?? 0, from = clip.in ?? 0, end = clip.out != null ? start + Math.max(0, lastsFor(pick(clip.speed), from, clip.out)) : scene.to - scene.from;
    ends[clip.slot] = end;
    return { ...clip, in: from, from: scene.from + start, to: Math.min(scene.from + end, scene.to) };
  });
}

/** What the timeline shows: the server's answer with the change that a pointer is making right now. */
function shownLine() {
  const line = S.line, live = S.live;
  if (!line || !live) return line;
  let by = 0;
  const lived = (item, bar) => ({ ...bar, ...live.bars?.[barKey(item)] });
  const moved = bar => by && bar ? { ...bar, from: bar.from + by, to: bar.to + by } : bar;
  const shown = line.scenes.map(scene => {
    const own = by, longer = live.scene?.id === scene.id ? live.scene.seconds - (scene.to - scene.from) : 0, end = scene.to;
    const grown = bar => longer && bar ? { ...bar, to: bar.to >= end - 1e-3 || bar.to > end + longer ? end + longer : bar.to } : bar;
    const next = { ...moved(scene), to: scene.to + own + longer };
    next.elements = scene.elements.map(bar => moved(grown(lived(ofScene(scene.id, bar.id, bar.source), bar))));
    next.clips = (live.clips?.scene === scene.id ? layClips({ ...scene, to: scene.to + Math.max(0, longer) }, live.clips.all) : scene.clips).map(grown).map(moved);
    next.voice = scene.voice && moved(lived({ kind: "voice", id: "voice", scene: scene.id }, scene.voice));
    by += longer;
    return next;
  });
  return { ...line, scenes: shown, seconds: line.seconds + by, elements: line.elements.map(bar => lived(ofFilm(bar.id), bar)), audio: line.audio.map(bar => lived({ kind: "audio", id: bar.id }, bar)) };
}

// ---------- Small pictures and waves. The newest wish first, a few at a time.

const small = new Map(), tries = new Map(), wishes = [];
let running = 0;
function wish(key, get) {
  if (small.has(key)) return small.get(key).value;
  small.set(key, { value: null });
  wishes.push({ key, get });
  if (wishes.length > 160) small.delete(wishes.shift().key);
  grant();
  return null;
}
function grant() {
  while (running < 3 && wishes.length) {
    const { key, get } = wishes.pop();
    running++;
    // What could not be made is asked for again, a few times.
    const failed = () => { const n = (tries.get(key) ?? 0) + 1; tries.set(key, n); small.set(key, { value: null }); if (n < 4) setTimeout(() => { small.delete(key); render(); }, 1500 * n); };
    get().then(value => value == null ? failed() : small.set(key, { value }), failed).finally(() => { running--; paint(); grant(); });
  }
}
function thumbHow(src, t, w) {
  const asset = assetOf(src), at = Math.min(t, Math.max(0, (asset?.seconds ?? 0) - 0.1)).toFixed(2);
  return { key: `${src}|${asset?.bytes}|${at}|${w}`, get: async () => { const answer = await fetch(`/api/thumb?src=${encodeURIComponent(src)}&t=${at}&w=${w}`); return answer.ok ? URL.createObjectURL(await answer.blob()) : null; } };
}
const thumbOf = (src, t = 0, w = 160) => { const { key, get } = thumbHow(src, t, w); return wish(key, get); };
/** Seconds of a file between the pictures along it, when so many pass in each. The same ones serve again when a clip is trimmed. */
const thumbStep = seconds => [0.05, 0.1, 0.25, 0.5, 1, 2, 4, 8, 15, 30, 60, 120].find(step => step >= seconds) ?? 300;
const peaksOf = src => wish(`peaks|${src}|${assetOf(src)?.bytes}`, async () => (await api(`/api/peaks?src=${encodeURIComponent(src)}&n=${clamp(Math.round((assetOf(src)?.seconds ?? 10) * 25), 200, 6000)}`)).peaks);

const waves = new Map();
function wavePath(src, from, seconds, isLoop, volume = 0, speed) {
  const peaks = peaksOf(src), length = assetOf(src)?.seconds;
  if (!peaks || !length || !(seconds > 0)) return null;
  const key = [src, assetOf(src).bytes, from.toFixed(2), seconds.toFixed(2), isLoop, volume, paceOf(speed) ? JSON.stringify(speed) : ""].join("|");
  if (waves.has(key)) return waves.get(key);
  const n = clamp(Math.ceil(seconds * 25), 40, 1500), gain = 10 ** (volume / 20) / Math.max(0.2, ...peaks), top = [], round = lastsFor(speed, from, length);
  for (let i = 0; i <= n; i++) {
    const t = i / n * seconds, own = fileAfter(speed, from, isLoop && round > 0 ? t % round : t), j = Math.floor(own / length * peaks.length);
    top.push(Math.min(1, (peaks[j] ?? 0) * gain));
  }
  const path = `M0 50${top.map((v, i) => `L${(i / n * 1000).toFixed(1)} ${(50 - v * 48).toFixed(1)}`).join("")}${top.map((v, i) => `L${(1000 - i / n * 1000).toFixed(1)} ${(50 + top[n - i] * 48).toFixed(1)}`).join("")}Z`;
  if (waves.size > 300) waves.clear();
  waves.set(key, path);
  return path;
}
const viewWave = (src, from, seconds, isLoop, volume, speed) => {
  const d = wavePath(src, from, seconds, isLoop, volume, speed);
  return h("svg", { key: "wave", class: "wave", viewBox: "0 0 1000 100", preserveAspectRatio: "none", "aria-hidden": "true" }, d && h("path", { d }));
};

/** Pictures of a video along its bar, at times that stay the same while the bar moves. */
function viewTiles(src, kind, inAt, from, to, height, speed) {
  const asset = assetOf(src), [w, hgt] = asset?.size ?? [16, 9], wide = clamp(height * w / hgt, 24, 140), pps = zoom(), width = (to - from) * pps;
  if (kind !== "video") { const url = thumbOf(src); return h("div", { key: "tiles", class: "tiles" }, h("i", { style: `left:0;width:${wide}px;${url ? `background-image:url(${url})` : ""}` })); }
  // Seconds of the file in one of them.
  const passes = (fileAfter(speed, inAt, to - from) - inAt) / Math.max(to - from, 1e-3) * wide / pps, each = thumbStep(passes), tiles = [];
  const left = from * pps, first = Math.max(0, Math.floor((S.view.x - left - wide) / wide)), last = Math.min(Math.ceil(width / wide), Math.ceil((S.view.x + room() - left) / wide));
  for (let i = first; i < last; i++) {
    const t = Math.round(fileAfter(speed, inAt, (i + 0.5) * wide / pps) / each) * each, url = thumbOf(src, t);
    tiles.push(h("i", { key: i, style: `left:${(i * wide).toFixed(1)}px;width:${Math.ceil(wide)}px;${url ? `background-image:url(${url})` : ""}` }));
  }
  return h("div", { key: "tiles", class: "tiles" }, tiles);
}

// ---------- Drags. Every one ends in a single edit.

/** The times that things stick to: the playhead, cuts between scenes, and the ends of all other bars. */
function edges(except) {
  const found = [0, S.t, total(), ...markers().map(marker => marker.at), ...beatEdges()];
  for (const scene of S.line.scenes) {
    if (except !== `scene/${scene.id}`) found.push(scene.to);
    for (const bar of scene.elements) if (barKey(ofScene(scene.id, bar.id)) !== except && bar.timed) found.push(bar.from, bar.to);
    for (const clip of scene.clips) if (barKey({ kind: "clip", id: clip.id, scene: scene.id }) !== except) found.push(clip.from, clip.to);
    if (scene.voice && `${scene.id}/voice/voice` !== except) found.push(scene.voice.from, scene.voice.to);
  }
  for (const bar of S.line.elements) if (barKey(ofFilm(bar.id)) !== except) found.push(bar.from, bar.to);
  for (const bar of S.line.audio) if (`/audio/${bar.id}` !== except && bar.from != null) found.push(bar.from, bar.to);
  return found;
}
/** The same for the end of a scene. What moves along with it is no edge. */
function edgesBefore(scene) {
  const home = lineScene(scene), own = [...S.line.scenes.filter(other => other.to < home.to - 1e-3).map(other => other.to), ...home.elements.filter(bar => bar.timed).flatMap(bar => [bar.from, bar.to]), ...home.clips.map(clip => clip.from), ...(home.voice ? [home.voice.from, home.voice.to] : [])];
  return [0, S.t, ...markers().map(marker => marker.at), ...beatEdges(), ...own, ...[...S.line.elements, ...S.line.audio].filter(bar => bar.from != null).flatMap(bar => [bar.from, bar.to]).filter(t => Math.abs(t - total()) > 1e-3)].filter(t => t > home.from + 1e-3 && Math.abs(t - home.to) > 1e-3);
}
/** How far to move so that one of these times meets an edge, or else a frame. A beat holds only where nothing else is as near. */
function stick(times, sticky, e) {
  if (S.isSnapping && !e.altKey) {
    const off = near => Math.abs(near.by) * zoom() + (beatHold.at.has(near.edge) ? 4 : 0), reach = near => beatHold.at.has(near.edge) ? beatHold.reach + 4 : 8;
    const near = times.flatMap(t => sticky.map(edge => ({ by: edge - t, edge }))).filter(near => off(near) <= reach(near)).sort((a, b) => off(a) - off(b))[0];
    if (near) return { by: near.by, guide: near.edge };
  }
  return { by: onFrame(times[0]) - times[0], guide: null };
}
const short = t => { const m = Math.floor(t / 60 + 1e-6), s = t - m * 60; return `${m}:${s.toFixed(2).padStart(5, "0")}`; };

/** Which layer the pointer is over, and what would lie directly below something dropped there. */
function spotAt(clientX, clientY, moment) {
  const lanes = $("lanes"), box = lanes.getBoundingClientRect();
  if (clientX < box.left || clientX > box.right || clientY < box.top || clientY > box.bottom) return null;
  const t = moment ?? clamp((clientX - box.left - LABEL + lanes.scrollLeft) / zoom(), 0, total());
  const lane = [...lanes.querySelectorAll(".lane[data-section]")].filter(lane => !lane.classList.contains("stuck") || clientY >= lane.getBoundingClientRect().top)
    .sort((a, b) => b.classList.contains("stuck") - a.classList.contains("stuck")).find(lane => { const own = lane.getBoundingClientRect(); return clientY >= own.top && clientY < own.bottom; });
  if (!lane) return { t };
  const own = lane.getBoundingClientRect(), { section, id, n } = lane.dataset, isUpper = clientY < own.top + own.height / 2, scene = lineSceneAt(t);
  const y = top => top - box.top + lanes.scrollTop, row = { top: y(own.top), height: own.height };
  if (section === "film") {
    if (id == null) return { t, section, above: undefined, y: y(own.bottom), row };
    const stack = list(S.film.script.elements).map(idOf);
    return { t, section, above: isUpper ? id : stack[stack.indexOf(lane.dataset.low) - 1] ?? null, y: y(isUpper ? own.top : own.bottom), row };
  }
  if (section === "scene") {
    const stack = scene.elements, packs = packBars(stack), level = Math.min(Number(n), packs.length - 1), order = list(packs[level]).map(bar => stack.indexOf(bar));
    return { t, section, scene: scene.id, above: (isUpper || Number(n) > level ? stack[Math.max(...order)]?.id : stack[Math.min(...order) - 1]?.id) ?? null, y: y(isUpper ? own.top : own.bottom), row };
  }
  if (section === "clips") return { t, section, scene: scene.id, slot: slotsOf(scene)[Number(n)], row };
  return { t, section, scene: scene?.id, row };
}

/** The picture of a file that is there already and lies nearest to a second. */
function nearThumb(src, second) {
  const start = `${src}|`, all = [...small].filter(([key, { value }]) => value && key.startsWith(start)).map(([key, { value }]) => ({ value, off: Math.abs(Number(key.split("|").at(-2)) - second) }));
  return all.sort((a, b) => a.off - b.off)[0]?.value ?? null;
}
let isLookingUp = false, lookUp = null;
/** The picture at a second that a pointer is changing. Only the newest one is asked for, or many that nobody needs would be made. */
function thumbUnder(src, second) {
  lookUp = thumbHow(src, Math.round(second * 25) / 25, 240);
  const next = async () => {
    if (isLookingUp || !lookUp) return;
    const { key, get } = lookUp;
    lookUp = null;
    if (small.get(key)?.value) return;
    isLookingUp = true;
    const value = await get().catch(() => null);
    if (value) small.set(key, { value });
    isLookingUp = false;
    // The pointer may have stopped there.
    if (S.rateCard && value) { S.rateCard.url = nearThumb(src, S.rateCard.second); paint(); }
    next();
  };
  next();
  return nearThumb(src, second);
}
/** The frame with which a video begins or ends while that is dragged, beside the pointer. */
function showEdge(src, second, edge, e) {
  const last = edge === "to" ? Math.max(0, second - 1 / (assetOf(src)?.fps || 25)) : second;
  S.rateCard = { x: e.clientX, y: e.clientY, isVideo: true, second: last, url: thumbUnder(src, last), text: `${second.toFixed(2)} s of the file` };
}

function dragElement(e, item, edge) {
  const pps = zoom(), now = timesOfItem(item), key = barKey(item), sticky = edges(key), base = S.film.revision, { start, end, begin, stop } = now;
  const inAt = read(item, "in") ?? 0, speed = speedAt(item), isVideo = read(item, "kind") === "video", isLayout = !!homeOf(item).over || barsTo(item).length > 1, isAlways = now.from == null && now.to == null && !isVideo;
  const isNested = barsTo(item).length > 1, isOpen = now.to == null && !(isVideo && stop < end - 1e-3), frame = 1 / fps(), box = $("lanes").getBoundingClientRect();
  const others = !edge && S.more.length && isPicked(item) ? allPicked().filter(other => !isSame(other, item)).map(other => ({ other, now: timesOfItem(other) })).filter(({ now }) => now.from != null || now.to != null) : [];
  let next = { from: begin, to: stop }, spot = null, note = "", target = null;
  follow(e, {
    scroller: $("lanes"),
    click: () => e.shiftKey ? toggleMore(item) : choose(item),
    cancel: () => { S.live = S.rateCard = null; endLive(false); },
    move: ({ dx, dy, e }) => {
      let d = dx / pps, guide = null;
      if (edge) {
        const from = edge === "from", stuck = stick([(from ? begin : stop) + d], sticky, e);
        const least = from ? Math.max(start, isVideo ? begin - lastsFor(speed, 0, inAt) : start) : begin + frame, most = from ? stop - frame : Math.min(end, isVideo ? begin + leftIn(read(item, "src"), inAt, speed) : end);
        const t = clamp((from ? begin : stop) + d + stuck.by, least, most);
        next = from ? { from: t, to: stop } : { from: begin, to: t };
        guide = stuck.guide != null && Math.abs(stuck.guide - t) < 1e-6 ? stuck.guide : null;
        S.live = { bars: { [key]: { ...next, ...(from && isVideo && { in: fileAfter(speed, inAt, t - begin) }) } }, guide, tip: `${short(next.from)} – ${short(next.to)}, ${(next.to - next.from).toFixed(2)} s` };
        if (isVideo) showEdge(read(item, "src"), fileAfter(speed, inAt, t - begin), edge, e);
        tryLive(() => trimOps(item, edge, next[edge], now, inAt));
        return paint();
      }
      spot = Math.abs(dy) > 12 && !others.length ? spotAt(e.clientX, e.clientY) : null;
      if (isNested || !["film", "scene"].includes(spot?.section)) spot = null;
      const isSameList = !spot || spot.section === (item.source === "film" ? "film" : "scene") && (item.source === "film" || spot.scene === item.scene);
      if (isAlways) next = { from: begin, to: stop };
      else {
        const stuck = stick(isOpen ? [begin + d] : [begin + d, stop + d], sticky, e);
        d += stuck.by;
        guide = stuck.guide;
        const stays = isLayout || isOpen, least = stays || isSameList && item.source === "film" ? start : 0, most = stays ? end - frame : total() - (stop - begin);
        const from = clamp(begin + d, least, isOpen ? most : Math.max(least, Math.min(most, isLayout ? end - (stop - begin) : Infinity)));
        if (Math.abs(from - begin - d) > 1e-6) guide = null;
        next = { from, to: isOpen ? stop : from + stop - begin };
      }
      if (others.length) {
        const by = clamp(next.from - begin, Math.max(start - begin, ...others.map(({ now }) => now.start - now.begin)), Math.min(end - stop + (isOpen ? stop - begin - frame : 0), ...others.map(({ now }) => now.end - now.stop)));
        next = { from: begin + by, to: isOpen ? stop : stop + by };
        tryLive(() => [[item, now], ...others.map(({ other, now }) => [other, now])].flatMap(([one, now]) => moveOps(one, { from: now.begin + by, to: now.stop + by }, now)));
        S.live = { bars: Object.fromEntries([[key, next], ...others.map(({ other, now }) => [barKey(other), { from: now.begin + by, to: now.to == null ? now.stop : now.stop + by }])]), guide, tip: `${others.length + 1} layers, ${by >= 0 ? "+" : "−"}${Math.abs(by).toFixed(2)} s` };
        return paint();
      }
      const isOut = item.source !== "film" && !isLayout && (next.from < start - 1e-3 || next.to > end + 1e-3);
      // What fits into another scene belongs to that one; only what lies over a cut belongs to the film.
      target = isOut && spot?.section !== "film" ? S.line.scenes.find(scene => scene.id !== item.scene && next.from >= scene.from - 1e-3 && next.to <= scene.to + 1e-3)?.id ?? null : null;
      const leaves = item.source !== "film" && !isLayout && (spot?.section === "film" || isOut);
      note = target ? `into scene ${target}` : leaves ? "over the film" : item.source === "film" && spot?.section === "scene" ? `into scene ${spot.scene}` : isAlways ? "shows all the time; drag an end to change that" : "";
      S.live = { bars: { [key]: next }, lift: { key, dy }, guide, layer: spot && { y: spot.y }, tip: `${isAlways ? "" : `${short(next.from)} – ${short(next.to)}`}${note ? `${isAlways ? "" : ", "}${note}` : ""}` };
      S.live.at = { x: e.clientX - box.left, y: e.clientY - box.top };
      const above = spot?.section === "film" || spot?.section === "scene" ? spot.above : undefined;
      if (!isAlways || spot) tryLive(target ? () => intoScene(item, target, next, spot?.section === "scene" && spot.scene === target ? above : undefined) : leaves ? () => toFilm(item, { ...next, above: spot?.section === "film" ? above : undefined })
        : item.source === "film" && spot?.section === "scene" ? () => { const home = lineSceneAt(clamp(spot.t, next.from, next.to - frame)); return toScene(item, home.id, { ...next, above: home.id === spot.scene ? above : undefined }); } : () => [...(isAlways ? [] : moveOps(item, next, now)), ...(above !== undefined && above !== item.id ? layerOps(item, above) : [])]);
      paint();
    },
    end: () => {
      S.rateCard = null;
      if (S.live) { delete S.live.lift; delete S.live.layer; delete S.live.guide; delete S.live.tip; }
      const isMoved = Math.abs(next.from - begin) > 1e-3 || Math.abs(next.to - stop) > 1e-3;
      if (edge) return isMoved ? tryTo(() => trimOps(item, edge, next[edge], now, inAt), "Trim", null, base).then(done => done || (S.live = null)) : endLive(false);
      if (others.length) return isMoved ? tryTo(() => [[item, now, next], ...others.map(({ other, now }) => [other, now, { from: now.begin + next.from - begin, to: now.stop + next.from - begin }])].flatMap(([one, now, next]) => moveOps(one, next, now)), `Move ${others.length + 1} layers`, null, base) : (S.live = null, endLive(false));
      if (target) return tryTo(() => intoScene(item, target, next, spot?.section === "scene" && spot.scene === target ? spot.above : undefined), "Move into another scene", () => choose(ofScene(target, item.id)), base);
      if (item.source !== "film" && !isLayout && (spot?.section === "film" || next.from < start - 1e-3 || next.to > end + 1e-3))
        return tryTo(() => toFilm(item, { ...next, above: spot?.section === "film" ? spot.above : undefined }), "Show it over the film", () => choose(ofFilm(item.id)), base);
      if (item.source === "film" && spot?.section === "scene") {
        const home = lineSceneAt(clamp(spot.t, next.from, next.to - frame));
        return tryTo(() => toScene(item, home.id, { ...next, above: home.id === spot.scene ? spot.above : undefined }), "Put it into a scene", () => choose(ofScene(home.id, item.id)), base);
      }
      choose(item);
      const stack = stackOf(item), place = stack[stack.indexOf(item.id) - 1] ?? null, isLayered = spot && (item.source === "film" || spot.scene === item.scene) && spot.above !== undefined && spot.above !== item.id && spot.above !== place;
      if (!isMoved && !isLayered) { S.live = null; return endLive(false); }
      tryTo(() => [...(isMoved ? moveOps(item, next, now) : []), ...(isLayered ? layerOps(item, spot.above) : [])], isLayered ? "Change the layer" : "Move", null, base);
    },
  });
}
/** Moves an element of one scene into another one, to a time of the film. */
function intoScene(item, scene, { from, to }, above) {
  const home = lineScene(scene), now = timesOfItem(item), element = withWords(structuredClone(elementOf(item)), item.scene), { after, before } = above === undefined ? {} : ownPlace(scene, item.id, above);
  if (elementIn(sceneOf(scene).elements, item.id) || elementIn(S.film.template.layouts?.[pick(sceneOf(scene).layout)]?.elements, item.id)) throw new Error(`${scene} has a ${item.id} already. Rename one of them first.`);
  if (from - home.from > 1e-3) element.from = ms(from - home.from); else delete element.from;
  if (home.to - to > 1e-3 && now.to != null || element.to != null) element.to = ms(to - home.from);
  shiftFx(element, now.start - home.from + from - now.begin);
  return [...unfollow(item.scene, item.id), ...forgetViews([item]), { op: "remove", path: `script/scenes/${item.scene}/elements/${item.id}` }, { op: "insert", path: `script/scenes/${scene}/elements`, value: { ...(after && { after }), element }, ...(before && { before }) }];
}
const moveOps = (item, { from, to }, now) => writes(item, { from: from - now.start < 1e-3 && now.from == null ? undefined : ms(from - now.start), ...(now.to != null && { to: ms(to - now.start) }), ...movedFx(item, from - now.begin) });
function trimOps(item, edge, t, now = timesOfItem(item), inAt = read(item, "in") ?? 0) {
  const isVideo = read(item, "kind") === "video";
  if (edge === "from") {
    const motion = list(read(item, "motion")), moved = later(motion, t - now.begin);
    return writes(item, { from: t - now.start < 1e-3 ? undefined : ms(t - now.start), ...(isVideo && { in: ms(Math.max(0, fileAfter(speedAt(item), inAt, t - now.begin))) }), ...(!same(motion, moved) && { motion: moved }) });
  }
  return writes(item, { to: t > now.end - 1e-3 ? undefined : ms(t - now.start) });
}

function dragTrack(e, id, edge) {
  const item = { kind: "audio", id }, bar = S.line.audio.find(track => track.id === id), pps = zoom(), key = barKey(item), sticky = edges(key), base = S.film.revision, frame = 1 / fps(), speed = speedAt(item);
  if (bar.from == null) return choose(item);
  let next = { from: bar.from, to: bar.to, in: bar.in };
  follow(e, {
    scroller: $("lanes"),
    click: () => choose(item),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const d = dx / pps, stuck = stick(edge === "to" ? [bar.to + d] : edge || bar.loop ? [bar.from + d] : [bar.from + d, bar.to + d], sticky, e), by = d + stuck.by;
      if (edge === "from") { const t = clamp(bar.from + by, Math.max(0, bar.from - lastsFor(speed, 0, bar.in)), bar.to - frame); next = { from: t, to: bar.to, in: fileAfter(speed, bar.in, t - bar.from) }; }
      else if (edge === "to") next = { from: bar.from, to: clamp(bar.to + by, bar.from + frame, Math.min(total(), bar.from + lastsFor(speed, bar.in, bar.seconds ?? Infinity))), in: bar.in };
      else { const t = clamp(bar.from + by, 0, total() - frame), length = lastsFor(speed, bar.in, bar.out ?? bar.seconds ?? 0); next = { from: t, to: bar.loop ? bar.to : Math.min(total(), t + length), in: bar.in }; }
      S.live = { bars: { [key]: next }, guide: stuck.guide, tip: `${short(next.from)} – ${short(next.to)}${edge === "from" ? `, from ${next.in.toFixed(2)} s of the file` : ""}` };
      paint();
    },
    end: () => {
      choose(item);
      if (S.live) { delete S.live.guide; delete S.live.tip; }
      tryTo(() => trackOps(id, edge, next, bar), edge ? "Trim the sound" : "Move the sound", null, base);
    },
  });
}
function trackOps(id, edge, next, bar) {
  const path = `script/audio/${id}`, track = at(path), ops = [];
  if (edge !== "to" && Math.abs(next.from - bar.from) > 1e-3) ops.push({ op: "set", path: isObject(track.at) ? `${path}/at/offset` : `${path}/at`, value: ms((isObject(track.at) ? (track.at.offset ?? 0) - bar.from : 0) + next.from) });
  if (edge === "from") ops.push({ op: "set", path: `${path}/in`, value: ms(next.in) });
  if (edge === "to") ops.push({ op: "set", path: `${path}/out`, value: ms(fileAfter(speedAt({ kind: "audio", id }), next.in, next.to - next.from)) });
  return ops;
}

function dragVoice(e, scene) {
  const item = { kind: "voice", id: "voice", scene }, home = lineScene(scene), bar = home.voice, key = barKey(item), pps = zoom(), sticky = edges(key), base = S.film.revision;
  let from = bar.from;
  follow(e, {
    scroller: $("lanes"),
    click: () => choose(item),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const d = dx / pps, stuck = stick([bar.from + d, bar.to + d], sticky, e);
      from = clamp(bar.from + d + stuck.by, home.from, home.by_voice ? Infinity : home.to - 1 / fps());
      S.live = { bars: { [key]: { from, to: from + bar.to - bar.from } }, guide: stuck.guide, tip: `starts ${(from - home.from).toFixed(2)} s into the scene` };
      paint();
    },
    end: () => { choose(item); act(() => write(`script/scenes/${scene}/voice/lead`, ms(from - home.from)), "Move the voice", null, base); },
  });
}

/** Puts a clip at another place among those of its slot. Only the last one may run on without an end. */
function moveClip(scene, id, to, base) {
  const path = `script/scenes/${scene}/clips`, bars = lineScene(scene).clips;
  return tryTo(() => {
    const all = list(at(path)), own = all.find(clip => clip.id === id), order = all.filter(clip => clip.slot === own.slot && clip !== own), before = order[to]?.id;
    order.splice(to, 0, own);
    const ends = order.slice(0, -1).filter(clip => clip.out == null).map(clip => { const bar = bars.find(other => other.id === clip.id); return { op: "set", path: `${path}/${clip.id}/out`, value: ms(fileAfter(speedAt({ kind: "clip", id: clip.id, scene }), bar.in, bar.to - bar.from)) }; });
    return [...ends, { op: "move", path: `${path}/${id}`, ...(before && { before }) }];
  }, "Move the clip", null, base);
}
function shiftClip({ scene, id }, by) {
  const all = list(at(`script/scenes/${scene}/clips`)), queue = all.filter(clip => clip.slot === all.find(own => own.id === id).slot);
  moveClip(scene, id, queue.findIndex(clip => clip.id === id) + by);
}

/** Whether nothing but the clips of one place fills a scene, up to its end. Its length then follows from them, so that no hole stays. */
function isFilled(scene) {
  const home = lineScene(scene), last = home.clips.at(-1);
  return !!last && home.clips.every(clip => clip.slot === last.slot) && Math.abs(last.to - home.to) < 0.5 / fps() && typeof resolve(`script/scenes/${scene}/length`).value === "number";
}
/** Whether trimming a clip here changes how long its scene is. The end is that of the last clip; the start counts only for a clip that
 *  is alone. */
function takesScene({ scene, id }, edge) {
  const { clips } = lineScene(scene), i = clips.findIndex(clip => clip.id === id);
  return isFilled(scene) && i === clips.length - 1 && (edge === "to" || i === 0);
}
/** The length of a scene without one of its clips, if the others do not fill it. The last one may show more of its file. */
function lengthWithout({ scene, id }) {
  const home = lineScene(scene), rest = home.clips.filter(clip => clip.id !== id), last = rest.at(-1);
  if (!last || !isFilled(scene)) return null;
  const isOpen = at(`script/scenes/${scene}/clips/${last.id}/out`) == null, all = rest.slice(0, -1).reduce((sum, clip) => sum + clip.to - clip.from, 0) + (isOpen ? leftIn(last.src, last.in ?? 0, speedAt({ kind: "clip", id: last.id, scene })) : last.to - last.from);
  return all < home.to - home.from - 0.5 / fps() ? wholeFrames(all) : null;
}
/** A clip that takes its scene along and plays `by` seconds longer at this end. */
function trimWithScene(item, edge, by) {
  const { scene, id } = item, home = lineScene(scene), path = `script/scenes/${scene}`, own = at(`${path}/clips/${id}`), speed = pick(own.speed), begin = clipBar(item).from - home.from, whole = home.to - home.from, seconds = Math.max(begin + 1 / fps(), onFrame(whole + by)), more = seconds - whole, inAt = own.in ?? 0, clip = { ...own };
  if (edge === "from") clip.in = ms(Math.max(0, fileAfter(speed, inAt, -more)));
  else if (own.out != null) clip.out = ms(fileAfter(speed, inAt, seconds - begin));
  const place = edge === "from" && fxItemOf(item), effects = place ? effectsOf(place) : [];
  // The effects of the clip stay with its pictures.
  const next = effects.some(isTimed) ? laterFx(more < 0 ? cutFx(effects, -more)[1] : effects, more) : null;
  return { clip, seconds, ops: [...["in", "out"].filter(name => clip[name] !== own[name]).flatMap(name => write(`${path}/clips/${id}/${name}`, clip[name])), ...write(`${path}/length`, ms(seconds)), ...(next ? writes(place, { effects: next }) : [])] };
}

/** The cut between two clips rolls: what one loses, the next one gains. The end of the last one takes the scene along. Other ends change
 *  one clip, and later ones follow. */
function dragClip(e, scene, id, edge) {
  const item = { kind: "clip", id, scene }, home = lineScene(scene), path = `script/scenes/${scene}/clips`, all = structuredClone(list(at(path))), own = all.find(clip => clip.id === id);
  const queue = all.filter(clip => clip.slot === own.slot), i = queue.indexOf(own), before = queue[i - 1], bar = home.clips.find(clip => clip.id === id), pps = zoom(), base = S.film.revision, frame = 1 / fps();
  const inAt = own.in ?? 0, speed = pick(own.speed), before_ = pick(before?.speed), left = leftIn(own.src, inAt, speed), early = lastsFor(speed, 0, inAt), isWhole = edge && takesScene(item, edge), sticky = isWhole ? edgesBefore(scene) : edges(barKey(item));
  let ops = [], next = null;
  follow(e, {
    scroller: $("lanes"),
    click: () => choose(item),
    cancel: () => { S.live = S.rateCard = null; endLive(false); },
    move: ({ dx, e }) => {
      let d = dx / pps;
      const clips = structuredClone(all), clip = clips.find(other => other.id === id);
      if (!edge) {
        const t = (e.clientX - $("lanes").getBoundingClientRect().left - LABEL + $("lanes").scrollLeft) / pps, bars = home.clips.filter(other => other.slot === own.slot && other.id !== id), to = bars.filter(other => t > (other.from + other.to) / 2).length;
        next = { to };
        S.live = { bars: {}, liftClip: { id, dx }, guide: bars.length ? bars[to]?.from ?? bars.at(-1).to : null, tip: "changes the order of the clips" };
        return paint();
      }
      if (isWhole) {
        // At the start the clip loses its first pictures, and its end is what moves.
        const isFrom = edge === "from", wanted = isFrom ? -d : d, stuck = stick([bar.to + wanted], sticky, e), by = clamp(wanted + stuck.by, frame - (bar.to - bar.from), isFrom ? early : left - (bar.to - bar.from)), { clip: next, seconds, ops: all_ } = trimWithScene(item, edge, by);
        ops = Math.abs(seconds - home.to + home.from) < 1e-3 ? [] : all_;
        tryLive(() => ops);
        showEdge(own.src, isFrom ? next.in ?? 0 : fileAfter(speed, inAt, seconds - bar.from + home.from), edge, e);
        S.live = { scene: { id: scene, seconds }, clips: { scene, all: clips.map(other => other.id === id ? next : other) }, guide: stuck.guide != null && Math.abs(home.from + seconds - stuck.guide) < 1e-3 ? stuck.guide : null, tip: `${(seconds - bar.from + home.from).toFixed(2)} s` };
        return paint();
      }
      const stuck = stick([(edge === "from" ? bar.from : bar.to) + d], sticky, e);
      d += stuck.by;
      if (edge === "from") {
        d = clamp(d, before ? Math.max(-early, frame - lastsFor(before_, before.in ?? 0, before.out ?? 0)) : -early, Math.min(own.out != null ? lastsFor(speed, inAt, own.out) : Infinity, bar.to - bar.from, left) - frame);
        if (before) d = Math.min(d, leftIn(before.src, before.out ?? 0, before_));
        clip.in = ms(Math.max(0, fileAfter(speed, inAt, d)));
        ops = [{ op: "set", path: `${path}/${id}/in`, value: clip.in }];
        if (before?.out != null) { const last = clips.find(other => other.id === before.id); last.out = ms(fileAfter(before_, before.out, d)); ops.push({ op: "set", path: `${path}/${before.id}/out`, value: last.out }); }
      } else {
        const t = clamp(bar.to + d, bar.from + frame, Math.min(home.to, bar.from + left));
        clip.out = i === queue.length - 1 && t > home.to - 1e-3 ? undefined : ms(fileAfter(speed, inAt, t - bar.from));
        ops = clip.out == null ? own.out == null ? [] : [{ op: "remove", path: `${path}/${id}/out` }] : [{ op: "set", path: `${path}/${id}/out`, value: clip.out }];
      }
      tryLive(() => ops);
      showEdge(own.src, edge === "from" ? clip.in : clip.out ?? fileAfter(speed, inAt, home.to - bar.from), edge, e);
      S.live = { clips: { scene, all: clips }, guide: before || edge === "to" ? stuck.guide : null, tip: edge === "from" ? `starts at ${clip.in.toFixed(2)} s of the file` : `ends at ${(clip.out ?? fileAfter(speed, inAt, home.to - bar.from)).toFixed(2)} s of the file` };
      paint();
    },
    end: () => {
      S.rateCard = null;
      choose(item);
      if (edge) return tryTo(() => ops, "Trim the clip", null, base);
      if (!next || next.to === i) { S.live = null; return; }
      moveClip(scene, id, next.to, base);
    },
  });
}

function dragLength(e, id) {
  const home = lineScene(id), pps = zoom(), sticky = edgesBefore(id), base = S.film.revision, seconds = home.to - home.from, least = 1 / fps();
  let next = seconds;
  follow(e, {
    scroller: $("lanes"),
    click: () => select(id),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const stuck = stick([home.to + dx / pps], sticky, e);
      next = Math.max(least, onFrame(seconds + dx / pps + stuck.by));
      const voice = home.voice && next < home.voice.to - home.from - 1e-3 ? ", shorter than its voice" : "";
      S.live = { scene: { id, seconds: next }, guide: stuck.guide, tip: `${id}: ${next.toFixed(2)} s${voice}` };
      paint();
    },
    end: () => {
      select(id);
      if (Math.abs(next - seconds) < 1e-3) { S.live = null; return; }
      act(() => write(`script/scenes/${id}/length`, ms(next)), "Change the length", null, base).then(seq => seq && home.by_voice && toast(`${id} no longer follows its voice. Turn that on again in its properties.`));
    },
  });
}
function dragScene(e, id) {
  const order = S.line.scenes, i = order.findIndex(scene => scene.id === id), pps = zoom();
  let to = null;
  follow(e, {
    scroller: $("lanes"),
    click: () => select(id),
    cancel: () => { S.live = null; endLive(false); },
    move: ({ dx, e }) => {
      const box = $("lanes").getBoundingClientRect(), t = (e.clientX - box.left - LABEL + $("lanes").scrollLeft) / pps, n = order.filter(scene => t > (scene.from + scene.to) / 2).length;
      to = n === i || n === i + 1 ? null : { before: order[n]?.id };
      S.live = { liftScene: { id, dx }, guide: to ? order[n]?.from ?? total() : null, tip: to ? to.before ? `before ${to.before}` : "to the end" : "" };
      paint();
    },
    end: () => { S.live = null; S.sel = id; S.pick = null; if (to) move(id, to.before); },
  });
}

/** Sets the start or the end of what is selected to the playhead. */
function trimToPlayhead(edge) {
  const item = S.pick, t = S.t, effect = pickedFx();
  if (effect) return trimFx(effect.item, effect.id, edge);
  if (!item) return toast("Select a layer, a clip or a sound first.");
  if (item.kind === "element") {
    const now = timesOfItem(item);
    if (edge === "from" ? t >= now.stop || t < now.start : t <= now.begin || t > now.end) return toast(`${item.id} cannot ${edge === "from" ? "start" : "end"} here.`);
    return tryTo(() => trimOps(item, edge, t), "Trim");
  }
  if (item.kind === "audio") {
    const bar = S.line.audio.find(track => track.id === item.id);
    if (edge === "to" && bar.loop) return toast("Music that repeats runs to the end of the film. Turn off “Repeat” first.");
    if (edge === "from" ? t >= bar.to || t < bar.from - lastsFor(speedAt(item), 0, bar.in) : t <= bar.from) return toast(`${item.id} cannot ${edge === "from" ? "start" : "end"} here.`);
    return tryTo(() => trackOps(item.id, edge, edge === "from" ? { from: t, to: bar.to, in: fileAfter(speedAt(item), bar.in, t - bar.from) } : { from: bar.from, to: t, in: bar.in }, bar), "Trim the sound");
  }
  if (item.kind === "clip") {
    const bar = clipBar(item), path = `script/scenes/${item.scene}/clips/${item.id}`;
    if (!isInside(t, bar.from, bar.to)) return toast(TOO_NEAR);
    if (takesScene(item, edge)) return tryTo(() => trimWithScene(item, edge, edge === "from" ? bar.from - t : t - bar.to).ops, "Trim the clip", () => { if (edge === "from") S.t = snap(bar.from); });
    return tryTo(() => [{ op: "set", path: `${path}/${edge === "from" ? "in" : "out"}`, value: ms(fileAfter(speedAt(item), bar.in, t - bar.from)) }], "Trim the clip");
  }
  toast(item.kind === "voice" ? "A voice is as long as its recording." : "Select a layer, a clip or a sound first.");
}

// ---------- The view

const slotsOf = scene => [...new Set([...allElements(S.film.template.layouts?.[pick(sceneOf(scene.id)?.layout)]?.elements), ...allElements(sceneOf(scene.id)?.elements)].filter(element => element.kind === "clip").map(element => element.id).concat(scene.clips.map(clip => clip.slot)))];

function barView(item, bar, { label, title, height, tiles, wave, speed, onpointerdown, edges = ["from", "to"], isOpen, extra, fades }) {
  const pps = zoom(), lift = S.live?.lift?.key === barKey(item) ? S.live.lift.dy : 0, width = Math.max(3, (bar.to - bar.from) * pps), isOn = isPicked(item);
  return h("div", {
    key: barKey(item), class: "bar", role: "button", tabindex: "0", "aria-pressed": String(isOn), "aria-label": title, title: S.isDragging ? null : title, "data-kind": item.kind === "element" ? bar.kind : item.kind, "data-from": item.source, "data-on": isOn, "data-lift": !!lift,
    "data-open": isOpen || null, style: `left:${(bar.from * pps).toFixed(1)}px;width:${width.toFixed(1)}px;${lift ? `transform:translateY(${lift}px)` : ""}`, ...extra,
    onpointerdown: e => { e.stopPropagation(); if (e.button) return; if ((e.ctrlKey || e.metaKey) && !e.target.dataset.edge && hasSpeed(item)) return drawPart(e, item); onpointerdown(e, e.target.dataset.edge); },
    onkeydown: e => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); choose(item); } },
    oncontextmenu: e => { e.preventDefault(); e.stopPropagation(); if (!isPicked(item)) choose(item); openMenu(barEntries(item), e.clientX, e.clientY); },
  },
    tiles, wave, width > 34 && h("span", { key: "name", class: "name", translate: "no" }, h("span", { style: `left:${Math.max(0, S.view.x - bar.from * pps).toFixed(0)}px` }, label)), width > 72 && viewSpeedMark(speed),
    width > 14 && edges.map(edge => h("b", { key: edge, class: `edge ${edge}`, "data-edge": edge })), fades, viewPartOn(item, bar));
}

/** The menu of a bar. */
function barEntries(item) {
  if (item.kind === "element") return layerEntries(item);
  if (item.kind === "voice") return [["Delete the voice", () => deleteItem(), "Del"], null, ["Note to the agent", () => noteOn(item), "C"]];
  return [["Split at the playhead", () => split(), "S"], ["Duplicate", () => copyItem(), "Ctrl D"], ["Delete", () => deleteItem(), "Del"], item.kind === "clip" && ["Delete and close the gap", () => closeGap(), "Shift Del"], item.kind === "clip" && assetOf(clipBar(item)?.src)?.has_sound && ["Cut pauses…", () => askPauses(item, document.querySelector('.bar[data-on="true"]').getBoundingClientRect())], null, item.kind === "clip" && ["Earlier", () => shiftClip(item, -1)], item.kind === "clip" && ["Later", () => shiftClip(item, 1)], ["Speed of a part…", () => partHere(item), "Ctrl drag"], ["Speed as a curve", () => openRate(item), "G"], item.kind === "clip" && fxItemOf(item) && ["Add an effect…", () => openGallery("effects", fxItemOf(item), { clip: item, span: "part" })], null, ["Start at the playhead", () => trimToPlayhead("from"), "["], ["End at the playhead", () => trimToPlayhead("to"), "]"], null, ["Note to the agent", () => noteOn(item), "C"]];
}
const sceneEntries = id => [["Split at the playhead", () => split(null), "S"], ["Duplicate", () => duplicate(id), "Ctrl D"], ["Delete the scene", () => remove(id), "Del"], null, ["Earlier", () => step(id, -1), "Alt ↑"], ["Later", () => step(id, 1), "Alt ↓"], null, ["Work area on this scene", () => { const time = timesOf(id); setArea(time.start, time.start + time.seconds); }], ["Zoom the timeline to it", () => { const time = timesOf(id); S.zoom = Math.min(LARGEST_ZOOM, (room() - 40) / time.seconds); draw(); $("lanes").scrollLeft = time.start * zoom() - 20; }], null, ["Note to the agent", () => beginNote(placeAt({ scene: id })), "C"]];

function viewElementBar(item, bar, height) {
  const src = bar.src, isVideo = bar.kind === "video", speed = isVideo ? speedAt(item) : null, to = isVideo && src ? Math.min(bar.to, bar.from + leftIn(src, bar.in ?? 0, speed)) : bar.to, inner = height - 4;
  if (bar.kind === "adjust") return viewLayerBar(item, bar, height);
  const from = { film: "Over the film", scene: `Only in scene ${item.scene}`, layout: "From the template" }[item.source];
  return barView(item, { ...bar, to }, {
    label: [bar.id, bar.text && h("em", null, ` ${bar.text}`)], height, title: `${bar.id} (${bar.kind}). ${from}. ${short(bar.from)} – ${short(to)}`,
    tiles: src && isPicture(bar.kind) && height > LOW && viewTiles(src, bar.kind, bar.in ?? 0, bar.from, to, inner, speed), speed,
    wave: isVideo && bar.sound != null && viewWave(src, bar.in ?? 0, to - bar.from, false, loudness(bar.sound), speed), onpointerdown: (e, edge) => dragElement(e, item, edge),
  });
}

/** The bar of a layer of effects: with the names of its effects, and with its fades. */
function viewLayerBar(item, bar, height) {
  const kinds = effectsOf(item).filter(effect => pick(effect.on) !== false).map(effect => kitName(effect.kind)), about = kinds.join(", ") || "no effect", isNamed = effectsOf(item).length === 1 && freeId(effectsOf(item)[0].kind, new Set()) === item.id.replace(/-\d+$/, "");
  return barView(item, bar, { label: [icon("effect"), isNamed ? kinds[0] ?? item.id : [item.id, h("em", null, ` ${about}`)]], height, title: `${item.id}: ${about}. Changes what lies below it ${item.source === "film" ? "in the whole film" : `in scene ${item.scene}`}, ${short(bar.from)} – ${short(bar.to)}`,
    onpointerdown: (e, edge) => dragElement(e, item, edge), fades: viewFades(layerTimes(item), (e, side) => dragLayerFade(e, item, side)) });
}

function lane(section, key, height, label, kids, props = {}) {
  const { labelProps, isStuck, top, ...rest } = props;
  return h("div", { key, class: `lane${isStuck ? " stuck" : ""}`, "data-section": section, style: `height:${height}px;${isStuck ? `top:${top}px` : ""}`, ...rest },
    h("div", { key: "label", class: "label", ...labelProps }, label), h("div", { key: "strip", class: "strip" }, kids));
}

/** Opens and closes the values of a layer. */
function viewTwisty(item) {
  const isOpen = !["shut", null, undefined].includes(laneState(item));
  return h("button", { class: "twisty", "data-open": isOpen, "aria-expanded": String(isOpen), "aria-label": `${isOpen ? "Close" : "Open"} the values of ${item.id}`, title: isOpen ? "Close" : "Show its values and keyframes", onclick: e => { e.stopPropagation(); toggleLane(item); } }, icon("next"));
}
/** What a lane inside the scenes is called: after the layer of the scene that is selected, or after those of the others. */
function laneNames(all) {
  const here = all.filter(([scene, bar]) => bar && scene.id === sceneNow()), found = here.length ? here : all.filter(([, bar]) => bar), [scene, bar] = here[0] ?? found[0] ?? [];
  return { isHere: here.length > 0, kind: bar?.kind, bar: here[0]?.[1], scene, text: [...new Set(found.map(([, bar]) => bar.id))].join(", ") || "Empty" };
}

function viewTime() {
  if (!S.film || !total() || !S.line) return [h("div", { key: "empty", class: "none" }, h("p", { class: "soft" }, !S.film ? "" : scenes().length ? "The timeline appears when the errors are fixed. See “Problems”." : "The timeline appears with the first scene."))];
  const curved = wideRate();
  if (curved) return viewRateWide(curved);
  const line = shownLine(), pps = zoom(), wide = Math.max(room(), line.seconds * pps + 28), live = S.live;
  const every = [0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600].find(step => step * pps >= 64) ?? 1200;
  const first = Math.max(0, Math.floor(S.view.x / pps / every)), last = Math.min(Math.floor(line.seconds / every), Math.ceil((S.view.x + room()) / pps / every));
  const tick = t => `${Math.floor(t / 60)}:${every < 1 ? (t % 60).toFixed(1).padStart(4, "0") : String(Math.round(t % 60)).padStart(2, "0")}`;
  const timeAt = e => (e.clientX - $("lanes").getBoundingClientRect().left - LABEL + $("lanes").scrollLeft) / zoom();
  const scrub = e => {
    if (e.button) return;
    const isRuler = !!e.target.closest(".ruler");
    e.preventDefault();
    $("lanes").focus({ preventScroll: true });
    if (!isRuler) S.pick = S.inside = null;
    seek(timeAt(e), !isRuler);
    if (!isRuler) S.sel = sceneAt(S.t) ?? S.sel;
    follow(e, { scroller: $("lanes"), move: ({ e }) => seek(timeAt(e), !!S.pick), end: () => {}, click: () => {} });
  };
  // Lanes are made from the film as it is, so that they stay while a bar is dragged.
  const packs = new Map(S.line.scenes.map(scene => [scene.id, packBars(scene.elements)])), layers = Math.max(...[...packs.values()].map(all => all.length)), slots = Math.max(...line.scenes.map(scene => slotsOf(scene).length));
  const film = packBars(S.line.elements).toReversed().map(all => all.map(bar => line.elements.find(own => own.id === bar.id))), isTall = bar => isTallKind(bar?.kind);
  const joins = (bars, make) => bars[0]?.kind === "adjust" ? [] : bars.slice(1).map((bar, i) => viewJoin(layerCut(make(bar), bars[i].id), Math.min(bar.to - bar.from, bars[i].to - bars[i].from) * pps));
  const cuts = line.scenes.slice(0, -1).map(scene => h("i", { key: `cut-${scene.id}`, class: "cutline", style: `left:${(scene.to * pps).toFixed(1)}px` }));
  // Below an open layer lie its values and what is in it. A layer that is selected opens by itself.
  const chosen = S.pick?.kind === "element" && isThere(S.pick) && barsTo(S.pick).length ? S.pick : null, path = chosen ? barsTo(chosen).map(bar => bar.id) : [];
  const clipSlot = S.pick?.kind === "clip" ? fxItemOf() : null;
  const isOnWay = item => chosen && path.length > 1 && path.slice(0, -1).includes(item.id) && chosen.source === item.source && (chosen.scene ?? null) === (item.scene ?? null);
  const below = (item, bar, depth = 1) => {
    const state = laneState(item), isAround = isOnWay(item), kids = list(bar.inside).filter(kid => path.includes(kid.id) && isAround || ["all", "kids"].includes(state) && !kid.id.includes("/")).toReversed();
    return [["all", "keys"].includes(state) && [viewFxRows(item, cuts, depth), viewKeyRows(item, state === "all", depth)], kids.map(kid => {
      const own = { ...item, id: kid.id }, lived = { ...kid, ...live?.bars?.[barKey(own)] };
      return [lane("keys", `inner-${barKey(own)}`, LOW, [viewTwisty(own), icon(KIND_ICON[kid.kind] ?? "rect"), h("span", { class: "cut grow", translate: "no" }, kid.id, kid.text && h("span", { class: "soft" }, ` ${kid.text}`))], [cuts, viewElementBar(own, lived, LOW)], { class: "lane inner", style: `height:${LOW}px;--depth:${depth}`, labelProps: { "data-on": isPicked(own), title: `${kid.id} is inside ${item.id}`, onclick: e => { if (e.target.closest("button")) return; S.inside = item.id; choose(own, { isKept: true }); } } }), below(own, kid, depth + 1)];
    })];
  };
    const isGraph = S.graph && !!chosen;
  const rows = [
    lane(null, "ruler", RULER, [h("span", { class: "soft num grow" }, `${line.scenes.length} scenes`), h("div", gripProps("label", 1, "Width of the names"))],
      [Array.from({ length: Math.max(0, last - first + 1) }, (_, i) => ms((first + i) * every)).map(t => h("span", { key: `t${t}`, class: "tick num", style: `left:${(t * pps).toFixed(1)}px` }, tick(t))),
        viewArea(pps), viewMarkers(pps), h("i", { key: "now", class: "now-top", style: `left:${(S.t * pps).toFixed(1)}px` })],
      { isStuck: true, top: 0, class: "lane stuck ruler" }),
    lane("scenes", "scenes", TALL + 2, [icon("scenes"), "Scenes"], line.scenes.map((scene, i) => {
      const url = S.thumbs.get(`${S.out}/${scene.id}`)?.url, isOn = scene.id === (S.playing ? sceneAt(S.t) : S.sel), mark = markOf(S.findings.filter(finding => finding.scene === scene.id));
      const lift = live?.liftScene?.id === scene.id ? live.liftScene.dx : 0, width = (scene.to - scene.from) * pps;
      return h("div", { key: scene.id, class: "block", role: "button", tabindex: "0", "aria-pressed": String(isOn && !S.pick), "aria-label": `Scene ${scene.id}`, "data-on": isOn, "data-pick": isOn && !S.pick, "data-lift": !!lift, title: S.isDragging ? null : `${scene.id}, ${(scene.to - scene.from).toFixed(2)} s${mark ? `, ${mark.text}` : ""}. Drag to reorder, drag the end to change the length.`,
        style: `left:${(scene.from * pps).toFixed(1)}px;width:${width.toFixed(1)}px;${lift ? `transform:translateX(${lift}px)` : ""}`,
        onpointerdown: e => { e.stopPropagation(); e.target.dataset.edge ? dragLength(e, scene.id) : dragScene(e, scene.id); },
        onkeydown: e => { if (e.key === "Enter") { e.preventDefault(); select(scene.id); } }, oncontextmenu: e => { e.preventDefault(); select(scene.id); openMenu(sceneEntries(scene.id), e.clientX, e.clientY); } },
        width > 60 && h("i", { class: "pic", style: url ? `background-image:url(${url})` : null }),
        width > 20 && h("span", { class: `cap cut${width < 48 ? " tight" : ""}`, translate: "no" }, h("b", null, `${i + 1} `), width >= 48 && scene.id, mark && h("span", { class: "mark", "data-kind": mark.kind }, icon(mark.kind === "error" ? "error" : "warn"))),
        h("b", { class: "edge to", "data-edge": "to" }));
    }).concat(live?.scene || live?.liftScene ? [] : line.scenes.slice(1).map((scene, i) => viewJoin(sceneCut(scene.id), Math.min(scene.to - scene.from, line.scenes[i].to - line.scenes[i].from) * pps))), { isStuck: true, top: RULER }),
    viewNoteLane(pps, cuts),
    ...(isGraph ? [viewGraph(chosen, Math.max(170, ($("lanes")?.clientHeight || S.height - 44) - RULER - TALL - 5 - noteLaneHeight()))] : [
    viewCameraLane(pps, cuts, line.scenes),
    film.length ? film.map((bars, i) => {
      const stack = line.elements.map(bar => bar.id), order = bars.map(bar => stack.indexOf(bar.id)), bar = bars.find(bar => isSame(S.pick, ofFilm(bar.id))) ?? bars[0], item = ofFilm(bar.id), height = isTall(bar) ? TALL : LOW, isHidden = read(item, "hidden") === true;
      return [lane("film", `film-${bars[0].id}`, height, [viewTwisty(item), icon(KIND_ICON[bar.kind] ?? "rect"), h("span", { class: "cut grow", translate: "no" }, bars.length > 1 && !isSame(S.pick, item) ? bars.map(bar => bar.id).join(", ") : bar.id),
        h("button", { class: "icon bare eye", "aria-pressed": String(!isHidden), "aria-label": isHidden ? `Show ${bar.id}` : `Hide ${bar.id}`, title: isHidden ? "Show" : "Hide", onclick: e => { e.stopPropagation(); act(() => writes(item, { hidden: isHidden ? undefined : true }), isHidden ? "Show" : "Hide"); } }, icon(isHidden ? "closed" : "eye"))],
        [cuts, bars.map(bar => viewElementBar(ofFilm(bar.id), bar, height)), !live?.lift && joins(bars, bar => ofFilm(bar.id))], { "data-id": stack[Math.max(...order)], "data-low": stack[Math.min(...order)], "data-hidden": isHidden, "data-first": i === 0, labelProps: { title: `${bar.id} lies over all scenes`, "data-on": bars.some(bar => isPicked(ofFilm(bar.id))), onpointerdown: e => dragLane(e, item) } }), bars.map(bar => below(ofFilm(bar.id), bar))];
    }) : lane("film", "film-none", LOW, [icon("layers"), h("span", { class: "soft" }, "Over the film")], [cuts, h("span", { key: "hint", class: "hint soft" }, "Drag a layer here to show it across scenes")], { "data-first": true }),
    Array.from({ length: layers }, (_, i) => layers - 1 - i).map((n, i) => {
      const all = line.scenes.flatMap(scene => list(packs.get(scene.id)?.[n]).map(own => [scene, scene.elements.find(bar => bar.id === own.id)])), height = all.some(([, bar]) => isTall(bar)) ? TALL : LOW;
      return [lane("scene", `layer-${n}`, height, [laneNames(all, line).bar ? viewTwisty(ofScene(laneNames(all, line).scene.id, laneNames(all, line).bar.id, laneNames(all, line).bar.source)) : h("i", { class: "twisty" }), icon(KIND_ICON[laneNames(all, line).kind] ?? "layers"), h("span", { class: "cut grow", translate: "no", "data-other": !laneNames(all, line).isHere }, laneNames(all, line).text)], [cuts, all.map(([scene, bar]) => bar && viewElementBar(ofScene(scene.id, bar.id, bar.source), bar, height)), !live?.lift && line.scenes.map(scene => joins(list(packs.get(scene.id)?.[n]).map(own => scene.elements.find(bar => bar.id === own.id)), bar => ofScene(scene.id, bar.id, bar.source)))],
        { "data-n": n, "data-first": i === 0, labelProps: { title: `${laneNames(all, line).text}: in ${laneNames(all, line).isHere ? "this scene" : "other scenes"}. Higher lanes lie in front.`, "data-on": all.some(([scene, bar]) => bar && isPicked(ofScene(scene.id, bar.id, bar.source))), onpointerdown: e => { const { bar, scene } = laneNames(all, line); if (bar) dragLane(e, ofScene(scene.id, bar.id, bar.source)); } } }), all.map(([scene, bar]) => bar && below(ofScene(scene.id, bar.id, bar.source), bar))];
    }),
    Array.from({ length: slots }, (_, n) => [lane("clips", `clips-${n}`, TALL + 2, [icon("video"), h("span", { class: "cut" }, slots > 1 ? `Clips ${n + 1}` : "Clips")], [cuts, line.scenes.map(scene => {
      const slot = slotsOf(scene)[n], clips = scene.clips.filter(clip => clip.slot === slot);
      if (slot && !clips.length) return h("span", { key: `none-${scene.id}`, class: "gap", style: `left:${(scene.from * pps).toFixed(1)}px;width:${((scene.to - scene.from) * pps).toFixed(1)}px` }, `Drop a video for “${slot}”`);
      return clips.map(clip => {
        const lift = live?.liftClip?.id === clip.id ? live.liftClip.dx : 0, speed = speedAt({ kind: "clip", id: clip.id, scene: scene.id });
        return barView({ kind: "clip", id: clip.id, scene: scene.id }, clip, { label: fileName(clip.src), title: `Clip ${clip.id} in “${slot}” of ${scene.id}: ${fileName(clip.src)}, ${clip.in.toFixed(2)} – ${fileAfter(speed, clip.in, clip.to - clip.from).toFixed(2)} s of the file`, speed,
          tiles: viewTiles(clip.src, "video", clip.in, clip.from, clip.to, TALL - 2, speed), wave: clip.sound != null && viewWave(clip.src, clip.in, clip.to - clip.from, false, loudness(clip.sound), speed), onpointerdown: (e, edge) => dragClip(e, scene.id, clip.id, edge), extra: lift ? { "data-lift": true, style: `left:${clip.from * pps + lift}px;width:${(clip.to - clip.from) * pps}px` } : {} });
      }).concat(live?.clips || live?.liftClip ? [] : clips.slice(1).map((clip, i) => viewJoin(clipCut(scene.id, clip.id), Math.min(clip.to - clip.from, clips[i].to - clips[i].from) * pps)));
    })], { "data-n": n, "data-first": n === 0, labelProps: { title: "Videos in the places that the layouts keep for them" } }), clipSlot && slotsOf(lineScene(clipSlot.scene))[n] === clipSlot.id && [viewFxRows(clipSlot, cuts), viewKeyRows(clipSlot, false)]]),
    lane("voice", "voice", TALL - 6, [icon("voice"), "Voice"], [cuts, line.scenes.map(scene => scene.voice && barView({ kind: "voice", id: "voice", scene: scene.id }, scene.voice, {
      label: scene.voice.planned ? [h("b", null, "Planned "), h("em", null, scene.voice.text)] : scene.voice.text || fileName(scene.voice.src), title: scene.voice.planned ? `Narration of ${scene.id}, not recorded yet; its length is a guess` : `Voice of ${scene.id}`,
      wave: !scene.voice.planned && !/\.json$/.test(scene.voice.src) && viewWave(scene.voice.src, 0, scene.voice.to - scene.voice.from), onpointerdown: e => dragVoice(e, scene.id), edges: [], extra: { "data-planned": scene.voice.planned },
    }))], { "data-first": true }),
    line.audio.length ? packBars(S.line.audio, true).map(all => all.map(own => line.audio.find(bar => bar.id === own.id))).map(bars => bars[0].from != null && lane("audio", `audio-${bars[0].id}`, TALL, [icon("sound"), h("span", { class: "cut grow", translate: "no" }, bars.map(bar => bar.id).join(", "))], [cuts, bars.map(bar => barView({ kind: "audio", id: bar.id }, bar, {
      label: fileName(bar.src), title: `${bar.id}, ${bar.role}${bar.loop ? ", repeats" : ""}. ${short(bar.from)} – ${short(bar.to)}`, speed: speedAt({ kind: "audio", id: bar.id }), wave: [viewWave(bar.src, bar.in, bar.to - bar.from, bar.loop, bar.volume, speedAt({ kind: "audio", id: bar.id })), viewBeats(bar)], onpointerdown: (e, edge) => dragTrack(e, bar.id, edge), edges: bar.loop ? ["from"] : ["from", "to"],
    }))], { labelProps: { "data-on": bars.some(bar => isSame(S.pick, { kind: "audio", id: bar.id })), onclick: () => choose({ kind: "audio", id: bars[0].id }) } }))
      : lane("audio", "audio-none", LOW, [icon("sound"), h("span", { class: "soft" }, "Sound")], [cuts, h("span", { key: "hint", class: "hint soft" }, "Drag music or an effect here")]),
    ]),
  ];
  const spot = S.spot;
  return [h("div", {
    key: "lanes", id: "lanes", tabindex: "0", "aria-label": `Timeline, ${clock(S.t)}`, onpointerdown: e => { if (e.target.closest(".label")) return; scrub(e); },
    onscroll: e => { S.view.x = e.currentTarget.scrollLeft; paint(); },
  }, h("div", { class: "all", style: `width:${(LABEL + wide).toFixed(0)}px` }, rows,
    h("i", { key: "now", class: "now", style: `left:${(LABEL + S.t * pps).toFixed(1)}px` }),
    (live?.guide ?? spot?.guide) != null && h("i", { key: "guide", class: "guide", style: `left:${(LABEL + (live?.guide ?? spot.guide) * pps).toFixed(1)}px` }),
    viewNoteBand(pps),
    markers().map(marker => h("i", { key: `ml${marker.at}`, class: "markline", style: `left:${(LABEL + (live?.marker?.id === String(marker.at) ? live.marker.at : marker.at) * pps).toFixed(1)}px` })),
    spot?.bar && spot.row && h("div", { key: "dropbar", class: "dropbar", style: `left:${(LABEL + spot.bar.from * pps).toFixed(1)}px;width:${Math.max(3, (spot.bar.to - spot.bar.from) * pps).toFixed(1)}px;top:${spot.row.top + 2}px;height:${spot.row.height - 4}px` }),
    (live?.layer ?? (spot?.y != null && spot)) && h("i", { key: "layer", class: "layer", style: `top:${(live?.layer ?? spot).y - 1}px` }))),
  (live?.tip || spot?.label) && h("div", { key: "tip", class: "tip", role: "status" }, live?.tip ?? spot.label)];
}

const showAll = () => { if (wideRate()) S.rateView = null; else S.zoom = null; render(); };
/** Keeps the playhead in sight while the film plays. */
function keepInSight() {
  const lanes = $("lanes"), x = S.t * zoom();
  if (lanes && (x < lanes.scrollLeft || x > lanes.scrollLeft + room() - 40)) lanes.scrollLeft = Math.max(0, x - 40);
}

function viewTransport() {
  if (!S.film) return [];
  const isOff = !total(), frame = 1 / fps(), effect = pickedFx(), item = S.pick, name = effect?.id ?? item?.id;
  const toStart = () => { const start = timesOf(sceneAt(S.t))?.start ?? 0; const before = sceneAt(start - frame); seek(S.t > start + frame / 2 ? start : timesOf(before)?.start ?? 0); };
  const preview = S.playError ? ["warn", S.playError] : S.job && !S.job.export ? [null, `Rendering preview${shareOf(S.job) == null ? "…" : ` ${shareOf(S.job)}%`}`] : isOff ? [null, ""]
    : [null, ""];
  const curved = wideRate();
  const ratio = Math.log(zoom() / fitZoom()) / Math.log(LARGEST_ZOOM / fitZoom());
  return [
    h("div", { key: "edit", class: "tools" },
      h("button", { class: "bare", disabled: isOff, title: `Split ${item && item.kind !== "view" ? name : "the scene"} at the playhead (S)`, onclick: () => split() }, icon("split"), "Split"),
      iconButton("copy", `Duplicate ${item && item.kind !== "view" ? name : "the scene"} (Ctrl+D)`, { disabled: isOff || ["voice", "view"].includes(item?.kind), onclick: () => copyItem() }),
      iconButton("bin", `Delete ${item ? allPicked().length > 1 ? "the selected layers" : item.kind === "marker" ? "the marker" : item.kind === "view" ? "the camera move" : name : "the scene"} (Del)`, { disabled: isOff, onclick: () => deleteItem() }),
      ["clip", "element"].includes(item?.kind) && !isLayer(item) && !effect && S.more.length === 0 && iconButton("close", `Delete ${item.id} and close the gap (Shift Del)`, { disabled: isOff, onclick: () => closeGap() }),
      h("button", { class: "bare", "aria-pressed": String(S.isSnapping), title: "Bars and pictures stick to edges (N). Hold Alt to turn it off for one drag.", onclick: () => { S.isSnapping = !S.isSnapping; remember(); render(); } }, icon("magnet"), "Snap"), h("button", { class: "bare", "aria-pressed": String(!!S.graph || !!wideRate()), disabled: isOff, title: "Values and speed over time as curves (G)", onclick: toggleGraph }, icon("graph"), "Graph"), h("button", { id: "fx-new", class: "bare", disabled: isOff || !S.kit, "aria-haspopup": "dialog", title: "Add an effect over a part of the film, from the playhead on (E)", onclick: openLayerGallery }, icon("effect"), "Effect"), hasSpeed(item) && S.more.length === 0 && iconButton("watch", `Speed of a part of ${item.id} (Ctrl drag over its bar)`, { class: "icon bare roomy", disabled: isOff, "aria-pressed": String(!!S.stretch), onclick: () => partHere(item) }), iconButton("mark", "Add a marker at the playhead, also while playing (M)", { disabled: isOff, onclick: addMarker })),
    h("div", { key: "play", class: "tools middle" },
      iconButton("start", "To the start of the scene", { disabled: isOff, onclick: toStart }),
      iconButton("back", "One frame back (,)", { disabled: isOff, onclick: () => seek(S.t - frame, true) }),
      h("button", { class: "main play", disabled: isOff, title: "Play (Space)", onclick: () => play() }, icon(S.playing ? "pause" : S.wantPlay ? "x" : "play"), S.playing ? "Pause" : S.wantPlay ? "Cancel" : "Play"),
      iconButton("next", "One frame on (.)", { disabled: isOff, onclick: () => seek(S.t + frame, true) }),
      iconButton("loop", S.loop ? "Stop the loop (Shift Space)" : "Play the selected move over and over (Shift Space)", { "aria-pressed": String(!!S.loop), disabled: isOff, onclick: loopMove }),
      h("span", { class: "clock" }, h("b", null, clock(S.t)), h("span", null, ` / ${clock(total())}`))),
    h("div", { key: "zoom", class: "tools right" },
      h("span", { class: "preview soft cut", "data-kind": preview[0], role: "status", title: preview[1] }, preview[0] && icon("warn"), h("span", { class: "cut" }, preview[1])),
      iconButton("minus", "Zoom out (−)", { disabled: isOff || !curved && S.zoom == null, onclick: () => setZoom(zoom() / 1.5) }),
      !curved && h("input", { type: "range", min: "0", max: "1", step: "0.01", "aria-label": "Zoom of the timeline", disabled: isOff, value: String(clamp(ratio || 0, 0, 1).toFixed(2)), oninput: e => setZoom(fitZoom() * (LARGEST_ZOOM / fitZoom()) ** Number(e.target.value)) }),
      iconButton("plus", "Zoom in (+)", { disabled: isOff, onclick: () => setZoom(zoom() * 1.5) }),
      h("button", { class: "bare", disabled: isOff || (curved ? !S.rateView : S.zoom == null), title: curved ? "Show all that plays (\\)" : "Show the whole film (\\)", onclick: showAll }, "Fit")),
  ];
}

function dragHeight(e) {
  const height = S.height;
  follow(e, { move: ({ dy }) => { S.height = clamp(height - dy, 150, innerHeight - 300); S.sized = true; render(); }, click: () => { if (S.lastSize && e.timeStamp - S.lastSize < 500) { S.sized = false; remember(); } S.lastSize = e.timeStamp; }, end: remember, cancel: () => { S.height = height; } });
}
