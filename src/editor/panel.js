// ---------- Properties

"use strict";

const TABS = [["props", "Properties"], ["styles", "Styles"], ["problems", "Problems"], ["history", "History"], ["notes", "Notes"]];
function viewPanel() {
  const mark = markOf(S.findings);
  const turn = e => {
    const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (!by) return;
    e.preventDefault(); e.stopPropagation();
    S.tab = TABS[(TABS.findIndex(([id]) => id === S.tab) + by + TABS.length) % TABS.length][0];
    render();
    setTimeout(() => $(`tab-${S.tab}`).focus());
  };
  const views = { props: viewProperties, styles: viewStyles, problems: viewProblems, history: viewHistory, notes: viewNotes };
  return [
    h("div", { key: "tabs", class: "tabs", role: "tablist", onkeydown: turn }, TABS.map(([id, name]) => h("button", { key: id, id: `tab-${id}`, role: "tab", "aria-selected": String(S.tab === id), "aria-controls": "tab-body", tabindex: S.tab === id ? "0" : "-1", onclick: () => show(id) },
      name, id === "problems" && S.findings.length > 0 && h("span", { class: "count num", "data-kind": mark.kind }, S.findings.length), id === "notes" && viewNoteCount()))),
    h("div", { key: `body-${S.tab}`, id: "tab-body", class: S.tab === "notes" ? "notetab" : "scroll", role: "tabpanel", "aria-labelledby": `tab-${S.tab}` }, S.film && views[S.tab]()),
  ];
}

function viewProperties() {
  const item = S.pick && isThere(S.pick) ? S.pick : null;
  if (item?.kind === "element" && allPicked().length > 1) return viewMany();
  if (item?.kind === "marker") return viewMarker(item);
  if (item?.kind === "element") return viewElement(item);
  if (item?.kind === "cut") return viewCut(item);
  if (item?.kind === "view") return viewCameraMove(item);
  if (item?.kind === "clip") return viewClip(item);
  if (item?.kind === "audio") return viewTrack(item);
  if (item?.kind === "voice") return viewVoice(item);
  return viewSceneProps();
}

function viewSceneProps() {
  const scene = sceneOf(S.sel);
  if (!scene) return h("div", { class: "none" }, h("p", null, "No scene is selected."));
  const base = `script/scenes/${scene.id}`, fields = fieldsOf(scene.layout, scene), layouts = Object.keys(S.film.template.layouts || {});
  const unused = Object.keys(scene.fields || {}).filter(name => !fields.has(name)), changes = Object.entries(scene.overrides || {});
  const note = plainField(`${base}/note`, "p-note", "What happens", { rows: "1", placeholder: "What the viewer sees" }), say = narrationField(scene, "p-say", { rows: "2", placeholder: "What is said" });
  return h("div", { key: base, class: "body tight" },
    viewTitle("scenes", scene.id, `Scene ${scenes().indexOf(scene) + 1} of ${scenes().length}`, `${base}`),
    S.film.outputs.length > 1 && h("p", { key: "outs", class: "scopeline" }, `Texts and times are the same in ${S.film.outputs.length === 2 ? "both outputs" : `all ${S.film.outputs.length} outputs`}, unless a field says otherwise.`),
    h("section", { key: "fields" },
      [...fields].map(([name, field]) => field.kind === "rows" ? rowsField(`${base}/fields/${name}`, name, field) : textField(`${base}/fields/${name}`, name, field)),
      !fields.size && h("p", { class: "soft" }, "This layout shows no texts.")),
    h("section", { key: "timing" }, h("div", { class: "pair" }, lengthField(scene, base),
      h("div", { class: "f" }, h("label", { for: "layout" }, "Layout"),
        h("select", { id: "layout", value: scene.layout, onchange: e => changeLayout(scene.id, e.target.value) },
          [...new Set([scene.layout, ...layouts])].map(name => h("option", { key: name, value: name }, layouts.includes(name) ? name : `${name} (missing)`)))))),
    viewSceneCamera(scene.id),
    h("section", { key: "chapter" }, h("div", { class: "f" }, h("label", { for: "p-chapter" }, "Chapter"), h("input", { ...plainField(`${base}/chapter`, "p-chapter", "Chapter", { placeholder: "Title, if a chapter begins here" }).own }), underField(`${base}/chapter`, null, S.drafts.get(resolve(`${base}/chapter`).path), "p-chapter"))),
    h("section", { key: "plan" }, h("div", { class: "f" }, h("label", { for: "p-note" }, "What happens"), h("textarea", note.own), underField(`${base}/note`, null, note.draft, "p-note")),
      h("div", { class: "f" }, h("label", { for: "p-say" }, "Narration"), h("textarea", say.own), underField(`${base}/voice/text`, null, say.draft, "p-say"),
        viewVoiceStates(scene))),
    changes.length > 0 && h("section", { key: "changes" }, h("div", { class: "f" }, h("span", { class: "lab" }, "Changed in this scene only"), changes.map(([id, change]) => h("div", { key: id, class: "row" },
      h("p", { class: "grow" }, h("b", { translate: "no" }, id), " ", h("span", { class: "soft" }, pick(change?.hidden) === true ? "hidden" : Object.keys(change || {}).join(", "))),
      h("button", { class: "link", onclick: () => act(() => [{ op: "remove", path: `${base}/overrides/${id}` }], "Back to the template") }, "Back to template"))))),
    unused.length > 0 && h("section", { key: "unused" }, h("div", { class: "f" }, h("span", { class: "lab" }, "Not shown by this layout"),
      unused.map(name => h("div", { key: name, class: "row" }, h("p", { class: "grow" }, h("b", null, name), " ", h("span", { class: "soft" }, quoted(plain(scene.fields[name]), 40))),
        h("button", { class: "link", "aria-label": `Remove ${name}`, onclick: () => act(() => [{ op: "remove", path: `${base}/fields/${name}` }], `Remove ${name}`) }, "Remove"))))));
}

/** What stands under a field: a problem, a conflict, or where else the value is used. */
function underField(path, spot, draft, id) {
  if (draft?.state === "clash" && !draft.isGone) return h("div", { class: "clash", id: `${id}-note`, role: "alert" },
    h("p", null, h("b", null, "Not saved. "), "Someone else changed this while you were typing. It is now:"),
    h("q", null, draft.theirs === undefined ? "(removed)" : plain(draft.theirs)),
    h("div", { class: "acts" }, h("button", { class: "main", onclick: () => useMine(draft.path) }, "Use mine"), h("button", { onclick: () => useTheirs(draft.path) }, "Use theirs")));
  if (draft?.problem) return h("p", { class: "fault", id: `${id}-note`, role: "alert" }, draft.problem);
  if (!spot || S.film.outputs.length < 2) return null;
  const used = spot.key && spot.key !== "*" ? spot.key.split("+") : [];
  const keys = isChoice(spot.whole) ? Object.keys(spot.whole).filter(key => key !== "*") : [];
  const splits = dimensions().filter(([, names]) => names.length > 1 && !used.some(name => names.includes(name)))
    .filter(([, names]) => used.length || !keys.length || keys.every(key => key.split("+").every(name => names.includes(name))))
    .map(([kind]) => output()[kind]).filter(name => name && spot.shared.some(out => ![out.language, out.cut, out.format].includes(name)));
  const split = name => act(() => {
    const now = resolve(path), key = [...used, name].join("+");
    return [isChoice(now.whole) ? { op: "set", path: `${path}/${key}`, value: now.value } : { op: "set", path, value: { "*": now.value, [key]: now.value } }];
  }, "Split the text");
  const join = () => act(() => [{ op: "set", path, value: resolve(path).value }], "Use the same value");
  const names = spot.shared.map(out => out.name).join(", ");
  // What all outputs share is said once at the top; a field tells it when somebody works in it.
  return h("div", { class: "where", "data-shared": spot.shared.length === S.film.outputs.length - 1 },
    h("span", { title: names }, spot.shared.length > 1 ? `Also in ${spot.shared.length} other outputs` : names ? `Also in ${names}` : `Only in ${S.out}`),
    (splits.length > 0 || keys.length > 0) && h("select", { value: "", "aria-label": "Which outputs share this value", onchange: e => { const { value } = e.target; e.target.value = ""; value === "*" ? join() : split(value); } },
      h("option", { key: "", value: "" }, "Change"), splits.map(name => h("option", { key: name, value: name }, `Own value for ${name}`)),
      keys.length > 0 && h("option", { key: "*", value: "*" }, "Same in all outputs")));
}
const described = (draft, id) => ({ "aria-invalid": draft?.problem || draft?.state === "clash" ? "true" : null, "aria-describedby": draft?.problem || draft?.state === "clash" ? `${id}-note` : null });

function textField(path, name, { kind }) {
  const spot = resolve(path), draft = S.drafts.get(spot.path), id = `f-${path}`, label = nameOf(name);
  const own = { id, value: String(draft ? draft.raw : spot.value ?? ""), oninput: e => type(spot.path, e.target.value, { label }), onblur: () => S.drafts.has(spot.path) && save(spot.path), ...described(draft, id) };
  return h("div", { key: path, class: "f" }, h("label", { for: id }, label),
    kind === "path" ? h("input", { ...own, class: "mono", spellcheck: "false", title: "A file in the project folder" }) : h("textarea", { ...own, rows: "1", lang: output()?.language }),
    underField(path, spot, draft, id));
}

function rowsField(path, name, { keys }) {
  const spot = resolve(path), draft = S.drafts.get(spot.path), rows = list(draft ? draft.raw : spot.value), id = `f-${path}`, label = nameOf(name);
  const write = (rows, delay) => type(spot.path, rows, { label, delay });
  const swap = (i, j) => { const next = [...rows]; [next[i], next[j]] = [next[j], next[i]]; write(next, 0); };
  const put = (i, key, text) => write(rows.map((row, at) => {
    if (at !== i) return row;
    const old = row?.[key];
    return { ...row, [key]: isChoice(old) ? { ...old, [chosenKey(old, output()) ?? output().language]: text } : text };
  }));
  return h("div", { key: path, class: "f", role: "group", "aria-label": label }, h("span", { class: "lab" }, label),
    rows.map((row, i) => h("div", { key: i, class: "row" }, h("span", { class: "n num" }, i + 1),
      h("div", { class: "cells" }, [...new Set([...keys.keys(), ...Object.keys(row || {})])].map(key => h("textarea", {
        key, rows: "1", value: plain(row?.[key]), "aria-label": `${label} ${i + 1}, ${key}`, placeholder: keys.size > 1 ? key : null, lang: output()?.language, ...described(draft, id),
        oninput: e => put(i, key, e.target.value), onblur: () => S.drafts.has(spot.path) && save(spot.path) }))),
      iconButton("up", `Move ${label} ${i + 1} up`, { disabled: i === 0, onclick: () => swap(i, i - 1) }),
      iconButton("x", `Remove ${label} ${i + 1}`, { onclick: () => write(rows.filter((_, at) => at !== i), 0) }))),
    h("div", null, h("button", { onclick: () => {
      write([...rows, Object.fromEntries([...keys].map(([key, inner]) => [key, placeholder(`new ${key}`, inner) ?? rows.at(-1)?.[key] ?? ""]))], 0);
      setTimeout(() => { const areas = document.querySelectorAll(`[aria-label^="${CSS.escape(label)} ${rows.length + 1},"]`); areas[0]?.focus(); areas[0]?.select(); });
    } }, icon("plus"), "Add row")),
    underField(path, spot, draft, id));
}

const number = ({ least = -Infinity, above, isOptional, what }) => raw => {
  const text = String(raw).trim().replace(",", ".");
  if (!text && isOptional) return undefined;
  const value = Number(text);
  if (!text || !Number.isFinite(value) || value < least || (above != null && value <= above)) throw new Error(what);
  return value;
};

function lengthField(scene, base) {
  const path = `${base}/length`, spot = resolve(path), draft = S.drafts.get(spot.path), time = timesOf(scene.id), isVoice = !draft && spot.value === "voice";
  return h("div", { class: "f" }, h("label", { for: "length" }, isVoice ? "Length" : "Length, seconds"),
    isVoice ? h("p", { id: "length", class: "num" }, `As long as the voice${time ? `, ${+time.seconds.toFixed(2)} s` : ""}`)
      : h("input", { id: "length", class: "num", inputmode: "decimal", autocomplete: "off", value: String(draft ? draft.raw : spot.value ?? ""), ...described(draft, "length"),
        oninput: e => type(spot.path, e.target.value, { label: "Length", parse: number({ above: 0, what: "Write seconds above 0, such as 2.5." }) }),
        onblur: () => S.drafts.has(spot.path) && save(spot.path) }),
    scene.voice && h("div", null, h("button", { class: "link", onclick: () => act(() => [{ op: "set", path: spot.path, value: isVoice ? time?.seconds ?? 3 : "voice" }], "Change length") }, isVoice ? "Set seconds" : "Follow the voice")),
    underField(path, spot, draft, "length"));
}

// ---------- Properties of one layer, clip or sound

const KIND_NAME = { rect: "Rectangle", text: "Text", image: "Picture", svg: "Drawing", video: "Video", clip: "Place for clips", group: "Group", repeat: "List", captions: "Captions", path: "Shape", radials: "Glow", ellipse: "Ellipse", cover: "Blurred cover" };

function viewTitle(sign, id, about, path) {
  const renamed = e => { const next = e.target.value.trim(); if (!next || next === id) { e.target.value = id; return; } tryTo(() => [{ op: "rename", path, id: next }], "Rename"); };
  return h("header", { key: "title", class: "titled" }, icon(sign), h("div", { class: "grow" },
    path ? h("input", { class: "title", "aria-label": "Name", spellcheck: "false", translate: "no", value: id, onchange: renamed, onkeydown: e => { if (e.key === "Enter") e.target.blur(); } }) : h("h3", { class: "title", translate: "no" }, id), h("p", { class: "soft" }, about)));
}
const back = scene => sceneOf(scene) && h("button", { key: "back", class: "link back", onclick: () => { S.pick = S.inside = null; S.sel = scene; render(); } }, `Properties of scene ${scene}`);

const SHORT = { Width: "W", Height: "H", Rotation: "Turn", "Corner radius": "Radius", "Starts in the file at": "File from", "Ends in the file at": "File to", "Moved across": "Across", "Moved down": "Down", "Turned by": "Turn" };
/** A number that takes effect while it is typed. Its name can be dragged sideways, sums are worked out, and the arrow keys change it by a step. */
function numberField(label, { path, value, ops, look, done, unit, step = 1, hint, isOptional, least, most, words = [], factor = 1, title }) {
  const draft = S.drafts.get(path), id = `n-${path}`, shown = value == null ? "" : typeof value === "number" ? String(+(value * factor).toFixed(3)) : isObject(value) ? "" : String(value), now = typeof value === "number" ? value * factor : Number(hint), start = Number.isFinite(now) ? now : 0;
  const wrong = () => new Error(least != null && most != null ? `Write a number from ${least} to ${most}.` : least != null ? `Write a number of at least ${least}.` : `Write a number${words.length ? ` or ${words.join(", ")}` : ""}.`);
  const parse = raw => {
    const text = String(raw).trim().replace(",", ".");
    if (!text && isOptional) return undefined;
    if (words.includes(text)) return text;
    let n;
    try { n = sumOf(text, start); } catch { throw wrong(); }
    if (least != null && n < least || most != null && n > most) throw wrong();
    return ms(n / factor);
  };
  const how = { label, parse, ops, look, done }, make = n => () => ops ? ops(ms(n / factor)) : [{ op: "set", path, value: ms(n / factor) }], digits = step < 1 ? 2 : 0, key = `n/${path}`, isDragged = S.scrub?.key === key;
  // A sum that is not finished yet is not wrong.
  const isOpen = draft?.problem && /[-+*/(.,]\s*$/.test(String(draft.raw)) && document.activeElement?.id === id;
  return h("div", { key: path, class: `f inline${(SHORT[label] ?? label).length > 12 ? " wide" : ""}`, title }, h("label", { for: id, class: "drag", title: title ?? `${label}. Drag sideways to change it.`, onpointerdown: e => { if (e.button) return; document.activeElement?.blur?.(); dragNumber(e, { value: start, step, digits: Math.max(digits, String(shown).split(".")[1]?.length ?? 0), least, most, live: n => { S.scrub = { key, value: n }; tryLive(make(n)); render(); }, commit: n => { type(path, String(n), how); return save(path); }, click: () => $(id)?.select() }); } }, SHORT[label] ?? label), h("span", { class: "unit" },
    h("input", { id, class: "num", inputmode: "decimal", autocomplete: "off", "aria-label": label, placeholder: hint, value: isDragged ? String(S.scrub.value) : String(draft ? draft.raw : shown), ...described(isOpen ? null : draft, id),
      oninput: e => type(path, e.target.value, how), onblur: () => S.drafts.has(path) && save(path),
      onkeydown: e => {
        const by = { ArrowUp: 1, ArrowDown: -1 }[e.key];
        if (e.key === "Enter") return e.target.blur();
        if (!by || e.altKey) return;
        e.preventDefault();
        const now = Number(e.target.value || hint || 0);
        if (Number.isFinite(now)) type(path, String(+clamp(now + by * step * (e.shiftKey ? 10 : 1), least ?? -Infinity, most ?? Infinity).toFixed(3)), how);
      } }), unit), isOpen ? null : underField(path, null, draft, id));
}
/** Where a property of an element is kept, for a field. */
function own(item, prop) {
  const { base, over } = homeOf(item);
  return { path: `${over && S.scope === "scene" ? over : base}/${prop}`, value: read(item, prop), look: () => read(item, prop), ops: value => writes(item, { [prop]: value }) };
}
const elementNumber = (item, prop, label, rest = {}) => numberField(label, ["w", "h", "radius"].includes(prop) && isKeyed(item, prop) ? { path: `keys/${barKey(item)}/${prop}/${Math.round(S.t * fps())}/own`, value: tidy(prop, valueAt(motionModel(item), prop, S.t)), look: () => tidy(prop, valueAt(motionModel(item), prop, S.t)), ops: value => keyOps(item, { [prop]: value }), unit: "px", least: 0 } : { ...own(item, prop), ...rest });

function choiceField(label, value, options, set, props = {}) {
  const id = `o-${label}`, known = options.some(([name]) => name === (value ?? ""));
  return h("div", { key: label, class: "f inline" }, h("label", { for: id }, SHORT[label] ?? label), h("select", { id, "aria-label": label, value: value ?? "", onchange: e => set(e.target.value || undefined), ...props },
    (known ? options : [[value ?? "", value ?? "None"], ...options]).map(([name, text]) => h("option", { key: name, value: name }, text))));
}
function check(label, isOn, set, about) {
  return h("label", { key: label, class: "choice" }, h("input", { type: "checkbox", checked: isOn, onchange: e => set(e.target.checked) }), h("span", null, label, about && h("span", { class: "soft" }, ` ${about}`)));
}

const colorField = (item, prop, label, usual) => colorButton(label, colorHow(item, prop, { get: () => read(item, prop), make: value => writes(item, { [prop]: value }), style: usual, usual: usual ? "As the style" : undefined }));

function viewElement(item) {
  const kind = read(item, "kind"), { base, over } = homeOf(item), layout = over && pick(sceneOf(item.scene).layout), now = timesOfItem(item), box = boxForPick(), ownPin = read(item, "pin"), isHung = isObject(ownPin) && !ownPin.corners, isPinned = isObject(ownPin) && !isHung, isFree = box?.free !== false;
  const about = `${KIND_NAME[kind] ?? kind}, ${item.source === "film" ? "over the whole film" : over ? `from the layout “${layout}”` : `only in scene ${item.scene}`}`, src = read(item, "src"), set = (values, label = "Change") => act(() => writes(item, values), label);
  const words = kind === "text" && wordsOf(item), stack = stackOf(item), i = stack.indexOf(item.id), isText = kind === "text" || kind === "captions", sizes = ["fill", "hug"], unitOf = item.source === "film" ? "Seconds of the film" : "Seconds of the scene";
  const corner = kind === "image" || kind === "svg" || kind === "group" ? "clip" : ["rect", "video", "clip", "cover"].includes(kind) ? "radius" : null, style = read(item, "style"), styleColor = pick(S.film.template.tokens?.text?.[style]?.color);
  const isMine = isFree && box?.seen, own_ = (prop, usual) => ({ get: () => read(item, prop), make: value => writes(item, { [prop]: value }) });
  return h("div", { key: barKey(item), class: "body tight" },
    viewTitle(KIND_ICON[kind] ?? "rect", item.id, about, over ? null : base),
    over && h("p", { key: "scope", class: "scopeline" }, S.scope === "scene" ? `Changes stay in ${item.scene}. ` : `Changes go to all scenes with “${layout}”. `, h("button", { class: "link", onclick: () => { S.scope = S.scope === "scene" ? "template" : "scene"; render(); } }, S.scope === "scene" ? "Change the whole template" : "Change only this scene")),
    viewReach(item),
    (S.anim || pickedKeys().size > 0) && viewMotionNow(item),
    isText && part("text", read(item, "count") ? "Counter" : "Text", [
      kind === "text" && (read(item, "count") ? viewCount(item, base) : words ? h("div", { key: "words", class: "f" }, wordsField(item, words)) : h("p", { key: "words", class: "soft" }, read(item, "field") === "caption" ? "Shows what is spoken." : "Made of several parts. Ask your agent to change them.")),
      h("div", { key: "style", class: "pair" }, choiceField("Text style", style, stylesOf().map(name => [name, name]), value => set({ style: value }, "Change the style")), colorField(item, "color", "Colour", styleColor)),
      h("div", { key: "align", class: "row" }, iconChoice("Align", read(item, "align") ?? "left", SIDEWAYS, value => set({ align: value === "left" ? undefined : value }, "Align")), iconChoice("In its box", read(item, "valign") ?? "top", UPWARDS, value => set({ valign: value === "top" ? undefined : value }, "Align")))]),
    part("place", "Place and size", [
      !isFree && h("p", { key: "fixed", class: "soft" }, `${parentOf(box).id} places it. `, h("button", { class: "link", onclick: () => choose(itemOfBox(parentOf(box)), { isKept: true }) }, `Select ${parentOf(box).id}`)),
      isPinned && h("p", { key: "laid", class: "soft" }, "It lies on a surface in the video, see below."),
      isHung && h("p", { key: "hung", class: "soft" }, "It hangs in the room of the video: this is its place at the second of its pin, see below."),
      h("div", { key: "numbers", class: "pair" }, isFree && !isPinned && !S.anim && elementNumber(item, "x", "X", { hint: "0", isOptional: true }), isFree && !isPinned && !S.anim && elementNumber(item, "y", "Y", { hint: "0", isOptional: true }),
        elementNumber(item, "w", "Width", { words: sizes, hint: box ? String(Math.round(box.w)) : "", isOptional: true }), elementNumber(item, "h", "Height", { words: sizes, hint: box ? String(Math.round(box.h)) : "", isOptional: true }),
        !S.anim && elementNumber(item, "rotation", "Rotation", { unit: "°", hint: "0", isOptional: true }),
        corner && elementNumber(item, corner, "Corner radius", { hint: "0", least: 0, isOptional: true })),
      !S.anim && isMine && viewAlign(1)]),
    part("look", "Look", [
      h("div", { key: "numbers", class: "pair" }, !S.anim && elementNumber(item, "opacity", "Opacity", { unit: "%", factor: 100, hint: "100", least: 0, most: 100, isOptional: true }), ["rect", "ellipse", "path"].includes(kind) && colorButton("Fill", colorHow(item, "fill", { get: () => read(item, "fill"), make: value => writes(item, { fill: value }), usual: "None" }))),
      ["rect", "ellipse", "path"].includes(kind) && viewStroke(item, base, kind),
      kind === "cover" && h("div", { key: "cover", class: "pair" }, elementNumber(item, "amount", "Blur", { hint: "24", least: 0, isOptional: true })),
      kind === "image" && viewOutline(`${base}/outline`, () => read(item, "outline"), value => writes(item, { outline: value })),
      kind === "video" && viewLook(() => read(item, "look"), value => writes(item, { look: value }))]),
    kind === "video" && viewSpeed(item),
    kind === "video" && viewSteer(steerOfElement(item)),
    ["video", "image"].includes(kind) && viewCutoutPart(steerOfElement(item), kind === "image"),
    canBePinned(item) && viewPinPart(item),
    viewEffects(item),
    kind === "video" && part("sound", "Sound", viewSound(`${base}/sound`, () => read(item, "sound"), value => writes(item, { sound: value }), src)),
    kind === "video" && soundOf(read(item, "sound")).role && part("treat", "Tone and room", viewClipTreat(`${base}/sound`, () => read(item, "sound"), value => writes(item, { sound: value }), spanOf(item))),
    part("time", "Time", h("div", { class: "pair" }, elementNumber(item, "from", "Starts at", { unit: "s", hint: "0", least: 0, isOptional: true, step: 0.1, title: `${unitOf}. Empty: from the beginning.` }), elementNumber(item, "to", "Ends at", { unit: "s", hint: String(+(now.stop - now.start).toFixed(2)), least: 0, isOptional: true, step: 0.1, title: `${unitOf}. Empty: until the end.` }),
        kind === "video" && elementNumber(item, "in", "Starts in the file at", { unit: "s", hint: "0", least: 0, isOptional: true, step: 0.1 }))),
    part("motion", "Motion", [h("div", { key: "ways", class: "pair" }, motionFields(item, "in"), motionFields(item, "out")), hasParts(item) && h("button", { key: "parts", onclick: e => openEntrances(item, e.currentTarget.getBoundingClientRect()) }, icon("stagger"), hasParts(item) === "text" ? "Letters, words or lines…" : "One after the other…"), !S.anim && !pickedKeys().size && [viewMoveHint(item), viewPathShapes(item)], viewMoveList(item), viewCameraHint(item)]),
    part("layer", "Layer", [i >= 0 && h("div", { key: "order", class: "acts" },
      h("button", { disabled: i >= stack.length - 1, title: "Page up", onclick: () => shiftLayer(item, 1) }, icon("up"), "Forward"), h("button", { disabled: i <= 0, title: "Page down", onclick: () => shiftLayer(item, -1) }, icon("down"), "Backward")),
      h("div", { key: "home", class: "acts" }, item.source === "film" ? h("button", { title: "Moves along with the scene, and is cut to its length", onclick: () => makeScene(item) }, "Put into a scene") : !over && h("button", { title: "Can then last over several scenes", onclick: () => makeFilm(item) }, "Show it over the film"),
        h("button", { onclick: () => deleteItem(item) }, icon("bin"), over && S.scope === "scene" ? "Hide in this scene" : "Delete"),
        item.scene && S.line?.scenes.at(-1)?.id !== item.scene && !["repeat", "captions", "clip"].includes(kind) && h("button", { title: "Copies it with its name, so that a morph moves it from its place here to its place there", onclick: () => takeAlong(item) }, icon("next"), "Take to the next scene"))]),
    src && part("file", "File", fileField(item.id, src, KINDS_FOR[kind] ?? [], value => set({ src: value }, "Change the file"))),
    back(item.scene ?? S.sel));
}
const KINDS_FOR = { image: ["image"], svg: ["svg"], video: ["video"] };

function wordsField(item, words) {
  const draft = S.drafts.get(words.path), text = draft ? draft.shown ?? words.text : words.text;
  return h("textarea", { id: "words", rows: "1", lang: output()?.language, value: text, ...described(draft, "words"),
    oninput: e => { const value = e.target.value; type(words.path, words.make(value), { label: "Text" }); const now = S.drafts.get(words.path); if (now) now.shown = value; }, onblur: () => S.drafts.has(words.path) && save(words.path) });
}

function motionFields(item, side) {
  const entry = motionOf(item, side), known = motionsFor(side), seconds = motionTime(entry), name = entry ? entry.preset ?? "*" : "";
  return h("div", { key: side, class: "f" }, h("label", { for: `m-${side}`, class: "soft" }, side === "in" ? "Comes in" : "Goes out"),
    h("select", { id: `m-${side}`, value: name, onchange: e => e.target.value !== "*" && setMotion(item, side, e.target.value || null) },
      [["", "At once"], name === "*" && ["*", "Its own motion"], name && name !== "*" && !(name in known) && [name, nameOf(name)], ...Object.keys(known).map(name => [name, nameOf(name)])].filter(Boolean).map(([value, text]) => h("option", { key: value, value }, text))),
    entry?.preset && seconds != null && h("span", { class: "unit" }, h("input", { class: "num", inputmode: "decimal", "aria-label": `Seconds it takes to ${side === "in" ? "come in" : "go out"}`, value: String(seconds),
      onchange: e => { const next = Number(e.target.value.replace(",", ".")); next > 0 && next < 20 ? setMotion(item, side, entry.preset, next) : e.target.value = String(seconds); }, onkeydown: e => { if (e.key === "Enter") e.target.blur(); } }), "s"));
}

/** The way to own keyframes, for someone who looks for it here. */
function viewMoveHint(item) {
  const n = momentsOf({ entries: motionModel(item).entries.filter(own => !own.preset) }).length;
  return h("div", { class: "acts" }, h("button", { title: "Changes on the picture become keyframes (A)", onclick: toggleAnimate }, icon("key"), n ? `Animate, ${plural(n, "keyframe")}` : "Animate by hand"),
    momentsOf(motionModel(item)).length > 0 && h("button", { title: "Play it over and over (Shift Space)", onclick: loopMove }, icon("loop"), S.loop ? "Stop" : "Loop"));
}

function fileField(id, src, kinds, set) {
  const same = list(S.assets).filter(asset => kinds.includes(asset.kind));
  return h("div", { class: "f" }, h("label", { for: "file" }, "File"), h("select", { id: "file", value: src, onchange: e => set(e.target.value) }, [...new Set([src, ...same.map(asset => asset.src)])].map(name => h("option", { key: name, value: name }, fileName(name)))));
}

/** A property that is written straight at its path. */
const plainNumber = (path, label, rest = {}) => { const spot = resolve(path); return numberField(label, { path: spot.path, value: spot.value, ...rest }); };
const setAt = (path, value, label) => act(() => write(path, value), label);

function viewClip(item) {
  const path = `script/scenes/${item.scene}/clips/${item.id}`, clip = pick(at(path)), bar = clipBar(item), queue = list(sceneOf(item.scene).clips).filter(other => other.slot === clip.slot), n = queue.findIndex(other => other.id === item.id);
  const asset = assetOf(resolve(`${path}/src`).value), done = seq => offerFit(item, seq);
  return h("div", { key: barKey(item), class: "body tight" }, viewTitle("video", item.id, `Clip in “${clip.slot}” of scene ${item.scene}`, path),
    part("time", "Time", [h("div", { key: "numbers", class: "pair" }, plainNumber(`${path}/in`, "Starts in the file at", { done, unit: "s", hint: "0", least: 0, isOptional: true, step: 0.1 }), plainNumber(`${path}/out`, "Ends in the file at", { done, unit: "s", hint: bar ? String(+fileAfter(speedAt(item), bar.in, bar.to - bar.from).toFixed(2)) : "", least: 0, isOptional: true, step: 0.1, title: "Empty: until the scene ends. Only the last clip can be left empty." })),
      asset?.has_sound && h("div", { key: "pauses", class: "acts" }, h("button", { title: "Finds where nobody speaks and takes it out", onclick: e => askPauses(item, e.currentTarget.getBoundingClientRect()) }, icon("split"), "Cut pauses…"))]),
    viewSpeed(item),
    part("sound", "Sound", viewSound(`${path}/sound`, () => resolve(`${path}/sound`).value, value => write(`${path}/sound`, value), clip.src)),
    soundOf(resolve(`${path}/sound`).value).role && part("treat", "Tone and room", viewClipTreat(`${path}/sound`, () => resolve(`${path}/sound`).value, value => write(`${path}/sound`, value), bar)),
    part("look", "Look", viewLook(() => resolve(`${path}/look`).value, value => write(`${path}/look`, value))),
    viewSteer(steerOfClip(item, path, clip)),
    viewCutoutPart(steerOfClip(item, path, clip)),
    part("layer", "Order", h("div", { class: "acts" }, h("button", { disabled: n <= 0, onclick: () => shiftClip(item, -1) }, icon("back"), "Earlier"), h("button", { disabled: n >= queue.length - 1, onclick: () => shiftClip(item, 1) }, "Later", icon("next")), h("button", { onclick: () => choose(ofScene(item.scene, clip.slot, "layout")) }, `Select its box, ${clip.slot}`), h("button", { onclick: () => deleteItem(item) }, icon("bin"), "Delete"), h("button", { title: "The scene gets shorter by as much (Shift Del)", onclick: () => closeGap(item) }, icon("close"), "Delete and close the gap"))),
    part("file", "File", fileField(item.id, resolve(`${path}/src`).value, ["video"], value => setAt(`${path}/src`, value, "Change the file"))),
    back(item.scene));
}

function viewTrack(item) {
  const path = `script/audio/${item.id}`, track = pick(at(path)), bar = S.line?.audio.find(bar => bar.id === item.id), role = resolve(`${path}/role`).value, start = pick(track.at), scene = isObject(start) ? start.scene : "";
  const anchor = next => act(() => { const from = bar?.from ?? 0; return [{ op: "set", path: `${path}/at`, value: next ? { scene: next, offset: ms(from - (timesOf(next)?.start ?? 0)) } : ms(from) }]; }, "Change the start");
  return h("div", { key: barKey(item), class: "body tight" }, viewTitle("sound", item.id, `${role === "music" ? "Music" : "Effect"}, ${bar?.seconds ? lasting(bar.seconds) : "length unknown"}`, path),
    part("sound", "Sound", h("div", { class: "pair" }, plainNumber(`${path}/volume`, "Volume", { unit: "dB", hint: "0", isOptional: true }), choiceField("Role", role, [["music", "Music"], ["effect", "Effect"]], value => setAt(`${path}/role`, value, "Change the role")),
      role === "music" && plainNumber(`${path}/under`, "While someone speaks", { unit: "dB", hint: String(filmSound().under ?? -10), isOptional: true })),
      role === "effect" && check("As loud as other effects", track.level === "even", isOn => setAt(`${path}/level`, isOn ? "even" : undefined, "Change the level"), "whatever its file is")),
    part("treat", "Tone and room", viewTrackTreat(path, track, bar, role)),
    role === "music" && part("beats", "Beat", viewBeatPart(item, track, bar)),
    part("time", "Time", [h("div", { key: "numbers", class: "pair" }, isObject(start) ? plainNumber(`${path}/at/offset`, "After the scene starts", { unit: "s", hint: "0", isOptional: true, step: 0.1 }) : plainNumber(`${path}/at`, "Starts at", { unit: "s", hint: "0", least: 0, isOptional: true, step: 0.1 }),
        choiceField("Moves with", scene, [["", "The film"], ...scenes().map(scene => [scene.id, scene.id])], anchor),
        plainNumber(`${path}/in`, "Starts in the file at", { unit: "s", hint: "0", least: 0, isOptional: true, step: 0.1 }), plainNumber(`${path}/out`, "Ends in the file at", { unit: "s", hint: bar?.seconds ? bar.seconds.toFixed(1) : "", least: 0, isOptional: true, step: 0.1 })),
      check("Repeat", !!track.loop, isOn => setAt(`${path}/loop`, isOn || undefined, "Change repeating"), "until the film ends"),
      role === "effect" && check("Goes on after its scene", track.carry === true, isOn => setAt(`${path}/carry`, isOn, "Change whether it goes on"))]),
    viewSpeed(item),
    part("fade", "Fades", h("div", { class: "pair" }, plainNumber(`${path}/fade_in`, "Fade in", { unit: "s", hint: "0.08", least: 0, isOptional: true, step: 0.1 }), plainNumber(`${path}/fade_out`, "Fade out", { unit: "s", hint: "0.8", least: 0, isOptional: true, step: 0.1 }))),
    isObject(resolve(`${path}/synth`).value) ? part("file", "Notes", h("p", { class: "soft" }, "This sound is written as notes in the film and made here. Your agent can change it: leave a note on this track.")) : part("file", "File", fileField(item.id, resolve(`${path}/src`).value, ["sound"], value => setAt(`${path}/src`, value, "Change the file"))), h("div", { class: "acts" }, h("button", { onclick: () => deleteItem(item) }, icon("bin"), "Delete")));
}

function viewVoice(item) {
  const base = `script/scenes/${item.scene}`, scene = sceneOf(item.scene), voice = pick(scene.voice), say = narrationField(scene, "v-say", { rows: "3" }), pads = S.film.script.voice || {}, sounds = list(S.assets).filter(asset => asset.kind === "sound");
  return h("div", { key: barKey(item), class: "body tight" }, viewTitle("voice", "Voice", `Narration of scene ${item.scene}`),
    h("section", { key: "say" }, h("div", { class: "f" }, h("label", { for: "v-say" }, "What is said"), h("textarea", say.own), underField(`${base}/voice/text`, null, say.draft, "v-say")),
      viewVoiceStates(scene)),
    voice.src && part("treat", "Tone and room", viewVoiceTreat(item.scene)),
    h("section", { key: "file" }, choiceField("Recording", voice.src, [["", "Not recorded yet"], ...sounds.map(asset => [asset.src, fileName(asset.src)])], value => value ? setVoice(item.scene, assetOf(value)) : act(() => ["src", "made_from", "timings"].filter(key => voice[key] !== undefined).map(key => ({ op: "remove", path: `${resolve(`${base}/voice`).path}/${key}` })), "Remove the recording"))),
    part("words", "Word times", viewSpeech(item)),
    h("section", { key: "pads" }, h("div", { class: "pair" }, plainNumber(`${base}/voice/lead`, "Silence before", { unit: "s", hint: String(pads.lead ?? 0.5), least: 0, isOptional: true, step: 0.1 }), plainNumber(`${base}/voice/tail`, "Silence after", { unit: "s", hint: String(pads.tail ?? 0.7), least: 0, isOptional: true, step: 0.1 })),
      h("div", { class: "acts" }, h("button", { onclick: () => deleteItem(item) }, icon("bin"), "Delete"))),
    back(item.scene));
}

// ---------- Styles of the template

const HEX = /^#?([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
const color = raw => { const text = String(raw).trim(); if (!HEX.test(text)) throw new Error("Write a colour such as #1d4ed8."); return `#${text.replace("#", "").toLowerCase()}`; };
const solid = value => { const hex = HEX.exec(value ?? "")?.[1]; return !hex ? "#000000" : `#${(hex.length === 3 ? [...hex].map(c => c + c).join("") : hex.slice(0, 6)).toLowerCase()}`; };
const usedIn = ids => ids.length ? `Used in ${ids.length === scenes().length && ids.length > 1 ? "all scenes" : ids.length > 2 ? `${ids.length} scenes` : ids.join(", ")}` : "Not used in any scene";

function viewStyles() {
  const { colors = {}, text = {}, fonts = {} } = S.film.template.tokens || {};
  return h("div", { class: "body" },
    viewMyStyles(),
    viewTemplates(),
    h("p", { class: "soft" }, "What follows belongs to the whole film and changes every scene that uses it."),
    h("section", { key: "film-look" }, h("h3", { class: "title" }, "All videos"), viewLook(() => resolve("script/look").value, value => write("script/look", value), true)),
    viewFilmSound(),
    viewFilmBlur(),
    h("section", null, h("h3", { class: "title" }, "Colours"), Object.keys(colors).map(name => {
      const path = `template/tokens/colors/${name}`, spot = resolve(path), draft = S.drafts.get(spot.path), id = `c-${name}`, value = String(draft ? draft.raw : spot.value ?? "");
      const alpha = /^#[0-9a-f]{8}$/i.test(spot.value) ? spot.value.slice(7) : "", users = usersOf("colors", name);
      return h("div", { key: name, class: "color" },
        h("input", { type: "color", value: solid(value), "aria-label": `Pick ${name}`, oninput: e => type(spot.path, e.target.value + alpha, { label: name, parse: color, delay: 250 }), onchange: () => S.drafts.has(spot.path) && save(spot.path) }),
        h("label", { for: id, class: "cut", translate: "no", title: users.join(", ") }, h("b", null, name)),
        h("input", { id, value, spellcheck: "false", autocomplete: "off", ...described(draft, id), oninput: e => type(spot.path, e.target.value, { label: name, parse: color }), onblur: () => S.drafts.has(spot.path) && save(spot.path) }),
        h("div", { class: "under soft" }, h("span", { title: users.join(", ") }, usedIn(users)), underField(path, spot, draft, id)));
    }), !Object.keys(colors).length && h("p", { class: "soft" }, "The template has no colours.")),
    Object.keys(text).map(name => viewStyle(name, text[name], Object.keys(colors), Object.keys(fonts))));
}

function viewStyle(name, style, colors, fonts) {
  const base = `template/tokens/text/${name}`, users = usersOf("text", name);
  const entry = (key, label, parse, hint) => {
    const path = `${base}/${key}`, spot = resolve(path), draft = S.drafts.get(spot.path), id = `s-${name}-${key}`;
    return h("div", { key, class: "f" }, h("label", { for: id }, label),
      h("input", { id, class: "num", inputmode: "decimal", autocomplete: "off", placeholder: hint, value: String(draft ? draft.raw : spot.value ?? ""), ...described(draft, id),
        oninput: e => type(spot.path, e.target.value, { label, parse }), onblur: () => S.drafts.has(spot.path) && save(spot.path) }),
      underField(path, spot, draft, id));
  };
  const option = (key, label, options) => {
    const path = `${base}/${key}`, spot = resolve(path), draft = S.drafts.get(spot.path), id = `s-${name}-${key}`, value = String((draft ? draft.raw : spot.value) ?? "");
    const known = options.some(([value]) => value === "") || value ? options : [["", "Choose"], ...options];
    return h("div", { key, class: "f" }, h("label", { for: id }, label),
      h("select", { id, value, onchange: e => type(spot.path, e.target.value, { label, delay: 0, parse: raw => raw || undefined }) },
        (known.some(([known]) => known === value) ? known : [[value, value], ...known]).map(([value, text]) => h("option", { key: value, value }, text))),
      underField(path, spot, draft, id));
  };
  return h("section", { key: name }, h("div", null, h("h3", { class: "title" }, "Text style ", h("span", { translate: "no" }, name)), h("p", { class: "soft", title: users.join(", ") }, usedIn(users))),
    h("div", { class: "pair" },
      option("font", "Font", fonts.map(font => [font, font])),
      entry("size", "Size, pixels", number({ above: 0, what: "Write pixels above 0." })),
      option("color", "Colour", colors.map(color => [color, color])),
      option("case", "Letters", [["", "As written"], ["upper", "Upper case"]]),
      entry("line_height", "Line height", number({ above: 0, isOptional: true, what: "Write a number above 0, such as 1.2." }), "1.2"),
      entry("spacing", "Letter spacing", number({ isOptional: true, what: "Write pixels, such as -2 or 1.5." }), "0")), viewOutline(`${base}/outline`, () => resolve(`${base}/outline`).value, value => write(`${base}/outline`, value)));
}

// ---------- Problems and history

/** Voices that nobody has checked, and captions that are only near: not errors, but not finished either. */
function viewOpenVoices() {
  const open = scenes().filter(scene => timesOf(scene.id)).map(scene => ({ scene, states: voiceStates(scene).filter(state => !state.isGood && !(state.key === "sound" && hasFinding(scene.id, "voice-missing")) && !(state.key === "times" && hasFinding(scene.id, "timings-missing")) && !(state.key === "text" && hasFinding(scene.id, "voice-outdated"))) })).filter(({ states }) => states.length);
  return open.length > 0 && h("section", { key: "voices", class: "openvoices" }, h("h3", { class: "lab" }, "Voices to look at"), h("ul", null, open.map(({ scene, states }) => h("li", { key: scene.id }, h("button", { class: "link", translate: "no", onclick: () => { choose({ kind: "voice", id: "voice", scene: scene.id }); if (middle(scene.id) != null) seek(middle(scene.id), true); } }, scene.id), h("span", { class: "soft" }, ` ${states.map(state => state.text).join(". ")}`)))));
}
function viewProblems() {
  const voices = viewOpenVoices();
  if (!S.findings.length) return voices ? h("div", { class: "body" }, h("p", null, "No problems found."), voices) : h("div", { class: "none" }, h("p", null, "No problems found."), h("p", { class: "soft" }, "Missing files, texts that do not fit and low contrast would be listed here."));
  const go = finding => {
    if (finding.outputs.length && !finding.outputs.includes(S.out)) switchOutput(finding.outputs[0]);
    const time = timesOf(finding.scene);
    S.sel = finding.scene;
    S.tab = "props";
    S.mode = "montage";
    S.pick = null;
    if (time) seek(finding.time != null ? time.start + finding.time : middle(finding.scene), true);
    render();
  };
  const isShort = finding => finding.outputs.length && finding.outputs.length < S.film.outputs.length;
  const sorted = [...S.findings].sort((a, b) => (a.severity === "error" ? 0 : 1) - (b.severity === "error" ? 0 : 1));
  return h("div", null, h("ul", { class: "list" }, sorted.map((finding, i) => h("li", { key: i },
    h("div", { class: "top" }, h("span", { class: "mark", "data-kind": finding.severity }, icon(finding.severity === "error" ? "error" : "warn"), finding.severity === "error" ? "Error" : "Warning"),
      h("span", { class: "soft cut grow", translate: "no" }, [finding.element, isShort(finding) && finding.outputs.join(", ")].filter(Boolean).join(", ")),
      finding.scene && sceneOf(finding.scene) && h("button", { class: "link", "aria-label": `Go to scene ${finding.scene}`, onclick: () => go(finding) }, finding.scene)),
    h("p", { title: finding.message }, bare(finding.message)),
    viewFit(finding) || finding.fix && h("p", { class: "soft" }, `Fix: ${finding.fix}`), viewDecision(finding)))), voices && h("div", { class: "body" }, voices));
}

const WHO = { editor: "Editor", agent: "Agent", outside: "Outside" };
function ago(at) {
  const minutes = Math.floor((Date.now() - at) / 60000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const date = new Date(at), isToday = date.toDateString() === new Date().toDateString();
  return new Intl.DateTimeFormat("en-GB", isToday ? { timeStyle: "short" } : { dateStyle: "medium", timeStyle: "short" }).format(date);
}
function viewHistory() {
  return h("ol", { class: "list" }, steps().map(step => {
    const isUndoing = step.depth % 2 === 1, isGone = !step.active.length && step.last.ops.length > 0, text = describe(step.depth ? step.root : step.last);
    return h("li", { key: step.id, "data-gone": isGone },
      h("div", { class: "top" }, h("b", null, WHO[step.author]), h("span", { class: "soft grow", title: new Date(step.last.at).toLocaleString("en-GB") }, ago(step.last.at)),
        step.active.length > 0 && h("button", { class: "link", disabled: !!S.busy, "aria-label": `${isUndoing ? "Redo" : "Undo"}: ${text}`, onclick: () => takeBack(step) }, isUndoing ? "Redo" : "Undo")),
      h("p", { class: "said" }, (isUndoing ? "undid: " : step.depth ? "redid: " : "") + text),
      step.last.ops.length > 0 && h("button", { class: "link more", "aria-expanded": String(S.opened === step.id), onclick: () => openStep(step) }, S.opened === step.id ? "Hide what changed" : `What changed${step.members.reduce((sum, change) => sum + change.ops.length, 0) > 1 ? ` (${step.members.reduce((sum, change) => sum + change.ops.length, 0)})` : ""}`),
      S.opened === step.id && viewStep(step));
  }));
}

/** One entry of the history in full: every value before and after, by scene. */
const entries = new Map();
async function openStep(step) {
  if (S.opened === step.id) { S.opened = null; return render(); }
  S.opened = step.id;
  render();
  for (const { seq } of step.members) if (!entries.has(seq)) try { entries.set(seq, await api(`/api/history?seq=${seq}`)); } catch (e) { entries.set(seq, { error: reason(e) }); }
  render();
}
function changesOf(step) {
  const by = new Map();
  for (const { seq } of step.members) {
    const own = entries.get(seq);
    if (!own || own.error) continue;
    const back = list(own.inverse);
    for (const op of own.ops) {
      const id = op.op === "insert" ? idOf(op.value) : null, path = id != null ? `${op.path}/${id}` : op.path, undoes = back.find(other => other.path === op.path && other.op !== "insert") ?? (op.op === "remove" ? back.find(other => other.op === "insert" && `${other.path}/${idOf(other.value)}` === op.path) : null);
      const old = by.get(path), was = old ? old.was : op.op === "set" && undoes?.op === "set" ? undoes.value : op.op === "remove" ? undoes?.value : undefined, now = op.op === "set" || op.op === "insert" ? op.value : undefined;
      by.set(path, { path, op: op.op, was, now, id: op.id });
    }
  }
  return [...by.values()];
}
/** The parts of a value that differ, so that a long list is told by what changed in it. */
function differences(path, was, now) {
  if (isObject(was) && isObject(now)) return [...new Set([...Object.keys(was), ...Object.keys(now)])].filter(key => !same(was[key], now[key])).flatMap(key => differences(`${path}/${key}`, was[key], now[key]));
  if (Array.isArray(was) && Array.isArray(now) && was.length === now.length && was.every(isObject)) return was.flatMap((one, i) => same(one, now[i]) ? [] : differences(`${path}/${idOf(one) ?? i + 1}`, one, now[i]));
  return [{ path, was, now }];
}
const tell = value => value === undefined ? "nothing" : value === null ? "taken away" : typeof value === "string" ? quoted(value, 80) : typeof value === "object" ? idOf(value) ?? cutText(JSON.stringify(value).replace(/["{}]/g, "").replace(/,/g, ", "), 80) : String(value);
function viewStep(step) {
  if (step.members.some(({ seq }) => !entries.has(seq))) return h("p", { class: "soft" }, "Reading…");
  const failed = step.members.map(({ seq }) => entries.get(seq).error).find(Boolean), groups = new Map();
  if (failed) return h("p", { class: "fault" }, failed);
  for (const change of changesOf(step)) {
    const [root, kind, id, ...rest] = change.path.split("/"), isScene = root === "script" && kind === "scenes" && id, group = isScene ? id : root === "template" ? kind === "layouts" ? `Layout ${id}` : "Styles of the template" : "The film", tail = isScene || root === "template" && kind === "layouts" ? rest : [kind, id, ...rest].filter(Boolean);
    const parts = change.op === "rename" ? [{ path: tail.join("/"), was: tail.at(-1), now: change.id }] : change.op === "move" ? [{ path: tail.join("/"), text: "moved to another place" }] : change.op === "set" ? differences(tail.join("/"), change.was, change.now) : [{ path: tail.join("/"), was: change.was, now: change.now }];
    groups.set(group, { scene: isScene ? id : null, all: [...(groups.get(group)?.all ?? []), ...parts] });
  }
  const names = new Set(dimensions().flatMap(([, all]) => all)), named = path => { const steps = path.split("/").filter(step => step && !["fields", "elements", "overrides"].includes(step)), only = steps.filter(step => step !== "*" && step.split("+").every(name => names.has(name))); return [steps.filter(step => step !== "*" && !only.includes(step)).join(" · ") || "scene", only.length ? ` (only ${only.join(", ")})` : ""].join(""); };
  return h("div", { class: "changes" }, [...groups].map(([group, { scene, all }]) => h("section", { key: group }, h("h4", null, scene && sceneOf(scene) ? h("button", { class: "link", title: "Go there", onclick: () => select(scene, true) }, group) : group),
    h("ul", null, all.slice(0, 40).map((part, i) => h("li", { key: i }, h("b", null, named(part.path)), " ", part.text ?? [part.was !== undefined && [h("del", null, tell(part.was)), " "], part.now === undefined ? h("span", { class: "soft" }, "taken away") : h("ins", null, tell(part.now))]))), all.length > 40 && h("p", { class: "soft" }, `and ${all.length - 40} more`))));
}

