"use strict";

// ---------- Playing without rendering: the server draws the frames in order while the finished sound tells the time

/** Frames that are asked for ahead, so that a cut that takes long does not stop the picture; large ones fill the memory sooner. */
const AHEAD = 75, ROOM_AHEAD = 250e6, AT_ONCE = 4;
/** A picture of this width is drawn fast enough on most computers. Playing starts with it. */
const QUICK = 640, SMALLEST = 320;
const sound = new Audio();
sound.preload = "auto";
const cine = $("cine").getContext("2d", { alpha: false });
const mixes = new Map();
/** The sound of the present film, or `null` if it has none. */
async function mixOf(out = S.out) {
  const key = `${out}|${S.film.revision}`;
  if (!mixes.has(key)) {
    if (mixes.size > 8) mixes.clear();
    mixes.set(key, apiLater(`/api/sound?output=${encodeURIComponent(out)}`).then(told => told.src).catch(e => { mixes.delete(key); throw e; }));
  }
  return mixes.get(key);
}

/** Seconds of the film at which a sound begins, for those that do not begin with it. */
const zeros = new Map();
const soundZero = () => zeros.get(sound.getAttribute("src")) ?? 0, soundTime = () => sound.currentTime + soundZero(), moveSound = t => { sound.currentTime = Math.max(0, t - soundZero()); };
/** The sound of the film to play from a second on: the finished mix, or, before that is there, one that the server makes on the way. The first mix of a long film takes minutes. */
async function hearFrom(t, out) {
  const finished = mixOf(out), ready = await Promise.race([finished.then(src => ({ src })), pause(250)]);
  if (ready) return ready.src;
  const rough = api(`/api/sound?output=${encodeURIComponent(out)}&now=${t.toFixed(2)}`).then(told => { if (told.src) zeros.set(told.src, told.from); return told.src; });
  return Promise.any([finished, rough]).catch(() => finished);
}

/** What is playing: `from` and `to` in seconds, the frames that wait for their moment, and the ones on their way. */
function newRun(t, { from = 0, to = total(), isLoop = false } = {}) {
  return { t, from, to, isLoop, revision: S.film.revision, out: S.out, frames: new Map(), files: new Map(), asked: new Set(), shown: -1, wide: Math.min(QUICK, liveWidth()), most: Infinity, since: null, base: t, lateSince: null, isStill: true, step: 1, judged: 0, lag: 0 };
}
const aheadOf = run => clamp(Math.floor(ROOM_AHEAD / (run.wide ** 2 * 4 * (output()?.h ?? 9) / (output()?.w ?? 16))), 20, AHEAD);
const frameOf = t => Math.floor(t * fps() + 0.01);
const clockOf = run => run.isStill ? run.t : run.isMute ? run.base + (performance.now() - run.since) / 1000 : soundTime();

async function playDrawn(t, how) {
  const run = newRun(t, how);
  S.run = run;
  S.wantPlay = true;
  render();
  try {
    pump(run);
    makeCopies();
    run.src = await hearFrom(run.isLoop ? run.from : t, run.out);
    if (S.run !== run) return;
    run.isMute = !run.src;
    if (run.src) await cueSound(run, t);
    // Some frames in hand before it starts, but nobody waits long for them.
    const first = frameOf(t), began = performance.now(), has = n => run.frames.has(first + n) || (first + n) / fps() >= run.to;
    while (S.run === run && !run.error && !(has(0) && has(3) && (has(24) || performance.now() - began > 1200)) && performance.now() - began < 12000) await pause(8);
    if (S.run !== run) return;
    if (run.error) throw new Error(run.error);
    if (run.src) await sound.play();
    if (S.run !== run) return sound.pause();
    Object.assign(run, { isStill: false, since: performance.now(), base: t });
    Object.assign(S, { wantPlay: false, playing: true, hold: true });
    render();
    requestAnimationFrame(() => tickRun(run));
  } catch (e) {
    if (S.run !== run) return;
    endRun();
    Object.assign(S, { wantPlay: false, playing: false, loop: null, playError: e?.name === "NotAllowedError" ? "The browser did not let the film start by itself. Press Play again." : reason(e) });
    render();
  }
}
async function cueSound(run, t) {
  if (sound.getAttribute("src") !== run.src) sound.src = run.src;
  if (sound.readyState < 1) await new Promise((done, failed) => { sound.onloadedmetadata = done; sound.onerror = () => failed(new Error("The sound could not be read.")); });
  moveSound(t);
  await new Promise(done => { if (!sound.seeking && sound.readyState > 2) return done(); sound.oncanplay = done; setTimeout(done, 1500); });
}

/** Asks for the frames that come next, in order. In a loop the first ones follow the last ones. */
function pump(run) {
  if (S.run !== run) return;
  const now = Math.max(frameOf(clockOf(run)), frameOf(run.from)), first = frameOf(run.from), end = Math.max(first + 1, Math.ceil(run.to * fps() - 0.01));
  // On a busy computer only every second or third frame is asked for, from a moment on that can still be reached.
  const begin = run.isStill ? now : Math.ceil((now + (run.step > 1 ? Math.min(run.lag * fps(), 90) : 0)) / run.step) * run.step;
  for (let i = 0; i < aheadOf(run) && run.asked.size < AT_ONCE; i += run.step) {
    let n = begin + i;
    if (n >= end) { if (!run.isLoop) break; n = first + (n - end) % (end - first); }
    if (run.frames.get(n)?.revision === run.revision || run.asked.has(n) || n === run.shown) continue;
    run.asked.add(n);
    fetchFrame(run, n);
  }
}
async function fetchFrame(run, n) {
  const { revision } = run, asked = performance.now();
  try {
    let file = run.files.get(n);
    if (!file) {
      const answer = await fetch(`/api/frame?output=${encodeURIComponent(run.out)}&t=${((n + 0.01) / fps()).toFixed(4)}&w=${run.wide}&play=1`);
      if (!answer.ok) throw new Error((await answer.json()).message);
      file = await answer.blob();
      if (run.isLoop && run.revision === revision) run.files.set(n, file);
    }
    const picture = await createImageBitmap(file), took = (performance.now() - asked) / 1000;
    run.lag = run.lag ? run.lag * 0.7 + took * 0.3 : took;
    if (S.run === run && run.revision === revision) { run.frames.get(n)?.close(); picture.revision = revision; run.frames.set(n, picture); } else picture.close();
  } catch (e) {
    // While an edit is written a frame can fail; a film that cannot be drawn at all ends the playing.
    if (S.run === run && run.revision === revision && !S.busy) { run.fails = (run.fails ?? 0) + 1; if (run.fails > 6) run.error = bare(reason(e)); }
  }
  if (run.revision === revision) run.asked.delete(n);
  pump(run);
}

function tickRun(run) {
  if (S.run !== run || !S.playing) return;
  if (run.error) { S.playError = run.error; return stop(); }
  let t = clockOf(run);
  const end = run.isMute ? run.to : Math.min(run.to, sound.duration + soundZero() || Infinity);
  if (t >= end - 0.5 / fps() || !run.isMute && sound.ended) {
    if (!run.isLoop) { S.t = total(); return stop(); }
    t = run.from;
    Object.assign(run, { base: t, since: performance.now(), shown: -1 });
    if (!run.isMute) { moveSound(t); sound.play().catch(() => {}); }
  }
  const n = frameOf(t), first = frameOf(run.from), before = sceneAt(S.t);
  // The newest frame that is due, also a late one: better than a picture that stands.
  let due = -1;
  for (const key of run.frames.keys()) if (key <= n && key > due && (run.isLoop ? n - key < AHEAD : key > run.shown)) due = key;
  if (due >= 0 && due !== run.shown) {
    const picture = run.frames.get(due), canvas = cine.canvas;
    if (canvas.width !== picture.width || canvas.height !== picture.height) { canvas.width = picture.width; canvas.height = picture.height; }
    cine.drawImage(picture, 0, 0);
    run.shown = due;
  }
  for (const [key, picture] of run.frames) if (key < Math.max(due, n - 1) && !(run.isLoop && key < first + AHEAD && n > first + AHEAD) || key > n + 120 && !run.isLoop) { picture.close(); run.frames.delete(key); }
  const now = performance.now(), late = n - run.shown, hand = Math.max(-1, ...run.frames.keys()) - n;
  if (now - run.judged > 400) {
    run.judged = now;
    // A smaller picture is quicker to draw, and comes before the frames in hand run out; only if that is not enough frames are left out.
    // At the end of the film, or of a loop, few frames are left to have in hand.
    const isShort = late > run.step + 1 && hand < 2 || hand < 12 && !run.isLoop && run.to * fps() - n > 20;
    // Each new size starts the programs that read the videos again, so one has to show first what it is worth.
    if (isShort && run.wide > SMALLEST) { if (now - (run.resized ?? -1e9) > 3000) { run.resized = now; run.wide = run.most = Math.max(SMALLEST, Math.min(QUICK, run.wide - 160)); } }
    else if (late > run.step + 1 && hand < 2) run.step = Math.min(8, run.step + (late > 12 ? 2 : 1));
    else if (hand > 18) { if (run.step > 1) run.step--; else if (hand > aheadOf(run) * 0.8 && run.wide < Math.min(liveWidth(), run.most) && now - (run.calmSince ??= now) > 2000) { run.wide = Math.min(liveWidth(), Math.round(run.wide * 1.5 / 160) * 160); run.calmSince = now; } }
    if (hand <= 18) run.calmSince = null;
  }
  if (late < 90) run.lateSince = null; else run.lateSince ??= now;
  if (run.lateSince && now - run.lateSince > 5000 && !S.busy) return tooSlow(run, t);
  S.t = clamp(t, 0, total());
  pump(run);
  if (sceneAt(S.t) !== before) render(); else paintTime();
  requestAnimationFrame(() => tickRun(run));
}
function endRun() {
  const { run } = S;
  if (!run) return;
  S.run = null;
  sound.pause();
  for (const picture of run.frames.values()) picture.close();
}
/** The drawing cannot keep up: a rendered preview takes over. */
function tooSlow(run, t) {
  const { loop } = S;
  endRun();
  // For a minute; then it is tried again.
  S.isSlow = true;
  setTimeout(() => { S.isSlow = false; }, 60000);
  S.playing = false;
  toast("The computer is too busy to draw the film while it plays. A preview is rendered instead.", null, "slow");
  if (loop) { S.wantPlay = true; render(); return loopAgain(loop); }
  S.wantPlay = true;
  render();
  playOn(snap(t));
}
/** The film has changed while its preview plays: it goes on drawn, with the change. */
function drawOn() {
  const t = snap(heldAt());
  video.pause();
  S.playing = false;
  S.t = t;
  playDrawn(t);
}
/** An edit while the film plays: the frames and the sound of the new film take over where it is. */
async function refreshRun() {
  const { run } = S;
  if (!run || run.revision === S.film.revision && run.out === S.out) return;
  Object.assign(run, { revision: S.film.revision, to: run.isLoop ? Math.min(run.to, total()) : total(), asked: new Set(), fails: 0 });
  // The frames in hand are shown until the new ones are there, so that nothing stops.
  run.files.clear();
  pump(run);
  const src = await hearFrom(run.isLoop ? run.from : clockOf(run), run.out).catch(() => run.src);
  if (S.run !== run || src === run.src) return;
  const t = clockOf(run);
  run.src = src;
  run.isMute = !src;
  if (!src) { sound.pause(); Object.assign(run, { base: t, since: performance.now() }); return; }
  Object.assign(run, { isMute: true, base: t, since: performance.now() });
  await cueSound(run, t).catch(() => { run.src = null; });
  if (S.run !== run || !run.src) return;
  moveSound(clockOf(run));
  await sound.play().catch(() => {});
  run.isMute = false;
}

async function play() {
  if (S.playing) return stop();
  if (S.wantPlay) { endRun(); Object.assign(S, { wantPlay: false, loop: null }); render(); return wantPicture(); }
  Object.assign(S, { wantPlay: true, playError: null, loop: null });
  render();
  await flush();
  if (!S.wantPlay) return;
  if (S.t >= total() - 1.5 / fps()) S.t = 0;
  if (errorsIn(S.out).length) {
    Object.assign(S, { wantPlay: false, playError: `Fix ${plural(errorsIn(S.out).length, "error")} to see the film play.` });
    return render();
  }
  if (S.isSlow) return playOn(S.t);
  const area = areaOf();
  if (area) return playDrawn(S.t >= area.from - 1e-3 && S.t < area.to - 1.5 / fps() ? S.t : area.from, { ...area, isLoop: true });
  await almostReady();
  if (!S.wantPlay) return;
  // The preview plays without any drawing.
  if (isCurrent()) return playOn(S.t);
  playDrawn(S.t);
}
/** Waits for a preview that is there within seconds: drawing beside the render would stutter. */
async function almostReady() {
  const revision = S.film.revision, isNear = () => {
    const { job } = S, since = (Date.now() - job?.since) / 1000;
    return job && !job.export && job.output === S.out && job.revision === revision && S.film.revision === revision && job.done > 0 && since * (job.total / job.done - 1) < PATIENCE;
  };
  if (isCurrent() || !isNear()) return;
  S.isAwaiting = true;
  render();
  while (S.wantPlay && !isCurrent() && isNear()) await pause(100);
  S.isAwaiting = false;
  render();
}
/** Gets the sound and the small copies ready where the film would begin to play, while nobody does anything: then Play starts at once. */
let restTimer = 0, restKey = null;
function prepareToPlay() {
  if (!S.film || !total() || S.isSlow) return;
  const key = `${S.film.revision}|${S.out}`;
  if (key === restKey) return;
  restKey = key;
  clearTimeout(restTimer);
  restTimer = setTimeout(() => {
    if (!S.playing && !S.busy && !errorsIn(S.out).length) hearFrom(S.t, S.out).then(src => { if (src && !S.playing && !S.wantPlay && sound.getAttribute("src") !== src) sound.src = src; }, () => {});
    makeCopies();
  }, 500);
}
/** Has the small copies of the videos made from which the film plays, for one film after the other. */
let copiedKey = null;
async function makeCopies() {
  const key = filmKey();
  if (S.isCopying || key === copiedKey || errorsIn(S.out).length) return;
  S.isCopying = true;
  await apiLater(`/api/copies?output=${encodeURIComponent(S.out)}`).then(() => { copiedKey = key; }, () => {});
  S.isCopying = false;
  if (filmKey() !== key) makeCopies();
}

/** Seconds: how long an edit has to be past before a preview is rendered, and how long Play waits for one. */
const CALM = 3, PATIENCE = 8;
/** Seconds: a longer film is not rendered by itself. It would take hours and fill the disk, and it plays drawn. */
const LONG = 1800;
let atRest = 0, atRestKey = null;
const filmKey = () => `${S.film?.revision}|${S.out}`;
/** Renders the preview while nobody does anything. Only scenes that have changed are rendered again. */
function renderAtRest() {
  if (!S.film || !total() || total() > LONG || isCurrent() || filmKey() === atRestKey) return;
  const key = atRestKey = filmKey();
  clearTimeout(atRest);
  const soon = () => {
    if (filmKey() !== key || isCurrent() || errorsIn(S.out).length) return;
    const isBusy = S.playing || S.wantPlay || S.busy || S.job || waiting.length || S.isLive || S.isDragging || S.isCopying || document.hidden;
    if (isBusy) { atRest = setTimeout(soon, 1000); return; }
    startRender({ export: false, output: S.out });
  };
  atRest = setTimeout(soon, CALM * 1000);
}
