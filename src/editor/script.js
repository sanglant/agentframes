"use strict";

// ---------- The script: what happens, what is said and what stands on the screen, scene by scene, before anything is recorded

const wordsIn = text => String(text ?? "").trim().split(/\s+/).filter(Boolean).length;

/** Narration makes a voice, even without a sound, and a scene that has none yet takes its length from it. */
function narrationField(scene, id, props = {}) {
  const path = `script/scenes/${scene.id}/voice/text`, spot = resolve(path), draft = S.drafts.get(spot.path), base = `script/scenes/${scene.id}`;
  const ops = value => {
    const now = pick(sceneOf(scene.id)?.voice), length = resolve(`${base}/length`);
    if (value === undefined) {
      if (now?.src) return [{ op: "remove", path: spot.path }];
      return [...(length.value === "voice" ? [{ op: "set", path: length.path, value: timesOf(scene.id)?.seconds ?? 3 }] : []), { op: "remove", path: `${base}/voice` }];
    }
    return [{ op: "set", path: spot.path, value }, ...(now ? [] : [{ op: "set", path: length.path, value: "voice" }])];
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

const voiceState = scene => {
  const voice = pick(scene.voice), time = lineScene(scene.id)?.voice;
  if (!voice) return null;
  if (voice.src) return ["ok", "Voice recorded", time ? time.to - time.from : null];
  return ["missing", "Voice missing", time ? time.to - time.from : null];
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

/** A new scene right after another one, with a layout that is ready for this format. */
function insertScene(after, layout) {
  const all = scenes(), i = all.findIndex(scene => scene.id === after), id = freeId("scene"), next = all[i + 1]?.id;
  const known = Object.entries(S.film.template.layouts || {}).filter(([, own]) => list(own.formats).includes(output()?.format)).map(([name]) => name);
  const chosen = layout ?? known[0];
  if (!chosen) return toast("The template has no layout for this format.");
  act(() => [{ op: "insert", path: "script/scenes", value: { id, layout: chosen, length: 3, fields: missingFields(chosen) }, ...(next && { before: next }) }], "Add scene", () => { S.sel = id; S.pick = null; S.t = snap(S.t); })
    .then(seq => { if (seq) { if (middle(id) != null) seek(middle(id), true); setTimeout(() => { const row = document.querySelector(`[data-row="${CSS.escape(id)}"]`); row?.scrollIntoView({ block: "nearest" }); $(`note-${id}`)?.focus(); }); } });
}

function viewScript() {
  if (!S.film) return [];
  const all = scenes(), voiced = all.filter(scene => scene.voice), missing = all.filter(scene => scene.voice && !pick(scene.voice).src), said = all.reduce((sum, scene) => sum + wordsIn(pick(pick(scene.voice)?.text)), 0);
  return [
    h("div", { key: "sum", class: "sum" },
      h("p", null, h("b", { class: "num big" }, clock(total())), " in ", plural(all.length, "scene")),
      h("p", { class: "soft num" }, `${plural(said, "word")} of narration`),
      voiced.length > 0 && h("p", { class: "mark", "data-kind": missing.length ? "warning" : "ok" }, icon(missing.length ? "voice" : "ok"), missing.length ? `${missing.length} of ${plural(voiced.length, "voice")} still to record` : "All voices recorded"),
      h("span", { class: "grow" }), h("button", { onclick: () => insertScene(all.at(-1)?.id) }, icon("plus"), "Add scene")),
    h("div", { key: "head", class: "rowhead", "aria-hidden": "true" }, h("span", null, "Scene"), h("span", null, "What happens"), h("span", null, "Narration"), h("span", null, "On screen"), h("span", null, "Length")),
    h("ol", { key: "rows", class: "scroll rows" }, all.map((scene, i) => viewRow(scene, i, all)),
      !all.length && h("li", { key: "none", class: "none" }, h("p", null, "Write the film before you make it."), h("p", { class: "soft" }, "Add a scene, say what happens in it and what is spoken. Its length follows the words."), h("div", null, h("button", { class: "main", onclick: () => insertScene() }, "Add the first scene")))),
  ];
}

function viewRow(scene, i, all) {
  const { id } = scene, isOn = id === S.sel, base = `script/scenes/${id}`, time = timesOf(id), url = S.thumbs.get(`${S.out}/${id}`)?.url, layout = pick(scene.layout), layouts = Object.keys(S.film.template.layouts || {});
  const note = plainField(`${base}/note`, `note-${id}`, `What happens in ${id}`, { rows: "2", placeholder: "What the viewer sees" }), say = narrationField(scene, `say-${id}`, { rows: "2", "aria-label": `Narration of ${id}`, placeholder: "What is said" });
  const state = voiceState(scene), fields = fieldsOf(layout, scene), length = resolve(`${base}/length`), draft = S.drafts.get(length.path), isVoice = !draft && length.value === "voice";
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
      state && h("p", { class: "mark", "data-kind": state[0] === "ok" ? "ok" : "warning" }, icon(state[0] === "ok" ? "ok" : "voice"), state[1], state[2] != null && h("span", { class: "soft num" }, `${state[0] === "ok" ? "" : "about "}${state[2].toFixed(1)} s`))),
    h("div", { class: "f texts" }, [...fields].filter(([, field]) => field.kind !== "path").map(([name, field]) => {
      if (field.kind === "rows") return rowsField(`${base}/fields/${name}`, name, field);
      const own = plainField(`${base}/fields/${name}`, `on-${id}-${name}`, `${nameOf(name)} of ${id}`, { rows: "1", placeholder: nameOf(name), title: nameOf(name) });
      return h("div", { key: name, class: "f" }, h("textarea", own.own), underField(`${base}/fields/${name}`, null, own.draft, own.own.id));
    }), ![...fields].some(([, field]) => field.kind !== "path") && h("p", { class: "soft" }, "This layout shows no text.")),
    h("div", { class: "f long" }, isVoice ? h("p", { class: "num" }, h("b", null, time ? `${time.seconds.toFixed(1)} s` : "–"), h("span", { class: "soft" }, " by voice"))
      : h("label", { class: "unit" }, h("input", { class: "num", inputmode: "decimal", "aria-label": `Length of ${id} in seconds`, value: String(draft ? draft.raw : length.value ?? ""), ...described(draft, `len-${id}`), oninput: e => type(length.path, e.target.value, { label: "Length", parse: number({ above: 0, what: "Write seconds above 0." }) }), onblur: () => S.drafts.has(length.path) && save(length.path) }), "s"),
      underField(`${base}/length`, null, draft, `len-${id}`),
      scene.voice && h("button", { class: "link", onclick: () => act(() => [{ op: "set", path: length.path, value: isVoice ? time?.seconds ?? 3 : "voice" }], "Change length") }, isVoice ? "Set seconds" : "Follow the voice")),
    h("div", { class: "do" }, iconButton("split", "Split at the cursor in the narration", { onpointerdown: e => e.preventDefault(), onclick: () => splitNarration(id) }), iconButton("copy", "Duplicate", { onclick: () => duplicate(id) }), iconButton("bin", "Delete scene", { onclick: () => remove(id) })),
    h("button", { class: "between", title: "Add a scene here", "aria-label": `Add a scene after ${id}`, onclick: () => insertScene(id) }, icon("plus")));
}
