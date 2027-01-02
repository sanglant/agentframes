"use strict";

// ---------- The person's own files for all films, what is written about files, and what an agent suggests of them

const isOwn = src => String(src ?? "").startsWith("user:");
const aboutText = about => about ? [about.text, about.use_when && `Use when: ${about.use_when}`, about.not_when && `Not when: ${about.not_when}`].filter(Boolean).join("\n\n") : "";

/** One sound of a file at a time, apart from the film. */
const hearing = new Audio();
function hearFile(src) {
  const isThis = S.hearing === src;
  hearing.pause();
  S.hearing = isThis ? null : src;
  if (!isThis) {
    if (S.playing) stop();
    hearing.src = `/films/asset/${encodeURIComponent(src)}`;
    hearing.play().catch(() => { if (S.hearing === src) { S.hearing = null; toast(`${fileName(src)} cannot be played here.`); render(); } });
  }
  render();
}
hearing.onended = () => { S.hearing = null; render(); };
const hearButton = (src, props) => iconButton(S.hearing === src ? "pause" : "play", S.hearing === src ? "Stop" : `Listen to ${fileName(src)}`, { ...props, onclick: () => hearFile(src) });

const openLibrary = () => api("/api/library", {}).catch(e => toast(`The folder cannot be opened: ${reason(e)}`));
function viewShelves(all) {
  const count = own => all.filter(asset => asset.kind !== "font" && isOwn(asset.src) === own).length, shelf = (own, name, title) => h("button", { key: name, title, "aria-pressed": String(S.isOwnShelf === own), onclick: () => { S.isOwnShelf = own; S.files = S.filesFor = []; render(); } }, name, h("span", { class: "soft num" }, count(own)));
  return h("div", { key: "shelf", class: "shelf" }, h("div", { class: "switch", role: "group", "aria-label": "Whose files" }, shelf(false, "This film", "Files in the film's folder"), shelf(true, "My library", "Your own files for all films. They stay out of every film's folder, so nobody passes them on by mistake")),
    S.isOwnShelf && iconButton("folder", `Open the folder${S.libraryAt ? `: ${S.libraryAt}` : ""}`, { onclick: openLibrary }));
}
/** What is missing or cannot be used, below the files of the library. */
function viewShelfTroubles() {
  if (!S.isOwnShelf) return null;
  return [S.lacking.length > 0 && h("section", { key: "missing" }, h("h3", null, "Described, but not there"), h("ul", { class: "lacking" }, S.lacking.map(({ src, about }) => h("li", { key: src }, h("b", { class: "cut", translate: "no" }, fileName(src)), about.text && h("span", { class: "soft" }, about.text))))),
    S.unlisted > 0 && h("p", { key: "more", class: "soft" }, `${plural(S.unlisted, "more file")} not shown: there are too many.`),
    S.unusable.length > 0 && h("section", { key: "refused" }, h("h3", null, "Give these another name"), h("ul", { class: "lacking" }, S.unusable.map(([src, why]) => h("li", { key: src }, h("b", { class: "cut", translate: "no" }, src.replace(/^user:/, "")), h("span", { class: "soft" }, why)))))];
}

// ---------- A description

async function openAbout(asset, e) {
  const rect = e.currentTarget.getBoundingClientRect();
  let text;
  try { text = (await api(`/api/describe?src=${encodeURIComponent(asset.src)}`)).text ?? ""; } catch (fault) { return toast(`${fileName(asset.src)}: ${reason(fault)}`); }
  openPop({ kind: "about", asset, own: readAbout(text) }, rect);
  setTimeout(() => $("about-text")?.focus());
}
/** The text of a description in its parts. What the page has no field for is kept as it is. */
function readAbout(text) {
  const parts = { text: "", use: "", not: "", role: "", hit: "", most: "", rest: [] }, lines = text.split("\n");
  if (lines[0] === "---") {
    const end = lines.indexOf("---", 1);
    for (const line of lines.splice(0, end + 1).slice(1, -1)) {
      const [, key, value] = /^(role|hit|most)\s*:\s*(.*)$/i.exec(line) ?? [];
      if (key) parts[key.toLowerCase()] = value.trim(); else parts.rest.push(line);
    }
  }
  let to = "text";
  for (const line of lines) {
    const heading = /^\s*#+\s*(use|not) when:?\s*$/i.exec(line);
    if (heading) to = heading[1].toLowerCase(); else parts[to] += `${line}\n`;
  }
  for (const key of ["text", "use", "not"]) parts[key] = parts[key].trim();
  return parts;
}
function textOfParts({ text, use, not, role, hit, most, rest }) {
  const values = [role && `role: ${role}`, hit && `hit: ${hit.replace(",", ".")}`, most && `most: ${most}`, ...rest].filter(Boolean);
  return [values.length && `---\n${values.join("\n")}\n---`, text.trim(), use.trim() && `## Use when\n${use.trim()}`, not.trim() && `## Not when\n${not.trim()}`].filter(Boolean).join("\n\n");
}
function viewAboutPop() {
  const { asset, own, fault } = S.pop, isSound = asset.kind === "sound", field = (key, label, more) => h("div", { key, class: "f" }, h("label", { for: `about-${key}` }, label), h("textarea", { id: `about-${key}`, rows: "2", value: own[key], oninput: e => { own[key] = e.target.value; render(); }, ...more }));
  const small = (key, label, title) => h("label", { key, title }, h("span", { class: "soft" }, label), h("input", { class: "num", inputmode: "decimal", value: own[key], oninput: e => { own[key] = e.target.value.trim(); render(); } }));
  const keep = async () => {
    try { await api("/api/describe", { src: asset.src, text: textOfParts(own) }); } catch (e) { if (S.pop?.own === own) { S.pop.fault = reason(e); render(); } return; }
    if (S.pop?.own === own) S.pop = null;
    await readAssets();
  };
  return [h("header", { key: "head", class: "pophead" }, h("b", { class: "cut", translate: "no" }, fileName(asset.src)), isSound && hearButton(asset.src), iconButton("x", "Close", { onclick: closePop })),
    h("p", { key: "why", class: "soft" }, "The agent reads this and suggests the file where it fits."),
    h("form", { key: "form", class: "aboutform", onsubmit: e => { e.preventDefault(); keep(); }, onkeydown: e => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); keep(); } } },
      field("text", "What it is", { placeholder: isSound ? "Short whoosh, dark" : "What can be seen" }), field("use", "Use when", { placeholder: isSound ? "A hard cut to a new topic" : "The product is named" }), field("not", "Not when", { placeholder: isSound ? "Someone is speaking" : "" }),
      isSound && h("div", { key: "sound", class: "aboutline" }, h("label", null, h("span", { class: "soft" }, "It is"), h("select", { value: own.role, onchange: e => { own.role = e.target.value; render(); } }, [["", "not said"], ["effect", "an effect"], ["music", "music"]].map(([value, name]) => h("option", { key: value, value }, name)))),
        small("hit", "Hits at", "The second of the sound that belongs on the cut. Without it, its loudest moment"), small("most", "At most", "How often one film may have it")),
      fault && h("p", { key: "fault", class: "fault", role: "alert" }, fault),
      h("div", { key: "do", class: "acts" }, h("button", { class: "main", type: "submit" }, "Save")))];
}

// ---------- Suggestions

const undecided = () => list(S.suggestions).filter(one => one.state === "waiting" && !one.gone);
/** Says what an agent has found, to somebody who does not see the script. */
function tellSuggested(before) {
  const fresh = before ? undecided().filter(one => !before.some(old => old.id === one.id)) : [];
  if (fresh.length && S.mode !== "script") toast(`The agent suggests ${fresh.length === 1 ? fileName(fresh[0].src) : `${fresh.length} files`}.`, ["Show", () => setMode("script")], "suggested");
}
async function takeOrLeave(one, what) {
  const told = await postChange("/api/suggestion", { id: one.id, do: what }, fileName(one.src));
  if (!told) return;
  S.suggestions = told.suggestions;
  render();
  if (what === "add") toast(`${fileName(one.src)} is in the film now, as ${told.added}.`, undoStep(told.seq), "info");
  if (what === "dismiss") toast(`${fileName(one.src)} will not be suggested there again.`, ["Undo", () => takeOrLeave(one, "wait")], "info");
}
/** What waits for a decision in a scene, or with `null` in the whole film. */
function viewSuggestions(scene) {
  const own = undecided().filter(one => (one.scene ?? null) === scene);
  return own.length > 0 && h("ul", { key: "suggested", class: "suggested", "aria-label": scene ? `Suggested for ${scene}` : "Suggested for the film" }, own.map(one => {
    const asset = assetOf(one.src), isSound = !!one.role, url = !isSound && asset && thumbOf(one.src, 0, 160);
    return h("li", { key: one.id }, isSound ? hearButton(one.src) : h("span", { class: "pic", style: url ? `background-image:url(${url})` : null }, !url && icon("image")),
      h("div", null, h("p", null, h("b", { translate: "no" }, fileName(one.src)), h("span", { class: "soft num" }, ` at ${one.from.toFixed(1)} s`)), h("p", { class: "said" }, one.text)),
      h("div", { class: "acts" }, h("button", { disabled: !!S.busy, onclick: () => takeOrLeave(one, "add") }, icon("plus"), "Add"), h("button", { class: "bare", disabled: !!S.busy, onclick: () => takeOrLeave(one, "dismiss") }, "Dismiss")));
  }));
}

// Another film, its agent or the person can change the library meanwhile, and no revision tells of it.
addEventListener("focus", () => { if (S.film && Date.now() - (S.assetsAt ?? 0) > 5000) readAssets(); });
