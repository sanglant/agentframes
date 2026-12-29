"use strict";

// ---------- Pictures. One request at a time; the picture at the playhead goes before the small ones.

let isDrawing = false, stillUrl = null;
const code = text => { let sum = 5381; for (let i = 0; i < text.length; i++) sum = (sum * 33 ^ text.charCodeAt(i)) >>> 0; return sum; };

function wantedPicture() {
  const width = Math.min(output()?.w || 1920, Math.ceil(($("frame").clientWidth || 960) * devicePixelRatio / 160) * 160);
  return { key: [S.film.revision, S.out, Math.round(S.t * fps()), width].join("|"), url: frameUrl(S.t, width) };
}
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
  if (!isMain && !small) return;
  isDrawing = true;
  const slow = isMain && setTimeout(() => { S.picture.slow = true; render(); }, 400);
  const revision = S.film.revision;
  let url = null, error = null;
  try {
    const answer = await fetch(isMain ? main.url : frameUrl(middle(small.id), 320));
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
    if (url) {
      const old = stillUrl;
      $("still").src = stillUrl = url;
      await $("still").decode().catch(() => {});
      if (old) URL.revokeObjectURL(old);
    }
    Object.assign(S.picture, { key: main.key, error, slow: false });
    if (!S.playing && wantedPicture().key === main.key) S.hold = false;
  }
  isDrawing = false;
  render();
  wantPicture();
}

// ---------- Time and playback

const video = $("film");

function seek(t, isKept) {
  const chosen = S.sel;
  S.wantPlay = false;
  // This selects the scene that was playing.
  if (S.playing) stop();
  S.t = snap(t);
  S.hold = false;
  S.sel = isKept ? chosen : sceneAt(S.t) ?? S.sel;
  render();
  wantPicture();
}

const isCurrent = () => !!S.film && S.previews[S.out] === S.film.revision;

async function play() {
  if (S.playing) return stop();
  if (S.wantPlay) { S.wantPlay = false; return render(); }
  Object.assign(S, { wantPlay: true, tries: 0, playError: null });
  render();
  await flush();
  playSoon();
}
function playSoon() {
  if (!S.wantPlay) return;
  if (isCurrent() || S.tries > 2) return start();
  if (errorsIn(S.out).length) {
    S.wantPlay = false;
    S.playError = `Fix ${plural(errorsIn(S.out).length, "error")} to render a new preview.`;
    return render();
  }
  S.tries++;
  startRender({ export: false, output: S.out });
}
async function start() {
  const src = `/films/preview/${encodeURIComponent(S.out)}.mp4?v=${S.previews[S.out]}`, isNew = video.getAttribute("src") !== src;
  if (isNew) video.src = src;
  try {
    if (video.readyState < 1) await new Promise((done, failed) => { video.onloadedmetadata = done; video.onerror = failed; });
    if (!S.wantPlay) return;
    const from = S.t >= total() - 1.5 / fps() ? 0 : S.t;
    // A little inside the frame, or rounding shows the one before.
    video.currentTime = from + 0.25 / fps();
    await new Promise(done => { video.onseeked = done; setTimeout(done, 1500); });
    if (!S.wantPlay) return;
    await video.play();
  } catch (e) {
    S.wantPlay = false;
    video.removeAttribute("src");
    if (e?.name === "NotAllowedError") S.playError = "The browser did not let the film start by itself. Press Play again.";
    else { delete S.previews[S.out]; remember(); S.playError = "The preview file could not be played. Press Play to render it again."; }
    return render();
  }
  Object.assign(S, { wantPlay: false, playing: true, hold: true });
  render();
  tick();
}
function stop() {
  video.pause();
  S.playing = false;
  S.t = snap(video.currentTime - 0.25 / fps());
  if (!$("panel").contains(document.activeElement) && !S.pick) S.sel = sceneAt(S.t) ?? S.sel;
  render();
  wantPicture();
}
function tick() {
  if (!S.playing) return;
  const before = sceneAt(S.t);
  S.t = Math.min(video.currentTime, total());
  if (sceneAt(S.t) !== before) render(); else paintTime();
  requestAnimationFrame(tick);
}
video.onended = () => { if (S.playing) stop(); };
video.ontimeupdate = () => { if (S.playing && document.hidden) S.t = Math.min(video.currentTime, total()); };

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
    if (job && S.wantPlay) {
      if (result.error) Object.assign(S, { wantPlay: false, playError: result.error === "invalid_film" ? "The film has errors, so there is no new preview." : result.message });
      else playSoon();
    }
  }
  render();
}

// ---------- What survives a reload

const memory = () => `agentframes:${S.film.dir}`;
const ROOM = "agentframes:room";
const remember = () => {
  try {
    localStorage.setItem(memory(), JSON.stringify(S.previews));
    localStorage.setItem(ROOM, JSON.stringify({ mode: S.mode, side: S.side, isSnapping: S.isSnapping, ...(S.sized && { height: S.height }) }));
  } catch { /* private window */ }
};
function boot() {
  try { S.previews = JSON.parse(localStorage.getItem(memory())) || {}; } catch { S.previews = {}; }
  try { Object.assign(S, JSON.parse(localStorage.getItem(ROOM))); } catch { /* the usual arrangement */ }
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

