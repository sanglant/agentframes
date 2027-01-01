"use strict";

// ---------- Notes to the agent: where they belong, how they are written and sent, and what comes back

const notes = () => list(S.notes);
const noteOf = id => notes().find(note => note.id === id);
const numberOf = note => note.id.replace(/^\D+/, "") || note.id;
const lastWord = note => list(note.replies).at(-1);
/** An answer that nobody has looked at yet. It stays on the picture and the timeline until then. */
const isNews = note => note.state === "done" && (lastWord(note)?.at ?? note.at) > (S.heard[note.id] ?? 0);
const isOnFilm = note => note.state !== "done" || isNews(note) || S.note === note.id;
const isGone = note => !!note.gone || !!note.scene && !sceneOf(note.scene);
/** The agent has the last word, but the note is still open: it wants to know something. */
const hasQuestion = note => note.state === "open" && (lastWord(note) ?? note).by === "agent";
/** Notes that wait to be sent. One with a question goes back once it is answered. */
const toSend = () => notes().filter(note => note.state === "open" && !hasQuestion(note));
const stateOf = note => hasQuestion(note) ? "ask" : note.state;
const typedNotes = () => [...S.noteTexts].filter(([, text]) => text.trim());

// ---------- Talking to the server

const answersKey = () => `${memory()}:answers`;
async function readNotes(key) {
  try { hear(await api("/api/notes")); S.notesFault = null; } catch (e) { if (e.isOffline) throw e; S.notesFault = reason(e); render(); }
  S.notesKey = key;
}
function hear(told) {
  const before = S.notes, was = S.agent;
  if (!before) try { Object.assign(S, JSON.parse(localStorage.getItem(answersKey()))); } catch { /* nothing was kept */ }
  const suggested = before && S.suggestions;
  Object.assign(S, { notes: told.notes, agent: told.agent, suggestions: list(told.suggestions) });
  tellSuggested(suggested);
  if (before) tellNews(new Map(before.map(note => [note.id, note])), was);
  if (S.note && !noteOf(S.note)) S.note = null;
  watchRun();
  render();
}
/** Says what came back to somebody who cannot see it. */
function tellNews(before, was) {
  if (S.mode === "script" || S.tab === "notes" && !S.isBare) return;
  const run = S.agent?.run, name = (was?.run?.state === "running" ? run?.name : list(S.agent?.targets).find(({ id }) => id === "open")?.name) ?? "The agent", answered = notes().filter(note => note.state === "done" && before.has(note.id) && before.get(note.id).state !== "done"), asked = notes().filter(note => hasQuestion(note) && !(before.has(note.id) && hasQuestion(before.get(note.id)))), isOver = was?.run?.state === "running" && run?.state !== "running";
  if (isOver && run?.state === "failed") toast(`${name} could not finish.`, ["Show", showNotes], "notes");
  else if (asked.length) toast(`${name} has ${asked.length === 1 ? "a question" : `${asked.length} questions`} for you.`, ["Show", () => openNote(asked[0].id)], "notes");
  else if (answered.length) toast(`${name} answered ${answered.length === 1 ? `note ${numberOf(answered[0])}` : plural(answered.length, "note")}.`, ["Show", () => answered.length === 1 ? openNote(answered[0].id) : showNotes()], "notes");
  else if (isOver && run?.state === "done") toast(`${name} is done.`, ["Show", showNotes], "notes");
}
let runTimer = 0;
function watchRun() {
  clearTimeout(runTimer);
  if (S.agent?.run?.state === "running") runTimer = setTimeout(() => { if (!document.hidden) render(); watchRun(); }, 1000);
}
async function tellServer(path, body, label) {
  try { hear(await serial(() => api(path, body))); return true; } catch (e) {
    if (e.isOffline) S.offline = true;
    toast(`${label}: ${e.isOffline ? "the server does not answer" : reason(e)}`);
    return false;
  }
}
function markHeard(all) {
  for (const note of all) if (note.state === "done") S.heard[note.id] = lastWord(note)?.at ?? note.at;
  for (const id of Object.keys(S.heard)) if (!noteOf(id)) delete S.heard[id];
  try { localStorage.setItem(answersKey(), JSON.stringify({ heard: S.heard, runSeen: S.runSeen })); } catch { /* private window */ }
}

// ---------- Where a note belongs

function itemOfNote({ item, scene }) {
  if (!item) return null;
  if (item.kind === "audio") return { kind: "audio", id: item.id };
  if (item.kind !== "element") return { kind: item.kind, id: item.kind === "voice" ? "voice" : item.id, scene };
  return scene ? ofScene(scene, item.id, ownElement(scene, item.id.split("/")[0]) ? "scene" : "layout") : ofFilm(item.id);
}
/** From when to when something shows, in seconds of the film. */
function spanOf(item) {
  if (!S.line || !isThere(item)) return null;
  const bar = item.kind === "clip" ? clipBar(item) : item.kind === "voice" ? lineScene(item.scene)?.voice : item.kind === "audio" ? S.line.audio.find(track => track.id === item.id) : null;
  if (item.kind !== "element") return bar?.from == null ? null : { from: bar.from, to: bar.to };
  const { begin, stop } = timesOfItem(item);
  return { from: begin, to: stop };
}
/** The place of a note in seconds of the film, or nothing for one about the whole film or a scene that is gone. */
function timeOfNote(note) {
  const start = note.scene ? timesOf(note.scene)?.start : 0, item = note.from == null ? itemOfNote(note) : null;
  if (start == null || !note.scene && note.from == null && !item) return null;
  return note.from != null ? { from: start + note.from, to: note.to != null ? start + note.to : null } : { from: item && spanOf(item)?.from || start, to: null };
}
/** A place as the server keeps it: seconds from the start of the scene. A stretch over a cut belongs to the film. */
function placeAt({ item, scene, t, to, point }) {
  const isFilm = item?.kind === "audio" || item?.source === "film", home = isFilm ? null : item?.scene ?? scene ?? sceneAt(t) ?? null, time = home && timesOf(home), isOver = !item && to != null && time && to > time.start + time.seconds + 1e-3, start = isOver || !time ? 0 : time.start;
  return { ...(home && !isOver && { scene: home }), ...(item && { item: { kind: item.kind, id: item.id } }), ...(S.film.outputs.length > 1 && { output: S.out }), ...(t != null && { from: ms(Math.max(0, t - start)) }), ...(to != null && { to: ms(to - start) }), ...(point && { point }) };
}
const hasNotes = item => ["element", "clip", "voice", "audio"].includes(item?.kind) && isThere(item);
/** What is selected, at the playhead if it shows then, or else this moment of the scene. */
function placeHere() {
  if (!hasNotes(S.pick)) return placeAt({ t: S.t });
  const span = spanOf(S.pick);
  return placeAt({ item: S.pick, t: span && S.t >= span.from - 1e-3 && S.t < span.to ? S.t : undefined });
}
const itemName = ({ kind, id }) => kind === "voice" ? "Voice" : kind === "clip" ? `Clip ${id}` : id;
/** The place in words. In the script the scene is known and its own seconds are shown. */
function whereWords(note, isInScript) {
  const item = itemOfNote(note), time = note.from == null ? null : timeOfNote(note), own = t => `${t.toFixed(1)}`, isScene = isInScript && note.scene && !isGone(note);
  return {
    name: item ? itemName(item) : note.scene ? isScene ? null : note.scene : note.from != null ? "The film" : isInScript ? null : "The whole film", scene: item && note.scene && !isScene ? note.scene : null,
    isLost: !!item && !isGone(note) && !isThere(item), isSceneLost: isGone(note), output: note.output && note.output !== S.out ? note.output : null,
    time: !time ? null : isScene ? note.to != null ? `${own(note.from)}–${own(note.to)} s` : `${own(note.from)} s` : time.to != null ? `${short(time.from)} – ${short(time.to)}` : short(time.from),
  };
}

// ---------- Writing a note: pick the place, then say what should change

const noteBoxAt = place => { const box = hitAt(place); return box && !coversAll(box) ? box : null; };
function startNote() {
  if (!S.film || !total()) return;
  if (S.playing) stop();
  if (S.mode !== "montage") setMode("montage");
  S.pop = null;
  setTool(S.tool === "note" ? "select" : "note");
}
function pressForNote(e) {
  e.preventDefault();
  const place = inFilm(e), out = output(), isIn = place.x >= 0 && place.y >= 0 && place.x <= out.w && place.y <= out.h, done = () => {
    const box = isIn ? noteBoxAt(place) : null;
    beginNote(placeAt({ item: box && itemOfBox(box), t: S.t, point: isIn ? shareOfFrame(place) : null }), { x: e.clientX, y: e.clientY });
  };
  follow(e, { click: done, end: done, cancel: () => {} });
}
const shareOfFrame = ({ x, y }) => [ms(clamp(x / output().w, 0, 1)), ms(clamp(y / output().h, 0, 1))];
const noteOn = (item, point) => { const span = spanOf(item), isNow = span && S.t >= span.from - 1e-3 && S.t < span.to; beginNote(placeAt({ item, t: isNow || point ? S.t : undefined, point })); };
const timeUnder = clientX => { const lanes = $("lanes"); return clamp((clientX - lanes.getBoundingClientRect().left - LABEL + lanes.scrollLeft) / zoom(), 0, total()); };
function itemOfBar(bar) {
  const [scene, kind, ...id] = bar.key.split("/");
  return { kind, id: id.join("/"), scene: scene || null, ...(kind === "element" && { source: bar.dataset.from }) };
}
/** Takes a press on the timeline before its bars do. A drag marks a stretch. */
function pressTimeline(e) {
  const bar = e.target.closest(".bar"), block = e.target.closest(".block"), item = bar && itemOfBar(bar), first = timeUnder(e.clientX), sticky = edges();
  e.preventDefault();
  e.stopPropagation();
  const stuck = (x, e) => { const t = timeUnder(x), { by, guide } = stick([t], sticky, e); return { t: clamp(t + by, 0, total()), guide }; }, click = () => {
    const t = snap(first);
    if (!block) seek(t, true); else if (sceneAt(S.t) !== block.key) seek(middle(block.key), true);
    beginNote(placeAt(block ? { scene: block.key } : { item, t }), { x: e.clientX, y: e.clientY });
  };
  follow(e, {
    scroller: $("lanes"), click, cancel: () => { S.noteDrag = S.live = null; },
    move: ({ e: now }) => {
      const a = stuck(e.clientX, now).t, { t, guide } = stuck(now.clientX, now);
      S.noteDrag = { from: Math.min(a, t), to: Math.max(a, t), x: now.clientX, y: now.clientY };
      S.live = { guide, tip: `Note on ${short(S.noteDrag.from)} – ${short(S.noteDrag.to)}, ${(S.noteDrag.to - S.noteDrag.from).toFixed(2)} s` };
      paint();
    },
    end: () => {
      const { from, to, x, y } = S.noteDrag ?? {};
      S.noteDrag = S.live = null;
      if (!(to - from > 1.5 / fps())) return click();
      seek(from, true);
      beginNote(placeAt({ item, t: from, to, scene: item ? undefined : lineSceneAt(from)?.id }), { x, y });
    },
  });
}
addEventListener("pointerdown", e => {
  if (S.tool !== "note" || S.mode !== "montage" || e.button || !e.target.closest?.("#lanes .strip") || e.target.closest(".nmark")) return;
  pressTimeline(e);
}, true);
// The names of layers and scenes select as always, and the note is about what they selected.
addEventListener("click", e => {
  if (S.tool !== "note" || S.mode !== "montage") return;
  if (e.target.closest?.(".scene > .pick")) beginNote(placeAt({ scene: S.sel }), { x: e.clientX, y: e.clientY });
  else if (e.target.closest?.(".layer-row[aria-selected=true], .label[data-on=true]") && !e.target.closest("button, input") && hasNotes(S.pick)) beginNote(placeHere(), { x: e.clientX, y: e.clientY });
});
addEventListener("keydown", e => {
  if (S.tool !== "note" || S.mode !== "montage" || e.key !== "Enter" || S.pop || document.querySelector("dialog[open]")) return;
  const bar = e.target.closest(".bar"), block = e.target.closest(".block"), row = e.target.closest(".layer-row");
  if (!bar && !block && !row && e.target.closest("button, input, textarea, select, [role=button]")) return;
  e.preventDefault();
  e.stopPropagation();
  if (bar || row) noteOn(bar ? itemOfBar(bar) : S.layerRows.get(row.dataset.key).item); else beginNote(block ? placeAt({ scene: block.key }) : placeHere());
}, true);

/** Where the window for a note opens when no pointer said it: beside its place on the picture, or else on the timeline. */
function spotOnPage(place) {
  const frame = $("frame").getBoundingClientRect(), view = $("view").getBoundingClientRect(), item = itemOfNote(place), box = item?.kind === "element" && isThere(item) && (!item.scene || item.scene === S.boxes.scene) ? boxOf(item) : null, lanes = $("lanes")?.getBoundingClientRect(), time = timeOfNote(place);
  if (place.point) return { x: frame.left + place.point[0] * frame.width, y: frame.top + place.point[1] * frame.height };
  if (box?.seen) { const { r, t } = boundsOf(cornersOf(lookOf(box))), k = scaleOfFrame(); return { x: clamp(frame.left + r * k, view.left, view.right - 40), y: clamp(frame.top + t * k, view.top + 20, view.bottom) }; }
  if (time && lanes) return { x: clamp(lanes.left + LABEL + time.from * zoom() - $("lanes").scrollLeft, lanes.left + LABEL, lanes.right - 40), y: lanes.top + RULER + TALL };
  return { x: view.left + view.width / 2 - 170, y: view.top + 70 };
}
/** The window stands below or above an element, and beside everything else. */
function placeNoting({ offsetWidth: wide, offsetHeight: high }) {
  const { x, y } = S.pop, item = itemOfNote(S.noting.place), box = item?.kind === "element" && isThere(item) && (!item.scene || item.scene === S.boxes.scene) ? boxOf(item) : null, view = $("view").getBoundingClientRect(), isInView = y < view.bottom;
  if (box?.seen && isInView) {
    const k = scaleOfFrame(), frame = $("frame").getBoundingClientRect(), { t, b } = boundsOf(cornersOf(lookOf(box))), top = frame.top + b * k + 10, over = frame.top + t * k - high - 10, left = clamp(x - 30, 8, innerWidth - wide - 8);
    if (top + high < view.bottom + 40) return { left, top };
    if (over > view.top) return { left, top: over };
  }
  const right = x + 26;
  return { left: right + wide > innerWidth - 8 ? Math.max(8, x - wide - 14) : right, top: clamp(y - 24, 8, innerHeight - high - 8) };
}
function beginNote(place, at) {
  if (S.tool === "note") setTool("select");
  S.noting = { place, text: "" };
  openNoting(at ?? spotOnPage(place));
}
function openNoting({ x, y }) {
  S.pop = { kind: "note", x, y, item: S.pick };
  render();
  setTimeout(() => $("noting")?.focus({ preventScroll: true }));
}
/** Keeps what was written, or throws it away. A click elsewhere keeps it, as everywhere in the editor. */
async function endNoting(isKept) {
  const own = S.noting, text = own?.text.trim(), at = S.pop?.kind === "note" ? S.pop : spotOnPage(own.place), again = () => { S.noting = own; openNoting(at); };
  S.noting = null;
  if (S.pop?.kind === "note") { S.pop = null; $("lanes")?.focus({ preventScroll: true }); }
  render();
  if (!text) return;
  if (!isKept) return toast("The note was thrown away.", ["Bring it back", again], "note");
  const known = new Set(notes().map(note => note.id));
  if (!await tellServer("/api/notes", { ...own.place, text }, "The note was not added")) return again();
  const note = notes().find(note => !known.has(note.id));
  if (note && (S.tab !== "notes" || S.isBare)) toast(`Added note ${numberOf(note)}.${toSend().length === 1 ? " Send your notes when you have written them all." : ""}`, ["Show", showNotes], "note");
  if (note) revealNote(note.id);
}
const onEnter = work => e => { if (e.key !== "Enter" || e.shiftKey || e.isComposing) return; e.preventDefault(); e.stopPropagation(); work(e); };
function viewNotePop() {
  const own = S.noting;
  if (!own) return null;
  return [h("div", { key: "noting", class: "noting", onkeydown: e => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); endNoting(false); } } },
    h("header", { class: "pophead" }, h("p", { class: "grow cut" }, viewWhere(whereWords(own.place))), iconButton("x", own.text.trim() ? "Throw the note away (Esc)" : "Close (Esc)", { onclick: () => endNoting(false) })),
    h("textarea", { id: "noting", rows: "2", value: own.text, placeholder: "What should change here?", "aria-label": "Note to the agent", oninput: e => { own.text = e.target.value; render(); }, onkeydown: onEnter(() => own.text.trim() && endNoting(true)) }),
    h("div", { class: "acts" }, h("button", { class: "main", disabled: !own.text.trim(), title: "Enter; Shift Enter makes a new line", onclick: () => endNoting(true) }, "Add note")))];
}
const nameHere = () => hasNotes(S.pick) ? itemName(S.pick) : null;
/** Says all the time that the next click is where a note belongs. */
function viewNoting() {
  if (S.tool !== "note" || S.playing) return null;
  return h("div", { key: "noteing", class: "badge act picking", role: "status" }, h("span", null, "Click its place or drag on the timeline."),
    h("span", { class: "acts" }, h("button", { title: "Write the note about this (Enter)", onclick: () => beginNote(placeHere()) }, nameHere() ? h("b", { translate: "no" }, nameHere()) : "This moment"), h("button", { title: "Write the note about all of it", onclick: () => beginNote({}) }, "Whole film"), h("button", { title: "Esc", onclick: () => setTool("select") }, "Cancel")));
}

// ---------- On the picture and on the timeline

const pinLabel = note => `Note ${numberOf(note)}, ${{ open: "open", ask: "a question for you", sent: "with the agent", done: "answered" }[stateOf(note)]}: ${cutText(note.text, 160)}`;
const pinSign = note => [note.state === "done" && icon("ok"), `${numberOf(note)}${hasQuestion(note) ? "?" : ""}`];
const viewPin = note => h("span", { class: "pin num", "data-state": stateOf(note), "data-on": S.note === note.id }, pinSign(note));
/** Where a note stands on the picture now, in pixels of the film: something seen keeps its note, a bare point shows it around its moment. */
function pinPlace(note) {
  if (note.output && note.output !== S.out || !S.line || isGone(note) || note.scene && note.scene !== sceneAt(S.t)) return null;
  const item = note.item?.kind === "element" ? itemOfNote(note) : null, box = item && isThere(item) && (!note.scene || note.scene === S.boxes.scene) ? boxOf(item) : null, time = timeOfNote(note), out = output();
  if (!note.point && !box?.seen) return null;
  if (!box?.seen && S.note !== note.id && !(time && S.t >= time.from - 0.5 && S.t <= (time.to ?? time.from) + 0.5)) return null;
  if (note.point) return { x: note.point[0] * out.w, y: note.point[1] * out.h };
  const { r, t } = boundsOf(cornersOf(lookOf(box)));
  return { x: clamp(r, 0, out.w), y: clamp(t, 0, out.h) };
}
function viewPins(k) {
  const taken = [], put = place => { let x = place.x * k; const y = place.y * k; while (taken.some(one => Math.abs(one.x - x) < 22 && Math.abs(one.y - y) < 18)) x += 24; taken.push({ x, y }); return `left:${x.toFixed(1)}px;top:${y.toFixed(1)}px`; };
  const own = S.noting && pinPlace({ ...S.noting.place, id: "new", state: "open" }), all = notes().filter(isOnFilm).map(note => ({ note, place: pinPlace(note) })).filter(({ place }) => place), hover = S.tool === "note" && S.hover;
  const bounds = hover && boundsOf(cornersOf(lookOf(hover)));
  return [all.map(({ note, place }) => h("button", { key: `pin-${note.id}`, class: "pin num", "data-state": stateOf(note), "data-on": S.note === note.id, style: put(place), title: cutText(note.text, 160), "aria-label": pinLabel(note), onclick: () => openNote(note.id) }, pinSign(note))),
    own && h("span", { key: "pin-new", class: "pin", "data-on": true, style: put(own) }, icon("plus")),
    bounds && h("span", { key: "pin-tag", class: "tag", translate: "no", style: `left:${bounds.l * k}px;top:${bounds.t * k + camera().y < 26 ? bounds.t * k + 6 : bounds.t * k - 24}px` }, hover.id)].flat();
}

const timedNotes = () => !S.line ? [] : notes().filter(isOnFilm).map(note => ({ note, time: timeOfNote(note) })).filter(({ time }) => time).sort((a, b) => a.time.from - b.time.from || Number(numberOf(a.note)) - Number(numberOf(b.note)));
const noteLaneHeight = () => timedNotes().length ? LOW + 2 : 0;
/** Marks for the notes, each at its moment. One that would lie on another moves aside; if it had to move far, both share a mark. */
function noteMarks(pps) {
  const marks = [], signWide = note => 20 + numberOf(note).length * 7 + ({ done: 12, ask: 7 }[stateOf(note)] ?? 0);
  let free = 0;
  for (const { note, time } of timedNotes()) {
    const x = time.from * pps, last = marks.at(-1);
    if (last && free - x > (last.all.length > 1 ? 0 : 44)) { last.all.push(note); free = last.x + signWide(last.all[0]) + 26; continue; }
    marks.push({ x: Math.max(x, free), all: [note] });
    free = marks.at(-1).x + signWide(note);
  }
  return marks;
}
function viewNoteMark({ x, all }, wide) {
  const note = all.find(one => one.id === S.note) ?? all.find(hasQuestion) ?? all[0], more = all.length - 1;
  const list_ = e => { const box = e.currentTarget.getBoundingClientRect(); openMenu(all.map(one => [`${numberOf(one)}  ${cutText(one.text, 44)}`, () => openNote(one.id)]), box.left, box.bottom + 4); };
  return h("button", { key: `mark-${all[0].id}`, class: "nmark", "data-state": stateOf(note), style: `left:${x.toFixed(1)}px;max-width:${wide.toFixed(0)}px`, title: S.isDragging ? null : more ? `${all.length} notes close together. Click for the list, or zoom in.` : cutText(note.text, 240), "aria-label": more ? `${all.length} notes: ${all.map(numberOf).join(", ")}` : pinLabel(note), "aria-haspopup": more ? "menu" : null, onpointerdown: e => e.stopPropagation(), onclick: more ? list_ : () => openNote(note.id) },
    viewPin(note), more ? h("b", { class: "num" }, `+${more}`) : wide > 64 && h("span", { class: "cut" }, note.text));
}
/** The lane of the notes. What one says stands beside its mark as far as there is room. */
function viewNoteLane(pps, cuts) {
  const marks = noteMarks(pps), end = Math.max(room(), total() * pps + 28);
  if (!marks.length) return null;
  return lane(null, "notes", LOW + 2, [icon("note"), h("span", { class: "grow" }, "Notes")], [cuts, timedNotes().map(({ note, time }) => time.to != null && h("i", { key: `range-${note.id}`, class: "nrange", "data-on": S.note === note.id, style: `left:${(time.from * pps).toFixed(1)}px;width:${Math.max(3, (time.to - time.from) * pps).toFixed(1)}px` })),
    marks.map((mark, i) => viewNoteMark(mark, Math.min(marks[i + 1]?.x ?? Infinity, mark.x + 366, end) - mark.x - 6))], { isStuck: true, top: RULER + TALL + 2, labelProps: { title: "What you wrote to the agent", onclick: showNotes } });
}
/** The stretch that is being marked, written about or looked at. */
function viewNoteBand(pps) {
  const time = S.noteDrag ?? timeOfNote(S.noting?.place ?? (S.tab === "notes" && noteOf(S.note)) ?? {});
  return time?.to != null && h("i", { key: "noteband", class: "noteband", style: `left:${(LABEL + time.from * pps).toFixed(1)}px;width:${((time.to - time.from) * pps).toFixed(1)}px` });
}

// ---------- One note

function showNotes() {
  S.isBare = false;
  applyWidths();
  if (S.mode !== "montage") setMode("montage");
  show("notes");
}
const revealNote = id => setTimeout(() => document.querySelector(`${S.mode === "script" ? "#script" : "#panel"} [data-note="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest" }));
/** Goes to the moment and the thing that a note is about, and shows what was said. */
function openNote(id) {
  const note = noteOf(id), item = note && itemOfNote(note), time = note && timeOfNote(note);
  if (!note) return;
  S.note = id;
  markHeard([note]);
  showNotes();
  if (note.output && note.output !== S.out && S.film.outputs.some(out => out.name === note.output)) switchOutput(note.output);
  if (time) seek(note.scene && note.from == null && !item ? middle(note.scene) : time.from, true);
  if (note.scene && !isGone(note)) S.sel = note.scene;
  if (item && isThere(item)) { choose(item, { isKept: true }); S.inside = item.kind === "element" ? barsTo(item).at(-2)?.id ?? null : null; } else S.pick = S.inside = null;
  S.tab = "notes";
  render();
  revealNote(id);
}
const viewWhere = ({ name, scene, isLost, isSceneLost, output }) => [name && h("b", { translate: "no" }, name), isLost && h("span", { class: "lost" }, " (deleted)"), scene && [h("span", { class: "soft" }, " in "), h("span", { translate: "no" }, scene)], isSceneLost && h("span", { class: "lost" }, " (scene deleted)"), output && h("span", { class: "soft" }, `, ${output}`)];

function deleteNotes(all, e) {
  const work = () => tellServer("/api/notes", { remove: all.map(note => note.id) }, "Not deleted"), hasAnswer = all.some(note => list(note.replies).length);
  if (hasAnswer) { const box = e.currentTarget.getBoundingClientRect(); return openMenu([{ title: all.length > 1 ? "Their answers are lost as well" : "Its answers are lost as well" }, [all.length > 1 ? `Delete ${all.length} answered notes` : `Delete note ${numberOf(all[0])}`, work]], box.left, box.bottom + 4); }
  const { id, by, state, at, revision, gone, replies, ...own } = all[0];
  work().then(isDone => isDone && toast(`Deleted note ${numberOf(all[0])}.`, ["Undo", () => tellServer("/api/notes", own, "Not brought back")], "note"));
}
/** A field in a card, for a correction or an answer. It saves itself, and Esc leaves the note as it was. */
function noteField(note, kind, props) {
  const id = `${kind}-${note.id}`, own = S.noteField, close = () => { if (S.noteField === own) S.noteField = null; render(); }, done = async () => {
    const text = own.text.trim();
    if (own.isDone) return;
    if (!text || kind === "edit" && text === note.text) return close();
    own.isDone = true;
    if (await tellServer("/api/notes", { id: note.id, [kind === "edit" ? "text" : "reply"]: text }, "Not saved")) close(); else own.isDone = false;
  };
  return h("textarea", { key: id, class: "notefield", rows: "1", value: own.text, ...props, oninput: e => { own.text = e.target.value; }, onblur: done, onkeydown: e => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); own.isDone = true; close(); } else onEnter(done)(e); } });
}
function openField(note, kind, e) {
  const card = e.currentTarget.closest("[data-note]");
  S.noteField = { id: note.id, kind, text: kind === "edit" ? note.text : "" };
  render();
  setTimeout(() => { const area = card.querySelector("textarea"); area?.focus(); area?.setSelectionRange(area.value.length, area.value.length); });
}
/** Text that is cut after some lines until somebody wants all of it. */
function viewLong(key, text, letters = 280, lines = 6) {
  const isOpen = S.longTexts.has(key), isLong = text.length > letters || text.split("\n").length > lines;
  return [h("p", { key: "text", style: `--lines:${lines}`, class: `said${isLong && !isOpen ? " clamped" : ""}` }, text), isLong && h("button", { key: "more", class: "link more", "aria-expanded": String(isOpen), onclick: () => { isOpen ? S.longTexts.delete(key) : S.longTexts.add(key); render(); } }, isOpen ? "Show less" : "Show all")];
}
function viewNote(note, isInScript) {
  const where = whereWords(note, isInScript), field = S.noteField?.id === note.id ? S.noteField.kind : null, isRunning = S.agent?.run?.state === "running", hasPlace = where.name || where.time, canGo = !isGone(note), select = () => { S.note = note.id; markHeard([note]); render(); };
  const line = [viewWhere(where), where.time && h("span", { class: "soft num when-at" }, where.time)];
  return h("li", { key: note.id, class: "notecard", "data-note": note.id, "data-on": S.note === note.id, onclick: e => { if (e.target.closest("button, textarea, a") || String(getSelection())) return; isInScript || !canGo ? select() : openNote(note.id); } },
    viewPin(note),
    h("div", { class: "notebody" },
      hasPlace && (canGo ? h("button", { class: "goto", title: "Go there", "aria-label": `Go to note ${numberOf(note)}`, onclick: () => openNote(note.id) }, line) : h("p", { class: "goto" }, line)),
      field === "edit" ? noteField(note, "edit", { "aria-label": `Note ${numberOf(note)}` }) : viewLong(`note/${note.id}`, note.text),
      list(note.replies).length > 0 && h("ul", { class: "answers" }, note.replies.map((reply, i) => h("li", { key: i, "data-by": reply.by }, h("span", { class: "soft" }, `${reply.by === "agent" ? reply.name ?? "Agent" : "You"}, ${ago(reply.at)}`), viewLong(`reply/${note.id}/${i}`, reply.text)))),
      field === "reply" && noteField(note, "reply", { placeholder: note.state === "done" ? "What is still to do?" : "Your answer", "aria-label": `Answer to note ${numberOf(note)}` }),
      (note.state === "done" || hasQuestion(note)) && !field && h("button", { key: "reply", class: "link more", title: note.state === "done" ? "Your answer opens the note again" : "Then the note can be sent again", onclick: e => openField(note, "reply", e) }, "Reply")),
    !field && h("div", { class: "cardacts" }, note.state === "open" && note.by !== "agent" && !hasQuestion(note) && iconButton("pencil", `Change note ${numberOf(note)}`, { onclick: e => openField(note, "edit", e) }), !(note.state === "sent" && isRunning) && iconButton("bin", `Delete note ${numberOf(note)}`, { onclick: e => deleteNotes([note], e) })));
}

// ---------- The tab

function viewNotes() {
  if (S.notesFault) return h("div", { class: "none" }, h("p", { class: "fault" }, "The notes cannot be read. ", S.notesFault));
  if (!S.notes) return h("div", { class: "none" }, h("p", { class: "soft", role: "status" }, "Reading…"));
  const by = state => notes().filter(note => note.state === state), open = by("open").filter(note => !hasQuestion(note)), asks = by("open").filter(hasQuestion), sent = by("sent"), done = by("done").sort((a, b) => (lastWord(b)?.at ?? b.at) - (lastWord(a)?.at ?? a.at)), { run, letter } = S.agent ?? {}, isRunning = run?.state === "running";
  const least = Math.max(5, done.filter(isNews).length), shown = S.isAllAnswers ? done : done.filter((note, i) => i < least || note.id === S.note);
  const group = (key, title, all, more) => all.length > 0 && h("section", { key }, h("header", null, h("h3", null, title, h("span", { class: "num" }, ` ${key === "done" ? done.length : all.length}`)), more), h("ul", null, all.map(note => viewNote(note))));
  return [
    h("div", { key: "bar", class: "mediabar" }, h("button", { title: "Then click what it is about (C)", "aria-pressed": String(S.tool === "note"), onclick: startNote }, icon("plus"), "Note"), h("span", { class: "soft" }, "or press ", h("kbd", null, "C"))),
    h("div", { key: "list", class: "scroll notelist" }, viewOutcome(), !notes().length ? h("div", { class: "none" }, h("p", null, "Tell your agent what to change."), h("p", { class: "soft" }, "Click something on the picture, a layer or a scene, or drag over the timeline, and write what you want there. Your agent gets all your notes at once, with pictures of their moments, and answers here."))
      : [group("ask", "Needs your answer", asks), group("open", "Open", open), group("sent", isRunning ? `With ${run.name}` : letter ? `Waiting for ${letter.name}` : "With the agent", sent, !isRunning && !letter && h("button", { class: "link", title: "If the agent was closed before it answered", onclick: () => sendNotes(sent) }, "Send again")),
        group("done", "Answered", shown, done.length > 1 && h("button", { class: "link", onclick: e => deleteNotes(done, e) }, "Delete all")), done.length > least && h("button", { key: "all", class: "link more", onclick: () => { S.isAllAnswers = !S.isAllAnswers; render(); } }, S.isAllAnswers ? "Show fewer answers" : `Show ${done.length - shown.length} older`)]),
    viewSending("panel"),
  ];
}
/** What stands on the tab: that an agent works, how many answers are new, or how many notes are not sent. */
function viewNoteCount() {
  const isRunning = S.agent?.run?.state === "running", asks = notes().filter(hasQuestion).length, news = notes().filter(isNews).length, open = toSend().length;
  return [isRunning && h("i", { key: "works", class: "works", role: "img", "aria-label": `${S.agent.run.name} is working` }), asks + news + open > 0 && h("span", { key: "count", class: "count num", "data-kind": asks ? "warning" : news ? "ok" : null, title: asks ? `${plural(asks, "question")} for you` : news ? plural(news, "new answer") : `${plural(open, "note")} not sent` }, asks || news || open)];
}

// ---------- Sending, and what the agent does

const targetNow = () => { const all = list(S.agent?.targets); return all.find(({ id }) => id === S.sendTo) ?? all.find(({ id }) => id === S.agent.usual) ?? all[0]; };
/** Adds what stands in the fields of the script but was not added yet. */
async function addTyped(only) {
  for (const [scene, text] of typedNotes()) {
    if (only != null && scene !== only) continue;
    if (!await tellServer("/api/notes", { ...(scene && { scene }), text: text.trim() }, "The note was not added")) return false;
    if (S.noteTexts.get(scene) === text) S.noteTexts.delete(scene);
  }
  render();
  return true;
}
/** Hands all open notes to the chosen agent, with a message if there is one. `more` are notes that it should get again. */
async function sendNotes(more = []) {
  const target = targetNow();
  if (S.isSending || !target || S.agent.run?.state === "running") return;
  S.isSending = true;
  render();
  await flush();
  if (await addTyped()) {
    const text = S.sendText.trim(), all = [...toSend(), ...more];
    if ((all.length || text || S.agent.changes > 0) && await tellServer("/api/send", { to: target.id, notes: all.map(note => note.id), ...(text && { message: text }) }, "Not sent")) {
      if (S.sendText.trim() === text) S.sendText = "";
      markHeard(notes().filter(isNews));
    }
  }
  S.isSending = false;
  render();
}
const copyText = text => navigator.clipboard.writeText(text).then(() => toast("Copied", null, "info"), () => toast("The browser did not allow copying"));
const sinceText = at => { const s = Math.max(0, Math.round((Date.now() - at) / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
/** What the agent does now, or that it has not taken the notes yet. */
function viewRun() {
  const { run, letter } = S.agent;
  if (run?.state === "running") return h("div", { key: "run", class: "run" },
    h("header", null, h("i", { class: "works" }), h("b", { class: "grow", role: "status" }, `${run.name} is working`), h("span", { class: "soft num" }, sinceText(run.since)), h("button", { onclick: () => tellServer("/api/agent/stop", {}, "Not stopped") }, "Stop")),
    list(run.steps).length > 0 && h("ol", { class: "steps", "aria-label": "What it does" }, run.steps.map((step, i) => [step, i]).slice(-3).map(([step, i]) => h("li", { key: i, class: "cut", title: step }, step))),
    toSend().length > 0 && h("p", { class: "soft" }, `You can send ${toSend().length === 1 ? "the open note" : `the ${toSend().length} open notes`} when it is done.`));
  if (letter) return h("div", { key: "letter", class: "run" }, h("header", null, icon("watch"), h("b", { class: "grow", role: "status" }, `Waiting for ${letter.name}`), h("span", { class: "soft num" }, ago(letter.at))),
    h("p", { class: "soft" }, `It gets ${list(letter.notes).length ? plural(letter.notes.length, "note") : "your message"} when it next asks for notes. If it is idle, tell it: `, h("button", { class: "link", title: "Copy", onclick: () => copyText("Read my notes in AgentFrames and work on them.") }, "“Read my notes”")));
  return null;
}
/** How the last run ended. In the tab it stands above the answers, in the script above the form. */
function viewOutcome() {
  const run = S.agent?.run;
  if (!run || run.state === "running" || S.agent.letter || S.runSeen === run.since) return null;
  const did = S.changes.filter(change => change.author !== "editor" && change.at >= run.since && change.ops.length).length, sign = { done: ["ok", "ok", `${run.name} is done`], failed: ["error", "error", `${run.name} could not finish`], stopped: ["minus", null, `${run.name} was stopped`] }[run.state] ?? ["minus", null, run.name];
  return h("div", { key: "outcome", class: "run outcome" }, h("header", null, h("b", { class: "mark grow", "data-kind": sign[1], role: run.state === "failed" ? "alert" : "status" }, icon(sign[0]), sign[2]), iconButton("x", "Close", { onclick: () => { S.runSeen = run.since; markHeard([]); render(); } })),
    run.text && viewLong(`run/${run.since}`, run.text, 130, 3), run.state !== "done" && list(run.notes).some(id => toSend().includes(noteOf(id))) && h("p", { class: "soft" }, "The notes it did not answer are open again."),
    did > 0 && h("button", { class: "link more", onclick: () => { showNotes(); show("history"); } }, `See what it changed (${did})`));
}
function viewSending(place) {
  const { agent } = S;
  if (!agent) return null;
  const targets = list(agent.targets), to = targetNow(), news = [viewRun(), place === "script" && viewOutcome()], n = toSend().length + typedNotes().length, isRunning = agent.run?.state === "running", id = `send-${place}`, isReady = !S.isSending && (n > 0 || !!S.sendText.trim() || agent.changes > 0), dir = slashed(S.film.dir), command = `agentframes notes ${/^[\w./-]+$/.test(dir) ? dir : dir !== S.film.dir ? `"${dir}"` : `'${S.film.dir.replaceAll("'", "'\\''")}'`} --wait`;
  if (!targets.length) return h("section", { key: "sending", class: "sending", "aria-label": "Send to an agent" }, news, h("div", { class: "sendform" }, h("p", null, h("b", null, "There is no agent to send notes to.")), h("p", { class: "soft" }, "Install Claude Code, Codex or Antigravity. Or let the agent you work with run this, and it appears here:"), h("div", { class: "command" }, h("code", { class: "mono cut grow", title: command }, command), iconButton("copy", "Copy the command", { onclick: () => copyText(command) }))));
  const about = to.id !== "open" ? agent.run?.agent === to.id ? "" : "Works in the background and may run commands in the film's folder. " : to.listening ? "Is listening and starts at once. " : "Is not listening right now. It gets the notes when it next asks for them. ", told = agent.changes > 0 && `It is ${n || S.sendText.trim() ? "also " : ""}told ${agent.changes === 1 ? "the change" : `the ${agent.changes} changes`} you made by hand.`;
  return h("section", { key: "sending", class: "sending", "aria-label": "Send to the agent" }, news, !isRunning && !(agent.letter && !n && !S.sendText) && h("div", { key: "form", class: "sendform" },
    h("textarea", { id, class: "sendtext", rows: "1", value: S.sendText, placeholder: n ? "Add a message, if you like" : "Write a message to the agent", "aria-label": "Message to the agent", oninput: e => { S.sendText = e.target.value; render(); }, onkeydown: e => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); sendNotes(); } } }),
    h("div", { class: "sendrow" }, targets.length > 1 ? h("select", { "aria-label": "Which agent gets it", value: to.id, onchange: e => { S.sendTo = e.target.value; render(); } }, targets.map(({ id, name }) => h("option", { key: id, value: id }, id === "open" ? `${name} (open)` : name))) : h("span", { class: "grow cut" }, `To ${to.name}`),
      viewSkillsButton(), h("button", { class: "main", disabled: !isReady, title: isReady ? "Ctrl Enter in the message" : "Write a note or a message first", onclick: () => sendNotes() }, S.isSending ? "Sending…" : n ? `Send ${plural(n, "note")}` : agent.changes > 0 && !S.sendText.trim() ? `Send ${plural(agent.changes, "change")}` : "Send")),
    (about || told) && h("p", { key: "about", class: "soft about" }, about, told)));
}

// ---------- In the script

/** A field that is always there for the next note, for a scene or with `null` for the whole film. */
function viewNewNote(scene) {
  const key = scene ?? "", text = S.noteTexts.get(key) ?? "";
  return h("div", { key: "new", class: "newnote" }, icon("note"), h("textarea", { id: `new-${key}`, rows: "1", value: text, placeholder: scene ? "What to do or correct in this scene" : "What to do or correct in all of it", "aria-label": scene ? `Note to the agent about ${scene}` : "Note to the agent about the whole film",
    oninput: e => { S.noteTexts.set(key, e.target.value); render(); }, onkeydown: onEnter(() => text.trim() && addTyped(key)) }), text.trim() && h("button", { key: "add", title: "Enter; Shift Enter makes a new line", onclick: () => addTyped(key) }, "Add note"));
}
/** The notes of a scene, or with `null` those of the whole film and of scenes that are gone. */
function viewSceneNotes(scene) {
  const own = notes().filter(note => scene ? note.scene === scene : !note.scene || isGone(note)), old = own.filter(note => !isOnFilm(note)), key = scene ?? "", isAll = S.oldNotes.has(key);
  return [own.length > old.length || isAll && old.length ? h("ul", { key: "notes" }, own.filter(note => isAll || !old.includes(note)).map(note => viewNote(note, true))) : null,
    old.length > 0 && h("button", { key: "old", class: "link more", "aria-expanded": String(isAll), onclick: () => { isAll ? S.oldNotes.delete(key) : S.oldNotes.add(key); render(); } }, isAll ? "Hide answered notes" : `Show ${plural(old.length, "answered note")}`), viewNewNote(scene)];
}
function viewBrief() {
  const brief = plainField("script/brief", "brief", "Brief of the film", { rows: "2", placeholder: "What the film is for, who watches it, what has to be in it, and how it should feel" });
  return h("div", { key: "brief", class: "briefing" }, h("div", { class: "f" }, h("label", { for: "brief" }, "Brief"), h("textarea", brief.own), underField("script/brief", null, brief.draft, "brief")),
    h("div", { class: "f", role: "group", "aria-label": "Notes about the whole film" }, h("span", { class: "lab" }, "Notes about the whole film"), viewSuggestions(null), viewSceneNotes(null)));
}
