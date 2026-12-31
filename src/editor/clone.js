"use strict";

// ---------- The same person twice: a second take from the same tripod, laid over a clip or video so that nobody sees the seam

Object.assign(S, {
  /** What is being chosen for the video with this key: a file, the second at which it begins, and how both are joined. */
  cloning: null,
  /** What the last one came to, by the key of the video, until something else is done with it. */
  cloned: null,
});

/** Only what belongs to one scene has a place above it there. */
const canClone = item => item.kind === "clip" || item.kind === "element" && item.source === "scene" && barsTo(item).length === 1;
const CLONE_WAYS = [["auto", "Auto", "A soft seam where one fits between the people, or a cutout where they cross"], ["mask", "Seam", "A soft line or rectangle between the people"], ["cutout", "Cutout", "The person alone, without their shadow"]];

function viewClonePart(item, how) {
  if (!canClone(item) || !how.src) return null;
  const key = barKey(item), own = S.cloning?.key === key ? S.cloning : null, told = S.cloned?.key === key ? S.cloned.told : null;
  const videos = list(S.assets).filter(asset => asset.kind === "video").map(asset => asset.src), length = Math.max(0.1, how.stop - how.begin);
  // In the same file the person has gone on to another place after what is shown.
  const usual = src => { const end = (assetOf(src)?.seconds ?? 0) - 0.1, next = lastOf(how); return src === how.src && next + length * 0.5 < end ? next : 0; };
  const open = () => { S.cloned = null; S.cloning = { key, src: how.src, at: ms(usual(how.src)), by: "auto" }; render(); };
  const set = values => { Object.assign(own, values); render(); };
  return part("clone", "Clone", [
    !own && h("p", { key: "about", class: "soft" }, "The same person twice in one picture, from two takes with the camera on a tripod."),
    !own && h("div", { key: "open", class: "acts" }, h("button", { id: "clone-open", disabled: !!S.busy, onclick: open }, icon("plus"), "Clone: add another take")),
    own && viewCloneTake(item, own, videos.includes(own.src) ? videos : [own.src, ...videos], set, usual),
    told && viewCloned(told)]);
}
function viewCloneTake(item, own, videos, set, usual) {
  const asset = assetOf(own.src), most = Math.max(0.1, Math.floor((asset?.seconds ?? 0) * 100 - 10) / 100), key = `clone ${own.key}`, aspect = (asset?.size?.[0] ?? 16) / (asset?.size?.[1] ?? 9);
  wantFrame(key, own.src, own.at, false, false);
  const seen = seenOn(key, own.src), go = at => set({ at: ms(clamp(at, 0, most)) });
  return h("div", { key: "take", class: "clonetake", role: "group", "aria-label": "The second take" },
    choiceField("From the file", own.src, videos.map(src => [src, fileName(src)]), src => set({ src, at: ms(usual(src)) })),
    h("div", { key: "frame", id: "clone-stage", class: "stageframe", "data-kind": "face", role: "img", "aria-label": `Second ${own.at.toFixed(2)} of ${fileName(own.src)}`, style: `aspect-ratio:${aspect};max-width:${Math.round(260 * aspect)}px;${seen?.url ? `background-image:url(${seen.url})` : ""}` }, !seen && h("span", { class: "soft", role: "status" }, "Reading the frame…"), seen?.error && h("span", { class: "fault" }, seen.error)),
    h("label", { key: "at", class: "slide" }, h("span", null, "Begins at"), h("input", { id: "clone-at", type: "range", min: "0", max: String(most), step: "0.01", value: String(own.at), "aria-valuetext": `${own.at.toFixed(2)} s of the file`, oninput: e => go(Number(e.target.value)) }), h("b", { class: "num" }, `${own.at.toFixed(2)} s`)),
    h("p", { key: "hint", class: "soft" }, "The second at which the person stands somewhere else. It plays together with the start of this take."),
    switchField("Joined by", own.by, CLONE_WAYS, by => set({ by })),
    S.busy ? h("p", { key: "wait", class: "lookingat soft", role: "status" }, h("progress", { "aria-hidden": "true" }), "Comparing both takes…")
      : h("div", { key: "do", class: "acts" }, h("button", { id: "clone-add", class: "main", onclick: () => addTake(item, own) }, "Add the take"), h("button", { onclick: () => { S.cloning = null; render(); } }, "Cancel")));
}
function addTake(item, own) {
  return postChange("/api/clone", { scene: item.scene, video: item.id, src: own.src, in: own.at, by: own.by, output: S.out }, "Add another take").then(told => {
    if (!told) return;
    S.cloned = { key: own.key, told };
    if (told.written) { S.cloning = null; toast(`${told.clone.id} lies over ${item.id} now.`, undoStep(told.seq), "info"); }
    render();
  });
}
/** What was found, in words. */
function viewCloned(told) {
  if (!told.written) return told.findings.map((finding, n) => h("p", { key: `no${n}`, class: "lostnote", role: "alert" }, icon("warn"), h("span", null, `${nameOf(bare(finding.message)).trim()}. ${nameOf(finding.fix ?? "")}.`)));
  const { by, why, shift, light, id, camera } = told.clone, scene = told.clone.path.split("/")[2], there = resolve(`script/scenes/${scene}/camera`).value, canGoCloser = camera && !there;
  // The button does what this one says, and a camera that is there already is for the person to change.
  const notices = list(told.notices).filter(notice => !notice.startsWith("go a little closer"));
  if (camera && there) notices.push(JSON.stringify(there) === JSON.stringify(camera) ? "the scene's camera is closer now, so that the edge is not seen" : "the scene has a camera of its own: let it go a little closer");
  return h("div", { key: "told", class: "cloned", role: "status" }, h("p", null, `Take ${told.clone.take}, “${id}”, is joined by a ${by === "cutout" ? by : `soft ${by}`}: ${why}.`),
    h("p", { class: "soft" }, `${shift.most ? `It was moved by ${shift.most} pixels to fit.` : "The camera stood still."} ${light.corrected ? `Its light was up to ${light.difference} levels off and is corrected${light.changes ? ", with every moment on its own" : ""}.` : "The light is the same."}`),
    notices.map((notice, n) => h("p", { key: `n${n}`, class: "soft" }, `${notice[0].toUpperCase()}${notice.slice(1)}.`)),
    canGoCloser && h("button", { key: "closer", title: "The scene's camera goes closer to everything in it, so that this edge is not seen", onclick: () => setAt(`script/scenes/${scene}/camera`, camera, "Go a little closer") }, icon("camera"), "Go a little closer"));
}
