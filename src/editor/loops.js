"use strict";

// ---------- An entry of motion that plays more than once, and parts that move one after the other

S.openMove = null;

/** How an entry comes again, as the engine counts it (`Again` in model.rs): from its first keyframe to its last, a pause, once more. */
function loopOf(own) {
  const { repeat, yoyo, pause = 0 } = own.entry, tracks = Object.values(own.tracks).filter(keys => keys.length);
  if (!repeat || !tracks.length) return null;
  const from = Math.min(...tracks.map(keys => keys[0].at)), length = Math.max(...tracks.map(keys => keys.at(-1).at)) - from, span = length + pause;
  if (length < 1e-6) return null;
  const times = repeat === "end" ? Math.max(0, Math.ceil((own.until - from) / span - 1e-6) - 1) : repeat;
  return { from, length, span, times, yoyo: !!yoyo, isEnd: repeat === "end", to: from + length + times * span };
}
function playedAt(own, t) {
  const loop = loopOf(own);
  if (!loop || t < loop.from) return t;
  const n = Math.min(Math.floor((t - loop.from) / loop.span + 1e-9), loop.times), within = clamp(t - loop.from - n * loop.span, 0, loop.length);
  return loop.from + (loop.yoyo && n % 2 ? loop.length - within : within);
}
const playsFor = (own, keys) => { const loop = loopOf(own); return { from: keys[0].at, to: loop ? Math.min(loop.to, own.until) : keys.at(-1).at }; };
function fits(model, own) {
  for (const [prop, keys] of Object.entries(own.tracks)) for (const other of keys.length ? tracksOf(model, prop) : []) {
    if (other.own === own) continue;
    const a = playsFor(own, keys), b = playsFor(other.own, other.keys);
    if (a.from < b.to - 1e-3 && b.from < a.to - 1e-3) throw new Error(`${rowAt(rowOf(prop))[0]} already moves from ${short(b.from)} to ${short(b.to)}, and this would run into it. Make one of them shorter, or delete those keyframes.`);
  }
}

const STAGGER = { letters: 0.03, words: 0.08, lines: 0.15, parts: 0.1 };
const staggerOf = ({ stagger }) => stagger == null ? null : { by: "words", from: "start", ...(typeof stagger === "number" ? { each: stagger } : stagger) };
const staggerJson = ({ each, by, from }, isText) => !(isText && by !== "words") && from === "start" ? each : { each, ...(isText && by !== "words" && { by }), ...(from !== "start" && { from }) };
const hasParts = item => { const kind = read(item, "kind"); return kind === "text" ? "text" : kind === "repeat" || ["group", "rect"].includes(kind) && list(read(item, "children")).length > 1 ? "parts" : null; };
/** How many parts there are. Where lines break only the program knows, so before it has told them the height of the text has to do. */
function partsOf(item, by) {
  const bar = barsTo(item).at(-1), told = list(bar?.tweens).find(({ parts }) => parts && (hasParts(item) === "parts" || parts.by === by))?.parts, text = bar?.text ?? "";
  if (told) return told.count;
  if (hasParts(item) === "parts") return bar?.children ?? list(read(item, "children")).length;
  if (by !== "lines") return by === "letters" ? [...text.replace(/\s/g, "")].length : text.split(/\s+/).filter(Boolean).length;
  const style = S.film.template.tokens?.text?.[read(item, "style")];
  return Math.max(1, Math.round((boxOf(item)?.h ?? 0) / ((pick(style?.size) ?? 40) * (pick(style?.line_height) ?? 1.2))));
}
/** The turn of each part, in the order of the engine (`delays` in project/motion.rs), also the one that looks like chance. */
function partSteps(n, from) {
  const all = Array.from({ length: n }, (_, i) => i), middle = (n - 1) / 2;
  if (from === "random") {
    let seed = BigInt(n);
    for (let i = n - 1; i > 0; i--) { seed = BigInt.asUintN(64, seed * 6364136223846793005n + 1442695040888963407n); const j = Number((seed >> 33n) % BigInt(i + 1)); [all[i], all[j]] = [all[j], all[i]]; }
    return all;
  }
  return all.map(i => from === "end" ? n - 1 - i : from === "middle" ? Math.floor(Math.abs(i - middle)) : i);
}
/** By how many seconds each part comes later than its entry says. What counts from the end is done in time, so there the last
 *  part keeps the time and the others go before it. */
function delaysOf(item, own) {
  const stagger = staggerOf(own.entry), steps = stagger ? partSteps(Math.min(500, partsOf(item, stagger.by)), stagger.from) : [0], lead = atEnd(own.entry) ? Math.max(0, ...steps) : 0;
  return steps.map(step => (step - lead) * (stagger?.each ?? 0));
}
const staggerTail = (item, own) => Math.max(0, ...delaysOf(item, own));
function endOf(item, own) {
  const all = Object.values(own.tracks).flat().map(key => key.at), loop = loopOf(own);
  return Math.min(own.until, (loop?.to ?? Math.max(own.from ?? 0, ...all)) + staggerTail(item, own));
}

// ---------- Changing them

const entryRows = own => movingRows({ entries: [own] });
const entryName = own => own.preset ? nameOf(own.preset) : entryRows(own).map(row => rowAt(row)[0]).join(", ");
const given = (entry, values) => Object.fromEntries(Object.entries({ ...entry, ...values }).filter(([, value]) => value !== undefined && value !== false));
/** Keyframes made by hand lie together in one entry, so a row of them that is to play by itself moves into one of its own. */
const isShared = (own, row) => !!row && isHandMade(own.entry) && !own.entry.repeat && own.entry.stagger == null && entryRows(own).length > 1;
function entryFor(model, id, row) {
  const own = ownOf(model, id);
  if (!isShared(own, row)) return own;
  const alone = { ...own, id: freeId("keys", new Set(model.entries.map(other => other.id))), tracks: {}, isChanged: true };
  alone.entry = { ...own.entry, id: alone.id };
  ownTracks(model, own);
  for (const prop of rowAt(row)[1]) if (own.tracks[prop]) { alone.tracks[prop] = own.tracks[prop]; delete own.tracks[prop]; }
  model.entries.splice(model.entries.indexOf(own) + 1, 0, alone);
  return alone;
}
function givePlays(model, id, row, values) {
  const own = entryFor(model, id, row);
  own.entry = given(own.entry, values);
  if (!own.entry.repeat) own.entry = given(own.entry, { yoyo: undefined, pause: undefined });
  fits(model, own);
  return own;
}
function setPlays(item, id, row, values, label) {
  let next = id;
  return editKeys(item, label, model => { next = givePlays(model, id, row, values).id; }, { after: () => { if (S.pop?.kind === "plays") S.pop.id = next; } });
}
const tryPlays = (item, id, row, values) => tryLive(() => { const model = motionModel(item); givePlays(model, id, row, values); return motionWrites(item, motionJson(model), false); });

function dragPlays(e, item, own, row) {
  const pps = zoom(), base = S.film.revision, loop = loopOf(own), end = Math.min(loop.to, own.until), id = own.id;
  e.stopPropagation();
  if (e.button) return;
  if (!isSame(item, S.pick)) choose(item);
  const rect = e.currentTarget.getBoundingClientRect();
  follow(e, {
    scroller: $("lanes"),
    click: () => openPlays(id, row, rect),
    cancel: () => { S.trialBend = S.live = null; endLive(false); },
    move: ({ dx }) => {
      const t = end + dx / pps, times = clamp(Math.round((t - loop.from - loop.length) / loop.span), 0, 10000), isEnd = t >= own.until - Math.min(8 / pps, loop.span / 2);
      S.trialBend = model => { const mine = ownOf(model, id); mine.entry = given(mine.entry, times || isEnd ? { repeat: isEnd ? "end" : times } : { repeat: undefined, yoyo: undefined, pause: undefined }); };
      S.live = { tip: isEnd ? "Repeats until it is gone" : times ? `Plays ${times + 1} times` : "Plays once" };
      tryLive(() => trialOps(item));
      paint();
    },
    end: () => { const make = S.trialBend; S.live = null; if (make) editKeys(item, "Change the repeat", model => { make(model); fits(model, ownOf(model, id)); }, { base }).then(() => { S.trialBend = null; render(); }); },
  });
}

// ---------- On the lanes

const openPlays = (id, row, rect) => openPop({ kind: "plays", id, row }, rect);
function viewAgain(item, own, used, row, isMine) {
  const loop = loopOf(own), stagger = staggerOf(own.entry), pps = zoom(), keys = own.tracks[used[0]], first = Math.min(...used.map(prop => own.tracks[prop][0].at)), last = Math.max(...used.map(prop => own.tracks[prop].at(-1).at)), kids = [];
  if (isMine && (S.live?.keys || S.live?.preset)) return [];
  if (stagger && last > first) {
    const delays = delaysOf(item, own), n = delays.length, shown = Math.min(n, 8), begin = Math.min(...delays), wide = (last - first + Math.max(...delays) - begin) * pps, y = i => 3.5 + (shown > 1 ? i / (shown - 1) : 0.5) * (ROW - 8);
    if (n > 1) kids.push(h("svg", { key: `parts-${own.id}`, class: "kparts", "aria-hidden": "true", style: `left:${((first + begin) * pps).toFixed(1)}px;width:${(wide + 2).toFixed(1)}px` }, h("path", { d: Array.from({ length: shown }, (_, i) => { const by = (delays[Math.round(i * (n - 1) / Math.max(1, shown - 1))] - begin) * pps; return `M${by.toFixed(1)} ${y(i).toFixed(1)}h${((last - first) * pps).toFixed(1)}`; }).join("") })));
  }
  const after = last + (stagger ? staggerTail(item, own) : 0);
  if (loop?.times) {
    const begin = loop.from + loop.length, until = Math.min(loop.to, own.until), wide = Math.max(0, (until - begin) * pps), low = clamp(Math.floor((S.view.x / pps - loop.from) / loop.span), 1, loop.times), high = Math.min(loop.times, Math.ceil(((S.view.x + room()) / pps - loop.from) / loop.span)), style = `left:${(begin * pps).toFixed(1)}px;width:${wide.toFixed(1)}px`;
    if (loop.span * pps < 9) kids.push(h("i", { key: `many-${own.id}`, class: "kmany", style }));
    else if (own.preset || typeof keys[0].v === "string") for (let k = low; k <= high; k++) {
      const from = loop.from + k * loop.span, to = Math.min(from + loop.length, until);
      if (to > from) kids.push(h("i", { key: `play-${own.id}-${k}`, class: "kagain", style: `left:${(from * pps).toFixed(1)}px;width:${((to - from) * pps).toFixed(1)}px;${own.preset ? "" : `background:${colorsOver(own, used[0], keys[0].at, keys.at(-1).at, loop.yoyo && k % 2 === 1)}`}` }));
    } else {
      let d = "";
      const X = at => ((at - begin) * pps).toFixed(1), Y = share => (ROW - 3 - (0.18 + 0.64 * share) * (ROW - 6)).toFixed(1);
      for (let k = low; k <= high; k++) { const isUp = !(loop.yoyo && k % 2 === 0), from = loop.from + k * loop.span; if (keys.length > 1 && from - loop.span + loop.length < from) d += `M${X(from - loop.span + loop.length)} ${Y(isUp ? 1 : 0)}H${X(from)}`; }
      for (let k = low; k <= high; k++) keys.slice(1).forEach((b, i) => {
        const a = keys[i], f = curve(b.ease), n = 14, isBack = loop.yoyo && k % 2 === 1;
        for (let j = 0; j <= n; j++) { const at = a.at + (b.at - a.at) * j / n - loop.from; d += `${j ? "L" : "M"}${X(loop.from + k * loop.span + (isBack ? loop.length - at : at))} ${Y(f(j / n))}`; }
      });
      kids.push(h("svg", { key: `wave-${own.id}`, class: "kwave", "aria-hidden": "true", style }, h("path", { d })));
    }
    kids.push(h("b", { key: `stop-${own.id}`, class: "kstop", role: "slider", tabindex: "0", "aria-label": `How often ${entryName(own)} plays`, "aria-valuenow": String(loop.times + 1), "aria-valuetext": loop.isEnd ? "until it is gone" : `${loop.times + 1} times`, title: S.isDragging ? null : "Drag it: how often this plays", style: `left:${(until * pps).toFixed(1)}px`, onpointerdown: e => dragPlays(e, item, own, row),
      onkeydown: e => { const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); return openPlays(own.id, row, e.currentTarget.getBoundingClientRect()); } if (!by || S.busy) return; e.preventDefault(); e.stopPropagation(); const times = Math.max(0, loop.times + by); setPlays(item, own.id, null, { repeat: times || undefined }, "Change the repeat"); } }));
  }
  const isSet = !!own.entry.repeat || !!stagger, next = Object.values(motionModel(item).entries).flatMap(other => other.id === own.id ? [] : used.flatMap(prop => list(other.tracks[prop]).map(key => key.at))).filter(at => at > last - 1e-3).sort((a, b) => a - b)[0] ?? Infinity;
  if (last > first && (isSet || isMine && (Math.min(next, own.until) - after) * pps > 30)) kids.push(h("button", { key: `loop-${own.id}`, class: "kloop", "data-set": isSet, "data-on": S.pop?.kind === "plays" && S.pop.id === own.id && S.pop.row === row, "aria-label": `Repeat ${rowAt(row)[0]}, or let its parts follow each other`, title: S.isDragging ? null : isSet ? playsText(item, own) : "Repeat it, go back and forth, or let its parts follow each other", style: `left:${((loop?.times ? loop.from + loop.length : after) * pps + 11).toFixed(1)}px`,
    onpointerdown: e => e.stopPropagation(), onclick: e => { const rect = e.currentTarget.getBoundingClientRect(); if (!isMine) choose(item); openPlays(own.id, row, rect); } }, icon(own.entry.repeat || !stagger ? "loop" : "stagger"), own.entry.repeat && h("span", { class: "num" }, own.entry.repeat === "end" ? "to the end" : `${own.entry.repeat}×`)));
  return kids;
}

// ---------- The controls, for the small window and for the properties

const FROMS = [["start", "Start"], ["middle", "Middle"], ["end", "End"], ["random", "Random"]];
const partWord = (item, by, n) => plural(n, hasParts(item) === "text" ? by.slice(0, -1) : "part");
function playsText(item, own) {
  const { repeat, yoyo } = own.entry, stagger = staggerOf(own.entry), all = [];
  if (repeat) all.push(`${repeat === "end" ? "repeats to the end" : `plays ${repeat + 1} times`}${yoyo ? ", back and forth" : ""}`);
  if (stagger) all.push(`${hasParts(item) === "text" ? stagger.by : "parts"} follow each other by ${stagger.each} s`);
  const text = all.join("; ");
  return text && `${text[0].toUpperCase()}${text.slice(1)}`;
}
const choices = (label, value, all, set) => h("span", { class: "switch", role: "group", "aria-label": label }, all.map(([key, name, title]) => h("button", { key, "aria-pressed": String(value === key), title, onclick: () => value === key || set(key) }, name)));

function viewLoop(item, own, row) {
  const { repeat, yoyo, pause = 0 } = own.entry, loop = loopOf(own), key = `plays/${barKey(item)}/${own.id}`, set = (values, label = "Change the repeat") => setPlays(item, own.id, row, values, label), isBeyond = loop && !loop.isEnd && loop.to > own.until + 1e-3;
  return h("div", { key: "loop", class: "playpart" }, h("h3", { class: "lab" }, "Repeat"),
    choices("Repeat", !repeat ? "once" : repeat === "end" ? "end" : "times", [["once", "Once"], ["times", "Several times"], ["end", "To the end", "Until the element is gone"]], kind => set({ repeat: { once: undefined, times: typeof repeat === "number" ? repeat : 3, end: "end" }[kind] })),
    !!repeat && h("div", { key: "how", class: "playrow" },
      repeat !== "end" && h("span", null, viewNumber({ key: `${key}/repeat`, value: repeat, unit: "×", least: 1, most: 10000, step: 0.1, label: "Times more", live: n => tryPlays(item, own.id, row, { repeat: n }), set: n => set({ repeat: n }) }), h("span", { class: "soft" }, "more")),
      h("span", null, h("span", { class: "soft" }, "Pause"), viewNumber({ key: `${key}/pause`, value: pause, unit: " s", digits: 2, step: 0.01, least: 0, most: 60, label: "Pause between two plays", live: n => tryPlays(item, own.id, row, { pause: n || undefined }), set: n => set({ pause: n || undefined }, "Change the pause") })),
      h("label", { class: "choice" }, h("input", { type: "checkbox", checked: !!yoyo, onchange: e => set({ yoyo: e.target.checked || undefined }) }), "Back and forth")),
    loop && h("p", { key: "sum", class: "soft num" }, loop.isEnd ? `Plays about ${loop.times + 1} times, until ${short(own.until)}.` : isBeyond ? `Plays ${loop.times + 1} times, but ${item.id} is gone at ${short(own.until)} already.` : `Plays ${loop.times + 1} times, until ${short(loop.to)}.`));
}
function viewStagger(item, own, row) {
  const kind = hasParts(item);
  if (!kind) return null;
  const stagger = staggerOf(own.entry), isText = kind === "text", key = `plays/${barKey(item)}/${own.id}`, json = change => staggerJson({ ...stagger, ...change }, isText), set = (value, label = "Change how the parts follow") => setPlays(item, own.id, row, { stagger: value }, label), n = stagger ? partsOf(item, stagger.by) : 0;
  const begin = by => set(by === "off" ? undefined : staggerJson({ from: "start", ...stagger, by, each: STAGGER[by] }, isText));
  return h("div", { key: "stagger", class: "playpart" }, h("h3", { class: "lab" }, "One after the other"),
    choices("One after the other", !stagger ? "off" : isText ? stagger.by : "parts", [["off", "Together"], ...(isText ? [["letters", "Letters"], ["words", "Words"], ["lines", "Lines"]] : [["parts", read(item, "kind") === "repeat" ? "Row by row" : "Layer by layer"]])], begin),
    stagger && h("div", { key: "how", class: "playgrid" }, h("span", { class: "soft" }, "Every"), h("span", null, viewNumber({ key: `${key}/each`, value: stagger.each, unit: " s", digits: 3, step: 0.005, least: 0, most: 60, label: "Seconds between two parts", live: each => tryPlays(item, own.id, row, { stagger: json({ each }) }), set: each => set(json({ each })) })),
      h("span", { class: "soft" }, "From"), choices("Which part begins", stagger.from, FROMS, from => set(json({ from })))),
    stagger && h("p", { key: "sum", class: "soft num" }, n > 1 ? `${partWord(item, stagger.by, n)}. The last one starts ${(Math.max(...delaysOf(item, own)) - Math.min(...delaysOf(item, own))).toFixed(2)} s after the first.` : `Only ${partWord(item, stagger.by, n)}, so nothing follows.`));
}
function viewPlaysPop() {
  const { item, id, row } = S.pop, own = item?.kind === "element" && isThere(item) ? motionModel(item).entries.find(own => own.id === id) : null;
  if (!own || own.from == null) return null;
  const isOnly = isShared(own, row);
  return [h("header", { key: "head", class: "pophead" }, h("b", null, isOnly ? rowAt(row)[0] : entryName(own)), h("button", { class: "bare", title: "Play it over and over (Shift Space)", onclick: loopMove }, icon(S.loop ? "pause" : "loop"), S.loop ? "Stop" : "Loop"), iconButton("x", "Close", { onclick: closePop })),
    viewLoop(item, own, row), viewStagger(item, own, row),
    isOnly && h("p", { key: "only", class: "soft" }, `Only the ${rowAt(row)[0].toLowerCase()} changes. For everything at once use “Motion” in the properties.`)];
}

function viewMoveList(item) {
  const all = motionModel(item).entries.filter(own => own.from != null && entryRows(own).length);
  return all.length > 0 && h("div", { key: "entries", class: "movelist" }, all.map(own => {
    const key = `${barKey(item)}/${own.id}`, isOpen = S.openMove === key, times = Object.values(own.tracks).flat().map(key => key.at);
    return h("div", { key: own.id, class: "moveitem", "data-open": isOpen }, h("button", { class: "movehead", "aria-expanded": String(isOpen), onclick: () => { S.openMove = isOpen ? null : key; render(); } }, icon("next"), h("span", { class: "grow" }, h("b", { class: "cut" }, entryName(own)), h("span", { class: "soft num" }, playsText(item, own) || `${short(Math.min(...times))} – ${short(Math.max(...times))}`))),
      isOpen && [viewLoop(item, own), viewStagger(item, own)]);
  }));
}
