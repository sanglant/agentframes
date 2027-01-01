"use strict";

// ---------- Styles of the library: how a film can look and sound, tried on the picture before it is taken

/** The pointer no longer rests on a style once its list is gone. */
const forgetStyle = () => { if (S.styleTried && (S.tab !== "styles" || S.mode !== "montage")) { S.styleTried = null; if (!S.busy) endLive(false); } };
async function readStyles() { try { Object.assign(S, { styles: await api("/api/styles") }); } catch { S.styles ??= { styles: [] }; } render(); }
const styleOps = name => wish(`style|${S.film.revision}|${S.styleSaves}|${name}`, async () => (await api(`/api/style?name=${encodeURIComponent(name)}`)).ops);
/** The present moment as a small picture, drawn with a style. */
const styleShot = (name, ops) => ops && wish(`tile|style|${S.film.revision}|${S.styleSaves}|${S.out}|${S.t.toFixed(2)}|${name}`, async () => { const blob = await draftPicture(() => ({ output: S.out, t: S.t, w: 240, ops })); return blob && URL.createObjectURL(blob); });

function takeStyle(name) {
  // The picture stays until the server has drawn the film with it.
  S.styleTried = null;
  return postChange("/api/style", { name }, name).then(told => told && toast(`The film has the style ${name} now.`, undoStep(told.seq), "info"));
}
async function keepStyle() {
  const own = S.newStyle, name = own.name.trim(), isThere = list(S.styles?.styles).some(style => style.name.toLowerCase() === name.toLowerCase());
  try {
    S.styles = { ...S.styles, styles: (await api("/api/style", { do: "save", name, about: own.about, output: S.out, replace: isThere })).styles };
    S.newStyle = null;
    S.styleSaves++;
    toast(`${name} is in your library. Other films can take it here.`, null, "info");
  } catch (e) { own.fault = reason(e); }
  render();
}

/** Asks for the name under which something goes into the library, and what it is like. */
function keepForm(what, own, isThere, keep, cancel) {
  const type = (key, more) => h("input", { value: own[key], oninput: e => { own[key] = e.target.value; own.fault = null; render(); }, ...more });
  return h("form", { class: "f", onsubmit: e => { e.preventDefault(); if (own.name.trim() && !own.isKept) keep(); } },
    type("name", { id: `${what}-name`, "aria-label": `Name of the ${what}`, placeholder: "Name" }),
    type("about", { "aria-label": "What it is like", placeholder: "What it is like, for you and the agent" }),
    own.fault && h("p", { class: "fault", role: "alert" }, own.fault),
    h("div", { class: "acts" }, h("button", { class: "main", type: "submit", disabled: !own.name.trim() || !!own.isKept }, own.isKept ? "Saving…" : isThere ? "Replace" : "Save"), h("button", { type: "button", onclick: cancel }, "Cancel")));
}

function viewMyStyles() {
  if (S.styles === undefined) { S.styles = null; readStyles(); }
  const all = list(S.styles?.styles), own = S.newStyle, isThere = own && all.some(style => style.name.toLowerCase() === own.name.trim().toLowerCase());
  const row = ({ name, about, colors, trouble, sound }) => {
    const ops = trouble ? null : styleOps(name), isSame = ops && !ops.length, url = ops?.length ? styleShot(name, ops) : null, swatches = Object.values(colors ?? {}).filter(value => typeof value === "string").slice(0, 6);
    // A picture of the film that came meanwhile has taken its place.
    if (S.styleTried === name && ops?.length && !S.isLive && !S.busy) queueMicrotask(() => S.styleTried === name && !S.isLive && tryLive(() => ops));
    return h("li", { key: name, onpointerenter: () => { if (!ops?.length || S.busy) return; S.styleTried = name; tryLive(() => ops); }, onpointerleave: () => { S.styleTried = null; if (!S.busy) endLive(false); } },
      h("span", { class: "pic", style: url ? `background-image:url(${url})` : null }, !url && h("span", { class: "swatches" }, swatches.map((color, i) => h("i", { key: i, style: `background:${color}` })))),
      h("div", null, h("b", { class: "cut", translate: "no" }, name), h("p", { class: trouble ? "fault" : "soft" }, trouble ?? [about, sound && "with sound"].filter(Boolean).join(" · "))),
      isSame ? h("span", { class: "mark", "data-kind": "ok" }, icon("ok"), "In use") : !trouble && h("button", { disabled: !!S.busy || !ops, "aria-label": `Use the style ${name}`, onclick: () => takeStyle(name) }, "Use"));
  };
  return h("section", { key: "mine" }, h("h3", { class: "title" }, "My styles"),
    all.length ? h("ul", { class: "mystyles" }, all.map(row)) : h("p", { class: "soft" }, "A style keeps the colours, fonts, texts, motions and the sound of a film, for your other films."),
    own ? keepForm("style", own, isThere, keepStyle, () => { S.newStyle = null; render(); })
      : h("div", { class: "acts" }, h("button", { onclick: () => { S.newStyle = { name: "", about: "" }; render(); setTimeout(() => $("style-name")?.focus()); } }, icon("plus"), "Save the style of this film")));
}

// ---------- Templates of the library: whole films from which others begin

async function readTemplates() { try { Object.assign(S, { templates: await api("/api/templates") }); } catch { S.templates ??= { templates: [] }; } render(); }
const isTemplate = name => list(S.templates?.templates).some(one => one.name.toLowerCase() === name.trim().toLowerCase());
async function keepTemplate() {
  const own = S.newTemplate, name = own.name.trim();
  own.isKept = true;
  render();
  try {
    const told = await api("/api/template", { name, about: own.about, replace: isTemplate(name) }), left = list(told.left_out?.elements).length + list(told.left_out?.audio).length;
    S.newTemplate = null;
    await readTemplates();
    toast([`${told.name} is in your library.`, left && `${left} layers and sounds that belong to moments of this film are not in it.`, told.before && "The one before is kept in the folder templates/.before."].filter(Boolean).join(" "), null, "info");
  } catch (e) { own.fault = reason(e); }
  own.isKept = false;
  render();
}

function viewTemplates() {
  if (S.templates === undefined) { S.templates = null; readTemplates(); }
  const all = list(S.templates?.templates), own = S.newTemplate;
  const row = ({ name, about, colors, trouble, formats }) => h("li", { key: name },
    h("span", { class: "pic" }, h("span", { class: "swatches" }, Object.values(colors ?? {}).filter(value => typeof value === "string").slice(0, 6).map((color, i) => h("i", { key: i, style: `background:${color}` })))),
    h("div", null, h("b", { class: "cut", translate: "no" }, name), h("p", { class: trouble ? "fault" : "soft" }, trouble ?? [about, list(formats).join(", ")].filter(Boolean).join(" · "))));
  return h("section", { key: "templates" }, h("h3", { class: "title" }, "My templates"),
    all.length > 0 && h("ul", { class: "mystyles" }, all.map(row)),
    h("p", { class: "soft" }, all.length ? "A new film begins from one when you ask your agent for it, or with agentframes new <folder> --template <name>." : "A template keeps the whole frame of a film, with its layouts, logo and music, for new films that should look alike."),
    own ? keepForm("template", own, isTemplate(own.name), keepTemplate, () => { S.newTemplate = null; render(); })
      : h("div", { class: "acts" }, h("button", { onclick: () => { S.newTemplate = { name: "", about: "" }; render(); setTimeout(() => $("template-name")?.focus()); } }, icon("plus"), "Save this film as a template")));
}
