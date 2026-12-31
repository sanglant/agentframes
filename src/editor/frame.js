"use strict";

// ---------- The frame of the editor: panels that can be made wider, and one search for everything it can do

const WIDTHS = { side: [248, 180, 460], panel: [308, 260, 520], label: [244, 150, 460] };
function setWidth(name, value) {
  const [, least, most] = WIDTHS[name];
  S.widths = { ...S.widths, [name]: Math.round(clamp(value, least, Math.min(most, innerWidth * 0.4))) };
  applyWidths();
  render();
}
function applyWidths() {
  const style = document.body.style, of = name => S.widths?.[name] ?? WIDTHS[name][0];
  LABEL = of("label");
  style.setProperty("--side", S.isBare ? "0px" : `${of("side")}px`);
  style.setProperty("--panel-w", S.isBare ? "0px" : `${of("panel")}px`);
  style.setProperty("--label", `${LABEL}px`);
}
/** An edge between two parts that can be dragged, moved with the arrow keys, and set back by a double click. */
function gripProps(name, sign, label) {
  const now = () => S.widths?.[name] ?? WIDTHS[name][0];
  return {
    class: `vgrip g-${name}`, role: "separator", tabindex: "0", "aria-orientation": "vertical", "aria-label": label, "aria-valuenow": String(now()), title: `${label}. Double click sets it back.`,
    onpointerdown: e => { if (e.button) return; e.preventDefault(); e.stopPropagation(); const start = now(); follow(e, { move: ({ dx }) => setWidth(name, start + dx * sign), click: () => { if (S.lastGrip && e.timeStamp - S.lastGrip < 500) { setWidth(name, WIDTHS[name][0]); remember(); } S.lastGrip = e.timeStamp; }, end: () => { remember(); wantPicture(); }, cancel: () => setWidth(name, start) }); },
    onkeydown: e => { const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (!by) return; e.preventDefault(); e.stopPropagation(); setWidth(name, now() + by * sign * 16); remember(); },
  };
}
const viewGrips = () => S.isBare ? [] : [h("div", { key: "left", ...gripProps("side", 1, "Width of the left panel") }), h("div", { key: "right", ...gripProps("panel", -1, "Width of the properties") })];
/** Only the picture and the timeline. */
function toggleBare() {
  S.isBare = !S.isBare;
  applyWidths();
  render();
  S.toasts = S.toasts.filter(other => other.about !== "bare");
  if (S.isBare) toast("The panels are hidden. Ctrl \\ brings them back.", ["Show them", toggleBare], "bare");
}

// ---------- Search: every command, scene, layer, output and file by its name

function commands() {
  const item = S.pick?.kind === "element" ? S.pick : null, isMontage = S.mode === "montage", all = [], add = (group, name, work, keys, isOn = true) => isOn && all.push({ group, name, work, keys });
  add("Film", S.playing ? "Pause" : "Play", play, "Space", isMontage);
  add("Film", "Play the selected move in a loop", loopMove, "Shift Space", isMontage);
  add("Film", "Write the script", () => setMode("script"), "1", !isMontage === false);
  add("Film", "Work on the montage", () => setMode("montage"), "2", !isMontage);
  add("Film", "Export the film", openExport);
  add("Film", "Add a language or a format", () => { const button = document.querySelector('#bar button[title^="Add a language"]'); openPop({ kind: "output" }, button.getBoundingClientRect()); });
  add("Film", "Undo", undo, "Ctrl Z");
  add("Film", "Redo", redo, "Ctrl Shift Z");
  add("Film", "Go to the start", () => seek(0), "Home", isMontage);
  add("Add", "Text", () => addText(), "T", isMontage);
  add("Add", "Rectangle", () => addRect(), "R", isMontage);
  add("Add", "Captions", addCaptions, null, isMontage);
  add("Add", "Effect over a part of the film…", openLayerGallery, "E", isMontage && !!S.line);
  add("Add", "Import files", () => { S.side = "media"; $("files").click(); render(); }, "Ctrl I");
  add("Add", "Marker at the playhead", addMarker, "M", isMontage);
  add("Add", "Camera: go closer from the playhead on", () => beginAim(sceneNow()), null, isMontage && !!S.line);
  for (const tool of TOOLS) if (tool && (HAS_SHAPES || ["select", "hand", "text", "rect"].includes(tool[0]))) add("Tool", tool[1], () => setTool(tool[0]), tool[2], isMontage);
  add("Agent", "Send the notes to the agent", () => { S.mode === "script" || showNotes(); sendNotes(); }, null, !!targetNow() && toSend().length + typedNotes().length > 0 && S.agent.run?.state !== "running");
  for (const thing of THINGS()) add("Insert", thing.name, () => insertThing(thing), null, isMontage);
  for (const [kind, name] of SCENE_KINDS()) add("Add", `Scene: ${name}`, () => insertScene(S.sel ?? scenes().at(-1)?.id, kind));
  add("Edit", "Split at the playhead", () => split(), "S", isMontage);
  add("Edit", "Duplicate", () => copyItem(), "Ctrl D", isMontage);
  add("Edit", "Delete", () => deleteItem(), "Del", isMontage);
  add("Edit", "Delete and close the gap", () => closeGap(), "Shift Del", isMontage && ["clip", "element"].includes(S.pick?.kind));
  if (item) {
    add("Layer", "Let the camera go to it", () => addView(item.scene, { look_at: item.id }), null, isMontage && !!viewCameraHint(item));
    add("Layer", S.anim ? "Stop animating" : "Animate", toggleAnimate, "A"); add("Layer", "Add a keyframe", () => keyHere(), "K"); add("Layer", "Ready-made entrances: letters, words, lines, one after the other", () => openEntrances(item), null, !!hasParts(item)); add("Layer", "Group", groupPicked, "Ctrl G"); add("Layer", "Take the group apart", ungroupPicked, "Ctrl Shift G", read(item, "kind") === "group");
    add("Layer", "Bring forward", () => shiftLayer(item, 1), "PgUp"); add("Layer", "Send backward", () => shiftLayer(item, -1), "PgDn"); add("Layer", isLocked(item) ? "Unlock" : "Lock", () => toggleLock(), "Ctrl Shift L"); add("Layer", read(item, "hidden") === true ? "Show" : "Hide", () => toggleHidden(item), "Ctrl Shift H");
    add("Layer", "Copy the look", () => copyLook(), "Ctrl Alt C"); add("Layer", "Paste the look", () => pasteLook(), "Ctrl Alt V", !!S.copiedLook); add("Layer", "Take to the next scene", () => takeAlong(item), null, !!item.scene);
    if (allPicked().length === 2) add("Layer", "Use the upper one as the mask", maskPicked);
    if (canHaveEffects(item)) { add("Layer", "Add an effect…", () => openGallery("effects", item)); add("Layer", "Blend…", () => openGallery("blend", item)); for (const spec of kitOf("effects")) add("Effect", kitName(spec.name), () => { S.tab = "props"; addEffect(item, spec.name); }); }
    for (const [line, name] of LINES) add("Layer", `Align: ${name}`, () => alignTo(line));
  }
  if (!item && isMontage && S.line) for (const spec of kitOf("effects")) add("Effect", kitName(spec.name), () => addLayer(spec.name, fxPlan({ to: "film", span: "part" })));
  if (S.pick?.kind === "cut" && isMontage) for (const spec of kindsFor(S.pick)) add("Transition", kitName(spec.name), () => setJoin(S.pick, { kind: spec.name }));
  add("View", "Whole picture", zoomFit, "Shift 1", isMontage); add("View", "Zoom to the selection", zoomToPick, "Shift 2", isMontage && !!item); add("View", "Picture at 100%", zoomFull, "Shift 0", isMontage);
  add("View", S.graph ? "Close the graph" : "Graph of values and speed", toggleGraph, "G", isMontage); add("View", "Show only what moves", showMoves, "U", isMontage); add("View", "Whole film on the timeline", () => { S.zoom = null; render(); }, "\\", isMontage);
  add("View", S.isSnapping ? "Turn snapping off" : "Turn snapping on", () => { S.isSnapping = !S.isSnapping; remember(); render(); }, "N", isMontage); add("View", S.isBare ? "Show the panels" : "Hide the panels", toggleBare, "Ctrl \\", isMontage);
  add("View", "Start the work area here", () => areaHere("from"), "Shift I", isMontage); add("View", "End the work area here", () => areaHere("to"), "Shift O", isMontage); add("View", "Take the work area away", () => setArea(null), "X", isMontage && !!S.area);
  for (const [id, name] of [["scenes", "Scenes"], ["layers", "Layers"], ["insert", "Insert"], ["media", "Media"]]) add("Open", name, () => { S.mode = "montage"; S.isBare = false; applyWidths(); S.side = id; remember(); });
  for (const [id, name] of TABS) add("Open", name, () => { S.mode = "montage"; S.isBare = false; applyWidths(); show(id); });
  add("Open", "Shortcuts", openHelp, "?");
  for (const scene of scenes()) add("Scene", scene.id, () => { S.mode = "montage"; select(scene.id, true); });
  if (isMontage && S.line) {
    const { film, scene } = treeOf(sceneNow()), each = node => { if (!node.isRow) add("Layer here", `${node.item.id}${node.text ? ` “${cutText(node.text, 40)}”` : ""}`, () => { S.inside = barsTo(node.item).at(-2)?.id ?? null; choose(node.item, { isKept: true }); }); node.kids.forEach(each); };
    [...film, ...scene].forEach(each);
  }
  for (const out of S.film.outputs) if (out.name !== S.out) add("Output", out.name, () => switchOutput(out.name));
  for (const asset of list(S.assets)) if (asset.kind !== "font") add("File", fileName(asset.src), () => { S.mode = "montage"; addAsset(asset); }, null);
  return all;
}
/** Commands whose name has all words, those that begin with them first. */
function found(text) {
  const words = text.toLowerCase().trim().split(/\s+/).filter(Boolean), rank = ({ group, name }) => { const own = name.toLowerCase(), all = `${own} ${group.toLowerCase()}`; if (!words.every(word => all.includes(word))) return -1; return (own.startsWith(words[0] ?? "") ? 4 : 0) + (own.split(/[\s-]+/).some(part => part.startsWith(words[0] ?? "")) ? 2 : 0) + (words.every(word => own.includes(word)) ? 1 : 0); };
  return commands().map((command, i) => ({ command, i, rank: rank(command) })).filter(({ rank }) => rank >= 0).sort((a, b) => words.length ? b.rank - a.rank || a.i - b.i : a.i - b.i).slice(0, 60).map(({ command }) => command);
}
function openFind() {
  S.pop = null;
  S.find = { text: "", n: 0 };
  $("find").showModal();
  render();
  setTimeout(() => $("find-text")?.focus());
}
function viewFind() {
  if (!S.find) return [];
  const all = found(S.find.text), n = S.find.n = clamp(S.find.n, 0, Math.max(0, all.length - 1)), close = () => $("find").close(), run = command => { close(); command.work(); render(); };
  let group = null;
  return [h("input", { key: "text", id: "find-text", value: S.find.text, placeholder: "Search for anything: split, scene, layer, file…", role: "combobox", "aria-expanded": "true", "aria-controls": "find-list", "aria-activedescendant": all.length ? `find-${n}` : null, autocomplete: "off", spellcheck: "false", "aria-label": "Search for a command",
    oninput: e => { S.find = { text: e.target.value, n: 0 }; render(); }, onkeydown: e => { const by = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (by) { e.preventDefault(); S.find.n = (n + by + all.length) % Math.max(1, all.length); render(); setTimeout(() => $(`find-${S.find.n}`)?.scrollIntoView({ block: "nearest" })); } else if (e.key === "Enter") { e.preventDefault(); if (all[n]) run(all[n]); } } }),
    h("ul", { key: "list", id: "find-list", role: "listbox", "aria-label": "Found" }, all.map((command, i) => { const isNew = !S.find.text && command.group !== group; group = command.group; return [isNew && h("li", { key: `g-${command.group}-${i}`, class: "findgroup", role: "presentation" }, command.group), h("li", { key: `${command.group}/${command.name}/${i}`, id: `find-${i}`, role: "option", "aria-selected": String(i === n), onpointermove: () => { if (S.find.n !== i) { S.find.n = i; render(); } }, onclick: () => run(command) }, h("span", { class: "grow cut" }, command.name), S.find.text && h("span", { class: "soft" }, command.group), command.keys && h("span", { class: "keys-of" }, command.keys.split(" ").map(key => h("kbd", null, key))))]; }),
      !all.length && h("li", { key: "none", class: "none" }, "Nothing has that name."))];
}
