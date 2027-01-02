"use strict";

// ---------- Parts of the properties: compact sections, values of several things, colours, sound, looks, speech

/** A section that can be closed. What is closed stays closed for everything that has it. */
function part(key, title, kids, more) {
  const isShut = S.shut.has(key);
  return h("section", { key, class: "part", "data-shut": isShut }, h("header", null, h("button", { class: "parthead", "aria-expanded": String(!isShut), onclick: () => { isShut ? S.shut.delete(key) : S.shut.add(key); remember(); render(); } }, icon("next"), title), more), !isShut && kids);
}
/** Buttons with pictures instead of a list, for a few choices. */
const iconChoice = (label, value, options, set) => h("div", { class: "iconchoice", role: "group", "aria-label": label }, options.map(([name, title, d]) => h("button", { key: name, class: "icon", "aria-pressed": String(value === name), "aria-label": title, title, onclick: () => set(name) }, h("svg", { class: "i", viewBox: "0 0 16 16", "aria-hidden": "true" }, h("path", { d })))));
const SIDEWAYS = [["left", "Left", "M2.500 3.500h11M2.500 6.500h7M2.500 9.500h11M2.500 12.500h7"], ["center", "Centre", "M2.500 3.500h11M4.500 6.500h7M2.500 9.500h11M4.500 12.500h7"], ["right", "Right", "M2.500 3.500h11M6.500 6.500h7M2.500 9.500h11M6.500 12.500h7"]];
const UPWARDS = [["top", "Top of its box", "M2.500 2.500h11M5 5.500h6M5 8.500h6"], ["middle", "Middle of its box", "M2.500 2.500h11M2.500 13.500h11M5 6.500h6M5 9.500h6"], ["bottom", "Bottom of its box", "M2.500 13.500h11M5 7.500h6M5 10.500h6"]];

// ---------- Several things at once

/** What several elements have in common, or `undefined`. */
const shared = (items, prop, usual) => { const all = items.map(item => read(item, prop) ?? usual); return all.every(value => same(value, all[0])) ? all[0] : undefined; };
function manyNumber(items, prop, label, { usual, ...rest } = {}) {
  const value = shared(items, prop, usual), isMixed = value === undefined && items.some(item => read(item, prop) !== undefined);
  return numberField(label, { path: `many/${prop}/${items.map(barKey).join("+")}`, value, look: () => shared(items, prop, usual), ops: value => items.flatMap(item => writes(item, { [prop]: value })), hint: isMixed ? "Mixed" : usual != null ? String(usual * (rest.factor ?? 1)) : "Mixed", isOptional: true, ...rest });
}
function viewManyFields() {
  const items = allPicked(), kinds = new Set(items.map(item => read(item, "kind"))), free = pickedBoxes().every(box => box.free), set = (values, label) => act(() => items.flatMap(item => writes(item, values)), label), isAll = (...names) => [...kinds].every(kind => names.includes(kind));
  return [part("place", "Place and size", h("div", { class: "pair" }, free && manyNumber(items, "x", "X", { usual: 0 }), free && manyNumber(items, "y", "Y", { usual: 0 }), manyNumber(items, "w", "Width", { words: ["fill", "hug"] }), manyNumber(items, "h", "Height", { words: ["fill", "hug"] }), manyNumber(items, "rotation", "Rotation", { unit: "°", usual: 0 }), isAll("rect", "video", "clip") && manyNumber(items, "radius", "Corner radius", { usual: 0, least: 0 }))),
    part("look", "Look", h("div", { class: "pair" }, manyNumber(items, "opacity", "Opacity", { unit: "%", factor: 100, usual: 1, least: 0, most: 100, step: 5 }),
      isAll("text", "captions") && choiceField("Text style", shared(items, "style"), [...(shared(items, "style") === undefined ? [["", "Mixed"]] : []), ...stylesOf().map(name => [name, name])], value => value && set({ style: value }, "Change the style")),
      isAll("text", "captions") && colorButton("Colour", { get: () => shared(items, "color"), make: value => items.flatMap(item => writes(item, { color: value })), usual: "As the style" }), isAll("rect") && colorButton("Fill", { get: () => shared(items, "fill"), make: value => items.flatMap(item => writes(item, { fill: value })) }))),
    part("time", "Time", h("div", { class: "pair" }, manyNumber(items, "from", "Starts at", { unit: "s", usual: 0, least: 0, step: 0.1 }), manyNumber(items, "to", "Ends at", { unit: "s", least: 0, step: 0.1 })))];
}

// ---------- Colours

const paintOf = value => typeof value !== "string" ? null : HEX.test(value) ? value : pick(S.film.template.tokens?.colors?.[value]) ?? null;
/** A field with a colour; a click opens the colours of the film, a picker and an eyedropper. */
function colorButton(label, how) {
  const value = how.get(), paint = paintOf(value) ?? paintOf(how.style), name = value == null ? how.usual ?? "Mixed" : isObject(value) ? "Gradient" : value;
  return h("div", { key: label, class: "f inline" }, h("span", { class: "lab" }, how.short ?? label), h("button", { class: "colorfield", "aria-label": `${label}: ${name}`, onclick: e => openPop({ kind: "color", label, how }, e.currentTarget.getBoundingClientRect()) }, h("i", { class: "chip", style: isObject(value) ? "background:linear-gradient(90deg,#888,#eee)" : paint ? `background:${paint}` : null }), h("span", { class: "cut", translate: "no" }, name)));
}
function viewColorPop() {
  const { label, how } = S.pop, value = how.get(), colors = Object.entries(S.film.template.tokens?.colors ?? {}).map(([name, own]) => [name, pick(own)]), isHex = typeof value === "string" && HEX.test(value), now = paintOf(value) ?? paintOf(how.style) ?? "#000000", alpha = /^#[0-9a-f]{8}$/i.test(now) ? now.slice(7) : "";
  const set = value => act(() => how.make(value), `Change ${label.toLowerCase()}`), live = value => tryLive(() => how.make(value));
  return [h("header", { key: "head", class: "pophead" }, h("b", null, label), iconButton("x", "Close", { onclick: closePop })),
    h("div", { key: "own", class: "swatches", role: "group", "aria-label": "Colours of the film" }, colors.map(([name, paint]) => h("button", { key: name, "aria-pressed": String(value === name), title: `${name}, ${paint}`, onclick: () => set(name), onpointerenter: () => S.busy || live(name), onpointerleave: () => S.busy || endLive(false) }, h("i", { class: "chip", style: `background:${paint}` }), h("span", { class: "cut", translate: "no" }, name)))),
    h("div", { key: "free", class: "freecolor" }, h("input", { type: "color", value: solid(now), "aria-label": "Any colour", oninput: e => live(e.target.value + alpha), onchange: e => set(e.target.value + alpha) }),
      h("input", { value: isHex ? value : "", placeholder: now, spellcheck: "false", "aria-label": "Colour as a number, such as #1d4ed8", class: "mono", onchange: e => { try { set(color(e.target.value)); } catch (error) { toast(error.message); e.target.value = isHex ? value : ""; } }, onkeydown: e => { if (e.key === "Enter") e.target.blur(); } }),
      "EyeDropper" in window && h("button", { title: "Take a colour from anywhere on the screen", onclick: () => new EyeDropper().open().then(told => set(color(told.sRGBHex)), () => {}) }, icon("dropper"), "Pick")),
    how.usual && value != null && h("button", { key: "usual", onclick: () => set(undefined) }, how.usual)];
}

// ---------- Copying how something looks

const LOOKING = ["style", "color", "align", "valign", "fill", "radius", "clip", "opacity", "stroke", "shadow", "outline", "look", "effects", "blend", "motion_blur", "w", "h"];
const CAN_HAVE = { style: ["text", "captions"], color: ["text", "captions"], align: ["text", "captions"], valign: ["text", "captions"], fill: ["rect", "path"], radius: ["rect", "video", "clip"], clip: ["image", "svg", "group"], stroke: ["rect"], outline: ["image"], look: ["video"], effects: Object.keys(KIND_ICON).filter(kind => kind !== "cover"), blend: Object.keys(KIND_ICON).filter(kind => kind !== "cover") };
function copyLook(isMove) {
  const item = S.pick;
  if (item?.kind !== "element") return toast("Select the layer whose look you want to copy first.");
  if (isMove) { const motion = list(read(item, "motion")); if (!motion.length) return toast(`${item.id} does not move.`); S.copiedMove = structuredClone(motion); return toast(`Copied the moves of ${item.id}.`, null, "info"); }
  const values = Object.fromEntries(LOOKING.filter(prop => !["w", "h"].includes(prop)).map(prop => [prop, read(item, prop)]).filter(([, value]) => value !== undefined));
  S.copiedLook = { kind: read(item, "kind"), values };
  toast(`Copied how ${item.id} looks. Ctrl Alt V gives it to others.`, null, "info");
}
function pasteLook(isMove) {
  const items = allPicked();
  if (!items.length || !(isMove ? S.copiedMove : S.copiedLook)) return toast(isMove ? "Copy the moves of a layer first." : "Copy the look of a layer first (Ctrl Alt C).");
  if (isMove) return act(() => items.flatMap(item => motionWrites(item, structuredClone(S.copiedMove), S.copiedMove.some(entry => entry.tracks?.x || entry.tracks?.y))), "Paste the moves");
  const { values } = S.copiedLook, corner = values.radius ?? values.clip;
  act(() => items.flatMap(item => { const kind = read(item, "kind"), own = Object.fromEntries(Object.entries(values).filter(([prop]) => !CAN_HAVE[prop] || CAN_HAVE[prop].includes(kind))); if (corner != null) for (const prop of ["radius", "clip"]) if (CAN_HAVE[prop].includes(kind)) own[prop] = corner; return Object.keys(own).length ? writes(item, own) : []; }), "Paste the look");
}

// ---------- What a sound is to the film

const HEARD = [["", "Off"], ["plain", "As recorded"], ["speech", "Speech"], ["ambience", "Ambience"], ["background", "Background"]];
const HEARD_ABOUT = { speech: "As loud as a voice; music goes down under it.", ambience: "Water, a market: heard, but below speech.", background: "Barely there." };
const soundOf = value => value == null ? { role: "", volume: 0 } : typeof value === "number" ? { role: "plain", volume: value } : typeof value === "string" ? { role: value, volume: 0 } : { role: value.role ?? "plain", volume: value.volume ?? 0, treat: value.treat };
const soundFrom = (role, volume, treat) => !role ? undefined : treat ? { ...(role !== "plain" && { role }), volume, treat } : role === "plain" ? volume : volume ? { role, volume } : role;
/** For drawing the wave: how loud it is about. */
const loudness = value => { const { role, volume } = soundOf(value); return volume + ({ ambience: -9, background: -18 }[role] ?? 0); };
function viewSound(key, get, make, src) {
  const asset = assetOf(src), { role, volume, treat } = soundOf(get()), set = value => act(() => make(value), "Change the sound");
  if (asset && !asset.has_sound) return h("p", { key: "mute", class: "soft" }, "This file has no sound.");
  return h("div", { key: "sound", class: "pair" }, choiceField("Sound", role, HEARD, value => set(soundFrom(value, volume, treat))),
    role && numberField("Volume", { path: `${key}#volume`, value: volume, look: () => soundOf(get()).volume, ops: value => make(soundFrom(soundOf(get()).role, value ?? 0, soundOf(get()).treat)), unit: "dB", hint: "0", isOptional: true }), HEARD_ABOUT[role] && h("p", { class: "soft wide" }, HEARD_ABOUT[role]));
}

// ---------- Colours of videos

const LOOKS = { none: [0, 1, 0, 0], subtle: [0.12, 1.07, 0, 0.06], vivid: [0.28, 1.2, 0, 0.08], warm: [0.08, 1.05, 0.02, 0.35], cool: [0.08, 1, 0, -0.3], mono: [0.18, 0, 0, 0] };
const LOOK_PARTS = [["contrast", "Contrast", -1, 1, 0], ["saturation", "Colour", 0, 2, 1], ["brightness", "Brightness", -1, 1, 0], ["warmth", "Warmth", -1, 1, 0]];
const lookName = value => value == null ? null : isObject(value) ? "own" : value;
function viewLook(get, make, isFilm) {
  const value = get(), name = lookName(value) ?? "", film = lookName(pick(S.film.script.look)), set = value => act(() => make(value), "Change the look"), numbers = value => isObject(value) ? value : Object.fromEntries(LOOK_PARTS.map(([key], i) => [key, (LOOKS[value] ?? LOOKS.none)[i]]));
  const start = () => numbers(value ?? (isFilm ? "none" : pick(S.film.script.look)) ?? "none");
  return h("div", { key: "look", class: "f looks" }, h("div", { class: "lookrow", role: "group", "aria-label": isFilm ? "Look of all videos" : "Look" }, [isFilm ? null : ["", `As the film${film ? ` (${film === "own" ? "own" : film})` : ""}`], ...Object.keys(LOOKS).filter(key => !(isFilm && key === "none")).map(key => [key, nameOf(key)]), ["own", "Own"]].concat(isFilm ? [["", "None"]] : []).filter(Boolean).map(([key, label]) =>
    h("button", { key: key || "film", "aria-pressed": String(name === key), onclick: () => set(key === "own" ? start() : key || undefined), onpointerenter: () => S.busy || key === "own" || tryLive(() => make(key || undefined)), onpointerleave: () => S.busy || endLive(false) }, label))),
    name === "own" && LOOK_PARTS.map(([key, label, least, most, usual]) => { const now = S.scrub?.key === `look/${key}` ? S.scrub.value : value[key] ?? usual, make_ = n => () => make({ ...numbers(value), [key]: n });
      return h("label", { key, class: "slide" }, h("span", null, label), h("input", { type: "range", min: String(least), max: String(most), step: "0.01", value: String(now), oninput: e => { const n = Number(e.target.value); S.scrub = { key: `look/${key}`, value: n }; tryLive(make_(n)); render(); }, onchange: e => { const n = Number(e.target.value); Promise.resolve(act(make_(n), "Change the look")).then(() => { S.scrub = null; render(); }); }, ondblclick: () => act(make_(usual), "Change the look") }), h("b", { class: "num" }, now.toFixed(2))); }));
}

/** A line around letters or around what is cut out. */
function viewOutline(key, get, make) {
  const value = get();
  return h("div", { key: "outline", class: "pair" }, numberField("Outline", { path: `${key}#width`, value: value?.width, look: () => get()?.width, ops: width => make(width ? { width, color: get()?.color ?? oneOf(colorsOf().filter(name => name === "ink"), ["ink"], "#000000") } : undefined), hint: "0", least: 0, isOptional: true }), value && colorButton("Outline colour", { short: "Colour", get: () => get()?.color, make: color => make({ ...get(), color }) }));
}

/** The line of a shape: its width, colour, dashes and tips. */
const TIPS = [["none", "None"], ["arrow", "Arrow"], ["dot", "Dot"], ["bar", "Bar"]];
function viewStroke(item, base, kind) {
  const get = () => read(item, "stroke"), value = get(), line = read(item, "line") ?? {}, setLine = (change, label) => act(() => { const next = Object.fromEntries(Object.entries({ ...read(item, "line"), ...change }).filter(([, one]) => one != null && one !== "none")); return writes(item, { line: Object.keys(next).length ? next : undefined }); }, label), width = value?.width ?? 4;
  return h("div", { key: "stroke", class: "pair" }, numberField("Line", { path: `${base}/stroke#width`, value: value?.width, look: () => get()?.width, ops: n => writes(item, { stroke: n ? { color: accent(), ...get(), width: n } : undefined }), hint: "0", least: 0, isOptional: true }), value && colorButton("Line colour", { short: "Colour", ...colorHow(item, "stroke", { get: () => get()?.color, make: color => writes(item, { stroke: { ...get(), color } }) }) }),
    kind === "path" && value && [choiceField("Start", line.start ?? "none", TIPS, tip => setLine({ start: tip }, "Change the tip")), choiceField("End", line.end ?? "none", TIPS, tip => setLine({ end: tip }, "Change the tip"))],
    kind === "path" && value && choiceField("Dashes", line.dash ? "yes" : "no", [["no", "None"], ["yes", "Dashed"]], kind => setLine({ dash: kind === "yes" ? [width * 2.5, width * 2] : null }, "Change the dashes")));
}
/** A number that runs. */
function viewCount(item, base) {
  const get = () => read(item, "count") ?? {}, put = (key, label, rest = {}) => numberField(label, { path: `${base}/count#${key}`, value: get()[key], look: () => get()[key], ops: value => { const next = { ...get(), [key]: value }; if (value === undefined) delete next[key]; return writes(item, { count: next }); }, isOptional: key !== "to", ...rest }), say = (key, label, hint) => h("div", { key, class: "f inline" }, h("label", { for: `count-${key}` }, label), h("input", { id: `count-${key}`, "aria-label": label, value: get()[key] ?? "", placeholder: hint, onchange: e => { const value = e.target.value; act(() => { const next = { ...get(), [key]: value }; if (!value) delete next[key]; return writes(item, { count: next }); }, "Change the counter"); }, onkeydown: e => { if (e.key === "Enter") e.target.blur(); } }));
  return h("div", { key: "count", class: "pair" }, put("from", "From", { hint: "0" }), put("to", "To"), put("at", "Begins at", { hint: "0", unit: "s", least: 0, step: 0.1 }), put("time", "Takes", { hint: "1.5", unit: "s", least: 0.1, step: 0.1 }), put("decimals", "Decimals", { hint: "0", least: 0, most: 6 }), say("separator", "Thousands", "none"), say("prefix", "Before", "$"), say("suffix", "After", " km"));
}

// ---------- Pauses, beats, chapters

function askPauses(item, rect) { openPop({ kind: "pauses", clip: item, pause: 0.5 }, rect); }
function viewPausePop() {
  const { clip, pause } = S.pop;
  return [h("header", { key: "head", class: "pophead" }, h("b", null, `Cut pauses out of ${clip.id}`), iconButton("x", "Close", { onclick: closePop })),
    h("p", { key: "about", class: "soft" }, `Where nobody speaks for longer than this, the clip is cut, and ${clip.scene} gets shorter by as much.`),
    h("label", { key: "slide", class: "slide" }, h("span", null, "Longer than"), h("input", { type: "range", min: "0.2", max: "2", step: "0.1", value: String(pause), oninput: e => { S.pop.pause = Number(e.target.value); render(); } }), h("b", { class: "num" }, `${pause.toFixed(1)} s`)),
    h("button", { key: "do", class: "main", disabled: !!S.busy, onclick: () => { S.pop = null; postChange("/api/tighten", { scene: clip.scene, clip: clip.id, pause }, "Cut the pauses").then(told => told && toast(told.removed ? `${told.removed.toFixed(2)} s of pauses are gone. ${told.notice[0].toUpperCase()}${told.notice.slice(1)}.` : "There is no pause that long.", told.seq != null ? undoStep(told.seq) : null)); } }, icon("split"), "Cut the pauses")];
}
/** Tempo and beats of a sound, once the server has listened to it. */
const heardIn = src => { const asset = assetOf(src); return asset?.kind === "sound" ? wish(`listen|${src}|${asset.bytes}`, () => api(`/api/listen?src=${encodeURIComponent(src)}`)) : null; };
/** The beats of a music track in seconds of the film. */
function beatsOf(bar) {
  const heard = bar.role === "music" && bar.from != null && heardIn(bar.src), long = heard?.seconds;
  if (!heard?.beats?.length) return [];
  const all = [], end = bar.out ?? long, speed = speedAt({ kind: "audio", id: bar.id });
  for (let start = bar.from; start < bar.to; start += Math.max(0.1, bar.loop ? lastsFor(speed, bar.in, end) : Infinity)) {
    for (const beat of heard.beats) { const at = start + lastsFor(speed, bar.in, beat); if (beat >= bar.in && beat <= end && at <= bar.to) all.push(at); }
    if (!bar.loop) break;
  }
  return all;
}
const canSeeBeats = bar => { const tempo = heardIn(bar.src)?.tempo; return tempo && 60 / tempo * zoom() >= 5; };
function viewBeats(bar) {
  if (!canSeeBeats(bar)) return null;
  const pps = zoom(), left = S.view.x / pps - 1, right = (S.view.x + room()) / pps + 1;
  return h("svg", { key: "beats", class: "beats", "aria-hidden": "true" }, h("path", { d: beatsOf(bar).filter(t => t > left && t < right).map(t => `M${((t - bar.from) * pps).toFixed(1)} 0v7`).join("") }));
}
/** Beats are close together: they hold a drag only when there is room between them. */
const beatEdges = () => list(S.line?.audio).filter(bar => { const tempo = bar.role === "music" && heardIn(bar.src)?.tempo; return tempo && 60 / tempo * zoom() > 28; }).flatMap(beatsOf);
function viewBeatPart(item, track, bar) {
  const heard = heardIn(track.src), start = track.in ?? 0;
  if (!heard) return h("p", { class: "soft" }, "Listening…");
  if (!heard.tempo) return h("p", { class: "soft" }, "No clear beat was heard.");
  return h("div", { class: "f" }, h("p", null, h("b", { class: "num" }, `${Math.round(heard.tempo)} beats per minute`), h("span", { class: "soft" }, " Bars stick to them when the timeline is zoomed in.")),
    h("div", { class: "acts" }, h("span", { class: "soft" }, "Markers on every"), [[1, "beat"], [2, "2nd"], [4, "4th"], [8, "8th"]].map(([every, name]) => h("button", { key: every, onclick: () => postChange("/api/beats", { track: item.id, every, output: S.out }, "Markers on the beat").then(told => told && toast(`${plural(list(S.film.script.markers).length, "marker")} on the beat now`, undoStep(told.seq), "info")) }, name))),
    heard.main - start > 0.3 && h("button", { onclick: () => setAt(`script/audio/${item.id}/in`, ms(heard.main), "Start at the main part") }, `Start at the main part, ${heard.main.toFixed(1)} s`));
}

// ---------- Writing down what is said

async function readSpeech() { try { S.speech = await api("/api/speech"); } catch (e) { S.speech = { error: reason(e), programs: [] }; } render(); }
function viewSpeech(item) {
  const voice = pick(sceneOf(item.scene).voice), isTimed = !!voice.timings || /\.json$/.test(voice.src ?? "");
  if (!voice.src) return h("p", { class: "soft" }, "Word times come from a recording. This voice is only planned.");
  if (!S.speech) { if (S.speech === undefined) { S.speech = null; readSpeech(); } return h("p", { class: "soft" }, "Looking for programs…"); }
  const chosen = S.speech.programs.find(own => own.id === (pick(S.film.script.speech) ?? S.speech.usual)) ?? S.speech.programs[0];
  if (!chosen) return h("p", { class: "fault" }, S.speech.error ?? "No program is known.");
  return h("div", { class: "f" }, isTimed ? h("p", { class: "mark", "data-kind": "ok" }, icon("ok"), "Each word has its time") : h("p", { class: "soft" }, "With the time of each word, captions and spoken cues are exact."),
    choiceField("Program", chosen.id, S.speech.programs.map(own => [own.id, `${own.name}${own.installed ? "" : ", not installed"}`]), value => act(() => [{ op: "set", path: "script/speech", value }], "Choose the program")),
    chosen.installed ? h("button", { disabled: !!S.busy, onclick: () => { toast("Listening to the recording…", null, "speech"); postChange("/api/transcribe", { scene: item.scene, language: output()?.language }, "Write down the words").then(told => told && toast(told.notice ?? "Each word has its time now.", told.seq != null ? undoStep(told.seq) : null, "speech")); } }, icon("caption"), isTimed ? "Listen again" : "Find the word times")
      : h("div", { class: "note f" }, h("p", null, h("b", null, `${chosen.name} is not installed. `), "AgentFrames downloads nothing. To use it, put these on this computer yourself:"),
        h("ul", { class: "needs" }, h("li", null, "The program ", h("code", { class: "mono" }, chosen.program), " into the folder below, or where the system finds programs"), h("li", null, `${chosen.needs.replace(/,$/, "")} into`)), h("p", { class: "path mono" }, chosen.folder),
        h("p", { class: "soft" }, `It comes from ${chosen.source.replace(/^https?:\/\//, "")}, ${chosen.download}, licence ${chosen.license}.${chosen.word_times ? "" : " It tells no word times, so captions stay near the words."}`),
        h("div", { class: "acts" }, h("button", { onclick: () => navigator.clipboard.writeText(chosen.folder).then(() => toast("Copied the folder", null, "info"), () => toast("The browser did not allow copying")) }, icon("copy"), "Copy the folder"), h("button", { onclick: () => { S.speech = null; render(); readSpeech(); } }, "Look again"))));
}
/** What the page itself can do about a scene that is longer than its clips or shorter than its voice. */
function viewFit({ code, scene, outputs }) {
  if (!lineScene(scene) || outputs.length && !outputs.includes(S.out)) return null;
  const button = (name, work) => h("div", { class: "acts" }, h("button", { disabled: !!S.busy, onclick: work }, name));
  if (code === "length-below-voice") return button("Make it as long as its voice", () => followVoice(scene));
  const fit = code === "clip-too-short" ? fitNow(scene) : null;
  return fit && fit.ops.length > 0 && button(`Shorten ${scene} to ${fit.seconds.toFixed(2)} s`, () => shorten(scene));
}
/** For a finding that something should be decided: the buttons that decide it. */
function viewDecision(finding) {
  if (finding.code !== "sound-over-cut") return viewLostEffect(finding);
  const id = list(S.film.script.audio).map(idOf).find(id => finding.message.includes(`"${id}"`) || finding.message.includes(id));
  return id && h("div", { class: "acts" }, h("button", { onclick: () => setAt(`script/audio/${id}/carry`, true, "Let the effect go on") }, "Let it go on"), h("button", { onclick: () => setAt(`script/audio/${id}/carry`, false, "End the effect with the scene") }, "End it with the scene"));
}
