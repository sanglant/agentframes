"use strict";

// ---------- How fast a video or a sound plays. What is written about a file stays in its own seconds, so the page needs both ways:
// from what has played to the second of the file, and back, as `Pace` in project/pace.rs.

Object.assign(S, {
  /** The point of a ramp that is changed, by the path of the speed; the part of the file that a curve shows while it is dragged. */
  ratePoint: null, rateSpan: null,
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

// ---------- Where it is written, and what of the file plays

function speedHow(item) {
  if (item.kind === "element") {
    const { base, over } = homeOf(item), home = over && S.scope === "scene" ? over : base, { begin, stop } = timesOfItem(item);
    return spanned({ item, begin, stop, src: read(item, "src"), from: read(item, "in") ?? 0, speed: steerProp(`${home}/speed`, () => read(item, "speed"), value => writes(item, { speed: value }), 1) });
  }
  const path = item.kind === "audio" ? `script/audio/${item.id}` : `script/scenes/${item.scene}/clips/${item.id}`, at_ = name => resolve(`${path}/${name}`).value, bar = item.kind === "audio" ? S.line?.audio.find(bar => bar.id === item.id) : clipBar(item);
  const from = at_("in") ?? 0, out = at_("out") ?? (item.kind === "audio" ? bar?.seconds : null), begin = bar?.from ?? 0;
  return spanned({ item, src: at_("src"), from, out, begin, stop: out == null ? bar?.to ?? 0 : begin + lastsFor(at_("speed"), from, out), speed: steerProp(`${path}/speed`, () => at_("speed"), value => write(`${path}/speed`, value), 1) });
}
function spanned(how) {
  const { from, out, begin, stop, src, speed } = how, end = out ?? Math.min(assetOf(src)?.seconds ?? Infinity, fileAfter(speed.shown(), from, stop - begin));
  return { ...how, key: speed.path, end: Math.max(end, from + 0.05), lasts: Math.max(stop - begin, 0.05) };
}
const speedNow = how => S.live?.speed?.key === barKey(how.item) ? S.live.speed.value : how.speed.shown();

/** Shows a speed without writing it: the picture, and the bars with those that follow. */
function trySpeed(how, next) {
  const value = speedFrom(next), { item, begin, from, end } = how, key = barKey(item);
  S.live = { speed: { key, value } };
  if (item.kind === "clip") S.live.clips = { scene: item.scene, all: list(at(`script/scenes/${item.scene}/clips`)).map(clip => clip.id === item.id ? { ...clip, speed: value } : clip) };
  else if (item.kind === "audio" && !S.line.audio.find(bar => bar.id === item.id)?.loop) S.live.bars = { [key]: { from: begin, to: Math.min(total(), begin + lastsFor(value, from, end)) } };
  tryLive(() => how.speed.ops(value));
  render();
}
async function setSpeed(how, next, label = "Change the speed", base) {
  const value = speedFrom(next), seq = await sendSteer({ ...how.speed, ops: () => how.speed.ops(value) }, () => value, label, base);
  if (seq) speedDone(how)?.(seq);
  return seq;
}
const speedDone = ({ item }) => item.kind === "clip" ? seq => offerFit(item, seq) : undefined;

// ---------- Ready ramps

/** Shares of the part that plays, and rates that are brought to where it takes as long as before. */
const RAMPS = [
  ["Slow in the middle", [[0.2, 2], [0.38, 0.4], [0.62, 0.4], [0.8, 2]]], ["Fast in the middle", [[0.2, 0.6], [0.38, 3], [0.62, 3], [0.8, 0.6]]],
  ["Fast to slow", [[0.4, 2.5], [0.65, 0.5]]], ["Slow to fast", [[0.35, 0.5], [0.6, 2.5]]],
  ["Two pulses", [[0.12, 2], [0.24, 0.4], [0.34, 0.4], [0.46, 2], [0.56, 2], [0.68, 0.4], [0.78, 0.4], [0.9, 2]]],
];
function rampFrom(how, shape) {
  const { from, end, lasts } = how, points = shape.map(([share, rate]) => ({ at: ms(from + share * (end - from)), rate, ease: RAMP_EASE })), more = lastsFor(points.map(({ at, rate }) => ({ at, rate })), from, end) / lasts;
  return points.map(point => ({ ...point, rate: +clamp(point.rate * more, LEAST_RATE, MOST_RATE).toFixed(3) }));
}

// ---------- The curve: across is the part of the file that plays, up is faster, and double is as far as half

const RATE_W = 268, RATE_H = 116, RATE_LINES = [0.25, 0.5, 1, 2, 4];
const rateY = rate => RATE_H / 2 - Math.log10(rate) * RATE_H / 2;
/** The path of the rates between two seconds of the file. */
function ratePath(points, from, end, x = at => (at - from) / (end - from) * RATE_W, y = rateY) {
  const steps = 20, parts = [`M${x(Math.min(from, points[0].at)).toFixed(1)} ${y(points[0].rate).toFixed(1)}`];
  points.forEach((point, i) => {
    const before = points[i - 1], ease = before && curve(point.ease);
    for (let n = 1; before && n < steps; n++) parts.push(`L${x(before.at + (point.at - before.at) * n / steps).toFixed(1)} ${y(before.rate + (point.rate - before.rate) * ease(n / steps)).toFixed(1)}`);
    parts.push(`L${x(point.at).toFixed(1)} ${y(point.rate).toFixed(1)}`);
  });
  return `${parts.join("")}L${x(Math.max(end, points.at(-1).at)).toFixed(1)} ${y(points.at(-1).rate).toFixed(1)}`;
}
function rateHere(points, at) {
  const i = points.findIndex(point => point.at > at);
  if (i < 1) return (i < 0 ? points.at(-1) : points[0]).rate;
  const [a, b] = [points[i - 1], points[i]];
  return a.rate + (b.rate - a.rate) * curve(b.ease)((at - a.at) / (b.at - a.at));
}
const NEAT_RATES = [0.1, 0.25, 0.5, 1, 2, 4, 10];

function viewRateCurve(how, now) {
  const { points } = now, key = how.key, [from, end] = S.rateSpan?.key === key ? S.rateSpan.span : [how.from, how.end], x = at => (at - from) / (end - from) * RATE_W, chosen = S.ratePoint?.key === key ? S.ratePoint.i : -1;
  const isIn = t => t >= from - 1e-3 && t <= end + 1e-3, t = isInside(S.t, how.begin - 1 / fps(), how.stop) ? fileAfter(speedNow(how), how.from, S.t - how.begin) : null, choose = i => { S.ratePoint = { key, i }; };
  const placed = (all, i, at, rate) => all.with(i, { ...all[i], at: ms(clamp(at, Math.max(all[i - 1] ? all[i - 1].at + 0.01 : 0, from), Math.min(all[i + 1] ? all[i + 1].at - 0.01 : Infinity, end))), rate: +clamp(rate, LEAST_RATE, MOST_RATE).toFixed(2) });
  const drag = (e, all, i, isNew) => {
    e.preventDefault(); e.stopPropagation();
    const svg = e.currentTarget.closest("svg"), area = svg.getBoundingClientRect(), k = area.width / (RATE_W + 16), base = all[i], { revision } = S.film;
    let next = null;
    choose(i);
    render();
    // Del then takes the point away, and not the clip.
    const take = () => setTimeout(() => document.querySelector('.ratepoint[data-on="true"]')?.focus({ preventScroll: true }));
    take();
    S.rateSpan = { key, span: [from, end] };
    follow(e, {
      move: ({ dx, dy, e }) => {
        let second = base.at + dx / k / RATE_W * (end - from), rate = 10 ** ((RATE_H / 2 - rateY(base.rate) - dy / k) / (RATE_H / 2));
        if (S.isSnapping && !e.altKey) { rate = NEAT_RATES.find(neat => Math.abs(rateY(neat) - rateY(rate)) < 3) ?? rate; if (t != null && Math.abs(x(t) - x(second)) < 4) second = t; }
        if (e.shiftKey) Math.abs(dx) > Math.abs(dy) ? rate = base.rate : second = base.at;
        next = placed(all, i, second, rate);
        trySpeed(how, { ...now, points: next, isRamp: true });
      },
      end: () => { S.rateSpan = null; setSpeed(how, { ...now, points: next, isRamp: true }, undefined, revision).then(take); },
      click: () => { S.rateSpan = null; if (isNew) setSpeed(how, { ...now, points: all, isRamp: true }, "Add a point").then(take); },
      cancel: () => { S.rateSpan = S.live = null; if (isNew) S.ratePoint = null; endLive(false); },
    });
  };
  const add = e => {
    if (e.button) return;
    const area = e.currentTarget.closest("svg").getBoundingClientRect(), at = ms(clamp(from + ((e.clientX - area.left) / area.width * (RATE_W + 16) - 8) / RATE_W * (end - from), from, end)), i = points.findIndex(point => point.at > at), n = i < 0 ? points.length : i;
    if (points.some(point => Math.abs(point.at - at) < 0.02)) return;
    drag(e, points.toSpliced(n, 0, { at, rate: +rateHere(points, at).toFixed(2), ease: points[n]?.ease ?? RAMP_EASE }), n, true);
  };
  const keys = (e, i) => {
    const by = ARROWS[e.key];
    if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); e.stopPropagation(); return S.busy || removeRate(how, now, i); }
    if (!by || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault(); e.stopPropagation(); choose(i);
    const next = { ...now, points: placed(points, i, points[i].at + by[0] * (end - from) * (e.shiftKey ? 0.1 : 0.01), points[i].rate * 1.05 ** (-by[1] * (e.shiftKey ? 5 : 1))) }, { revision } = S.rest?.key === key ? S.rest : S.film, span = [from, end];
    // The part that shows stays while the keys are used, or a video without an end would slide away under them.
    S.rateSpan = { key, span };
    trySpeed(how, next);
    restKeys(key, () => { S.rateSpan = null; return setSpeed(how, next, undefined, revision); }, S.live);
    S.rest.revision = revision;
  };
  const beyond = points.filter(point => !isIn(point.at)).length;
  return [h("div", { key: "curve", class: "ratecurve" }, h("svg", { viewBox: `-8 -8 ${RATE_W + 16} ${RATE_H + 16}`, role: "group", "aria-label": "Speed over the part of the file that plays" },
      h("path", { key: "axis", class: "axis", d: `M0 0V${RATE_H}M${RATE_W} 0V${RATE_H}${RATE_LINES.map(rate => `M0 ${rateY(rate).toFixed(1)}H${RATE_W}`).join("")}` }), h("path", { key: "one", class: "one", d: `M0 ${RATE_H / 2}H${RATE_W}` }),
      t != null && isIn(t) && h("path", { key: "now", class: "nowline", d: `M${x(t).toFixed(1)} 0V${RATE_H}` }),
      h("path", { key: "shape", class: "shape", d: ratePath(points, from, end) }), h("path", { key: "grab", class: "grab", d: ratePath(points, from, end), onpointerdown: add }),
      points.map((point, i) => isIn(point.at) && h("circle", { key: `p${i}`, class: "ratepoint", "data-on": i === chosen, cx: x(point.at).toFixed(1), cy: rateY(point.rate).toFixed(1), r: 6, tabindex: "0", role: "slider", "aria-label": `Point ${i + 1} of ${points.length}`, "aria-valuetext": `${rateText(point.rate)} at ${secondsText(point.at)} of the file`, "aria-valuenow": String(point.rate), "aria-valuemin": String(LEAST_RATE), "aria-valuemax": String(MOST_RATE),
        onpointerdown: e => { if (!e.button) drag(e, points, i); }, onfocus: () => { if (chosen !== i) { choose(i); render(); } }, ondblclick: () => S.busy || removeRate(how, now, i), onkeydown: e => keys(e, i) }))),
    RATE_LINES.map(rate => h("span", { key: rate, class: "num", "aria-hidden": "true", style: `top:${((rateY(rate) + 8) / (RATE_H + 16) * 100).toFixed(1)}%` }, rateText(rate)))),
    h("div", { key: "ends", class: "stagehow soft num" }, h("span", null, secondsText(from)), h("span", { title: "Seconds of the file" }, "of the file"), h("span", null, secondsText(end))),
    beyond > 0 && h("p", { key: "beyond", class: "soft" }, `${plural(beyond, "point")} ${beyond === 1 ? "lies" : "lie"} in a part of the file that does not play.`)];
}
/** Without its last point it plays at that rate all the time. */
function removeRate(how, now, i) {
  const points = now.points.toSpliced(i, 1);
  S.ratePoint = null;
  setSpeed(how, points.length ? { ...now, points } : { ...now, points: [now.points[i]], isRamp: false }, "Remove the point");
}

/** Eases that stay between two speeds; one that goes beyond them could stand still or run back. */
const RAMP_EASES = ["none", "power1InOut", "power2InOut", "power3InOut", "expoInOut", "power2In", "power2Out"];
const easeField = (label, value, set) => choiceField(label, value, [...new Set([...RAMP_EASES, value])].map(name => [name, easeName(name)]), set);
function viewRatePoint(how, now) {
  const { points } = now, i = S.ratePoint?.key === how.key ? S.ratePoint.i : -1, point = points[i], known = () => speedOf(how.speed.get()).points[i];
  if (!point) return h("p", { key: "point", class: "soft" }, "Click the line to add a point, and drag points: up is faster.");
  const put = change => speedFrom({ ...speedOf(how.speed.get()), points: speedOf(how.speed.get()).points.map((own, n) => n === i ? { ...own, ...change } : own) });
  return h("div", { key: "point", class: "pair" },
    numberField("At", { path: `${how.key}#${i}/at`, value: point.at, look: () => known()?.at, ops: at => how.speed.ops(put({ at })), done: speedDone(how), unit: "s", step: 0.05, least: points[i - 1]?.at ?? 0, most: points[i + 1]?.at ?? assetOf(how.src)?.seconds ?? 1e6, title: "Second of the file" }),
    numberField("Speed", { path: `${how.key}#${i}/rate`, value: point.rate, look: () => known()?.rate, ops: rate => how.speed.ops(put({ rate })), done: speedDone(how), unit: "×", step: 0.05, least: LEAST_RATE, most: MOST_RATE }),
    i > 0 && h("div", { key: "ease", class: "wide" }, easeField("The way to it", point.ease, ease => setSpeed(how, { ...now, points: points.map((own, n) => n === i ? { ...own, ease } : own) }))),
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

const FRAME_WAYS = [["sharp", "Sharp", "Repeats the recorded pictures. Good for up to half the speed of the film's rate"], ["blend", "Blend", "Mixes two pictures"], ["flow", "Flow", "Makes new pictures from the movement. Looks best and takes longest to prepare"]];
function viewSpeed(item) {
  const how = speedHow(item), value = speedNow(how), now = speedOf(value), { points, isRamp } = now, asset = assetOf(how.src), isSound = item.kind === "audio", isChanged = !isPlainSpeed(value), even = points[0].rate;
  const setKind = kind => { S.ratePoint = null; setSpeed(how, kind === "ramp" ? { ...now, isRamp: true, points: [0.25, 0.75].map(share => ({ at: ms(how.from + share * (how.end - how.from)), rate: even, ease: RAMP_EASE })) } : { ...now, isRamp: false, points: [{ ...points[0], rate: +clamp((how.end - how.from) / how.lasts, LEAST_RATE, MOST_RATE).toFixed(2) }] }); };
  return part("speed", "Speed", [
    switchField("It plays", isRamp ? "ramp" : "even", [["even", "Evenly", "At one speed"], ["ramp", "As a ramp", "The speed changes while it plays"]], setKind),
    !isRamp && h("div", { key: "even", class: "rateline" }, numberField("Speed", { path: `${how.key}#rate`, value: even, look: () => speedOf(how.speed.get()).points[0].rate, ops: rate => how.speed.ops(speedFrom({ ...speedOf(how.speed.get()), points: [{ ...points[0], rate }], isRamp: false })), done: speedDone(how), unit: "×", step: 0.05, least: LEAST_RATE, most: MOST_RATE, title: "1 is as recorded, 0.5 half as fast" }),
      h("div", { class: "switch", role: "group", "aria-label": "Usual speeds" }, [0.25, 0.5, 1, 2, 4].map(rate => h("button", { key: rate, "aria-pressed": String(even === rate), onclick: () => even === rate || setSpeed(how, { ...now, points: [{ ...points[0], rate }] }) }, rateText(rate))))),
    isRamp && viewRateCurve(how, now), isRamp && viewRatePoint(how, now),
    h("div", { key: "ready", class: "ramps", role: "group", "aria-label": "Ready ramps" }, RAMPS.map(([name, shape]) => h("button", { key: name, class: "icon", "aria-label": name, title: `${name}. It takes as long as now.`, onclick: () => { S.ratePoint = null; setSpeed(how, { ...now, isRamp: true, points: rampFrom(how, shape) }, name); } },
      h("svg", { viewBox: "0 0 40 22", "aria-hidden": "true" }, h("path", { d: ratePath(shape.map(([at, rate]) => ({ at, rate, ease: RAMP_EASE })), 0, 1, at => at * 40, rate => 11 - Math.log10(rate) * 18) }))))),
    isChanged && !isSound && switchField("Between frames", now.frames, FRAME_WAYS, frames => setSpeed(how, { ...now, frames })),
    isChanged && (isSound || asset?.has_sound) && switchField("Pitch", now.pitch, [["keep", "Keeps", "It sounds as high as recorded"], ["follow", "Follows", "Deeper when slow and higher when fast, as on tape"]], pitch => setSpeed(how, { ...now, pitch })),
    canFollowBeat(item) && viewBeatSpeed(item, now)], isChanged && h("span", { class: "soft num" }, viewSpeedMark(value).kids));
}
