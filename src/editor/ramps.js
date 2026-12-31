"use strict";

// ---------- Ready speeds: curves over all that plays, and a part that is slower or faster. The program works out the points, as it does
// for a command, and the page tries and writes them.

Object.assign(S, {
  /** Whether something plays for as long as before with a ready curve, and a clip also with another even speed; and what the last part
   *  was given. */
  curveAfter: "stays", partHow: { rate: 0.4, soft: 0.3, after: "moves" },
  /** The part of a bar that gets another speed: `{item, from, to}` in seconds of its file, and what was worked out for it. */
  stretch: null,
});

const planRamp = (how, now, wish) => api("/api/ramp", { speed: speedFrom(now) ?? null, in: how.from, out: how.end, seconds: fileLength(how), ...wish });
/** Whether it is slower somewhere than the recording has pictures for. */
const lacksFrames = (how, points) => { const rate = assetOf(how.src)?.fps, slowest = Math.min(...points.map(point => point.rate)); return slowest < 1 && rate > 0 && rate * slowest < fps() * 0.99; };
/** The speed with the points that were worked out. New pictures are made where it was not that slow before. */
function rampFrom(how, now, made) {
  const { points } = speedOf(made.rate), isNew = now.frames === "sharp" && lacksFrames(how, points) && !lacksFrames(how, now.points);
  return { ...now, isRamp: true, points, frames: isNew ? "flow" : now.frames };
}
/** What else changes with it, as `speed` in app.rs: where a clip or a sound ends in its file, and for one that takes another time, its
 *  own end and that of its scene. */
function followOps({ item, end, isOpen, stop }, { gains, end: over }, moves) {
  const ops = [], isElement = item.kind === "element", path = item.kind === "audio" ? `script/audio/${item.id}` : `script/scenes/${item.scene}/clips/${item.id}`;
  if (!isOpen && Math.abs(over - end) > 1e-3) ops.push(...write(`${path}/out`, ms(over)));
  if (!moves || Math.abs(gains) < 1e-3) return ops;
  const to = isElement ? read(item, "to") : null, home = item.scene && lineScene(item.scene);
  if (to != null) ops.push(...writes(item, { to: ms(to + gains) }));
  const next = home && longerScene(item, home, stop, to, gains);
  if (next) ops.push(...write(`script/scenes/${item.scene}/length`, next));
  return ops;
}
/** The new length of its scene, or nothing if that stays. */
function longerScene(item, home, stop, to, gains) {
  const whole = home.to - home.from, isLast = item.kind === "clip" || to == null && Math.abs(stop - home.to) < 0.5 / fps(), next = isLast ? whole + gains : Math.max(whole, stop - home.from + gains);
  return typeof resolve(`script/scenes/${item.scene}/length`).value === "number" && Math.abs(next - whole) > 1e-3 ? ms(Math.max(next, 1 / fps())) : null;
}
/** The bars as they would be with it. */
function liveRamp(how, value, made, moves) {
  const { item, begin, stop } = how, key = barKey(item), home = item.scene && lineScene(item.scene), live = { speed: { key, value } }, to = item.kind === "element" ? read(item, "to") : null, next = moves && home ? longerScene(item, home, stop, to, made.gains) : null;
  if (next) live.scene = { id: item.scene, seconds: next };
  if (item.kind === "clip") live.clips = { scene: item.scene, all: list(at(`script/scenes/${item.scene}/clips`)).map(clip => clip.id === item.id ? { ...clip, speed: value, ...(clip.out != null && { out: ms(made.end) }) } : clip) };
  else if (moves && made.gains && !S.line.audio.find(bar => bar.id === item.id)?.loop) live.bars = { [key]: { from: begin, to: item.kind === "element" && to == null && next == null ? stop : item.kind === "audio" ? Math.min(total(), stop + made.gains) : stop + made.gains } };
  return live;
}
/** Gives something a speed that was worked out, in one step together with what follows from it. */
function writeRamp(how, next, made, moves, label, base) {
  const value = speedFrom(next);
  S.ratePoint = S.rateStretch = null;
  return sendSteer({ ...how.speed, ops: () => [...how.speed.ops(value), ...followOps(how, made, moves)] }, () => value, label, base);
}

// ---------- Curves for all of it

const MINE = "agentframes:curve";
const readMine = () => { try { const own = JSON.parse(localStorage.getItem(MINE)); return Array.isArray(own) && own.length ? own : null; } catch { return null; } };
/** Keeps the curve that is there for other films too, as shares of what plays. */
function keepMine(how, now) {
  const mine = now.points.filter(point => point.at >= how.from - 1e-3 && point.at <= how.end + 1e-3).map(({ at, rate, ease }) => [+clamp((at - how.from) / (how.end - how.from), 0, 1).toFixed(4), rate, ease]);
  if (!mine.length) return toast("No point lies in the part that plays.");
  try { localStorage.setItem(MINE, JSON.stringify(mine)); toast("Your curve is among the ready ones now.", null, "info"); } catch { toast("The browser keeps nothing here."); }
  render();
}
async function useCurve(item, curve, title) {
  const how = speedHow(item), now = speedOf(how.speed.get()), moves = S.curveAfter === "moves", { revision } = S.film;
  // A second click would otherwise come before the first one is written.
  S.busy++;
  render();
  try {
    const made = await planRamp(how, now, { curve, after: S.curveAfter }).finally(() => S.busy--);
    return await writeRamp(how, rampFrom(how, now, made), made, moves, `${title}, a ready curve`, revision);
  } catch (e) { toast(`${title}: ${reason(e)}`); }
  render();
}
const curveDrawing = points => { const all = points.map(([at, rate, ease]) => ({ at, rate, ease })); return h("svg", { viewBox: "0 0 64 26", "aria-hidden": "true" }, h("path", { class: "one", d: "M0 13H64" }), h("path", { d: ratePath(all, 0, 1, at => at * 64, rate => 13 - Math.log10(rate) * 14, 12) })); };
/** Whether another speed or a ready curve changes how long something plays. */
const viewLengthChoice = () => switchField("Its length", S.curveAfter, [["stays", "Stays", "It plays for as long as now, and shows more or less of its file"], ["moves", "Changes", "It gets longer when slow and shorter when fast, and what follows moves"]], after => { S.curveAfter = after; render(); });
function viewCurves(how, now) {
  const mine = readMine(), { item } = how, tile = (key, title, about, points, curve) => h("button", { key, disabled: !!S.busy, title: about, onclick: () => useCurve(item, curve, title) }, curveDrawing(points), h("span", null, title));
  return h("div", { key: "ready", class: "f" }, h("span", { class: "lab" }, "Ready curves"),
    h("div", { class: "ramps", role: "group", "aria-label": "Ready curves" }, list(S.kit?.curves).map(({ name, title, about, points }) => tile(name, title, nameOf(about), points, name)), mine && tile("mine", "My own", "The curve that you kept in this browser", mine, mine)),
    now.isRamp && h("button", { class: "link", title: "For this and other films, in this browser", onclick: () => keepMine(how, now) }, mine ? "Keep this curve as my own instead" : "Keep this curve as my own"));
}

// ---------- A part: chosen on the bar, tried at once, and written with a button

/** Seconds of the film at which a second of the file plays, with the speed that shows. */
const filmOf = (how, second) => how.begin + lastsFor(speedNow(how), how.from, second);
/** Begins with a part around the playhead, or in the middle. */
function partHere(item) {
  const how = speedHow(item), t = playedNow(how) ?? (how.from + how.end) / 2, half = Math.min((how.end - how.from) / 6, 1), middle = clamp(t, how.from + half, how.end - half);
  S.rateWide = null;
  S.stretch = { item, from: ms(middle - half), to: ms(middle + half), revision: S.film.revision, isDrawn: true };
  if (!isSame(item, S.pick)) choose(item);
  draw();
  openPart();
}
function openPart() {
  const node = document.querySelector(".ratepart");
  if (!node) { S.stretch = null; return toast("The timeline does not show it."); }
  node.scrollIntoView({ block: "nearest", inline: "nearest" });
  S.stretch.isDrawn = false;
  openPop({ kind: "stretch" }, node.getBoundingClientRect());
  tryPart();
}
/** Draws a part on a bar, with Ctrl held. */
function drawPart(e, item) {
  const how = speedHow(item), lanes = $("lanes"), timeOf = e => (e.clientX - lanes.getBoundingClientRect().left - LABEL + lanes.scrollLeft) / zoom(), first = timeOf(e), sticky = edges(barKey(item)), { revision } = S.film, second = t => clamp(ms(fileAfter(speedNow(how), how.from, t - how.begin)), how.from, how.end);
  e.preventDefault();
  follow(e, {
    scroller: lanes, click: () => choose(item), cancel: () => { S.stretch = S.live = null; },
    move: ({ e }) => {
      const stuck = t => clamp(t + stick([t], sticky, e).by, how.begin, how.stop), [a, b] = [stuck(first), stuck(timeOf(e))].sort((a, b) => a - b);
      S.stretch = { item, from: second(a), to: second(b), revision, isDrawn: true };
      S.live = { tip: `${(b - a).toFixed(2)} s for another speed` };
      paint();
    },
    end: () => {
      S.live = null;
      const own = S.stretch;
      if (!own || own.to - own.from < 0.05) { S.stretch = null; return toast("That part is too short."); }
      if (!isSame(item, S.pick)) choose(item);
      draw();
      openPart();
    },
  });
}
/** Moves an end of the part. It stays under the pointer, so the speed that shows is worked out again only at the end. */
function dragPart(e, edge) {
  if (e.button) return;
  e.preventDefault(); e.stopPropagation();
  const own = S.stretch, how = own.how ?? speedHow(own.item), pps = zoom(), start = { ...own }, t0 = { from: filmOf(how, own.from), to: filmOf(how, own.to) }, second = t => clamp(ms(fileAfter(speedNow(how), how.from, t - how.begin)), how.from, how.end), sticky = edges(barKey(own.item));
  follow(e, {
    scroller: $("lanes"), click: () => {}, cancel: () => { Object.assign(own, { from: start.from, to: start.to }); tryPart(); },
    move: ({ dx, e }) => {
      const t = (t0[edge] ?? t0.from) + dx / pps, by = stick([t], sticky, e).by;
      if (edge === "from") own.from = Math.min(second(t + by), own.to - 0.05);
      else if (edge === "to") own.to = Math.max(second(t + by), own.from + 0.05);
      else { const length = start.to - start.from; own.from = clamp(second(t + by), how.from, how.end - length); own.to = own.from + length; }
      render();
    },
    end: tryPart,
  });
}
function partKeys(e, edge) {
  const by = ARROWS[e.key]?.[0], own = S.stretch;
  if (!by) return;
  e.preventDefault(); e.stopPropagation();
  const how = own.how ?? speedHow(own.item), next = own[edge] + by * (e.shiftKey ? 10 : 1) / fps();
  own[edge] = ms(edge === "from" ? clamp(next, how.from, own.to - 0.05) : clamp(next, own.from + 0.05, how.end));
  tryPart();
}
function setPart(values) { Object.assign(S.partHow, values); tryPart(); render(); }

let isPlanning = false, isPlanWanted = false;
/** Works out the part and shows it, one question at a time and always with the newest values. */
async function tryPart() {
  const own = S.stretch;
  if (!own || own.isDrawn) return;
  if (isPlanning) { isPlanWanted = true; return; }
  isPlanning = true;
  isPlanWanted = false;
  // From the film as it is written, not as it is tried.
  const kept = S.live;
  if (kept?.speed?.key === barKey(own.item)) S.live = null;
  const how = speedHow(own.item), now = speedOf(speedNow(how)), { rate, soft, after } = S.partHow;
  S.live = kept;
  own.seen = S.film.revision;
  try {
    const made = await planRamp(how, now, { from: own.from, to: own.to, rate, soft, after });
    if (S.stretch === own && !S.busy) {
      const next = rampFrom(how, now, made), value = speedFrom(next);
      Object.assign(own, { how, next, made, problem: null, before: how.isOpen && after === "stays" ? null : lastsFor(speedFrom(now), how.from, how.end) });
      S.live = liveRamp(how, value, made, after === "moves");
      tryLive(() => [...how.speed.ops(value), ...followOps(how, made, after === "moves")]);
    }
  } catch (e) { if (S.stretch === own) Object.assign(own, { made: null, problem: reason(e) }); }
  isPlanning = false;
  render();
  if (isPlanWanted) tryPart();
}
/** Takes the part away again, unless it is just being written. */
function endPart() {
  S.stretch = S.live = null;
  endLive(false);
}
function writePart() {
  const own = S.stretch, moves = S.partHow.after === "moves";
  if (!own?.made || isPlanning || S.busy) return;
  S.pop = S.stretch = null;
  writeRamp(own.how, own.next, own.made, moves, "Speed of a part", own.revision).then(seq => seq && toast(`A part of ${own.item.id} plays at ${rateText(S.partHow.rate)} now.${moves && own.item.scene ? " What else is timed in the scene stayed where it was." : ""}`, undoStep(seq), "info"));
}

/** The part on its bar. */
function viewPartOn(item, bar) {
  const own = S.stretch;
  if (!own || barKey(own.item) !== barKey(item)) return null;
  const how = own.how ?? speedHow(item), pps = zoom(), [a, b] = [filmOf(how, own.from), filmOf(how, own.to)], edge = (name, label) => h("b", { key: name, class: `partedge ${name}`, role: "slider", tabindex: "0", "aria-label": label, "aria-valuetext": `${own[name].toFixed(2)} s of the file`, "aria-valuenow": own[name].toFixed(2), onpointerdown: e => dragPart(e, name), onkeydown: e => partKeys(e, name) });
  return h("div", { key: "ratepart", class: "ratepart", style: `left:${((a - bar.from) * pps).toFixed(1)}px;width:${Math.max(4, (b - a) * pps).toFixed(1)}px`, onpointerdown: e => dragPart(e, "all") }, edge("from", "Start of the part"), !own.isDrawn && (b - a) * pps > 44 && h("span", { class: "num" }, rateText(S.partHow.rate)), edge("to", "End of the part"));
}
function viewPartPop() {
  const own = S.stretch, { rate, soft, after } = S.partHow;
  if (!own || !isThere(own.item)) return null;
  // Somebody else changed the film meanwhile: it is worked out for the new one.
  if (own.seen && own.seen !== S.film.revision && !S.busy && !isPlanning) { own.revision = S.film.revision; setTimeout(tryPart); }
  const { how, made } = own, after_ = made && own.before != null ? own.before + made.gains : null, isTrack = own.item.kind === "audio", log = v => Math.log10(v);
  return [h("header", { key: "head", class: "pophead" }, h("b", null, `Speed of a part of ${own.item.id}`), iconButton("x", "Close", { onclick: closePop })),
    h("p", { key: "where", class: "soft num" }, `${own.from.toFixed(2)} – ${own.to.toFixed(2)} s of the file. Drag its ends on the bar.`),
    h("label", { key: "rate", class: "slide" }, h("span", null, "Speed"), h("input", { type: "range", min: "-1", max: "1", step: "0.01", "aria-valuetext": rateText(rate), value: log(rate).toFixed(2), oninput: e => { const own = 10 ** Number(e.target.value); setPart({ rate: ALL_RATES.find(neat => Math.abs(log(neat) - log(own)) < 0.015) ?? +own.toFixed(2) }); } }), viewNumber({ key: "part/rate", value: rate, unit: "×", digits: 2, step: 0.01, least: LEAST_RATE, most: MOST_RATE, label: "Speed", live: rate => setPart({ rate }), set: rate => setPart({ rate }) })),
    h("label", { key: "soft", class: "slide", title: "Seconds of the file before and after the part in which the speed goes there and back" }, h("span", null, "Soft edges"), h("input", { type: "range", min: "0", max: "2", step: "0.05", value: String(soft), "aria-valuetext": `${soft} s`, oninput: e => setPart({ soft: Number(e.target.value) }) }), h("b", { class: "num" }, `${soft.toFixed(2)} s`)),
    switchField(isTrack ? "Its length" : "What follows", after, isTrack ? [["moves", "Changes", "The sound gets longer or shorter"], ["stays", "Stays", "The sound ends at another second of its file"]] : [["moves", "Moves", "It takes the time that it needs. Later clips and scenes move"], ["stays", "Stays", "It is as long as before and ends at another second of its file"]], after => setPart({ after })),
    own.problem ? h("p", { key: "problem", class: "fault", role: "alert" }, own.problem) : made && h("p", { key: "played", class: "played num" }, after_ != null && Math.abs(made.gains) >= 5e-3 ? [h("span", { class: "soft" }, `${own.before.toFixed(2)} s`), " → ", h("b", null, `${after_.toFixed(2)} s`)] : h("b", null, `${(how.stop - how.begin).toFixed(2)} s, as before`), Math.abs(made.end - how.end) > 5e-3 && h("span", { class: "soft" }, `, to second ${made.end.toFixed(2)} of the file`)),
    !isTrack && made && lacksFrames(how, own.next.points) && h("p", { key: "frames", class: "soft" }, own.next.frames === "flow" ? "New pictures are made from the movement (Flow)." : `Between the frames: ${own.next.frames}.`),
    h("button", { key: "do", class: "main", disabled: !made || !!S.busy, onclick: writePart }, icon("ok"), "Give it this speed")];
}
