"use strict";

// ---------- Pictures. One request at a time; the picture at the playhead goes before the small ones.

let isDrawing = false, stillUrl = null;
const code = text => { let sum = 5381; for (let i = 0; i < text.length; i++) sum = (sum * 33 ^ text.charCodeAt(i)) >>> 0; return sum; };

function wantedPicture() {
  const width = Math.min(output()?.w || 1920, Math.ceil(($("frame").clientWidth || 960) * devicePixelRatio / 160) * 160);
  return { key: [S.film.revision, S.out, Math.round(S.t * fps()), width].join("|"), url: frameUrl(S.t, width) };
}
/** With `&soon=1` the server does not wait for clips to be prepared, and answers 203 when a recorded picture stands in for a new one. */
const frameUrl = (t, width) => `/api/frame?output=${encodeURIComponent(S.out)}&t=${t.toFixed(4)}&w=${width}`;
function wantedThumbs() {
  const look = code(JSON.stringify([S.film.template, scenes().map(scene => scene.id)]));
  return scenes().filter(scene => timesOf(scene.id)).map(scene => ({ id: scene.id, name: `${S.out}/${scene.id}`, key: `${look}|${code(JSON.stringify(scene))}|${timesOf(scene.id).seconds}` }));
}

async function wantPicture() {
  wantBoxes();
  // While an edit is on its way, the server may already have a film with other times.
  if (isDrawing || !S.film || !total() || S.broken || S.busy || [...S.drafts.values()].some(draft => draft.state === "saving")) return;
  const main = wantedPicture();
  const isMain = !S.playing && S.mode === "montage" && main.key !== S.picture.key;
  const small = isMain ? null : wantedThumbs().find(({ name, key }) => S.thumbs.get(name)?.key !== key);
  if (!isMain && (S.isLive || S.isDragging)) return;
  const area = !isMain && !S.playing && S.mode === "montage" ? sharpArea() : null, sharp = area && `${S.film.revision}|${S.out}|${Math.round(S.t * fps())}|${areaText(area)}|${area.px}`;
  if (sharp && S.sharpKey !== sharp) {
    isDrawing = true;
    try {
      const answer = await fetch(`/api/frame?output=${encodeURIComponent(S.out)}&t=${S.t.toFixed(4)}&w=${area.px}&area=${areaText(area)}&soon=1`);
      // What has changed meanwhile is drawn in the next round.
      const isMine = !S.isLive && !S.isDragging && wantedPicture().key === S.picture.key;
      if (isMine || !answer.ok) S.sharpKey = sharp;
      if (answer.ok && isMine) await showSharp(URL.createObjectURL(await answer.blob()), area);
    } catch { S.sharpKey = sharp; }
    isDrawing = false;
    render();
    return wantPicture();
  }
  if (!isMain && !small) { makeReady(); return prepare(); }
  isDrawing = true;
  const slow = isMain && setTimeout(() => { S.picture.slow = true; render(); }, 400);
  const { revision } = S.film, before = triedCount;
  let url = null, error = null, isRough = false;
  try {
    const answer = await fetch(`${isMain ? main.url : frameUrl(middle(small.id), 320)}&soon=1`);
    isRough = answer.status === 203;
    if (answer.ok) url = URL.createObjectURL(await answer.blob()); else error = (await answer.json()).message;
  } catch {
    error = "The server does not answer.";
  }
  clearTimeout(slow);
  if (small) {
    const known = S.thumbs.get(small.name);
    if (revision === S.film.revision) {
      S.thumbs.set(small.name, { key: small.key, url: url || known?.url });
      if (url && known?.url) setTimeout(URL.revokeObjectURL, 2000, known.url);
    } else if (url) URL.revokeObjectURL(url);
  } else {
    if (url && S.isLive && triedCount !== before) {
      // Something is being tried since this was asked for. It comes back when that ends.
      if (stillUrl) setTimeout(URL.revokeObjectURL, 1000, stillUrl);
      stillUrl = url;
    } else if (url) {
      await showStill(url);
      closeLive();
      // The sharp part belongs to the picture before.
      if (S.isSharp) hideSharp();
    }
    Object.assign(S.picture, { key: main.key, error, slow: false, isRough });
    if (!S.playing && wantedPicture().key === main.key) S.hold = false;
  }
  isDrawing = false;
  render();
  wantPicture();
}

async function showStill(url) {
  const old = stillUrl;
  $("still").src = stillUrl = url;
  await $("still").decode().catch(() => {});
  if (old) URL.revokeObjectURL(old);
}

// ---------- Clips are prepared while nobody waits for them, one after the other: then the film plays at once, and a slowed clip shows
// its new pictures.

const prepared = new Set();
let isReadying = false, readyTimer = 0;
/** A moment of every clip and video, from the scene at the playhead on. Each belongs to what its scene says. */
function readyMoments() {
  const look = code(JSON.stringify([S.film.template, S.out, fps()])), videos = bars => list(bars).flatMap(bar => [...(bar.kind === "video" ? [bar] : []), ...videos(bar.inside)]), now = S.line.scenes.findIndex(scene => scene.id === sceneAt(S.t));
  const own = S.line.scenes.map(scene => { const key = code(JSON.stringify([sceneOf(scene.id), scene.to - scene.from])); return [...scene.clips, ...videos(scene.elements)].map(bar => ({ key: `${look}|${key}|${scene.id}/${bar.slot ?? ""}/${bar.id}`, t: (bar.from + bar.to) / 2 })); });
  const over = videos(S.line.elements).map(bar => ({ key: `${look}|${code(JSON.stringify(at(`script/elements/${bar.id}`)))}|/${bar.id}`, t: (bar.from + bar.to) / 2 }));
  return [...own.slice(Math.max(0, now)), ...own.slice(0, Math.max(0, now)), over].flat();
}
function makeReady() {
  clearTimeout(readyTimer);
  // Not between two changes that follow each other.
  if (S.line && !isReadying) readyTimer = setTimeout(getReady, 400);
}
async function getReady() {
  if (isReadying || S.playing || S.wantPlay || S.busy || S.isLive || S.isDragging || S.mode !== "montage" || !S.line || S.broken || errorsIn(S.out).length) return;
  const main = wantedPicture(), isHere = S.picture.isRough && S.picture.key === main.key, next = isHere ? { key: main.key, t: S.t } : readyMoments().find(({ key }) => !prepared.has(key));
  if (!next) return;
  isReadying = true;
  try {
    const answer = await fetch(isHere ? main.url : frameUrl(snap(next.t), 160)), blob = await answer.blob();
    if (isHere && answer.ok && !S.playing && !S.isLive && !S.isDragging && wantedPicture().key === main.key && S.picture.key === main.key) await showStill(URL.createObjectURL(blob));
  } catch { /* It is asked for again when it has to be shown. */ }
  if (isHere && S.picture.key === main.key) { S.picture.isRough = false; S.sharpKey = null; }
  if (!isHere) { if (prepared.size > 2000) prepared.clear(); prepared.add(next.key); }
  isReadying = false;
  wantPicture();
}

// ---------- Time and playback

/** Two players take turns: while one shows a part of the film, the next part is loaded into the other. */
let video = $("film"), spare = $("film-next");
/** What the player holds: the whole preview, or a part of the film from `from` to `to`. */
const WHOLE = { from: 0, to: Infinity };
S.reel = WHOLE;
const heldAt = () => S.run ? S.t : S.reel.from + video.currentTime - 0.25 / fps();

function seek(t, isKept) {
  const chosen = S.sel;
  S.wantPlay = false;
  // This selects the scene that was playing.
  if (S.playing) stop();
  if (S.isLive && !S.writing) endLive(true);
  S.t = snap(t);
  S.hold = false;
  S.sel = isKept ? chosen : sceneAt(S.t) ?? S.sel;
  render();
  wantPicture();
}

const isCurrent = () => !!S.film && S.previews[S.out] === S.film.revision;

// ---------- Parts of the film. A few seconds are ready at once, while the whole preview is rendered behind them.

const PART = 5;
let parts = [], partChain = Promise.resolve();
const isFresh = part => part.revision === S.film.revision && part.out === S.out;
const partAt = t => parts.find(part => isFresh(part) && !part.isLoop && part.from <= t + 1e-3 && part.to > t + 2 / fps());

/** Renders some seconds and keeps them in memory, because the next part takes the place of the file. */
function makePart(from, to, isLoop) {
  const known = parts.find(part => isFresh(part) && part.from === from && part.to === to);
  if (known) return Promise.resolve(known);
  const out = S.out;
  partChain = partChain.catch(() => {}).then(async () => {
    const told = await api("/api/part", { output: out, from, to });
    const answer = await fetch(`/films/preview/${encodeURIComponent(told.name)}?v=${told.revision}-${from}`);
    if (!answer.ok) throw new Error("The part could not be read.");
    const part = { from: told.from, to: told.to, revision: told.revision, out, isLoop, url: URL.createObjectURL(await answer.blob()) };
    parts.push(part);
    const isHeld = part => part === S.reel || [video, spare].some(player => player.getAttribute("src") === part.url);
    for (const old of parts.filter(part => !isFresh(part)).concat(parts.filter(isFresh).slice(0, -6)).filter(part => !isHeld(part))) { URL.revokeObjectURL(old.url); parts = parts.filter(part => part !== old); }
    return part;
  });
  return partChain;
}

/** Plays from a moment on: the whole preview if it shows the present film, or else a part of it. */
async function playOn(t) {
  if (!S.wantPlay) return;
  if (isCurrent()) return start({ ...WHOLE, url: `/films/preview/${encodeURIComponent(S.out)}.mp4?v=${S.previews[S.out]}` }, t);
  if (errorsIn(S.out).length) {
    S.wantPlay = false;
    S.playError = `Fix ${plural(errorsIn(S.out).length, "error")} to see the film play.`;
    return render();
  }
  try {
    const part = partAt(t) ?? await makePart(t, Math.min(total(), t + PART));
    if (!S.wantPlay) return;
    await start(part, t);
  } catch (e) {
    Object.assign(S, { wantPlay: false, playError: reason(e) });
    return render();
  }
  if (S.playing && !S.job && !waiting.length) startRender({ export: false, output: S.out });
  queueNext();
}
/** Loads what comes after the part that is playing. */
async function queueNext() {
  const now = S.reel;
  if (!S.playing || now === WHOLE || S.loop || now.to === Infinity || now.to >= total() - 1.5 / fps() || now.next) return;
  now.next = true;
  try {
    const part = partAt(now.to) ?? await makePart(now.to, Math.min(total(), now.to + PART + 2));
    if (S.reel !== now || !S.playing || !parts.includes(part)) { now.next = null; return; }
    now.next = part;
    spare.src = part.url;
  } catch { now.next = null; }
}

async function start(reel, t) {
  if (video.getAttribute("src") !== reel.url) video.src = reel.url;
  try {
    if (video.readyState < 1) await new Promise((done, failed) => { video.onloadedmetadata = done; video.onerror = failed; });
    if (!S.wantPlay) return;
    // A little inside the frame, or rounding shows the one before.
    video.currentTime = Math.max(0, t - reel.from) + 0.25 / fps();
    const player = video;
    await new Promise(done => { player.onseeked = done; setTimeout(done, 1500); });
    if (!S.wantPlay) return;
    await video.play();
  } catch (e) {
    S.wantPlay = false;
    video.removeAttribute("src");
    if (e?.name === "NotAllowedError") S.playError = "The browser did not let the film start by itself. Press Play again.";
    else if (!S.isRetry && !S.loop) {
      // A preview that cannot be read is made again once, without asking anybody.
      delete S.previews[S.out];
      parts = [];
      S.isRetry = S.wantPlay = true;
      render();
      return playOn(t).finally(() => { S.isRetry = false; });
    } else { delete S.previews[S.out]; parts = []; remember(); S.playError = "The preview could not be played. Press Play to make it again."; }
    return render();
  }
  const isRunning = S.playing;
  Object.assign(S, { wantPlay: false, playing: true, hold: true, reel });
  render();
  if (!isRunning) tick();
}
/** Goes on with the next part, or with the whole preview once it is there. */
function goOn() {
  const { to, next } = S.reel;
  if (S.loop) { video.currentTime = 0.25 / fps(); video.play().catch(() => {}); return; }
  if (S.reel.to === Infinity || to >= total() - 1.5 / fps() || !S.film) return stop();
  if (next?.url && isFresh(next) && !isCurrent()) {
    [video, spare] = [spare, video];
    S.reel = next;
    video.currentTime = Math.max(0, to - next.from) + 0.25 / fps();
    video.play().catch(() => S.playing && stop());
    render();
    return queueNext();
  }
  S.wantPlay = true;
  playOn(to);
}
function stop() {
  const isDrawn = !!S.run;
  endRun();
  video.pause();
  spare.removeAttribute("src");
  if (S.reel !== WHOLE) S.reel.next = null;
  const back = S.loop?.back;
  S.playing = false;
  S.t = snap(back ?? (isDrawn ? S.t : heldAt()));
  S.wasDrawn = isDrawn;
  S.loop = null;
  if (back != null) S.hold = false;
  writeTaps();
  if (!$("panel").contains(document.activeElement) && !S.pick) S.sel = sceneAt(S.t) ?? S.sel;
  render();
  wantPicture();
}
function tick() {
  if (!S.playing || S.run) return;
  const before = sceneAt(S.t);
  if (!S.wantPlay) S.t = clamp(S.reel.from + video.currentTime, 0, total());
  if (sceneAt(S.t) !== before) render(); else paintTime();
  requestAnimationFrame(tick);
}
for (const player of [video, spare]) {
  player.onended = () => { if (S.playing && player === video) goOn(); };
  player.ontimeupdate = () => { if (S.playing && document.hidden && player === video) S.t = clamp(S.reel.from + video.currentTime, 0, total()); };
}

/** Plays some seconds over and over. A change of the film is taken up while it runs. */
async function loopRange(from, to) {
  const back = S.loop?.back ?? (S.playing ? heldAt() : S.t), own = { from: onFrame(clamp(from, 0, total())), back };
  own.to = onFrame(Math.min(total(), to, own.from + 20));
  if (S.playing) stop();
  Object.assign(S, { wantPlay: true, playError: null, loop: own });
  render();
  await flush();
  if (S.loop !== own) return;
  if (errorsIn(S.out).length) { Object.assign(S, { wantPlay: false, loop: null, playError: `Fix ${plural(errorsIn(S.out).length, "error")} to see it play.` }); return render(); }
  if (S.isSlow) return loopAgain(own);
  playDrawn(own.from, { ...own, isLoop: true });
}
async function loopAgain(own = S.loop) {
  if (!own || errorsIn(S.out).length) return;
  try {
    const part = await makePart(own.from, Math.min(own.to, total()), true);
    if (S.loop !== own) return;
    S.wantPlay = true;
    await start(part, part.from);
  } catch (e) {
    if (S.loop === own) { Object.assign(S, { wantPlay: false, loop: S.playing ? own : null, playError: reason(e) }); render(); }
  }
}

function paintTime() {
  keepInSight();
  paint();
}

// ---------- Rendering: one film at a time, a preview into the cache or an export into `out`

const waiting = [];
let isWorking = false;
const pause = ms => new Promise(done => setTimeout(done, ms));
const errorsIn = out => S.findings.filter(finding => finding.severity === "error" && (!out || !finding.outputs.length || finding.outputs.includes(out)));

function startRender(job) {
  waiting.push(job);
  work();
  render();
}
async function followJob(job) {
  S.job = { ...job, since: Date.now() };
  for (;;) {
    let told;
    try { told = await api("/api/render"); } catch (e) { if (!e.isOffline) throw e; await pause(1000); continue; }
    if (!told.running) { S.job = null; return told.result; }
    for (const name of ["export", "output", "done", "total", "scale"]) if (told[name] !== undefined) S.job[name] = told[name];
    render();
    await pause(250);
  }
}
async function work() {
  if (isWorking) return;
  isWorking = true;
  while (waiting.length) {
    const job = waiting[0];
    let result;
    try {
      await api("/api/render", job);
      result = await followJob(job);
    } catch (e) {
      // A render that this page did not start, or one from before it was loaded.
      if (e.status === 400 && /running/.test(e.message)) { finish(await followJob({ isForeign: true })); continue; }
      result = { error: "failed", message: e.message, export: job.export };
    }
    waiting.shift();
    finish(result, job);
  }
  isWorking = false;
  render();
}
function finish(result, job) {
  if (!result) return;
  if (result.export) {
    if (result.error) Object.assign(S, { exportError: result, exported: null });
    else Object.assign(S, { exported: result, exportError: null, copied: false });
    if (job && !$("export").open) toast(result.error ? "The export did not work" : `Exported ${plural(result.films.length, "film")}`, ["Show", openExport]);
  } else {
    for (const film of list(result.films)) S.previews[film.output] = result.revision;
    remember();
    if (job && result.error && result.error !== "invalid_film") S.playError = result.message;
  }
  render();
}

// ---------- What survives a reload

const memory = () => `agentframes:${S.film.dir}`;
const ROOM = "agentframes:room";
const remember = () => {
  try {
    localStorage.setItem(memory(), JSON.stringify(S.previews));
    localStorage.setItem(`${memory()}:locked`, JSON.stringify([...S.locked]));
    localStorage.setItem(ROOM, JSON.stringify({ mode: S.mode, side: S.side, isSnapping: S.isSnapping, shut: [...S.shut], widths: S.widths, ...(S.sized && { height: S.height }) }));
  } catch { /* private window */ }
};
function boot() {
  try { S.previews = JSON.parse(localStorage.getItem(memory())) || {}; } catch { S.previews = {}; }
  try { S.area = JSON.parse(localStorage.getItem(`${memory()}:area`)); } catch { S.area = null; }
  try { S.locked = new Set(JSON.parse(localStorage.getItem(`${memory()}:locked`)) ?? []); } catch { S.locked = new Set(); }
  try { const room = JSON.parse(localStorage.getItem(ROOM)) ?? {}; Object.assign(S, room, { sized: room.height != null, shut: new Set(room.shut ?? S.shut) }); applyWidths(); } catch { /* the usual arrangement */ }
  const place = new URLSearchParams(location.hash.slice(1));
  if (S.film.outputs.some(out => out.name === place.get("output"))) S.out = place.get("output");
  if (sceneOf(place.get("scene"))) S.sel = place.get("scene");
  if (Number(place.get("t")) >= 0 && place.has("t")) S.t = Number(place.get("t"));
  else S.t = middle(S.sel ?? scenes()[0]?.id) ?? 0;
  api("/api/render").then(async told => finish(told.running ? await followJob({ isForeign: true }) : told.result), () => {});
}
function keepPlace() {
  const place = `#${new URLSearchParams({ output: S.out ?? "", scene: S.sel ?? "", t: S.t.toFixed(3) })}`;
  if (!S.playing && location.hash !== place) { try { history.replaceState(null, "", place); } catch { /* too many in a short time */ } }
}

function toast(text, action, about) {
  const own = { text, action, about, id: Math.random() };
  S.toasts = [...S.toasts.filter(other => !about || other.about !== about).slice(-2), own];
  setTimeout(() => { S.toasts = S.toasts.filter(other => other !== own); render(); }, action ? 8000 : 6000);
  render();
}

