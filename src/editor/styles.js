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
    own ? h("form", { class: "f", onsubmit: e => { e.preventDefault(); if (own.name.trim()) keepStyle(); } }, h("input", { id: "style-name", "aria-label": "Name of the style", placeholder: "Name", value: own.name, oninput: e => { own.name = e.target.value; own.fault = null; render(); } }), h("input", { "aria-label": "What it is like", placeholder: "What it is like, for you and the agent", value: own.about, oninput: e => { own.about = e.target.value; render(); } }), own.fault && h("p", { class: "fault", role: "alert" }, own.fault),
        h("div", { class: "acts" }, h("button", { class: "main", type: "submit", disabled: !own.name.trim() }, isThere ? "Replace" : "Save"), h("button", { type: "button", onclick: () => { S.newStyle = null; render(); } }, "Cancel")))
      : h("div", { class: "acts" }, h("button", { onclick: () => { S.newStyle = { name: "", about: "" }; render(); setTimeout(() => $("style-name")?.focus()); } }, icon("plus"), "Save the style of this film")));
}
