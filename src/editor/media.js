"use strict";

// ---------- Files: bringing them in, showing them, and dragging them into the film

async function readAssets() {
  try { S.assets = (await api("/api/assets")).assets; } catch { S.assets ??= []; }
  render();
}

/** Copies files into the project one after the other, and tells what each became. */
async function importFiles(files, where) {
  const queue = [...files].map(file => ({ id: Math.random(), name: file.name, file, size: file.size }));
  S.imports.push(...queue);
  if (!where && S.mode === "montage") S.side = "media";
  render();
  for (const entry of queue) {
    try {
      const answer = await fetch(`/api/import?name=${encodeURIComponent(entry.name)}`, { method: "POST", headers: { "content-type": "application/octet-stream" }, body: entry.file });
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
  const all = S.assets, usable = list(all).filter(asset => asset.kind !== "font"), text = JSON.stringify(S.film?.script ?? "");
  return [
    h("div", { key: "do", class: "mediabar" }, h("button", { class: "main", onclick: () => $("files").click() }, icon("plus"), "Import files"), h("span", { class: "soft" }, "or drop them anywhere")),
    S.imports.length > 0 && h("ul", { key: "coming", class: "coming", role: "status" }, S.imports.map(entry => h("li", { key: entry.id }, h("span", { class: "cut grow" }, entry.name), h("span", { class: "soft num" }, bytes(entry.size)), h("progress", { "aria-label": `Importing ${entry.name}` })))),
    all && !usable.length && !S.imports.length ? h("div", { key: "none", class: "none" }, h("p", null, "No pictures, videos or sounds yet."), h("p", { class: "soft" }, "Files you import are copied into the film's assets folder."))
      : h("div", { key: "list", class: "scroll media" }, KINDS.map(([kind, title]) => {
        const files = usable.filter(asset => groupOf(asset) === kind);
        return files.length > 0 && h("section", { key: kind }, h("h3", null, title), h("ul", { role: "list", class: kind === "sound" ? "sounds" : "grid" }, files.map(asset => viewAsset(asset, text.includes(JSON.stringify(asset.src).slice(1, -1))))));
      }), usable.length > 0 && h("p", { key: "how", class: "soft how" }, "Drag a file onto the picture or the timeline, or double click it to add it at the playhead.")),
  ];
}

function viewAsset(asset, isUsed) {
  const name = fileName(asset.src), url = asset.kind !== "sound" && thumbOf(asset.src, Math.min(1, (asset.seconds ?? 0) / 2), 240), isSound = asset.kind === "sound";
  const about = [asset.size?.join(" × "), lasting(asset.seconds), bytes(asset.bytes)].filter(Boolean).join(", ");
  return h("li", { key: asset.src }, h("div", {
    class: "asset", tabindex: "0", draggable: "true", role: "button", "aria-label": `${name}, ${about}. Press Enter to add it at the playhead.`, title: `${asset.src}\n${about}${isUsed ? "\nUsed in the film" : ""}`, "data-fresh": S.freshAsset === asset.src,
    ondragstart: e => { S.carry = asset; e.dataTransfer.effectAllowed = "copy"; e.dataTransfer.setData("text/x-agentframes", asset.src); },
    ondragend: endCarry, ondblclick: () => addAsset(asset), onkeydown: e => { if (e.key === "Enter") { e.preventDefault(); addAsset(asset); } },
  },
    isSound ? h("span", { class: "pic" }, viewWave(asset.src, 0, asset.seconds)) : h("span", { class: "pic", style: url ? `background-image:url(${url})` : null }, !url && icon(asset.kind === "video" ? "video" : "image"), asset.seconds != null && h("span", { class: "long num" }, lasting(asset.seconds))),
    h("span", { class: "fileline" }, h("span", { class: "cut grow", translate: "no" }, name), isUsed && h("span", { class: "used", title: "Used in the film" }, icon("ok")), isSound && h("span", { class: "soft num" }, lasting(asset.seconds)))),
    isSound && h("div", { class: "acts" }, h("button", { class: "link", onclick: () => addAsset(asset) }, "Add as sound"), sceneOf(S.sel) && h("button", { class: "link", title: `Use it as the narration of scene ${S.sel}`, onclick: () => setVoice(S.sel, asset) }, `Voice of ${cutText(S.sel, 12)}`)));
}

// ---------- Dropping: files of the media panel, and files from outside the browser

const isFiles = e => list([...(e.dataTransfer?.types ?? [])]).includes("Files");
function endCarry() { S.carry = S.spot = null; S.isDropping = false; render(); }

/** What the pointer would drop onto. */
function dropPlace(e, asset) {
  if (S.mode !== "montage" || !S.line) return null;
  if (asset?.kind === "join") { const near = cutNear(e.clientX, e.clientY); return near && { cut: near.cut, guide: near.at }; }
  const frame = $("frame").getBoundingClientRect();
  if (e.clientX >= frame.left && e.clientX <= frame.right && e.clientY >= frame.top && e.clientY <= frame.bottom) {
    if (asset?.kind === "sound") return { t: S.t };
    const { x, y } = inFilm(e), [w0, h0] = asset?.size ?? [16, 9], out = output(), scale = Math.min(out.w * 0.5 / w0, out.h * 0.6 / h0, asset?.size && asset.kind !== "svg" ? 1 : Infinity);
    return { t: S.t, x, y, box: { x: x - w0 * scale / 2, y: y - h0 * scale / 2, w: w0 * scale, h: h0 * scale } };
  }
  const spot = spotAt(e.clientX, e.clientY);
  if (!spot) return null;
  spot.t = clamp(spot.t + stick([spot.t], edges(), e).by, 0, total());
  return { ...spot, guide: spot.t };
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
  if (asset) return spot && addAsset(asset, spot);
  if (files.length) importFiles(files, spot);
});
