"use strict";

// ---------- The curve of a speed: across is the file, up is faster, and double is as far as half. It lies in the properties, or wide in
// place of the timeline.

Object.assign(S, {
  /** The point that is chosen, or the stretch by the point at its end, with the path of the speed. */
  ratePoint: null, rateStretch: null,
  /** The part of the file that a curve shows while it is dragged; the part that somebody zoomed to; how long it played before a drag. */
  rateSpan: null, rateView: null, rateWas: null,
  /** The bar whose curve lies in place of the timeline, the frame at the pointer, and what to know about a drag. */
  rateWide: null, rateCard: null, rateTip: "",
  /** Whether both handles of a point turn together, and the track whose beats are lines in the curve. */
  isPaired: true, rateTrack: undefined,
});

const RATE_W = 256, RATE_H = 124, RATE_LINES = [0.25, 0.5, 1, 2, 4], ALL_RATES = [0.1, 0.25, 0.5, 1, 2, 4, 10], RATE_SIDE = 44, RATE_PAD = 10, FILM_H = 34, SECONDS_H = 20;
/** A curve that is drawn starts and ends softly; double click makes it straight or this again. */
const SMOOTH = "bezier(0.5,0,0.5,1)";
const short2 = v => Math.round(v * 100) / 100;

/** The item whose curve is open wide, if it can be. A note needs the timeline. */
function wideRate() {
  const item = S.pick;
  return S.rateWide && item && barKey(item) === S.rateWide && isThere(item) && S.more.length === 0 && hasSpeed(item) && total() && S.line && S.tool !== "note" && S.pop?.kind !== "note" && !S.stretch ? item : null;
}
function openRate(item) {
  S.graph = null;
  S.rateView = null;
  S.rateWide = barKey(item);
  if (S.tab !== "props") S.tab = "props";
  render();
}
const closeRate = () => { S.rateWide = S.rateView = S.rateCard = null; render(); setTimeout(() => $("lanes")?.focus({ preventScroll: true })); };
/** One speed as two points, from which a ramp is made. */
const rampOf = (how, now) => ({ ...now, isRamp: true, points: [0.25, 0.75].map(share => ({ at: ms(how.from + share * (how.end - how.from)), rate: now.points[0].rate, ease: SMOOTH })) });

/** One speed all the time as a line between two points, to pull others out of it. Nothing is written before that. */
const asRamp = (how, now) => now.isRamp ? now : { ...now, points: [how.from, how.end].map(at => ({ at: ms(at), rate: now.points[0].rate, ease: SMOOTH })) };

/** What is where: seconds of the file across and rates up, in pixels of the wide curve or in units of the small one. */
function rateScale(how, isWide) {
  const own = S.rateSpan?.key === how.key ? S.rateSpan.span : isWide && S.rateView?.key === how.key ? S.rateView.span : [how.from, how.end], [from, end] = own;
  const left = isWide ? RATE_PAD : 26, w = isWide ? Math.max(160, S.view.w - RATE_SIDE - RATE_PAD) : RATE_W, high = isWide ? Math.max(90, fitHeight() - 44 - 36 - FILM_H - SECONDS_H - 24) : RATE_H;
  return { isWide, from, end, w, high, left, whole: left + w + RATE_PAD, x: at => (at - from) / (end - from) * w, second: x => from + x / w * (end - from), y: rate => high / 2 - Math.log10(rate) * high / 2, rate: y => clamp(10 ** (1 - y / high * 2), LEAST_RATE, MOST_RATE), isIn: at => at >= from - 1e-3 && at <= end + 1e-3 };
}
/** The path of the rates between two seconds of the file. */
function ratePath(points, from, end, x, y, steps = 24) {
  const parts = [`M${x(Math.min(from, points[0].at)).toFixed(1)} ${y(points[0].rate).toFixed(1)}`];
  points.forEach((_, i) => i && parts.push(stretchPath(points, i, x, y, steps).replace("M", "L")));
  return `${parts.join("")}L${x(Math.max(end, points.at(-1).at)).toFixed(1)} ${y(points.at(-1).rate).toFixed(1)}`;
}
/** From the point before to this one. */
function stretchPath(points, i, x, y, steps) {
  const a = points[i - 1], b = points[i], ease = curve(b.ease);
  return Array.from({ length: steps + 1 }, (_, n) => { const p = n / steps; return `${n ? "L" : "M"}${x(a.at + (b.at - a.at) * p).toFixed(1)} ${y(a.rate + (b.rate - a.rate) * (n === steps ? 1 : ease(p))).toFixed(1)}`; }).join("");
}
function rateHere(points, at) {
  const i = points.findIndex(point => point.at > at);
  if (i < 1) return (i < 0 ? points.at(-1) : points[0]).rate;
  const [a, b] = [points[i - 1], points[i]];
  return a.rate + (b.rate - a.rate) * curve(b.ease)((at - a.at) / (b.at - a.at));
}

// ---------- Handles. They stay between both rates, so that the speed never goes beyond them.

/** The handles of the stretch that ends at a point, or nothing where they could not bend it. */
function handlesAt(points, i) {
  const a = points[i - 1], b = points[i], own = a && b && b.at - a.at > 5e-3 && Math.abs(b.rate - a.rate) > 1e-3 ? easeHandles(b.ease) : null;
  return own ? own.map(v => clamp(v, 0, 1)) : null;
}
const withHandles = (points, i, handles) => points.with(i, { ...points[i], ease: `bezier(${handles.map(short2)})` });
/** Both stretches at a point, `null` unless the curve can go smoothly through it. */
function bothAt(points, i) {
  const [left, right] = [handlesAt(points, i), handlesAt(points, i + 1)];
  if (!left || !right) return null;
  const [a, b, c] = [points[i - 1], points[i], points[i + 1]], before = { t: b.at - a.at, v: b.rate - a.rate }, after = { t: c.at - b.at, v: c.rate - b.rate };
  return { left, right, before, after, turns: before.v * after.v < 0 };
}
/** How steep a handle leaves its point, in rate for each second. */
const steepness = (x, y, { t, v }) => x < 5e-3 ? y < 5e-3 ? 0 : Infinity : y * v / (x * t);
/** The height of a handle that is this steep. */
const heightFor = (steep, x, { t, v }) => clamp(steep * x * t / v, 0, 1);
/** Whether both handles of a point lie on one line. */
function isSmoothAt(points, i) {
  const both = bothAt(points, i);
  if (!both) return false;
  const { left, right, before, after } = both, steep = steepness(right[0], right[1], after);
  return Number.isFinite(steep) ? Math.abs(heightFor(steep, 1 - left[2], before) - (1 - left[3])) < 0.04 : false;
}
/** Turns both handles of a point onto one line. Where the speed goes up and then down again, that line is level. */
function smoothed(points, i) {
  const both = bothAt(points, i);
  if (!both) return points;
  const { left, right, before, after, turns } = both, ends = [steepness(1 - left[2], 1 - left[3], before), steepness(right[0], right[1], after)].filter(Number.isFinite), steep = turns || !ends.length ? 0 : ends.reduce((a, b) => a + b, 0) / ends.length;
  return withHandles(withHandles(points, i, [left[0], left[1], left[2], 1 - heightFor(steep, 1 - left[2], before)]), i + 1, [right[0], heightFor(steep, right[0], after), right[2], right[3]]);
}
/** Moves the handle at the start (0) or the end (1) of a stretch, and with it the one on the other side of its point: as long, and
 *  on one line. */
function bent(points, i, side, x, y, isPaired) {
  const own = [...handlesAt(points, i)], at = side ? i : i - 1, both = isPaired ? bothAt(points, at) : null;
  if (both?.turns) y = side;
  own[side * 2] = x;
  own[side * 2 + 1] = y;
  const next = withHandles(points, i, own);
  if (!both) return next;
  const [mine, other] = side ? [both.before, both.after] : [both.after, both.before], far = side ? 1 - x : x, steep = both.turns ? 0 : steepness(far, side ? 1 - y : y, mine);
  if (!Number.isFinite(steep)) return next;
  const reach = Math.min(1, far * mine.t / other.t, steep * other.v > 0 ? other.v / (steep * other.t) : 1), high = heightFor(steep, reach, other), [j, handles] = side ? [i + 1, [reach, high, both.right[2], both.right[3]]] : [i - 1, [both.left[0], both.left[1], 1 - reach, 1 - high]];
  return withHandles(next, j, handles);
}
/** A point in its new place, between its neighbours. Handles that lay on one line still do. */
function placedRate(points, i, at, rate, [from, end]) {
  const next = points.with(i, { ...points[i], at: ms(clamp(at, Math.max(points[i - 1] ? points[i - 1].at + 0.01 : 0, from), Math.min(points[i + 1] ? points[i + 1].at - 0.01 : Infinity, end))), rate: +clamp(rate, LEAST_RATE, MOST_RATE).toFixed(2) });
  return [i - 1, i, i + 1].filter(n => S.isPaired && isSmoothAt(points, n)).reduce(smoothed, next);
}

// ---------- Beats, and the frame at the pointer

const beatTracks = () => list(S.line?.audio).filter(bar => bar.role === "music" && bar.from != null);
/** The beats that fall into what plays, in seconds of the film. */
function beatsFor(how) {
  const tracks = beatTracks(), track = S.rateTrack === null ? null : tracks.find(bar => bar.id === S.rateTrack) ?? tracks[0];
  return track && track.id !== how.item.id ? beatsOf(track).filter(beat => beat > how.begin + 1e-3 && beat < how.stop - 1e-3) : [];
}
/** The second of the file at which a point has to lie to be reached on a beat. Moving it changes when it is reached, so it is looked for. */
function onBeat(how, points, i, at, rate, span, beat) {
  for (let n = 0; n < 12; n++) {
    const next = placedRate(points, i, at, rate, span), off = beat - how.begin - lastsFor({ rate: next }, how.from, next[i].at);
    if (Math.abs(off) < 5e-4) return next[i].at;
    at = next[i].at + off * rate;
    if (at < span[0] || at > span[1]) return null;
  }
  return null;
}
/** The frame of the file at a second, beside the pointer. The last one stays until the next has come. */
function showCard(how, scale, second, e, text) {
  const isVideo = assetOf(how.src)?.kind === "video", url = isVideo ? thumbOf(how.src, Math.round(second * 25) / 25, 240) : null, strip = scale.isWide && isVideo && filmSecond(how, scale, scale.x(second));
  S.rateCard = { x: e.clientX, y: e.clientY, isVideo, url: url ?? S.rateCard?.url ?? (strip !== false ? thumbOf(how.src, strip) : null), text: `${second.toFixed(2)} s of the file`, more: text };
}
function drawCard() {
  const own = S.rateCard, node = $("ratecard");
  node.hidden = !own;
  if (!own) return patch(node, []);
  patch(node, [own.isVideo && h("i", { key: "frame", style: own.url ? `background-image:url(${own.url})` : null }), h("b", { key: "at", class: "num" }, own.text), own.more && h("span", { key: "more", class: "num" }, own.more)]);
  node.style.left = `${clamp(own.x - node.offsetWidth / 2, 8, innerWidth - node.offsetWidth - 8)}px`;
  const above = own.y - node.offsetHeight - 26;
  node.style.top = `${above >= 8 ? above : own.y + 30}px`;
}

// ---------- Drags and keys

const NEAT_RATES = ALL_RATES, chooseRate = (key, i) => { S.ratePoint = { key, i }; S.rateStretch = null; };
/** Keys then go to what was dragged: Del takes a point away, and not the clip. */
const focusRate = selector => setTimeout(() => document.querySelector(selector)?.focus({ preventScroll: true }));
const CHOSEN_POINT = '.ratepoint[data-on="true"]';
/** Follows a pointer on the curve. `change` returns the points for it, and the second of the file that it is about. */
function dragRate(e, how, now, scale, { change, click, label, focus }) {
  e.preventDefault(); e.stopPropagation();
  const svg = e.currentTarget.closest("svg"), k = svg.getBoundingClientRect().width / scale.whole, { revision } = S.film;
  let next = null;
  const clean = () => { S.rateSpan = S.rateWas = S.rateCard = null; S.rateTip = ""; };
  render();
  focusRate(focus);
  follow(e, {
    move: ({ dx, dy, e }) => {
      S.rateSpan = { key: how.key, span: [scale.from, scale.end] };
      S.rateWas ??= { key: how.key, told: tellPlayed(how, speedFrom(now)) };
      S.rateTip = "";
      const told = change({ dx: dx / k, dy: dy / k, e });
      next = told.points;
      showCard(how, scale, told.second, e, told.text);
      trySpeed(how, { ...now, points: next, isRamp: true });
    },
    end: () => { clean(); if (next) setSpeed(how, { ...now, points: next, isRamp: true }, label, revision).then(() => focusRate(S.rateStretch || focus.startsWith(".ratehandle") ? focus : CHOSEN_POINT)); },
    click: () => { clean(); click?.(); },
    cancel: () => { clean(); S.live = null; endLive(false); },
  });
}
function dragPoint(e, how, now, scale, all, i, isNew) {
  const base = all[i], beats = scale.isWide ? beatsFor(how) : [], t = playedNow(how), span = [scale.isWide ? Math.min(scale.from, base.at) : scale.from, scale.isWide ? Math.max(scale.end, base.at) : scale.end];
  chooseRate(how.key, i);
  dragRate(e, how, now, scale, {
    label: isNew ? "Add a point" : undefined, focus: CHOSEN_POINT,
    change: ({ dx, dy, e }) => {
      let at = base.at + scale.second(dx) - scale.from, rate = scale.rate(scale.y(base.rate) + dy), beat = null;
      if (e.shiftKey) Math.abs(dx) > Math.abs(dy) ? rate = base.rate : at = base.at;
      if (S.isSnapping && !e.altKey) {
        if (!e.shiftKey || rate !== base.rate) rate = NEAT_RATES.find(neat => Math.abs(scale.y(neat) - scale.y(rate)) < 4) ?? rate;
        if (t != null && Math.abs(scale.x(t) - scale.x(at)) < 5) at = t;
        else if (!e.shiftKey || at !== base.at) {
          const value = { rate: placedRate(all, i, at, rate, span) }, near = beats.map(beat => ({ beat, off: Math.abs(scale.x(fileAfter(value, how.from, beat - how.begin)) - scale.x(at)) })).sort((a, b) => a.off - b.off)[0];
          const found = near?.off < 7 ? onBeat(how, all, i, at, rate, span, near.beat) : null;
          if (found != null) { at = found; beat = near.beat; }
        }
      }
      const points = placedRate(all, i, at, rate, span);
      return { points, second: points[i].at, text: `${rateText(points[i].rate)}${beat == null ? "" : ", on the beat"}` };
    },
    click: () => { if (isNew) setSpeed(how, { ...now, points: all, isRamp: true }, "Add a point").then(() => focusRate(CHOSEN_POINT)); },
  });
}
/** A new point under the pointer. Only a drag makes one: a click chooses the stretch, and a double click bends it. */
function dragLine(e, how, now, scale, i) {
  if (e.button) return;
  const { points } = now, area = e.currentTarget.closest("svg").getBoundingClientRect(), k = area.width / scale.whole, at = ms(clamp(scale.second((e.clientX - area.left) / k - scale.left), scale.from, scale.end));
  const pressed = i > 0 && i < points.length ? () => { S.ratePoint = null; S.rateStretch = { key: how.key, i }; } : () => { S.ratePoint = S.rateStretch = null; }, all = withPoint(points, at);
  pressed();
  if (!all) return e.stopPropagation();
  const n = all.findIndex(point => point.at === at), base = all[n];
  dragRate(e, how, now, scale, {
    label: "Add a point", focus: i > 0 && i < points.length ? `.ratecurve [data-stretch="${i}"]` : ".ratecurve .void",
    change: ({ dx, dy, e }) => {
      chooseRate(how.key, n);
      let rate = scale.rate(scale.y(base.rate) + dy);
      if (S.isSnapping && !e.altKey) rate = NEAT_RATES.find(neat => Math.abs(scale.y(neat) - scale.y(rate)) < 4) ?? rate;
      const placed = placedRate(all, n, base.at + scale.second(dx) - scale.from, rate, [scale.from, scale.end]);
      return { points: placed, second: placed[n].at, text: rateText(placed[n].rate) };
    },
  });
}
/** The points with one more on the line, or nothing right beside another one. */
function withPoint(points, at) {
  if (points.some(point => Math.abs(point.at - at) < 0.02)) return null;
  const i = points.findIndex(point => point.at > at), n = i < 0 ? points.length : i, ease = points[n]?.ease ?? SMOOTH;
  return points.toSpliced(n, 0, { at, rate: +rateHere(points, at).toFixed(2), ease: n && points[n] ? ease : SMOOTH });
}
/** Adds a point at the playhead, or else in the middle of the stretch that is chosen. */
function addRate(how, now) {
  const { points } = now, own = S.rateStretch?.key === how.key ? S.rateStretch.i : -1, t = playedNow(how), middle = points[own] ? (points[own - 1].at + points[own].at) / 2 : (how.from + how.end) / 2, at = ms(t ?? middle), all = withPoint(points, at) ?? withPoint(points, ms(middle));
  if (!all) return toast("There is a point here already.");
  chooseRate(how.key, all.findIndex(point => !points.includes(point)));
  setSpeed(how, { ...now, points: all, isRamp: true }, "Add a point").then(() => focusRate(CHOSEN_POINT));
}
/** The second of the file at the playhead, or nothing beside it. */
const playedNow = how => S.t >= how.begin - 0.5 / fps() && S.t < how.stop - 0.5 / fps() ? fileAfter(speedNow(how), how.from, S.t - how.begin) : null;

function dragRateHandle(e, how, now, scale, i, side) {
  if (e.button) return;
  const { points } = now, own = handlesAt(points, i), a = points[i - 1], b = points[i], dt = b.at - a.at, dv = b.rate - a.rate, at0 = a.at + own[side * 2] * dt, y0 = scale.y(a.rate + own[side * 2 + 1] * dv), end = scale.y(side ? b.rate : a.rate), isPaired = S.isPaired && isSmoothAt(points, side ? i : i - 1), turns = isPaired && bothAt(points, side ? i : i - 1).turns;
  S.ratePoint = { key: how.key, i: side ? i : i - 1 };
  S.rateStretch = null;
  dragRate(e, how, now, scale, {
    label: "Bend the curve", focus: `.ratehandle[data-of="${i}-${side}"]`,
    change: ({ dx, dy, e }) => {
      const x = short2(clamp((at0 + scale.second(dx) - scale.from - a.at) / dt, 0, 1)), high = y0 + dy, isLevel = e.shiftKey || S.isSnapping && Math.abs(high - end) < 5, y = isLevel ? side : short2(clamp((scale.rate(high) - a.rate) / dv, 0, 1)), isBoth = isPaired && !e.altKey;
      S.rateTip = isBoth ? turns ? "Level, because the speed turns here. Alt bends one side alone" : "Alt moves this handle alone" : "";
      return { points: bent(points, i, side, x, y, isBoth), second: a.at + x * dt, text: isLevel || isBoth && turns ? "level" : `${Math.round((side ? 1 - y : y) * 100)}% of the way` };
    },
  });
}
/** Changes the curve by keys: shown at once, written when they rest. The part that shows stays, or it would slide away under them. */
function nudgeRate(how, now, points, scale) {
  const next = { ...now, points }, { revision } = S.rest?.key === how.key ? S.rest : S.film;
  S.rateSpan = { key: how.key, span: [scale.from, scale.end] };
  trySpeed(how, next);
  restKeys(how.key, () => { S.rateSpan = null; return setSpeed(how, next, undefined, revision); }, S.live);
  S.rest.revision = revision;
}
function pointKeys(e, how, now, scale, i) {
  const by = ARROWS[e.key];
  if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); e.stopPropagation(); return S.busy || removeRate(how, now, i); }
  if (!by || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault(); e.stopPropagation(); chooseRate(how.key, i);
  const { points } = now;
  nudgeRate(how, now, placedRate(points, i, points[i].at + by[0] * (scale.end - scale.from) * (e.shiftKey ? 0.1 : 0.01), points[i].rate * 1.05 ** (-by[1] * (e.shiftKey ? 5 : 1)), [scale.from, scale.end]), scale);
}
function handleKeys(e, how, now, scale, i, side) {
  const by = ARROWS[e.key];
  // Del would otherwise take the clip away.
  if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); e.stopPropagation(); return now.points[i].ease === "none" || turnStretch(how, now, i); }
  if (!by || e.ctrlKey || e.metaKey) return;
  e.preventDefault(); e.stopPropagation();
  const { points } = now, own = handlesAt(points, i), step = e.shiftKey ? 0.1 : 0.02, up = points[i].rate > points[i - 1].rate ? -1 : 1;
  nudgeRate(how, now, bent(points, i, side, short2(clamp(own[side * 2] + by[0] * step, 0, 1)), short2(clamp(own[side * 2 + 1] + by[1] * up * step, 0, 1)), S.isPaired && !e.altKey && isSmoothAt(points, side ? i : i - 1)), scale);
}
/** A stretch goes straight, or softly if it was straight. */
const turnStretch = (how, now, i) => S.busy || setSpeed(how, { ...now, points: now.points.with(i, { ...now.points[i], ease: now.points[i].ease === "none" ? SMOOTH : "none" }) }, now.points[i].ease === "none" ? "Make it smooth" : "Make it straight").then(() => focusRate(`.ratecurve [data-stretch="${i}"]`));
function stretchKeys(e, how, now, i) {
  const isAway = ["Delete", "Backspace"].includes(e.key);
  if (e.key !== "Enter" && e.key !== " " && !isAway) return;
  e.preventDefault(); e.stopPropagation();
  if (!isAway || now.points[i].ease !== "none") turnStretch(how, now, i);
}
/** Without its last point it plays at that rate all the time. */
function removeRate(how, now, i) {
  const points = now.points.toSpliced(i, 1);
  S.ratePoint = null;
  setSpeed(how, points.length ? { ...now, points } : { ...now, points: [now.points[i]], isRamp: false }, "Remove the point");
}

// ---------- The picture of it

function viewCurve(how, now, scale) {
  const { points } = now, { key } = how, { from, end, w, high, x, y, isIn, isWide } = scale, chosen = S.ratePoint?.key === key ? S.ratePoint.i : -1, stretch = S.rateStretch?.key === key ? S.rateStretch.i : -1, t = playedNow(how), steps = isWide ? 60 : 24;
  const value = speedNow(how), beats = (isWide ? beatsFor(how) : []).map(beat => fileAfter(value, how.from, beat - how.begin)).filter(isIn), isDense = beats.length * 5 > w, lines = isWide ? ALL_RATES : RATE_LINES, tall = high + 16;
  const isOpen = i => handlesAt(points, i) && points[i].at > from && points[i - 1].at < end && (i === stretch || i === chosen || i - 1 === chosen || isWide && x(points[i].at) - x(points[i - 1].at) > 110);
  const line = (i, d, props) => h("path", { key: `s${i}`, class: "grab", d, onpointerdown: e => dragLine(e, how, now, scale, i), ...props });
  const outside = [[from, Math.max(from, how.from)], [Math.min(end, how.end), end]].filter(([a, b]) => b - a > 1e-3);
  return h("svg", { key: "svg", viewBox: `${-scale.left} -8 ${scale.whole} ${tall}`, style: isWide ? `width:${scale.whole}px;height:${tall}px;margin-left:${-scale.left}px` : null, role: "group", "aria-label": "Speed over the part of the file that plays" },
    outside.map(([a, b], i) => h("path", { key: `o${i}`, class: "outside", d: `M${x(a).toFixed(1)} 0H${x(b).toFixed(1)}V${high}H${x(a).toFixed(1)}Z` })),
    h("path", { key: "axis", class: "axis", d: lines.map(rate => `M0 ${y(rate).toFixed(1)}H${w}`).join("") }), h("path", { key: "one", class: "one", d: `M0 ${y(1).toFixed(1)}H${w}` }),
    !isDense && beats.length > 0 && h("path", { key: "beats", class: "beatline", d: beats.map(at => `M${x(at).toFixed(1)} 0V${high}`).join("") }),
    h("path", { key: "empty", class: "void", tabindex: "-1", d: `M0 0H${w}V${high}H0Z`, onpointerdown: e => panRate(e, how, scale) }),
    t != null && isIn(t) && h("path", { key: "now", class: "nowline", d: `M${x(t).toFixed(1)} 0V${high}` }),
    h("path", { key: "shape", class: "shape", d: ratePath(points, from, end, x, y, steps) }),
    stretch > 0 && points[stretch] && h("path", { key: "picked", class: "shape picked", d: stretchPath(points, stretch, x, y, steps) }),
    line(0, `M${x(Math.min(from, points[0].at)).toFixed(1)} ${y(points[0].rate).toFixed(1)}H${x(points[0].at).toFixed(1)}`), line(points.length, `M${x(points.at(-1).at).toFixed(1)} ${y(points.at(-1).rate).toFixed(1)}H${x(Math.max(end, points.at(-1).at)).toFixed(1)}`),
    points.map((point, i) => i > 0 && line(i, stretchPath(points, i, x, y, steps), { "data-stretch": i, tabindex: "0", role: "button", "aria-label": `Stretch ${i} of ${points.length - 1}, from ${rateText(points[i - 1].rate)} to ${rateText(point.rate)}, ${point.ease === "none" ? "straight" : "smooth"}. Enter changes that.`, ondblclick: () => turnStretch(how, now, i), onkeydown: e => stretchKeys(e, how, now, i), onfocus: () => { if (stretch !== i && !S.isDragging) { S.ratePoint = null; S.rateStretch = { key, i }; render(); } } })),
    points.map((point, i) => i > 0 && isOpen(i) && [0, 1].map(side => {
      const own = handlesAt(points, i), a = points[i - 1], hx = x(a.at + own[side * 2] * (point.at - a.at)).toFixed(1), hy = y(a.rate + own[side * 2 + 1] * (point.rate - a.rate)).toFixed(1), root = side ? point : a;
      return [h("path", { key: `a${i}-${side}`, class: "arm", d: `M${x(root.at).toFixed(1)} ${y(root.rate).toFixed(1)}L${hx} ${hy}` }),
        h("circle", { key: `h${i}-${side}`, class: "ratehandle", "data-of": `${i}-${side}`, cx: hx, cy: hy, r: 4.5, tabindex: "0", role: "slider", "aria-label": side ? `Handle before point ${i + 1}` : `Handle after point ${i}`, "aria-valuetext": `${Math.round(own[side * 2] * 100)}% across, ${Math.round(own[side * 2 + 1] * 100)}% of the way`, "aria-valuenow": String(own[side * 2]), "aria-valuemin": "0", "aria-valuemax": "1",
          onpointerdown: e => dragRateHandle(e, how, now, scale, i, side), onkeydown: e => handleKeys(e, how, now, scale, i, side) })];
    })),
    points.map((point, i) => isIn(point.at) && h("circle", { key: `p${i}`, class: "ratepoint", "data-on": i === chosen, cx: x(point.at).toFixed(1), cy: y(point.rate).toFixed(1), r: 6, tabindex: "0", role: "slider", "aria-label": `Point ${i + 1} of ${points.length}`, "aria-valuetext": `${rateText(point.rate)} at ${secondsText(point.at)} of the file`, "aria-valuenow": String(point.rate), "aria-valuemin": String(LEAST_RATE), "aria-valuemax": String(MOST_RATE),
      onpointerdown: e => { if (!e.button) dragPoint(e, how, now, scale, points, i); }, onfocus: () => { if (chosen !== i && !S.isDragging) { chooseRate(key, i); render(); } }, ondblclick: () => S.busy || removeRate(how, now, i), onkeydown: e => pointKeys(e, how, now, scale, i) })));
}
const viewRateLabels = scale => (scale.isWide ? ALL_RATES : RATE_LINES).map(rate => h("span", { key: rate, class: "num", "aria-hidden": "true", style: `top:${((scale.y(rate) + 8) / (scale.high + 16) * 100).toFixed(1)}%` }, rateText(rate)));

/** How long it plays: one with an end of its own gets longer and shorter, another one shows more or less of its file. */
function tellPlayed(how, value) {
  return how.isOpen ? `${(fileAfter(value, how.from, how.stop - how.begin) - how.from).toFixed(2)} s` : `${lastsFor(value, how.from, how.end).toFixed(2)} s`;
}
function viewPlayed(how) {
  const now = tellPlayed(how, speedNow(how)), was = S.rateWas?.key === how.key ? S.rateWas.told : null;
  return h("p", { key: "played", class: "played num", role: "status" }, was && was !== now && [h("span", { class: "soft" }, was), " → "], h("b", null, now), h("span", { class: "soft" }, how.isOpen ? ` of the file in ${(how.stop - how.begin).toFixed(2)} s` : ` for ${(how.end - how.from).toFixed(2)} s of the file`));
}

function viewRateCurve(how, now) {
  if (wideRate()) return h("p", { key: "curve", class: "soft row" }, "The curve is open below.", h("button", { class: "link", onclick: closeRate }, "Back to the timeline"));
  const scale = rateScale(how, false), beyond = now.points.filter(point => !scale.isIn(point.at)).length;
  return [h("div", { key: "curve", class: "ratecurve" }, viewCurve(how, now, scale), viewRateLabels(scale)),
    h("div", { key: "ends", class: "stagehow soft num" }, h("span", null, secondsText(scale.from)), h("button", { class: "link", title: "In place of the timeline, with frames, beats and zoom (G)", onclick: () => openRate(how.item) }, icon("graph"), "Open it wide"), h("span", null, secondsText(scale.end))),
    viewPlayed(how),
    beyond > 0 && h("p", { key: "beyond", class: "soft" }, `${plural(beyond, "point")} ${beyond === 1 ? "lies" : "lie"} in a part of the file that does not play.`)];
}

// ---------- Wide, in place of the timeline

const fileLength = how => Math.max(assetOf(how.src)?.seconds ?? how.end, how.end, 0.1);
/** Shows a part of the file. `null` shows all that plays. */
function lookAtFile(how, from, span) {
  const whole = fileLength(how), wide = clamp(span, 0.1, whole), start = clamp(from, 0, whole - wide);
  S.rateView = { key: how.key, span: [start, start + wide] };
  render();
}
function zoomRate(item, by, clientX) {
  const how = speedHow(item), scale = rateScale(how, true), area = document.querySelector(".ratewide svg")?.getBoundingClientRect(), t = playedNow(how), pin = clientX != null && area ? clamp(scale.second(clientX - area.left - scale.left), scale.from, scale.end) : t != null && scale.isIn(t) ? t : (scale.from + scale.end) / 2, span = (scale.end - scale.from) / by;
  lookAtFile(how, pin - (pin - scale.from) / by, span);
}
/** Moves the view by so many pixels. */
function slideRate(item, by) {
  const how = speedHow(item), { from, end, w } = rateScale(how, true);
  if (S.rateView) lookAtFile(how, from + by / w * (end - from), end - from);
}
/** Drags the view when it is zoomed; a click lets go of what is chosen. */
function panRate(e, how, scale) {
  if (e.button) return;
  e.stopPropagation();
  follow(e, { isFree: true, click: () => { S.ratePoint = S.rateStretch = null; }, end: () => {}, move: ({ dx }) => { if (scale.isWide && S.rateView) lookAtFile(how, scale.from - dx / scale.w * (scale.end - scale.from), scale.end - scale.from); } });
}
/** Goes to the moment of the film at which a second of the file plays. */
function seekFile(e, how, scale) {
  if (e.button) return;
  e.preventDefault(); e.stopPropagation();
  const box = e.currentTarget.getBoundingClientRect(), go = e => seek(how.begin + clamp(lastsFor(speedNow(how), how.from, clamp(scale.second(e.clientX - box.left), how.from, how.end)), 0, how.stop - how.begin - 1 / fps()), true);
  go(e);
  follow(e, { isFree: true, move: ({ e }) => go(e), end: () => {}, click: () => {} });
}
/** How wide a picture of the strip is, and the second that the one at a place shows. */
const filmWide = how => { const [w, high] = assetOf(how.src)?.size ?? [16, 9]; return clamp(FILM_H * w / high, 24, 140); };
const filmSecond = (how, scale, x) => { const wide = filmWide(how); return clamp(scale.second((Math.floor(x / wide) + 0.5) * wide), 0, fileLength(how)); };
function viewFilm(how, scale) {
  const asset = assetOf(how.src);
  if (asset?.kind !== "video") return h("div", { key: "film", class: "ratefilm" }, viewWave(how.src, scale.from, scale.end - scale.from));
  const wide = filmWide(how), n = Math.ceil(scale.w / wide);
  return h("div", { key: "film", class: "ratefilm" }, Array.from({ length: n }, (_, i) => { const url = thumbOf(how.src, filmSecond(how, scale, (i + 0.5) * wide)); return h("i", { key: i, style: `left:${(i * wide).toFixed(1)}px;width:${Math.ceil(wide)}px;${url ? `background-image:url(${url})` : ""}` }); }));
}
function viewRateWide(item) {
  const how = speedHow(item), now = asRamp(how, speedOf(speedNow(how))), scale = rateScale(how, true), span = scale.end - scale.from, every = [0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300].find(step => step * scale.w / span >= 64) ?? 600, tracks = beatTracks().filter(bar => bar.id !== item.id), t = playedNow(how);
  const ticks = Array.from({ length: Math.min(80, Math.floor(scale.end / every) - Math.ceil(scale.from / every) + 1) }, (_, i) => ms((Math.ceil(scale.from / every) + i) * every)), isEven = !now.isRamp;
  return [h("div", { key: "wide", class: "ratewide", role: "region", "aria-label": `Speed of ${item.id}`, onkeydown: e => { if (e.key === "Escape" && !S.isDragging) { e.preventDefault(); e.stopPropagation(); closeRate(); } } },
    h("div", { key: "head", class: "ratehead" }, h("b", { class: "cut", translate: "no" }, `Speed of ${item.id}`), viewPlayed(how),
      h("span", { key: "tip", class: "soft cut grow" }, S.rateTip || (isEven ? "It plays at one speed. Drag the line where that should change." : "Drag the line for a point. Double click makes a stretch straight or smooth.")),
      h("button", { key: "add", class: "bare", disabled: !!S.busy, title: "At the playhead, or in the middle of the chosen stretch", onclick: () => addRate(how, now) }, icon("plus"), "Point"),
      h("button", { key: "pair", class: "bare", "aria-pressed": String(S.isPaired), title: "Both handles of a point turn together. Hold Alt to move one alone.", onclick: () => { S.isPaired = !S.isPaired; render(); } }, icon("curve"), "Handles together"),
      tracks.length > 0 && h("label", { key: "beats", class: "beatpick", title: "Points stick to the beats of this track" }, icon("sound"), h("select", { "aria-label": "Beats", value: S.rateTrack === null ? "" : tracks.find(bar => bar.id === S.rateTrack)?.id ?? tracks[0].id, onchange: e => { S.rateTrack = e.target.value || null; render(); } }, h("option", { key: "", value: "" }, "No beats"), tracks.map(bar => h("option", { key: bar.id, value: bar.id }, `Beats of ${bar.id}`)))),
      h("button", { key: "close", title: "Back to the timeline (G or Esc)", onclick: closeRate }, icon("x"), "Timeline")),
    h("div", { key: "body", class: "ratebody", style: `padding-left:${RATE_SIDE}px` },
      h("div", { key: "seconds", class: "ratescale", title: "Seconds of the file. Drag to move the playhead.", style: `width:${scale.w}px;height:${SECONDS_H}px`, onpointerdown: e => seekFile(e, how, scale) }, ticks.map(at => h("span", { key: at, class: "num", style: `left:${scale.x(at).toFixed(1)}px` }, every < 1 ? at.toFixed(every < 0.1 ? 2 : 1) : `${at}`)), t != null && scale.isIn(t) && h("i", { key: "now", class: "now-top", style: `left:${scale.x(t).toFixed(1)}px` })),
      h("div", { key: "strip", style: `width:${scale.w}px;height:${FILM_H}px`, onpointerdown: e => seekFile(e, how, scale) }, viewFilm(how, scale)),
      h("div", { key: "curve", class: "ratecurve wide" }, viewCurve(how, now, scale), viewRateLabels(scale))))];
}
