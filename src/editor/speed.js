"use strict";

// ---------- How fast a video or a sound plays. What is written about a file stays in its own seconds, so the page needs both ways:
// from what has played to the second of the file, and back, as `Pace` in project/pace.rs.

Object.assign(S, {
  /** The track whose beat a speed follows, how slow it is there, and on which beats. */
  beatHow: { track: null, slow: 0.4, every: 1 },
});

const LEAST_RATE = 0.1, MOST_RATE = 10, RAMP_EASE = "power2InOut";
const rateText = rate => `${+rate.toFixed(2)}×`;
/** Everything that can be written as `speed`, in one shape. */
function speedOf(value) {
  const own = isObject(value) ? value : { rate: value }, points = typeof own.rate === "number" ? [{ at: 0, rate: own.rate }] : list(own.rate).filter(point => Number.isFinite(point?.at) && point.rate > 0);
  return { points: (points.length ? points : [{ at: 0, rate: 1 }]).map(({ at, rate, ease }) => ({ at, rate, ease: ease ?? RAMP_EASE })), isRamp: Array.isArray(own.rate) && points.length > 0, pitch: own.pitch ?? "keep", frames: own.frames ?? "sharp" };
}
/** The shortest way to write it, `undefined` for one as recorded. */
function speedFrom({ points, isRamp, pitch, frames }) {
  const rate = isRamp ? points.map(({ at, rate, ease }) => ({ at, rate, ...(ease !== RAMP_EASE && { ease }) })) : points[0].rate, more = { ...(pitch !== "keep" && { pitch }), ...(frames !== "sharp" && { frames }) };
  return rate === 1 ? undefined : Object.keys(more).length ? { rate, ...more } : rate;
}
const isPlainSpeed = value => value == null || speedOf(value).points.every(({ rate }) => rate === 1);

const paces = new Map();
/** Seconds that have played against those of the file, counted from the first point, or nothing for one that plays as recorded. */
function paceOf(value) {
  if (isPlainSpeed(value)) return null;
  const { points } = speedOf(value), key = JSON.stringify([points, points.map(({ ease }) => !!easeKnown.get(ease))]);
  if (paces.has(key)) return paces.get(key);
  const nodes = [[0, points[0].at]], pieces = 48;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1], b = points[i], ease = curve(b.ease), step = (b.at - a.at) / pieces;
    for (let n = 0; n < pieces && step > 0; n++) { const [played, at] = nodes.at(-1), rate = a.rate + (b.rate - a.rate) * ease((n + 0.5) / pieces); nodes.push([played + step / Math.max(rate, LEAST_RATE), at + step]); }
  }
  const along = (x, from, to, first, last) => {
    let low = 0, high = nodes.length;
    while (low < high) { const middle = low + high >> 1; if (nodes[middle][from] <= x) low = middle + 1; else high = middle; }
    if (!low) return nodes[0][to] + (x - nodes[0][from]) * first;
    const a = nodes[low - 1], b = nodes[low];
    return b ? a[to] + (x - a[from]) * (b[to] - a[to]) / (b[from] - a[from]) : a[to] + (x - a[from]) * last;
  };
  const first = points[0].rate, last = points.at(-1).rate, pace = { fileAt: played => along(played, 0, 1, first, last), playedAt: second => along(second, 1, 0, 1 / first, 1 / last) };
  if (paces.size > 300) paces.clear();
  paces.set(key, pace);
  return pace;
}
/** The second of the file after so many have played since `from`; before it if there are less than none. */
const fileAfter = (speed, from, played) => { const pace = paceOf(speed); return pace ? pace.fileAt(pace.playedAt(from) + played) : from + played; };
/** How long a part of a file plays. */
const lastsFor = (speed, from, to) => { const pace = paceOf(speed); return pace && Number.isFinite(to) ? pace.playedAt(to) - pace.playedAt(from) : to - from; };

/** The speed of a clip, a video or a track as it is written, or as a pointer is changing it. */
function speedAt(item) {
  if (S.live?.speed?.key === barKey(item)) return S.live.speed.value;
  if (item.kind === "element") return read(item, "speed");
  return resolve(`${item.kind === "audio" ? "script/audio" : `script/scenes/${item.scene}/clips`}/${item.id}/speed`).value;
}
/** What a bar says about it. */
function viewSpeedMark(value) {
  if (isPlainSpeed(value)) return null;
  const rates = speedOf(value).points.map(({ rate }) => rate), least = Math.min(...rates), most = Math.max(...rates);
  return h("span", { key: "speed", class: "speedmark num", title: least === most ? `Plays at ${rateText(least)}` : `Its speed changes between ${rateText(least)} and ${rateText(most)}` }, least === most ? rateText(least) : `${+least.toFixed(1)}–${rateText(+most.toFixed(1))}`);
}

/** Whether something plays a file, and so can play it at another speed. */
const hasSpeed = item => ["clip", "audio"].includes(item?.kind) || item?.kind === "element" && read(item, "kind") === "video";

// ---------- Where it is written, and what of the file plays

function speedHow(item) {
  if (item.kind === "element") {
    const { base, over } = homeOf(item), home = over && S.scope === "scene" ? over : base, { begin, stop } = timesOfItem(item);
    return spanned({ item, begin, stop, src: read(item, "src"), from: read(item, "in") ?? 0, speed: steerProp(`${home}/speed`, () => read(item, "speed"), value => writes(item, { speed: value }), 1) });
  }
  const path = item.kind === "audio" ? `script/audio/${item.id}` : `script/scenes/${item.scene}/clips/${item.id}`, at_ = name => resolve(`${path}/${name}`).value, bar = item.kind === "audio" ? S.line?.audio.find(bar => bar.id === item.id) : clipBar(item);
  // Music that the film ends has no end of its own.
  const from = at_("in") ?? 0, isCut = !at_("loop") && bar?.from + lastsFor(at_("speed"), from, bar?.seconds ?? 0) > total() + 1e-3, out = at_("out") ?? (item.kind === "audio" && !isCut ? bar?.seconds : null), begin = bar?.from ?? 0;
  return spanned({ item, src: at_("src"), from, out, begin, stop: out == null ? bar?.to ?? 0 : begin + lastsFor(at_("speed"), from, out), speed: steerProp(`${path}/speed`, () => at_("speed"), value => write(`${path}/speed`, value), 1) });
}
/** A sound that goes round and round has no end that could move, unless one is written. */
const isRepeated = ({ id }) => !!at(`script/audio/${id}/loop`) && at(`script/audio/${id}/out`) == null;
function spanned(how) {
  const { from, out, begin, stop, src, speed } = how, end = out ?? Math.min(assetOf(src)?.seconds ?? Infinity, fileAfter(speed.shown(), from, stop - begin));
  return { ...how, key: speed.path, isOpen: out == null || how.item.kind === "audio" && isRepeated(how.item), end: Math.max(end, from + 0.05), lasts: Math.max(stop - begin, 0.05) };
}
const speedNow = how => S.live?.speed?.key === barKey(how.item) ? S.live.speed.value : how.speed.shown();

/** How much longer a scene gets with another speed of the clip that ends it. Where the file is over earlier than the scene, the scene
 *  gets shorter and no hole stays. If the length `moves`, the same part of the file plays as before. */
function speedGains({ item, src, from, end, isOpen, begin, stop }, value, moves) {
  if (item.kind !== "clip" || !takesScene(item, "to")) return 0;
  const played = stop - begin, lasts = !isOpen || moves ? lastsFor(value, from, end) : Math.min(played, leftIn(src, from, value)), gains = wholeFrames(lasts) - played;
  return Math.abs(gains) < 0.5 / fps() || gains > 0 && !moves ? 0 : gains;
}
/** The operations for a speed and for what follows from it. */
const speedOps = (how, value, moves) => [...how.speed.ops(value), ...followOps(how, { gains: speedGains(how, value, moves), end: how.end }, true)];
const changesLength = (how, isRamp) => !isRamp && how.item.kind === "clip" && S.curveAfter === "moves";

/** Shows a speed without writing it: the picture, and the bars with those that follow. */
function trySpeed(how, next) {
  const value = speedFrom(next), { item, begin, from, end } = how, key = barKey(item), moves = changesLength(how, next.isRamp), gains = speedGains(how, value, moves);
  S.live = { speed: { key, value } };
  if (item.kind === "clip") S.live.clips = { scene: item.scene, all: list(at(`script/scenes/${item.scene}/clips`)).map(clip => clip.id === item.id ? { ...clip, speed: value } : clip) };
  else if (item.kind === "audio" && !S.line.audio.find(bar => bar.id === item.id)?.loop) S.live.bars = { [key]: { from: begin, to: Math.min(total(), begin + lastsFor(value, from, end)) } };
  if (gains) { const home = lineScene(item.scene); S.live.scene = { id: item.scene, seconds: home.to - home.from + gains }; }
  tryLive(() => speedOps(how, value, moves));
  render();
}
async function setSpeed(how, next, label = "Change the speed", base) {
  const value = speedFrom(next), moves = changesLength(how, next.isRamp), gains = speedGains(how, value, moves), seq = await sendSteer({ ...how.speed, ops: () => speedOps(how, value, moves) }, () => value, label, base);
  if (seq && gains) toast(`${how.item.scene} is ${Math.abs(gains).toFixed(2)} s ${gains > 0 ? "longer" : "shorter"} now${moves ? "" : `, because ${fileName(how.src)} is over there`}.`, undoStep(seq), "info");
  return seq;
}

// ---------- One point, and the way to it

/** Eases that stay between two speeds; one that goes beyond them could stand still or run back. */
const RAMP_EASES = ["none", "power1InOut", "power2InOut", "power3InOut", "expoInOut", "power2In", "power2Out"];
const easeField = (label, value, set) => choiceField(label, value, [...new Set([...RAMP_EASES, value])].map(name => [name, easeName(name)]), set);
function viewRatePoint(how, now) {
  const { points } = now, at = S.ratePoint?.key === how.key ? S.ratePoint.i : -1, stretch = S.rateStretch?.key === how.key ? S.rateStretch.i : -1, i = points[at] ? at : -1, point = points[i], known = () => speedOf(how.speed.get()).points[i];
  const setWay = (i, ease) => setSpeed(how, { ...now, points: points.map((own, n) => n === i ? { ...own, ease } : own) });
  if (!point && stretch > 0 && points[stretch]) return h("div", { key: "stretch", class: "pair" }, h("div", { class: "wide" }, easeField(`From ${rateText(points[stretch - 1].rate)} to ${rateText(points[stretch].rate)}`, points[stretch].ease, ease => setWay(stretch, ease))));
  if (!point) return h("div", { key: "point", class: "f" }, h("p", { class: "soft" }, "Drag the line to pull a point out of it: up is faster. A click shows its handles, and a double click makes it straight or smooth."), h("button", { onclick: () => addRate(how, now) }, icon("plus"), "Add a point at the playhead"));
  const put = change => speedFrom({ ...speedOf(how.speed.get()), points: speedOf(how.speed.get()).points.map((own, n) => n === i ? { ...own, ...change } : own) });
  return h("div", { key: "point", class: "pair" },
    numberField("At", { path: `${how.key}#${i}/at`, value: point.at, look: () => known()?.at, ops: at => how.speed.ops(put({ at })), unit: "s", step: 0.05, least: points[i - 1]?.at ?? 0, most: points[i + 1]?.at ?? assetOf(how.src)?.seconds ?? 1e6, title: "Second of the file" }),
    numberField("Speed", { path: `${how.key}#${i}/rate`, value: point.rate, look: () => known()?.rate, ops: rate => how.speed.ops(put({ rate })), unit: "×", step: 0.05, least: LEAST_RATE, most: MOST_RATE }),
    i > 0 && h("div", { key: "ease", class: "wide" }, easeField("The way to it", point.ease, ease => setWay(i, ease))),
    bothAt(points, i) && h("div", { key: "pair", class: "wide" }, switchField("Its handles", S.isPaired && isSmoothAt(points, i) ? "both" : "alone", [["both", "Together", "They lie on one line, and turn together"], ["alone", "Apart", "Each is moved alone, which can leave a corner. Alt does that for one drag"]], way => { S.isPaired = way === "both"; const next = smoothed(points, i); if (S.isPaired && !isSmoothAt(points, i)) setSpeed(how, { ...now, points: next }, "Make it smooth"); else render(); })),
    h("button", { key: "remove", class: "link", title: "Del, or a double click on it", onclick: () => removeRate(how, now, i) }, "Remove this point"));
}

// ---------- Slow on the beat

/** Only a video that belongs to one scene, and not to a group in it, can follow a beat. */
const canFollowBeat = item => item.kind === "clip" || item.kind === "element" && item.source === "scene" && barsTo(item).length === 1;
function viewBeatSpeed(item, now) {
  const tracks = list(S.line?.audio).filter(bar => bar.role === "music" && bar.from != null), own = S.beatHow, track = tracks.find(bar => bar.id === own.track) ?? tracks[0], heard = track && heardIn(track.src);
  if (!tracks.length) return h("p", { key: "beat", class: "soft" }, "With music in the film, it can be slow on every beat and fast between.");
  const set = values => { Object.assign(own, values); render(); }, isMute = heard && !heard.beats?.length;
  return h("div", { key: "beat", class: "beatspeed", role: "group", "aria-label": "Slow on the beat" }, h("span", { class: "lab" }, "Slow on the beat"),
    tracks.length > 1 && choiceField("Of", track.id, tracks.map(bar => [bar.id, bar.id]), id => set({ track: id })),
    h("label", { key: "slow", class: "slide", title: "How fast it is on the beat" }, h("span", null, "On it"), h("input", { type: "range", min: "0.1", max: "0.9", step: "0.05", value: String(own.slow), "aria-valuetext": rateText(own.slow), oninput: e => set({ slow: Number(e.target.value) }) }), h("b", { class: "num" }, rateText(own.slow))),
    switchField("On every", String(own.every), [["1", "beat"], ["2", "2nd"], ["4", "4th"], ["8", "8th"]], every => set({ every: Number(every) })),
    isMute ? h("p", { class: "soft" }, `No clear beat was heard in ${track.id}.`) : h("button", { disabled: !!S.busy, title: "Writes a ramp that is over at the same second of its file as now", onclick: () => followBeat(item, track.id, now) }, icon("sound"), `Follow the beat${tracks.length > 1 ? "" : ` of ${track.id}`}`));
}
function followBeat(item, track, now) {
  const { slow, every } = S.beatHow, frames = isPlainSpeed(speedAt(item)) ? "flow" : now.frames;
  S.ratePoint = null;
  return postChange("/api/velocity", { scene: item.scene, video: item.id, track, slow, every, frames, output: S.out }, "Follow the beat").then(told => told && toast(`${item.id} is slow on ${every === 1 ? "every beat" : `every ${every}${every === 2 ? "nd" : "th"} beat`} of ${track} now.`, undoStep(told.seq), "info"));
}

// ---------- The controls

const FRAME_WAYS = [["sharp", "Sharp", "Repeats recorded pictures. Nothing to wait for; slow parts go in steps."], ["blend", "Blend", "Mixes the pictures next to each other. A short wait; slow parts look soft, fast ones blurred."], ["flow", "Flow", "Makes new pictures from the movement. Looks best when slow, and takes longest to prepare, once for each change."]];
/** What shows between the recorded pictures, what that costs, and a word when there are too few. */
function viewFrames(how, now) {
  const { frames, points } = now, rate = assetOf(how.src)?.fps, slowest = Math.min(...points.map(point => point.rate)), set = frames => setSpeed(how, { ...now, frames }, "Change the pictures between");
  return h("div", { key: "frames", class: "f" }, switchField("Between frames", frames, FRAME_WAYS, set), h("p", { class: "soft" }, FRAME_WAYS.find(([name]) => name === frames)?.[2]),
    frames === "sharp" && lacksFrames(how, points) && h("div", { class: "note row" }, h("p", { class: "grow" }, `At ${rateText(slowest)} the recording has ${+(rate * slowest).toFixed(1)} pictures a second, and the film shows ${+fps().toFixed(2)}.`), h("button", { onclick: () => set("flow") }, "Use Flow")));
}
function viewSpeed(item) {
  const how = speedHow(item), value = speedNow(how), now = speedOf(value), { points, isRamp } = now, asset = assetOf(how.src), isSound = item.kind === "audio", isChanged = !isPlainSpeed(value), even = points[0].rate;
  const setKind = kind => { S.ratePoint = S.rateStretch = null; setSpeed(how, kind === "ramp" ? rampOf(how, now) : { ...now, isRamp: false, points: [{ ...points[0], rate: +clamp((how.end - how.from) / how.lasts, LEAST_RATE, MOST_RATE).toFixed(2) }] }); };
  return part("speed", "Speed", [
    switchField("It plays", isRamp ? "ramp" : "even", [["even", "Evenly", "At one speed"], ["ramp", "As a ramp", "The speed changes while it plays"]], setKind),
    !isRamp && h("div", { key: "even", class: "rateline" }, numberField("Speed", { path: `${how.key}#rate`, value: even, look: () => speedOf(how.speed.get()).points[0].rate, ops: rate => speedOps(how, speedFrom({ ...speedOf(how.speed.get()), points: [{ ...points[0], rate }], isRamp: false }), changesLength(how, false)), unit: "×", step: 0.05, least: LEAST_RATE, most: MOST_RATE, title: "1 is as recorded, 0.5 half as fast" }),
      h("div", { class: "switch", role: "group", "aria-label": "Usual speeds" }, [0.25, 0.5, 1, 2, 4].map(rate => h("button", { key: rate, "aria-pressed": String(even === rate), onclick: () => even === rate || setSpeed(how, { ...now, points: [{ ...points[0], rate }] }) }, rateText(rate))))),
    isRamp && viewRateCurve(how, now), isRamp && viewRatePoint(how, now),
    item.kind === "clip" && viewLengthChoice(),
    h("div", { key: "part", class: "acts" }, h("button", { title: "Slow down or speed up a part, with soft edges. Ctrl drag over its bar chooses one.", onclick: () => partHere(item) }, icon("watch"), "Speed of a part…"), !isRamp && h("button", { title: "In place of the timeline (G)", onclick: () => openRate(item) }, icon("graph"), "Curve")),
    viewCurves(how, now), item.kind !== "clip" && viewLengthChoice(),
    isChanged && !isSound && viewFrames(how, now),
    isChanged && (isSound || asset?.has_sound) && switchField("Pitch", now.pitch, [["keep", "Keeps", "It sounds as high as recorded"], ["follow", "Follows", "Deeper when slow and higher when fast, as on tape"]], pitch => setSpeed(how, { ...now, pitch })),
    canFollowBeat(item) && viewBeatSpeed(item, now)], isChanged && h("span", { class: "soft num" }, viewSpeedMark(value).kids));
}
