"use strict";

// ---------- Files: bringing them in, showing them, and dragging them into the film

async function readAssets() {
  S.assetsAt = Date.now();
  try {
    const { assets, missing, refused, more, library } = await api("/api/assets");
    Object.assign(S, { assets, lacking: list(missing).filter(one => isOwn(one.src)), unusable: list(refused), unlisted: more ?? 0, libraryAt: library });
  } catch { S.assets ??= []; }
  render();
}

/** Copies files into the project one after the other, and tells what each became. */
async function importFiles(files, where) {
  const isForAll = !where && S.isOwnShelf && S.side === "media", queue = [...files].map(file => ({ id: Math.random(), name: file.name, file, size: file.size }));
  S.imports.push(...queue);
  if (!where && S.mode === "montage") S.side = "media";
  render();
  for (const entry of queue) {
    try {
      const answer = await fetch(`/api/import?name=${encodeURIComponent(entry.name)}${isForAll ? "&user=1" : ""}`, { method: "POST", headers: { "content-type": "application/octet-stream" }, body: entry.file });
      const told = await answer.json();
      if (!answer.ok) throw new Error(told.message || told.error);
      await readAssets();
      S.freshAsset = told.src;
      if (where) await addAsset(told, where); else toast(`Imported ${fileName(told.src)}`, ["Add at the playhead", () => addAsset(told)]);
    } catch (e) {
      toast(`${entry.name} was not imported: ${e.message}`);
    }
    S.imports = S.imports.filter(other => other !== entry);
    render();
  }
}

const KINDS = [["video", "Videos"], ["image", "Pictures"], ["sound", "Sounds"]];
const groupOf = asset => asset.kind === "svg" ? "image" : asset.kind;
const bytes = n => n > 1e9 ? `${(n / 1e9).toFixed(1)} GB` : n > 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1e3))} kB`;
const lasting = seconds => seconds == null ? "" : seconds < 60 ? `${seconds.toFixed(1)} s` : `${Math.floor(seconds / 60)}:${String(Math.round(seconds % 60)).padStart(2, "0")}`;

function viewMedia() {
  const all = S.assets, usable = list(all).filter(asset => asset.kind !== "font" && isOwn(asset.src) === S.isOwnShelf), text = JSON.stringify(S.film?.script ?? "");
  return [
    h("div", { key: "do", class: "mediabar" }, h("button", { class: "main", onclick: () => $("files").click() }, icon("plus"), "Import files"), h("span", { class: "soft" }, "or drop them anywhere")),
    all && viewShelves(all),
    S.imports.length > 0 && h("ul", { key: "coming", class: "coming", role: "status" }, S.imports.map(entry => h("li", { key: entry.id }, h("span", { class: "cut grow" }, entry.name), h("span", { class: "soft num" }, bytes(entry.size)), h("progress", { "aria-label": `Importing ${entry.name}` })))),
    !all ? h("p", { key: "reading", class: "none soft", role: "status" }, "Reading the files…") : !usable.length && !S.imports.length && !(S.isOwnShelf && (S.lacking.length || S.unusable.length)) ? h("div", { key: "none", class: "none" }, h("p", null, "No pictures, videos or sounds yet."), h("p", { class: "soft" }, S.isOwnShelf ? "Put files here that all your films may use, such as sounds you bought. A film only names them: they are not copied into its folder, so they are not passed on with it." : "Files you import are copied into the film's assets folder."))
      : h("div", { key: "list", class: "scroll media" }, KINDS.map(([kind, title]) => {
        const files = usable.filter(asset => groupOf(asset) === kind);
        return files.length > 0 && h("section", { key: kind }, h("h3", null, title), h("ul", { role: "list", class: kind === "sound" ? "sounds" : "grid" }, files.map(asset => viewAsset(asset, text.includes(JSON.stringify(asset.src).slice(1, -1))))));
      }), viewShelfTroubles(), usable.length > 0 && h("p", { key: "how", class: "soft how" }, "Drag a file onto the picture or the timeline, or double click it to add it at the playhead. Ctrl click selects several, to make scenes of them.")),
    S.filesFor.some(src => ["image", "svg", "video"].includes(assetOf(src)?.kind)) && viewFileActs(),
  ];
}

let filesTimer = 0;
/** The buttons for the selected files come and go once a double click is over, or its second half would meet something else. */
function chooseFiles(files) {
  S.files = files;
  clearTimeout(filesTimer);
  filesTimer = setTimeout(() => { S.filesFor = S.files; render(); }, 500);
  render();
}

/** Scenes from the files that are selected, in the order they were selected. */
function viewFileActs() {
  const n = S.files.filter(src => assetOf(src) && assetOf(src).kind !== "sound").length, hasStills = S.filesFor.some(src => ["image", "svg"].includes(assetOf(src)?.kind));
  return h("div", { key: "acts", class: "fileacts" }, h("b", null, n ? `${plural(n, "file")} selected` : "No picture or video selected"),
    hasStills && h("div", { class: "pair" }, h("label", null, h("span", { class: "soft" }, "Seconds each"), h("input", { class: "num", inputmode: "decimal", value: String(S.each), onchange: e => { const value = Number(e.target.value.replace(",", ".")); if (value > 0 && value < 600) S.each = value; e.target.value = String(S.each); } })),
      h("label", null, h("span", { class: "soft" }, "Pictures"), h("select", { value: S.isFull === false ? "fit" : "fill", onchange: e => { S.isFull = e.target.value === "fill"; render(); } }, h("option", { value: "fill" }, "Fill"), h("option", { value: "fit" }, "Whole")))),
    h("button", { class: "main", disabled: !n, onclick: () => addAsScenes(S.isFull !== false) }, icon("scenes"), n < 2 ? "Add as a scene" : `Add as ${n} scenes`));
}

function viewAsset(asset, isUsed) {
  const name = fileName(asset.src), url = asset.kind !== "sound" && thumbOf(asset.src, Math.min(1, (asset.seconds ?? 0) / 2), 240), isSound = asset.kind === "sound";
  const about = [asset.size?.join(" × "), lasting(asset.seconds), bytes(asset.bytes)].filter(Boolean).join(", ");
  return h("li", { key: asset.src }, h("div", {
    class: "asset", tabindex: "0", draggable: "true", role: "button", "aria-label": `${name}, ${about}. Press Enter to add it at the playhead.`, title: [asset.src, about, isUsed && "Used in the film", aboutText(asset.about)].filter(Boolean).join("\n"), "data-fresh": S.freshAsset === asset.src,
    ondragstart: e => { S.carry = asset; e.dataTransfer.effectAllowed = "copy"; e.dataTransfer.setData("text/x-agentframes", asset.src); },
    onclick: e => { const isIn = S.files.includes(asset.src); chooseFiles(e.ctrlKey || e.metaKey || e.shiftKey ? isIn ? S.files.filter(src => src !== asset.src) : [...S.files, asset.src] : isIn && S.files.length === 1 ? [] : [asset.src]); }, "aria-pressed": String(S.files.includes(asset.src)), "data-n": S.files.length > 1 && S.files.includes(asset.src) ? S.files.indexOf(asset.src) + 1 : null,
    ondragend: endCarry, ondblclick: () => { chooseFiles([]); addAsset(asset); }, onkeydown: e => { if (e.key === "Enter") { e.preventDefault(); addAsset(asset); } },
  },
    isSound ? h("span", { class: "pic" }, viewWave(asset.src, 0, asset.seconds)) : h("span", { class: "pic", style: url ? `background-image:url(${url})` : null }, !url && icon(asset.kind === "video" ? "video" : "image"), asset.seconds != null && h("span", { class: "long num" }, lasting(asset.seconds))),
    h("span", { class: "fileline" }, h("span", { class: "cut grow", translate: "no" }, name), isUsed && h("span", { class: "used", title: "Used in the film" }, icon("ok")), isSound && h("span", { class: "soft num" }, lasting(asset.seconds)))),
    h("button", { class: "describe link", "data-on": !!asset.about, title: asset.about?.trouble ?? (aboutText(asset.about) || "Tell the agent what this is and when to suggest it"), onclick: e => openAbout(asset, e) }, asset.about?.trouble ? "The description cannot be read" : asset.about ? cutText(asset.about.text || asset.about.use_when || "Described", 60) : "Describe"),
    isSound && h("div", { class: "acts" }, hearButton(asset.src), h("button", { class: "link", onclick: () => addAsset(asset) }, "Add as sound"), sceneOf(S.sel) && h("button", { class: "link", title: `Use it as the narration of scene ${S.sel}`, onclick: () => setVoice(S.sel, asset) }, `Voice of ${cutText(S.sel, 12)}`)));
}

// ---------- Dropping: files of the media panel, and files from outside the browser

const isFiles = e => list([...(e.dataTransfer?.types ?? [])]).includes("Files");
function endCarry() { S.carry = S.spot = null; S.isDropping = false; render(); }

/** Where something will be once it is dropped: its time, and whether the scene or the film has it. */
function landing(asset, spot) {
  const home = lineSceneAt(Math.min(spot.t, total() - 0.5 / fps())), t = onFrame(spot.t), isFilm = spot.section === "film", to = end => asset?.seconds != null ? Math.min(end, t + asset.seconds) : end, span = (from, to) => `${short(from)} – ${short(to)}`;
  if (!home) return {};
  if (asset?.kind === "sound") return spot.section === "voice" ? { bar: { from: home.from, to: Math.min(home.to, home.from + asset.seconds) }, label: `The voice of ${home.id}` } : { bar: { from: t, to: Math.min(total(), t + (asset.seconds ?? 1)) }, label: `${asset.seconds > 20 ? "Music" : "An effect"} from ${short(t)}` };
  if (spot.section === "scenes" && (!asset || asset.kind === "video")) return { bar: { from: home.from, to: home.to }, label: `The recording of ${home.id}` };
  if (spot.section === "clips" && asset?.kind === "video") return { bar: { from: t, to: to(home.to) }, label: `A clip in ${home.id}` };
  if (["voice", "audio", "clips"].includes(spot.section) && asset?.kind !== "thing") return { label: "Drop it on the layers above" };
  const end = isFilm ? asset?.seconds != null ? to(total()) : Math.min(total(), t + 4) : to(home.to);
  return { scene: home.id, bar: { from: t, to: end }, label: `${isFilm ? "Over the film" : `In scene ${home.id}`}, ${span(t, end)}` };
}

/** What the pointer would drop onto. */
function dropPlace(e, asset) {
  if (S.mode !== "montage" || !S.line) return null;
  if (asset?.kind === "join") { const near = cutNear(e.clientX, e.clientY); return near && { cut: near.cut, guide: near.at }; }
  const frame = $("frame").getBoundingClientRect();
  if (e.clientX >= frame.left && e.clientX <= frame.right && e.clientY >= frame.top && e.clientY <= frame.bottom) {
    if (asset?.kind === "sound") return { t: S.t };
    const { x, y } = inFilm(e), [w0, h0] = asset?.size ?? [16, 9], out = output(), scale = asset?.kind === "thing" ? 1 : Math.min(out.w * 0.5 / w0, out.h * 0.6 / h0, asset?.size && asset.kind !== "svg" ? 1 : Infinity);
    return { t: S.t, x, y, box: { x: x - w0 * scale / 2, y: y - h0 * scale / 2, w: w0 * scale, h: h0 * scale }, at: { x: e.clientX, y: e.clientY }, label: asset?.kind === "video" && isWaiting(sceneAt(S.t)) ? `The recording of ${sceneAt(S.t)}` : `In scene ${sceneAt(S.t)}, from ${short(S.t)}` };
  }
  const under = spotAt(e.clientX, e.clientY);
  if (!under) return null;
  // The scene is the one at the moment that it sticks to, not the one below the pointer.
  const t = clamp(under.t + stick([under.t], edges(), e).by, 0, total()), spot = { ...spotAt(e.clientX, e.clientY, Math.min(t, total() - 0.5 / fps())), t, guide: t, at: { x: e.clientX, y: e.clientY } };
  return { ...spot, ...landing(asset, spot) };
}

document.addEventListener("dragover", e => {
  if (!S.carry && !isFiles(e)) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = "copy";
  S.isDropping = isFiles(e);
  S.spot = dropPlace(e, S.carry);
  render();
});
document.addEventListener("dragleave", e => { if (!e.relatedTarget && (S.carry || isFiles(e))) { S.spot = null; S.isDropping = false; render(); } });
document.addEventListener("drop", e => {
  if (!S.carry && !isFiles(e)) return;
  e.preventDefault();
  const asset = S.carry, spot = dropPlace(e, asset), files = [...e.dataTransfer.files];
  endCarry();
  if (asset?.kind === "join") return spot ? setJoin(spot.cut, asset.join) : toast("Drop it on a cut: the mark between two scenes, or between two clips.");
  if (asset?.kind === "thing") return spot && insertThing(asset.thing, spot);
  if (asset) return spot && addAsset(asset, spot);
  if (files.length) importFiles(files, spot);
});
