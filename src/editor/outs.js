"use strict";

// ---------- Outputs: new languages and formats, and which of them share a value

const SIZES = [["tall", "Vertical 9:16", 1080, 1920], ["square", "Square 1:1", 1080, 1080], ["portrait", "Portrait 4:5", 1080, 1350], ["wide", "Wide 16:9", 1920, 1080]];
const TONGUES = [["en", "English"], ["de", "Deutsch"], ["es", "Español"], ["fr", "Français"], ["it", "Italiano"], ["pl", "Polski"], ["pt", "Português"], ["nl", "Nederlands"], ["cs", "Čeština"], ["uk", "Українська"], ["ja", "日本語"], ["zh", "中文"]];

/** The other outputs that a change of these properties reaches, as things are set now. */
function reachOf(item, props) {
  const out = output(), { base, over } = homeOf(item), path = over && S.scope === "scene" ? over : base, found = new Set();
  if (S.only) return [];
  for (const prop of props) {
    const whole = go(`${path}/${prop}`, true).value;
    for (const other of S.film.outputs) {
      if (other === out || item.scene && !S.film.scenes.find(scene => scene.id === item.scene)?.times?.[other.name]) continue;
      if ((PER_FORMAT.has(prop) || prop === "motion") && other.format !== out.format) continue;
      if (!isChoice(whole) || chosenKey(whole, other) === chosenKey(whole, out)) found.add(other.name);
    }
  }
  return [...found];
}
/** For the words beside the pointer: where else this lands. */
const alsoIn = (item, props) => { const all = S.film.outputs.length > 1 ? reachOf(item, props) : []; return !all.length ? "" : all.length > 2 ? `, also in ${all.length} other outputs` : `, also in ${all.join(" and ")}`; };
/** The key of exactly this output in a choice. */
const ownKey = out => dimensions().filter(([, names]) => names.length > 1).map(([kind]) => out[kind]).filter(Boolean).join("+");

function viewReach(item) {
  if (S.film.outputs.length < 2) return null;
  const all = reachOf(item, ["x", "y"]);
  if (!all.length && !S.only) return null;
  return h("p", { key: "reach", class: "note", "data-kind": S.only ? "only" : null }, S.only ? `Changes stay in ${S.out}. ` : all.length ? `Moving it also moves it in ${all.join(", ")}. ` : `Its place is its own in ${S.out}. `,
    h("button", { class: "link", onclick: () => { S.only = !S.only; render(); } }, S.only ? "Share changes again" : `Change only ${S.out}`));
}

/** A change that the server works out itself. */
async function postChange(path, body, label, after) {
  S.busy++;
  render();
  await flush();
  return serial(async () => {
    try {
      const told = await api(path, body);
      if (told.seq != null) S.own.add(told.seq);
      S.landing = after && (() => after(told));
      await load();
      return told;
    } catch (e) {
      if (e.isOffline) S.offline = true; else toast(`${label}: ${reason(e)}`);
    } finally {
      S.busy--;
      if (!S.busy) S.live = S.rest?.live ?? null;
      render();
      wantPicture();
    }
  });
}
function addOutput(path, body, name) {
  const before = new Set(S.film.outputs.map(out => out.name)), isLanguage = path.endsWith("language");
  S.pop = null;
  return postChange(path, body, "Add an output").then(told => {
    if (!told) return;
    const added = S.film.outputs.filter(out => !before.has(out.name)).map(out => out.name);
    if (added.length) switchOutput(added.find(own => own.includes(output().format) && isLanguage) ?? added.find(own => own.includes(output().language)) ?? added[0]);
    const voices = isLanguage ? voiceSums().missing : 0;
    toast(isLanguage ? `Added ${name}. Its texts are copies for now: translate them in the script.${voices ? ` ${plural(voices, "voice")} to record.` : ""}` : `Added ${name}. Everything has a first place in it; look through the scenes and move what does not fit.`, undoStep(told.seq));
  });
}

function viewOutputPop() {
  const out = output(), formatsNow = list(S.film.script.formats), own = S.newOut ??= { name: "", w: "1080", h: "1080", language: "" };
  const has = (w, high) => formatsNow.some(format => format.w === w && format.h === high), free = name => freeId(name, new Set(formatsNow.map(format => format.name).concat(list(S.film.script.languages))));
  const size = value => /^\d+$/.test(value) && value >= 64 && value <= 7680 && value % 2 === 0, isFine = size(own.w) && size(own.h) && !has(Number(own.w), Number(own.h)), code = own.language.trim().toLowerCase(), isCode = /^[\p{L}][\p{L}\p{N}_]*$/u.test(code) && !list(S.film.script.languages).includes(code);
  const field = (key, label, props) => h("label", null, h("span", { class: "soft" }, label), h("input", { value: own[key], oninput: e => { own[key] = e.target.value; render(); }, ...props }));
  return [h("header", { key: "head", class: "pophead" }, h("b", null, "New output"), iconButton("x", "Close", { onclick: closePop })),
    h("section", { key: "format", class: "f" }, h("h3", { class: "lab" }, "In another shape", h("span", { class: "soft" }, ` arranged from ${out.format}`)), h("div", { class: "shapes" }, SIZES.filter(([, , w, high]) => !has(w, high)).map(([name, label, w, high]) => h("button", { key: name, title: `${w} × ${high}`, onclick: () => addOutput("/api/format", { name: free(name), w, h: high, from: out.format }, label) },
        h("i", { style: `aspect-ratio:${w}/${high};${w > high ? "width:34px" : "height:34px"}` }), h("span", null, label)))),
      h("div", { class: "own" }, field("w", "Width", { inputmode: "numeric", class: "num" }), field("h", "Height", { inputmode: "numeric", class: "num" }), h("button", { disabled: !isFine, title: isFine ? "" : "Even numbers of pixels from 64 to 7680 that the film does not have yet", onclick: () => addOutput("/api/format", { name: free(`f${own.w}x${own.h}`), w: Number(own.w), h: Number(own.h), from: out.format }, `${own.w} × ${own.h}`) }, "Add"))),
    h("section", { key: "platform", class: "f" }, h("h3", { class: "lab" }, "For an app", h("span", { class: "soft" }, " upright, clear of its buttons")), viewPlatformShapes()),
    h("section", { key: "language", class: "f" }, h("h3", { class: "lab" }, "In another language", h("span", { class: "soft" }, ` copied from ${out.language}`)), h("div", { class: "tongues" }, TONGUES.filter(([code]) => !list(S.film.script.languages).includes(code)).map(([code, label]) => h("button", { key: code, title: `Adds the language ${code}`, onclick: () => addOutput("/api/language", { name: code, from: out.language }, label) }, label))),
      h("div", { class: "own" }, field("language", "Another, by its code", { placeholder: "sv", spellcheck: "false" }), h("button", { disabled: !isCode, onclick: () => addOutput("/api/language", { name: code, from: out.language }, code) }, "Add")))];
}
