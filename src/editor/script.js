"use strict";

// ---------- The script: what happens, what is said and what stands on the screen, scene by scene, before anything is recorded

const wordsIn = text => String(text ?? "").trim().split(/\s+/).filter(Boolean).length;

/** Narration makes a voice, even without a sound. The scene keeps its length: how long the words take is shown beside them. */
function narrationField(scene, id, props = {}) {
  const path = `script/scenes/${scene.id}/voice/text`, spot = resolve(path), draft = S.drafts.get(spot.path), base = `script/scenes/${scene.id}`;
  const ops = value => {
    const now = pick(sceneOf(scene.id)?.voice), length = resolve(`${base}/length`);
    if (value === undefined) {
      if (now?.src) return [{ op: "remove", path: spot.path }];
      return [...(length.value === "voice" ? [{ op: "set", path: length.path, value: timesOf(scene.id)?.seconds ?? 3 }] : []), { op: "remove", path: `${base}/voice` }];
    }
    return [{ op: "set", path: spot.path, value }];
  };
  return { spot, draft, own: {
    id, value: String(draft ? draft.raw : spot.value ?? ""), lang: output()?.language, ...described(draft, id), ...props,
    oninput: e => type(spot.path, e.target.value, { label: "Narration", parse: raw => raw.trim() ? raw : undefined, delay: 700, ops, look: () => at(spot.path) }), onblur: () => S.drafts.has(spot.path) && save(spot.path),
  } };
}
function plainField(path, id, label, props = {}) {
  const spot = resolve(path), draft = S.drafts.get(spot.path);
  return { spot, draft, own: { id, "aria-label": label, value: String(draft ? draft.raw : spot.value ?? ""), lang: output()?.language, ...described(draft, id), ...props,
    oninput: e => type(spot.path, e.target.value, { label, parse: raw => raw.trim() ? raw : undefined }), onblur: () => S.drafts.has(spot.path) && save(spot.path) } };
}

const hasFinding = (scene, code) => S.findings.some(finding => finding.code === code && finding.scene === scene && (!finding.outputs.length || finding.outputs.includes(S.out)));
/** What is known about a voice, one thing per line: whether it is recorded, whether it says the text, and whether captions
 *  can follow it. Each as `{key, isGood, text, act}`. */
function voiceStates(scene) {
  const voice = pick(scene.voice), time = lineScene(scene.id)?.voice, seconds = time ? time.to - time.from : null, isTimed = !!voice?.timings || /\.json$/.test(voice?.src ?? "");
  if (!voice) return [];
  if (!voice.src) return [{ key: "sound", isGood: false, text: "To be recorded", seconds }];
  const said = pick(voice.text), fits = () => act(() => write(`script/scenes/${scene.id}/voice/made_from`, pick(pick(sceneOf(scene.id).voice).text)), "Confirm the recording");
  const matches = hasFinding(scene.id, "voice-outdated") || voice.made_from != null && said && pick(voice.made_from) !== said ? { key: "text", isGood: false, text: "The text changed after the recording", act: ["It still fits", fits] }
    : voice.made_from != null || isTimed ? { key: "text", isGood: true, text: "Says this text" }
      : said ? { key: "text", isGood: false, text: "Does it say this text?", act: ["Yes, it does", fits] } : { key: "text", isGood: false, text: "Write down what it says" };
  return [{ key: "sound", isGood: true, text: "Recorded", seconds }, matches, isTimed ? { key: "times", isGood: true, text: "Captions follow each word" } : { key: "times", isGood: false, text: "Captions only near their words", title: "The recording has no word times, so the captions are spread evenly over it. Your agent can add them as “timings”." }];
}
/** How long a scene would have to be for its voice. */
function voiceNeeds(scene) {
  const home = lineScene(scene.id), voice = pick(scene.voice), pads = S.film.script.voice || {};
  if (!home?.voice || !voice) return null;
  return home.voice.to - home.voice.from + (voice.lead ?? pads.lead ?? 0.5) + (voice.tail ?? pads.tail ?? 0.7);
}
const followVoice = id => act(() => { const { path } = resolve(`script/scenes/${id}/length`); return [{ op: "set", path, value: "voice" }]; }, "Follow the voice");
function viewVoiceStates(scene) {
  const states = voiceStates(scene), needs = voiceNeeds(scene), time = timesOf(scene.id), isFixed = resolve(`script/scenes/${scene.id}/length`).value !== "voice", isShort = isFixed && needs != null && time && needs > time.seconds + 0.02;
  return [states.map(({ key, isGood, text, seconds, act, title }) => h("p", { key, class: "mark", "data-kind": isGood ? "ok" : key === "times" ? "note" : "warning", title }, icon(isGood ? "ok" : key === "times" ? "caption" : "voice"), h("span", null, text), seconds != null && h("span", { class: "soft num" }, `${isGood ? "" : "about "}${seconds.toFixed(1)} s`), act && h("button", { class: "link", onclick: act[1] }, act[0]))),
    isShort && h("p", { key: "short", class: "mark", "data-kind": "warning" }, icon("warn"), h("span", null, `Needs ${needs.toFixed(1)} s, the scene has ${time.seconds.toFixed(1)} s`), h("button", { class: "link", onclick: () => followVoice(scene.id) }, "Follow the voice"))];
}
/** Voices that are not ready, counted for the script and the export. */
function voiceSums() {
  const all = scenes().filter(scene => pick(scene.voice) && timesOf(scene.id)).map(scene => voiceStates(scene)), count = (key, isGood) => all.filter(states => states.some(state => state.key === key && state.isGood === isGood)).length;
  return { all: all.length, recorded: count("sound", true), missing: count("sound", false), checked: count("text", true), unchecked: count("text", false), exact: count("times", true), near: count("times", false) };
}
const viewVoiceSums = () => {
  const n = voiceSums();
  return n.all > 0 && [["voice", n.missing, `${n.missing} of ${plural(n.all, "voice")} to record`, "All voices recorded"], n.recorded > 0 && ["ok", n.unchecked, `${plural(n.unchecked, "recording")} to check against the text`, "Recordings say the text"], n.recorded > 0 && ["caption", n.near, `${plural(n.near, "recording")} without word times`, "Captions follow each word"]]
    .filter(Boolean).map(([sign, open, bad, good]) => h("p", { key: sign, class: "mark", "data-kind": open ? sign === "caption" ? "note" : "warning" : "ok" }, icon(open ? sign === "ok" ? "warn" : sign : "ok"), open ? bad : good));
};

function splitNarration(id) {
  const area = $(`say-${id}`), text = area?.value ?? "", caret = area?.selectionStart ?? 0, isIn = caret > 0 && caret < text.length;
  const time = lineScene(id), voice = pick(sceneOf(id)?.voice);
  if (text && voice?.src) return toast(`The voice of ${id} is recorded, so its text cannot be divided. Split it in the montage, after the voice.`);
  let cut = isIn ? caret : null;
  if (text && cut == null) { const ends = [...text.matchAll(/[.!?…]\s+/g)].map(end => end.index + end[0].length); cut = ends.sort((a, b) => Math.abs(a - text.length / 2) - Math.abs(b - text.length / 2))[0]; }
  if (text && cut == null) return toast("Put the cursor into the narration, where the next scene begins, then split.");
  const texts = text ? [text.slice(0, cut).trim(), text.slice(cut).trim()] : null, share = text ? cut / text.length : 0.5;
  if (time) flush().then(() => splitScene(id, time.from + (time.to - time.from) * share, texts));
}

// ---------- New scenes: a recording, an empty one, or a layout of the template

const filled = make => boxFor((w, h) => make(w, h));
/** Layouts that a film may lack. They are added to the template when they are used for the first time. */
const READY = {
  recording: () => ({ formats: formats(), elements: [{ id: "background", kind: "rect", x: 0, y: 0, w: "fill", h: "fill", fill: oneOf(colorsOf().filter(name => name === "ink"), ["ink"], "#14182b") }, { id: "recording", kind: "clip", ...filled((w, h) => ({ x: 0, y: 0, w, h })) }] }),
  blank: () => ({ formats: formats(), elements: [{ id: "background", kind: "rect", x: 0, y: 0, w: "fill", h: "fill", fill: oneOf(colorsOf().filter(name => name === "paper"), ["paper"], "#ffffff") }] }),
};
const layoutsOf = () => S.film.template.layouts || {};
const isReadyLayout = name => formats().every(format => list(layoutsOf()[name]?.formats).includes(format));
/** The layout for a kind of scene, with the operations that add it if the film has none. */
function layoutFor(kind) {
  if (!READY[kind] || isReadyLayout(kind)) return { name: kind, ops: [] };
  const name = freeId(kind, new Set(Object.keys(layoutsOf())));
  return { name, ops: [{ op: "set", path: `template/layouts/${name}`, value: READY[kind]() }] };
}
const slotIn = layout => allElements(layoutsOf()[layout]?.elements ?? READY[layout]?.().elements).find(element => element.kind === "clip")?.id;
const SCENE_KINDS = () => [["recording", "Recording", "A video that fills the picture"], ["blank", "Blank", "An empty picture for your own texts and pictures"],
  ...Object.keys(layoutsOf()).filter(name => !READY[name]).map(name => [name, nameOf(name), isReadyLayout(name) || list(layoutsOf()[name].formats).includes(output()?.format) ? [...fieldsOf(name).keys()].map(nameOf).join(", ") || "No texts" : `Not arranged for ${output()?.format}`])];

/** A new scene after another one. Nothing else in the film changes, but the later scenes start later. */
function insertScene(after, kind = "blank") {
  const all = scenes(), i = all.findIndex(scene => scene.id === after), id = freeId(kind === "recording" ? "take" : kind === "blank" ? "scene" : kind), next = after ? all[i + 1]?.id : undefined;
  S.pop = null;
  S.adding = false;
  return act(() => { const { name, ops } = layoutFor(kind); return [...ops, { op: "insert", path: "script/scenes", value: { id, layout: name, length: 3, ...(READY[kind] ? {} : { fields: missingFields(name) }) }, ...(next && { before: next }) }]; }, "Add scene", () => { S.sel = id; S.pick = null; S.t = snap(S.t); })
    .then(seq => {
      if (!seq) return;
      if (middle(id) != null) seek(middle(id), true);
      if (kind === "recording" && S.mode === "montage") { S.side = "media"; render(); }
      setTimeout(() => { const row = document.querySelector(`[data-row="${CSS.escape(id)}"]`); row?.scrollIntoView({ block: "nearest" }); (S.mode === "script" ? $(`note-${id}`) : document.querySelector("#tab-body textarea"))?.focus(); });
      return id;
    });
}
const askScene = (e, after) => openPop({ kind: "scene", after }, e.currentTarget.getBoundingClientRect());
function viewSceneKinds(after) {
  return SCENE_KINDS().map(([kind, name, about]) => {
    const model = scenes().find(scene => pick(scene.layout) === kind && S.thumbs.get(`${S.out}/${scene.id}`)?.url), url = model && S.thumbs.get(`${S.out}/${model.id}`).url;
    return h("li", { key: kind }, h("button", { onclick: () => insertScene(after, kind) }, h("span", { class: "thumb", style: url ? `background-image:url(${url})` : null }, !url && icon(kind === "recording" ? "video" : kind === "blank" ? "rect" : "text")), h("span", { class: "grow" }, h("b", { translate: "no" }, name), h("br"), h("span", { class: "soft" }, about))));
  });
}

// ---------- What stands on the screen

/** Every text that the picture shows in a scene, with its time, whether it is hidden, and where it can be changed. */
function textsOn(id) {
  const home = lineScene(id), found = [];
  if (!home) return found;
  const own = [], walk = elements => { for (const extra of list(elements)) { const element = extra?.element ?? extra; own.push(element); walk(insides(element)); } };
  walk(layoutsOf()[pick(sceneOf(id).layout)]?.elements);
  walk(sceneOf(id).elements);
  const hidden = new Set(), hide = (elements, isIn) => { for (const extra of list(elements)) { const element = extra?.element ?? extra, isOff = isIn || read(ofScene(id, element.id, ownElement(id, element.id) ? "scene" : "layout"), "hidden") === true; if (isOff) hidden.add(element.id); hide(insides(element), isOff); } };
  hide(layoutsOf()[pick(sceneOf(id).layout)]?.elements, false);
  hide(sceneOf(id).elements, false);
  const shown = (bars, isFilm) => { for (const bar of list(bars)) { if (bar.kind === "captions") continue; if (bar.kind === "text" && bar.text && bar.to > home.from + 1e-3 && bar.from < home.to - 1e-3) found.push({ id: bar.id, text: bar.text, from: Math.max(bar.from, home.from), to: Math.min(bar.to, home.to), item: isFilm ? ofFilm(bar.id) : ofScene(id, bar.id, bar.source) }); shown(bar.inside, isFilm); } };
  shown(home.elements, false);
  shown(S.line.elements, true);
  for (const element of own) if (element.kind === "text" && hidden.has(element.id) && !found.some(one => one.id === element.id)) { const item = ofScene(id, element.id, ownElement(id, element.id) ? "scene" : "layout"), field = pick(element.field), words = field ? pick(sceneOf(id).fields?.[field]) : list(pick(element.content)).map(part => pick(part.text) ?? pick(sceneOf(id).fields?.[part.field]) ?? "").join(""); found.push({ id: element.id, text: plain(words), item, isHidden: true }); }
  return found;
}
/** Goes to the moment when a text shows, and selects it on the picture. */
function goToText({ item, from, to, isHidden }, scene) {
  S.mode = "montage";
  if (isHidden) seek(middle(scene), true); else seek((from + to) / 2, true);
  const around = barsTo(item).at(-2);
  S.inside = around?.id ?? null;
  choose(item, { isKept: true });
  S.sel = scene;
  remember();
  render();
  wantPicture();
}
/** The names of fields whose text can be seen. */
function visibleFields(id) {
  const hiddenIds = new Set(textsOn(id).filter(text => text.isHidden).map(text => text.id)), all = [];
  const walk = (elements, isIn) => { for (const extra of list(elements)) { const element = extra?.element ?? extra, isOff = isIn || hiddenIds.has(element.id) || read(ofScene(id, element.id, "layout"), "hidden") === true; if (!isOff) { all.push(pick(element.field), pick(element.items)?.field, ...list(pick(element.content)).map(part => part?.field)); } walk(insides(element), isOff); } };
  walk(layoutsOf()[pick(sceneOf(id).layout)]?.elements, false);
  walk(sceneOf(id).elements, false);
  return new Set(all.filter(Boolean));
}

function viewScript() {
  if (!S.film) return [];
  const all = scenes(), said = all.reduce((sum, scene) => sum + wordsIn(pick(pick(scene.voice)?.text)), 0);
  return [
    h("div", { key: "sum", class: "sum" },
      h("p", null, h("b", { class: "num big" }, clock(total())), " in ", plural(all.length, "scene")),
      h("p", { class: "soft num" }, `${plural(said, "word")} of narration`),
      viewVoiceSums(),
      h("span", { class: "grow" }), h("button", { onclick: e => askScene(e, all.at(-1)?.id) }, icon("plus"), "Add scene")),
    h("div", { key: "sheet", class: "scroll scriptsheet" },
      viewBrief(),
      h("div", { key: "head", class: "rowhead", "aria-hidden": "true" }, h("span", null, "Scene"), h("span", null, "What happens"), h("span", null, "Narration"), h("span", null, "On screen"), h("span", null, "Length")),
      h("ol", { key: "rows", class: "rows" }, all.map((scene, i) => viewRow(scene, i, all)),
        !all.length && h("li", { key: "none", class: "none" }, h("p", null, "Write the film before you make it."), h("p", { class: "soft" }, "Add a scene, say what happens in it and what is spoken."), h("div", null, h("button", { class: "main", onclick: e => askScene(e) }, "Add the first scene"))))),
    viewSending("script"),
  ];
}

function viewRow(scene, i, all) {
  const { id } = scene, isOn = id === S.sel, base = `script/scenes/${id}`, time = timesOf(id), url = S.thumbs.get(`${S.out}/${id}`)?.url, layout = pick(scene.layout), layouts = Object.keys(S.film.template.layouts || {});
  const note = plainField(`${base}/note`, `note-${id}`, `What happens in ${id}`, { rows: "2", placeholder: "What the viewer sees" }), say = narrationField(scene, `say-${id}`, { rows: "2", "aria-label": `Narration of ${id}`, placeholder: "What is said" });
  const texts = textsOn(id), seen = time ? visibleFields(id) : null, fields = [...fieldsOf(layout, scene)].filter(([name]) => !seen || seen.has(name)), extra = texts.filter(text => text.isHidden || !fields.some(([name]) => [pick(read(text.item, "field")), ...list(read(text.item, "content")).map(part => part?.field)].includes(name)) && !/\/\d+\//.test(text.id)), length = resolve(`${base}/length`), draft = S.drafts.get(length.path), isVoice = !draft && length.value === "voice";
  const isAfter = e => { const box = e.currentTarget.getBoundingClientRect(); return e.clientY > box.top + box.height / 2; };
  const open = () => { S.mode = "montage"; S.pick = null; S.side = "scenes"; select(id); remember(); };
  return h("li", {
    key: id, class: "row", "data-row": id, "data-on": isOn, "data-fresh": S.fresh.has(id), "data-out": !!time, "data-drop": S.drop?.id === id ? S.drop.side : null,
    onfocusin: () => { if (S.sel !== id) { S.sel = id; S.pick = null; if (middle(id) != null) S.t = middle(id); render(); } },
    ondragover: e => { if (!S.drag) return; e.preventDefault(); S.drop = { id, side: isAfter(e) ? "after" : "before" }; render(); },
    ondrop: e => { if (!S.drag) return; e.preventDefault(); const before = isAfter(e) ? all[i + 1]?.id : id; if (S.drag !== id && before !== S.drag) move(S.drag, before); S.drag = S.drop = null; render(); },
    onkeydown: e => { if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); e.stopPropagation(); step(id, e.key === "ArrowUp" ? -1 : 1); } },
  },
    h("div", { class: "who" },
      h("button", { class: "grip", draggable: "true", title: "Drag to reorder (Alt+↑ or Alt+↓)", "aria-label": `Move ${id}`, ondragstart: e => { S.drag = id; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", id); }, ondragend: () => { S.drag = S.drop = null; render(); } }, h("span", { class: "num" }, i + 1), icon("grip")),
      h("button", { class: "shot", title: "Open in the montage", onclick: open, style: url ? `background-image:url(${url})` : null }, !url && icon("image")),
      h("div", { class: "id" }, h("b", { class: "cut", title: id, translate: "no" }, id),
        h("select", { "aria-label": `Layout of ${id}`, value: layout, onchange: e => changeLayout(id, e.target.value) }, [...new Set([layout, ...layouts])].map(name => h("option", { key: name, value: name }, name))))),
    h("div", { class: "f" }, h("textarea", note.own), underField(`${base}/note`, null, note.draft, note.own.id)),
    h("div", { class: "f" }, h("textarea", say.own), underField(`${base}/voice/text`, null, say.draft, say.own.id),
      viewVoiceStates(scene)),
    h("div", { class: "f texts" }, fields.filter(([, field]) => field.kind !== "path").map(([name, field]) => {
      if (field.kind === "rows") return rowsField(`${base}/fields/${name}`, name, field);
      const own = plainField(`${base}/fields/${name}`, `on-${id}-${name}`, `${nameOf(name)} of ${id}`, { rows: "1", placeholder: nameOf(name), title: nameOf(name) });
      return h("div", { key: name, class: "f" }, h("textarea", own.own), underField(`${base}/fields/${name}`, null, own.draft, own.own.id));
    }), extra.length > 0 && h("ul", { key: "extra", class: "onscreen" }, extra.map(text => h("li", { key: `${text.id}${text.isHidden}` }, h("button", { "data-off": !!text.isHidden, title: text.isHidden ? `${text.id} is hidden in this scene. Click to go there.` : `${text.id}, ${short(text.from)} – ${short(text.to)}. Click to go there.`, onclick: () => goToText(text, id) },
      icon(text.isHidden ? "closed" : "text"), h("span", { class: "grow" }, text.text || text.id), h("span", { class: "soft num" }, text.isHidden ? "hidden" : `${(text.from - time.start).toFixed(1)}–${(text.to - time.start).toFixed(1)} s`))))),
      !extra.length && !fields.some(([, field]) => field.kind !== "path") && h("p", { class: "soft" }, "No text on the screen.")),
    h("div", { class: "f long" }, isVoice ? h("p", { class: "num" }, h("b", null, time ? `${time.seconds.toFixed(1)} s` : "–"), h("span", { class: "soft" }, " by voice"))
      : h("label", { class: "unit" }, h("input", { class: "num", inputmode: "decimal", "aria-label": `Length of ${id} in seconds`, value: String(draft ? draft.raw : length.value ?? ""), ...described(draft, `len-${id}`), oninput: e => type(length.path, e.target.value, { label: "Length", parse: number({ above: 0, what: "Write seconds above 0." }) }), onblur: () => S.drafts.has(length.path) && save(length.path) }), "s"),
      underField(`${base}/length`, null, draft, `len-${id}`),
      scene.voice && h("button", { class: "link", onclick: () => act(() => [{ op: "set", path: length.path, value: isVoice ? time?.seconds ?? 3 : "voice" }], "Change length") }, isVoice ? "Set seconds" : "Follow the voice")),
    h("div", { class: "do" }, iconButton("split", "Split at the cursor in the narration", { onpointerdown: e => e.preventDefault(), onclick: () => splitNarration(id) }), iconButton("copy", "Duplicate", { onclick: () => duplicate(id) }), iconButton("bin", "Delete scene", { onclick: () => remove(id) })),
    h("div", { class: "rownotes" }, viewSuggestions(id), viewSceneNotes(id)),
    h("button", { class: "between", title: "Add a scene here", "aria-label": `Add a scene after ${id}`, onclick: e => askScene(e, id) }, icon("plus")));
}

/** What a video becomes that was dropped on a scene. */
function viewDropPop() {
  const { asset, where } = S.pop, id = where.scene, home = lineScene(id);
  if (!home) return null;
  const has = home.to - home.from, long = asset.seconds ?? has, isLonger = long > has + 0.02, isShorter = long < has - 0.02, isBehind = freeSlot(id) == null && !isBare(id), isVoiced = home.by_voice;
  const pick = (key, name, about, work) => h("button", { key, class: "option", onclick: work }, h("b", null, name), h("span", { class: "soft" }, about)), fills = isBehind ? "Fills the picture, behind the texts" : "Fills the picture";
  return [h("header", { key: "head", class: "pophead" }, h("b", null, `${fileName(asset.src)} in ${id}`), iconButton("x", "Close", { onclick: closePop })),
    h("p", { key: "about", class: "soft" }, `The file has ${lasting(long)}, the scene ${has.toFixed(1)} s${isVoiced ? ", as long as its voice" : ""}.`),
    h("div", { key: "options", class: "options" }, !isShorter && pick("trim", isLonger ? `Recording, scene stays ${has.toFixed(1)} s` : "Recording", `${fills}${isLonger ? "; the rest is cut off" : ""}`, () => makeRecording(id, asset, false)),
      (isLonger || isShorter) && pick("fit", `Recording, scene becomes ${long.toFixed(1)} s`, `${fills}; later scenes start ${isLonger ? "later" : "earlier"}`, () => makeRecording(id, asset, true)),
      pick("layer", "A layer on top", "Smaller, to move and resize as you like", () => { S.pop = null; addAsset(asset, { ...where, section: "scene", above: undefined }); }))];
}
