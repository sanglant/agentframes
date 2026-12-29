"use strict";

// ---------- The page

let isPlanned = false, isPainting = false;
function render() {
  if (isPlanned) return;
  isPlanned = true;
  queueMicrotask(() => { isPlanned = false; draw(); });
}
/** Only what follows a pointer or the time: the marks on the picture and the timeline, once per frame of the screen. */
function paint() {
  if (isPainting) return;
  isPainting = true;
  requestAnimationFrame(() => {
    isPainting = false;
    if (!S.film) return;
    patch($("marks"), viewMarks());
    if (S.mode === "montage") patch($("time"), viewTimeArea());
    if (S.pop) drawPop();
    if (S.side === "media") patch($("side"), viewSide());
  });
}
const viewTimeArea = () => [h("div", { key: "resize", class: "resize", role: "separator", "aria-orientation": "horizontal", title: "Drag to resize the timeline", onpointerdown: dragHeight }), h("div", { key: "transport", id: "transport" }, viewTransport()), ...viewTime()];

function draw() {
  const focused = document.activeElement, isScript = S.mode === "script";
  document.body.dataset.mode = S.mode;
  document.body.style.setProperty("--time", `${S.film ? fitHeight() : S.height}px`);
  // The page shows the change of a pointer until the server has drawn the film with it.
  if (S.ghosts?.isDone && !S.busy && S.film && S.picture.key === wantedPicture().key && S.boxes.key === wantedBoxes().key) S.ghosts = null;
  if (S.ghost?.isDone && !S.busy && S.film && S.picture.key === wantedPicture().key && S.boxes.key === wantedBoxes().key) S.ghost = null;
  patch($("bar"), viewBar());
  patch($("notices"), viewNotices());
  $("script").hidden = !isScript;
  for (const id of ["side", "stage", "panel", "time"]) $(id).hidden = isScript;
  if (isScript) patch($("script"), viewScript());
  else {
    patch($("side"), viewSide());
    patch($("over"), viewOver());
    patch($("marks"), viewMarks());
    patch($("tools"), viewToolbar());
    patch($("panel"), viewPanel());
    patch($("time"), viewTimeArea());
  }
  patch($("grips"), isScript ? [] : viewGrips());
  if ($("find").open) patch($("find"), viewFind());
  patch($("toasts"), S.toasts.map(({ text, action, id }) => h("div", { key: id, class: "toast" }, h("span", null, text),
    action && h("button", { onclick: () => { S.toasts = S.toasts.filter(other => other.id !== id); action[1](); render(); } }, action[0]))));
  if ($("export").open) patch($("export"), viewExport());
  drawPop();
  $("frame").dataset.anim = !!S.anim && !isScript && !S.playing;
  patch($("curtain"), S.isDropping ? [h("p", null, icon("image"), S.spot ? "Drop to import and place it here" : "Drop to import into the film")] : []);
  $("curtain").hidden = !S.isDropping;
  const out = output();
  if (out?.w) placeFrame();
  const isDrawn = S.playing ? !!S.run : S.hold && S.wasDrawn, isVideo = isDrawn || S.playing || S.hold && video.readyState > 1;
  $("cine").hidden = !isDrawn;
  video.hidden = !isVideo || isDrawn;
  $("sharp").hidden = isVideo || !S.isSharp || !scenes().length;
  spare.hidden = true;
  $("still").hidden = isVideo || !stillUrl || !scenes().length;
  $("still").alt = S.film ? `Picture at ${clock(S.t)}, scene ${sceneAt(S.t) ?? "none"}` : "";
  if (focused !== document.activeElement && focused?.isConnected && focused !== document.body) focused.focus();
  openWriting();
  if (S.shownScene !== S.sel) { S.shownScene = S.sel; document.querySelector(".scene[data-on=true]")?.scrollIntoView({ block: "nearest" }); }
  if (!CSS.supports("field-sizing", "content")) for (const area of document.querySelectorAll("textarea")) { area.style.height = "auto"; area.style.height = `${area.scrollHeight + 2}px`; }
  if (S.film) { document.title = `${folder()} – AgentFrames`; keepPlace(); }
}

function drawPop() {
  const view = S.pop ? viewPop() : null, own = $("pop");
  if (S.pop && !view) S.pop = null;
  own.hidden = !view;
  patch(own, view ?? []);
  if (!view) return;
  own.dataset.kind = S.pop.kind;
  // The window for a path lies over the list of scenes, so that the path itself stays in sight.
  own.style.left = S.pop.kind === "ease" ? "8px" : `${clamp(S.pop.x - own.offsetWidth / 2, 8, innerWidth - own.offsetWidth - 8)}px`;
  const above = S.pop.y - own.offsetHeight - 10;
  if (S.pop.kind === "menu") { own.style.left = `${Math.min(S.pop.x, innerWidth - own.offsetWidth - 8)}px`; own.style.top = `${Math.max(8, S.pop.y + own.offsetHeight > innerHeight - 8 ? S.pop.y - own.offsetHeight : S.pop.y)}px`; return; }
  if (S.pop.kind === "ease") { own.style.top = "48px"; return; }
  own.style.top = `${above >= 8 ? above : Math.min((S.pop.bottom ?? S.pop.y) + 10, Math.max(8, innerHeight - own.offsetHeight - 8))}px`;
}

const iconButton = (name, label, props) => h("button", { class: "icon bare", "aria-label": label, title: label, ...props }, icon(name));
const markOf = found => {
  const errors = found.filter(finding => finding.severity === "error").length, kind = errors ? "error" : "warning";
  return found.length ? { kind, n: errors || found.length, text: plural(errors || found.length, kind) } : null;
};

function viewBar() {
  if (!S.film) return [h("h1", null, "AgentFrames")];
  const drafts = [...S.drafts.values()], stuck = drafts.filter(draft => draft.state === "clash" || draft.problem);
  const state = S.offline ? ["No connection", "bad"] : stuck.length ? [`${stuck.length} not saved`, "bad"] : drafts.length || S.busy ? ["Saving…"] : ["Saved"];
  const all = steps(), last = nextUndo(all), again = nextRedo(all);
  const isExporting = S.job?.export, share = shareOf(S.job);
  return [
    h("h1", { class: "cut", title: S.film.dir, translate: "no" }, folder()),
    h("span", { class: "state soft", "data-kind": state[1], role: "status" }, state[0]),
    iconButton("undo", last ? `Undo: ${describe(last.root)}` : "Nothing of yours to undo", { disabled: !last || !!S.busy, onclick: undo }),
    iconButton("redo", again ? `Redo: ${describe(again.root)}` : "Nothing to redo", { disabled: !again || !!S.busy, onclick: redo }),
    h("span", { class: "grow" }),
    h("div", { class: "switch modes", role: "group", "aria-label": "View" }, [["script", "Script", "Write the film scene by scene (1)"], ["montage", "Montage", "Work on the picture and the timeline (2)"]].map(([id, name, title]) => h("button", { key: id, "aria-pressed": String(S.mode === id), title, onclick: () => setMode(id) }, name))),
    h("span", { class: "grow" }),
    S.film.outputs.length > 1 && h("label", null, h("span", { class: "soft" }, "Output"),
      h("select", { value: S.out, onchange: e => switchOutput(e.target.value) },
        S.film.outputs.map(out => h("option", { key: out.name, value: out.name }, out.w ? `${out.name}, ${out.w} × ${out.h}` : out.name)))),
    S.film.outputs.length > 1 && h("button", { class: "only", "aria-pressed": String(S.only), title: S.only ? `Changes stay in ${S.out}. Click to share them again.` : "Changes also reach outputs that share the value. Click to change only this one.", onclick: () => { S.only = !S.only; render(); } }, S.only ? `Only ${S.out}` : "Only this one"),
    h("button", { title: "Add a language or a format", onclick: e => openPop({ kind: "output" }, e.currentTarget.getBoundingClientRect()) }, icon("plus"), "Output"),
    iconButton("search", "Search for anything (Ctrl K)", { onclick: openFind }),
    iconButton("help", "Shortcuts (?)", { onclick: openHelp }),
    h("button", { class: "main", onclick: openExport }, isExporting ? `Exporting${share == null ? "…" : ` ${share}%`}` : "Export"),
  ];
}

function setMode(mode) {
  if (S.playing) stop();
  S.mode = mode;
  S.pick = S.inside = null;
  remember();
  render();
  wantPicture();
}

function switchOutput(name) {
  if (S.playing) stop();
  const inside = S.t - (timesOf(S.sel)?.start ?? 0);
  S.out = name;
  S.only = false;
  S.cam = null;
  S.wantPlay = false;
  const time = timesOf(S.sel);
  S.t = snap(time ? time.start + Math.min(inside, time.seconds) : S.t);
  S.playError = null;
  S.line = null;
  readLine(name).then(line => { if (S.out === name) S.line = line; render(); }, () => {});
  render();
  wantPicture();
}

function viewNotices() {
  const found = [];
  if (S.offline) found.push(h("div", { key: "offline", class: "notice", "data-kind": "bad" }, h("p", null, h("b", null, "The editor's server does not answer. "), "Start it again in the terminal with ", h("code", { class: "mono" }, `agentframes open ${S.film?.dir ?? ""}`), ". What you typed stays here and is saved then.")));
  else if (S.broken) found.push(h("div", { key: "broken", class: "notice", "data-kind": "bad" }, h("p", null, h("b", null, "The film's files cannot be read, so editing waits. "), S.broken)));
  if (S.clash) found.push(h("div", { key: "clash", class: "notice" },
    h("p", null, h("b", null, `${S.clash.label} was not done. `), `Someone else changed ${S.clash.paths.join(", ") || "the film"} at the same moment. You now see the newest film.`),
    h("button", { onclick: () => { const { make, label, after } = S.clash; act(make, label, after).then(land); } }, "Do it anyway"),
    h("button", { onclick: () => { S.clash = null; render(); } }, "Leave it")));
  for (const draft of S.drafts.values()) {
    if (draft.state !== "clash") continue;
    const scene = /^script\/scenes\/([^/]+)/.exec(draft.path)?.[1], isSeen = scene ? S.tab === "props" && scene === S.sel : S.tab === "styles";
    if (draft.isGone) found.push(h("div", { key: draft.path, class: "notice" },
      h("p", null, h("b", null, `${place(draft.path)} no longer exists. `), "Your text was not saved: ", h("q", null, plain(draft.raw))),
      h("button", { onclick: () => show("history") }, "Open history"),
      h("button", { onclick: () => useTheirs(draft.path) }, "Discard my text")));
    else if (!isSeen) found.push(h("div", { key: draft.path, class: "notice" },
      h("p", null, h("b", null, `${place(draft.path)} is not saved. `), "Someone else changed it while you were typing."),
      h("button", { onclick: () => scene ? (select(scene), show("props")) : show("styles") }, "Decide")));
  }
  return found;
}
const plain = value => Array.isArray(value) ? value.map(row => Object.values(row || {}).map(plain).join(", ")).join("\n") : isObject(value) ? String(pick(value) ?? JSON.stringify(value)) : String(value ?? "");

/** The left side: the scenes in their order, or the files to make them from. */
function viewSide() {
  if (!S.film) return [];
  const all = scenes();
  return [
    h("div", { key: "tabs", class: "tabs", role: "tablist" }, [["scenes", "Scenes"], ["layers", "Layers"], ["media", "Media"], ["joins", "Transitions"]].map(([id, name]) => h("button", { key: id, role: "tab", "aria-selected": String(S.side === id), onclick: () => { S.side = id; remember(); render(); } }, name))),
    ...(S.side === "media" ? viewMedia() : S.side === "joins" ? viewJoinSide() : S.side === "layers" ? viewLayers() : viewScenes()),
  ];
}

function viewScenes() {
  if (S.adding) return viewLayouts();
  const all = scenes();
  return [
    h("div", { key: "head", class: "mediabar" }, h("button", { id: "add", onclick: () => { S.adding = true; render(); setTimeout(() => document.querySelector(".layouts button")?.focus()); } }, icon("plus"), "Add scene")),
    all.length ? h("ol", { key: "list", class: "scroll", ondragleave: () => { S.drop = null; render(); } }, all.map((scene, i) => viewScene(scene, i, all)))
      : h("div", { key: "none", class: "none" }, h("p", null, "This film has no scenes yet."), h("p", { class: "soft" }, "Add one from a layout of the template.")),
  ];
}

function viewScene(scene, i, all) {
  const { id } = scene, isOn = id === S.sel, time = timesOf(id), mark = markOf(S.findings.filter(finding => finding.scene === id));
  const hasDraft = [...S.drafts.values()].some(draft => draft.path.startsWith(`script/scenes/${id}/`) && (draft.state === "clash" || draft.problem));
  const url = S.thumbs.get(`${S.out}/${id}`)?.url;
  const isAfter = e => { const box = e.currentTarget.getBoundingClientRect(); return e.clientY > box.top + box.height / 2; };
  return h("li", {
    key: id, class: "scene", "data-on": isOn, "data-out": !!time, "data-fresh": S.fresh.has(id), "data-drop": S.drop?.id === id ? S.drop.side : null, draggable: "true",
    ondragstart: e => { S.drag = id; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", id); },
    ondragend: () => { S.drag = S.drop = null; render(); },
    ondragover: e => { if (!S.drag) return; e.preventDefault(); S.drop = { id, side: isAfter(e) ? "after" : "before" }; render(); },
    ondrop: e => { e.preventDefault(); if (S.drag && S.drag !== id) { const before = isAfter(e) ? all[i + 1]?.id : id; if (before !== S.drag) move(S.drag, before); } S.drag = S.drop = null; render(); },
    onkeydown: e => {
      if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); e.stopPropagation(); step(id, e.key === "ArrowUp" ? -1 : 1); }
      else if (e.key === "Delete") { e.preventDefault(); remove(id); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "d") { e.preventDefault(); duplicate(id); }
      else if (!e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown") && e.target.classList.contains("pick")) {
        const next = all[i + (e.key === "ArrowUp" ? -1 : 1)];
        e.preventDefault();
        if (next) { select(next.id); setTimeout(() => document.querySelector(".scene[data-on=true] .pick")?.focus()); }
      }
    },
  },
    h("button", { class: "pick", "aria-current": isOn ? "true" : null, onclick: () => select(id) },
      h("span", { class: "soft num" }, i + 1),
      h("span", { class: "thumb", style: url ? `background-image:url(${url})` : null }),
      h("span", { class: "what" }, h("span", { class: "name cut", title: id, translate: "no" }, id),
        h("span", { class: "soft num cut" }, time ? `${+time.seconds.toFixed(2)} s, ${scene.layout}` : total() ? "Not in this output" : pick(scene.layout))),
      hasDraft ? h("span", { class: "mark", "data-kind": "error", title: "Has text that is not saved" }, icon("error"))
        : mark && h("span", { class: "mark", "data-kind": mark.kind, title: mark.text, "aria-label": mark.text }, icon(mark.kind === "error" ? "error" : "warn"))),
    isOn && h("div", { class: "do" },
      iconButton("up", "Move up (Alt+↑)", { disabled: i === 0, onclick: () => step(id, -1) }),
      iconButton("down", "Move down (Alt+↓)", { disabled: i === all.length - 1, onclick: () => step(id, 1) }),
      iconButton("copy", "Duplicate (Ctrl+D)", { onclick: () => duplicate(id) }),
      iconButton("bin", "Delete scene (Del)", { onclick: () => remove(id) })));
}

function viewLayouts() {
  const close = () => { S.adding = false; render(); setTimeout(() => $("add")?.focus()); };
  return [
    h("div", { key: "head", class: "head" }, h("h2", null, `New scene${sceneOf(S.sel) ? ` after ${S.sel}` : ""}`), iconButton("x", "Close", { onclick: close })),
    h("ul", { key: "layouts", class: "scroll layouts", onkeydown: e => { if (e.key === "Escape") { e.stopPropagation(); close(); } } }, viewSceneKinds(S.sel)),
  ];
}

function viewOver() {
  if (!S.film) return [h("div", { class: "blank" }, h("p", null, S.broken || S.offline ? "The film could not be opened." : "Opening the film…"))];
  if (!scenes().length) return [h("div", { class: "blank" }, h("p", null, "Nothing to show yet. Add the first scene to begin."), h("button", { class: "main", onclick: () => { S.adding = true; render(); } }, "Add scene"))];
  const problem = !total() ? errorsIn(S.out)[0]?.message ?? "This output has no scenes." : S.picture.error;
  if (problem && !S.playing) return [h("div", { class: "blank" }, h("p", null, h("b", null, "There is no picture. "), bare(problem)), S.findings.length > 0 && h("button", { onclick: () => show("problems") }, "Show problems"))];
  if (S.playing && !S.run && !(S.reel.to === Infinity ? isCurrent() : isFresh(S.reel))) return [h("span", { class: "badge", "data-kind": "warn" }, icon("warn"), "Outdated: the film has changed since")];
  if (S.wantPlay && S.isSlow) {
    return [h("span", { class: "badge", role: "status" }, "Rendering the next seconds…")];
  }
  return [viewAnimating(), viewZoom(), viewUnseen() ?? (S.picture.slow && h("span", { key: "slow", class: "badge" }, "Drawing…"))].filter(Boolean);
}

/** Says all the time that changes become keyframes, and where. */
function viewAnimating() {
  if (!S.anim || S.playing) return null;
  const item = S.pick?.kind === "element" ? S.pick : null;
  return h("span", { key: "anim", class: "badge act anim" }, icon("key"), item ? h("span", null, "Animating ", h("b", { translate: "no" }, item.id), `: a change here becomes a keyframe at ${short(S.t)}`) : "Animate is on. Select what should move.", h("button", { onclick: toggleAnimate }, "Done"));
}

// Nothing is done while clips and sound are prepared.
const shareOf = job => job?.total && job.done ? Math.min(100, Math.floor(job.done / job.total * 100)) : null;

// ---------- Export

function openExport() {
  if (!S.film) return;
  S.exportOf ||= S.out;
  $("export").showModal();
  render();
}
const isExporting = () => S.job?.export || waiting.some(job => job.export);

function viewExport() {
  const outs = S.film.outputs, wanted = outs.filter(out => S.exportOf === "all" || out.name === S.exportOf), errors = errorsIn(S.exportOf === "all" ? null : S.exportOf);
  const big = wanted.find(out => out.w), unsaved = [...S.drafts.values()].filter(draft => draft.state === "clash" || draft.problem).length;
  const close = () => $("export").close(), size = scale => big ? `${big.w * scale} × ${big.h * scale}` : `${scale} ×`;
  const head = h("div", { key: "top", class: "top" }, h("h2", null, "Export"), iconButton("x", "Close", { onclick: close }));
  if (isExporting()) {
    const share = shareOf(S.job), isWaiting = S.job && !S.job.export;
    return [h("div", { class: "sheet" }, head,
      h("div", { key: "busy", class: "f", role: "status" }, h("p", null, isWaiting ? "Waiting for the preview to finish…" : `${share == null ? "Preparing" : "Rendering"} ${S.job?.output && S.job.output !== "all" ? S.job.output : "the film"}${share == null ? "…" : `, ${share}%`}`),
        h("progress", { max: "100", value: share ?? undefined, "aria-label": "Export progress", ...(share == null && { key: "open" }) }),
        S.job?.export && h("p", { class: "soft num" }, `${Math.round((Date.now() - S.job.since) / 1000)} s so far. You can close this and keep editing; the export stays as it was when it started.`)))];
  }
  return [h("div", { class: "sheet" }, head,
    S.exported && h("div", { key: "done", class: "f" }, h("b", null, "Exported"),
      S.exported.films.map(film => h("div", { key: film.file, class: "f" }, h("p", { class: "path mono" }, film.file),
        h("div", { class: "acts" },
          h("button", { onclick: () => navigator.clipboard.writeText(film.file).then(() => { S.copied = film.file; render(); }, () => toast("The browser did not allow copying")) }, S.copied === film.file ? [icon("ok"), "Copied"] : "Copy path"),
          h("button", { onclick: () => open(`/films/out/${encodeURIComponent(film.output)}.mp4`, "_blank") }, icon("play"), "Watch")))),
      S.exported.revision !== S.film.revision && h("p", { style: "color:var(--warn)" }, "The film has changed since this export.")),
    S.exportError && h("div", { key: "failed", class: "f", role: "alert" }, h("b", { class: "fault" }, "The export did not work"),
      h("p", null, S.exportError.error === "invalid_film" ? plural(list(S.exportError.details).filter(finding => finding.severity === "error").length, "error") + " in the film." : S.exportError.message)),
    outs.length > 1 && h("div", { key: "which", class: "f" }, h("label", { for: "which" }, "Output"),
      h("select", { id: "which", value: S.exportOf, onchange: e => { S.exportOf = e.target.value; render(); } }, h("option", { key: "", value: "all" }, `All ${outs.length} outputs`), outs.map(out => h("option", { key: out.name, value: out.name }, out.name)))),
    h("fieldset", { key: "size" }, h("legend", null, "Size"), [1, 2].map(scale => h("label", { key: scale, class: "choice" },
      h("input", { type: "radio", name: "scale", checked: S.scale === scale, onchange: () => { S.scale = scale; render(); } }), h("span", { class: "num" }, size(scale)), scale === 2 && h("span", { class: "soft" }, "double, takes longer")))),
    errors.length > 0 && h("div", { key: "errors", class: "f" }, h("p", { class: "fault" }, `Fix ${plural(errors.length, "error")} before exporting.`)),
    voiceSums().missing + voiceSums().unchecked + voiceSums().near > 0 && h("div", { key: "voices", class: "f" }, h("b", null, "Voices and captions"), viewVoiceSums()),
    unsaved > 0 && h("p", { key: "unsaved", style: "color:var(--warn)" }, `${plural(unsaved, "change")} not saved yet will not be in the film.`),
    h("div", { key: "acts", class: "acts" },
      errors.length ? h("button", { class: "main", onclick: () => { close(); show("problems"); } }, "Show problems")
        : h("button", { class: "main", onclick: async () => { await flush(); Object.assign(S, { exported: null, exportError: null }); startRender({ export: true, output: S.exportOf, scale: S.scale }); } }, S.exported ? "Export again" : "Export"),
      h("button", { onclick: close }, "Close")))];
}

// ---------- Keys and start

const KEYS = [
  ["Film", [["Space", "Play or pause"], [", .", "One frame back or on"], ["← →", "The same, when nothing is selected"], ["Shift ← →", "One second back or on"], ["Home End", "Start or end of the film"], ["1 2", "Script or montage"], ["Ctrl K", "Search for anything"], ["Ctrl \\", "Hide or show the panels"]]],
  ["Editing", [["S", "Split at the playhead"], ["[ ]", "Start or end what is selected at the playhead"], ["Ctrl D", "Duplicate"], ["Del", "Delete"], ["Shift Del", "Delete and close the gap"], ["Ctrl C V", "Copy layers, paste them into the scene at the playhead"], ["Ctrl Alt C V", "Copy how a layer looks, give it to others"], ["Shift click", "Select several"], ["Ctrl Z", "Undo"], ["Ctrl Shift Z", "Redo"], ["Esc", "Leave a group, then select nothing"]]],
  ["Animation", [["A", "Animate on or off: changes on the picture become keyframes"], ["K", "Add a keyframe at the playhead"], ["Shift K", "To the next keyframe"], ["J", "To the keyframe before"], ["L", "Play the selected move or cut over and over"], ["U", "Show only what moves"], ["G", "Values and speed as curves"], ["Shift click", "Select several keyframes"], ["Ctrl C V", "Copy keyframes, put them at the playhead"], ["Del", "Delete the selected keyframes"]]],
  ["Picture", [["← ↑ → ↓", "Move by a pixel, with Shift by ten"], ["Shift drag", "Keep to one direction"], ["Shift resize", "Free the shape of a picture, keep that of a box"], ["Shift turn", "In steps of 15°"], ["Double click", "Write in a text, or open a group"], ["PgUp PgDn", "One layer forward or backward"], ["T R", "Add a text or a rectangle"], ["Ctrl wheel", "Zoom at the pointer"], ["Space drag", "Move the view (also with the wheel or the middle button)"], ["Shift 1", "Show the whole picture"], ["Shift 2", "Zoom to the selection"], ["Shift 0", "Show it at 100%"], ["Alt", "Show the distances to what the pointer is over"], ["Ctrl click", "Select the thing itself, inside its groups"], ["Ctrl A", "Select everything"], ["Ctrl G", "Group, with Shift take apart"], ["Ctrl Shift L H", "Lock, hide"]]],
  ["Timeline", [["N", "Snapping on or off"], ["Alt drag", "No snapping for this drag"], ["+ −", "Zoom what the pointer is over"], ["Ctrl wheel", "Zoom at the pointer"], ["\\", "Show the whole film"], ["Ctrl I", "Import files"], ["I O", "Begin or end the work area here; playing goes round in it"], ["X", "Take the work area away"], ["M", "Add a marker, also while playing"], ["Ctrl ← →", "To the marker before or after"]]],
];
function openHelp() {
  const close = () => $("help").close();
  patch($("help"), [h("div", { class: "sheet wide" }, h("div", { class: "top" }, h("h2", null, "Shortcuts"), iconButton("x", "Close", { onclick: close })),
    h("div", { class: "keys" }, KEYS.map(([title, keys]) => h("section", { key: title }, h("h3", null, title), h("dl", null, keys.map(([key, what]) => [h("dt", null, key.split(" ").map(one => h("kbd", null, one))), h("dd", null, what)]))))))]);
  $("help").showModal();
}

document.onkeydown = e => {
  const isTyping = e.target.closest("input:not([type=color], [type=radio], [type=checkbox], [type=range]), textarea"), isControl = !e.target.closest("#lanes") && e.target.closest("button, select, input, [role=tab], [role=button]");
  const mod = e.ctrlKey || e.metaKey, key = e.key.toLowerCase(), done = work => { e.preventDefault(); work(); };
  if (e.defaultPrevented || $("export").open || $("help").open || $("find").open || !S.film) return;
  if (mod && key === "k") return done(openFind);
  if (mod && e.key === "\\") return done(toggleBare);
  if (mod && key === "i" && !e.shiftKey) return done(() => { S.side = "media"; $("files").click(); render(); });
  if (mod && !isTyping && (key === "z" || key === "y")) return done(() => key === "y" || e.shiftKey ? redo() : undo());
  if (isTyping) return;
  if (e.key === "?") return done(openHelp);
  if (!mod && !e.altKey && (key === "1" || key === "2")) return done(() => setMode(key === "1" ? "script" : "montage"));
  if (S.mode === "script" || !total()) return;
  if (mod && key === "d") return done(() => copyItem());
  if (mod && e.altKey && ["c", "v"].includes(key)) return done(() => key === "c" ? copyLook() : pasteLook());
  if (mod && key === "a") return done(chooseAll);
  if (mod && key === "g") return done(e.shiftKey ? ungroupPicked : groupPicked);
  if (mod && e.shiftKey && key === "l" && allPicked().length) return done(() => toggleLock());
  if (mod && e.shiftKey && key === "h" && S.pick?.kind === "element") return done(() => toggleHidden(S.pick));
  if (mod && ["+", "=", "-"].includes(e.key)) return done(() => zoomView(camera().k * (e.key === "-" ? 1 / 1.4 : 1.4)));
  if (e.shiftKey && !mod && !e.altKey && ["Digit0", "Digit1", "Digit2"].includes(e.code)) return done({ Digit0: zoomFull, Digit1: zoomFit, Digit2: zoomToPick }[e.code]);
  if (mod && key === "c" && !String(getSelection()) && S.pick) return done(copyAny);
  if (mod && key === "v" && S.clip) return done(pasteAny);
  if (mod && (e.key === "ArrowLeft" || e.key === "ArrowRight")) return done(() => toMarker(e.key === "ArrowLeft" ? -1 : 1));
  if (mod || e.altKey) return;
  // Space plays when it is let go, unless it was held to drag the view.
  if (e.key === " " && !isControl) return done(() => { if (e.repeat || S.space) return; S.space = { isUsed: false }; document.documentElement.classList.add("spaced"); });
  if (e.target.closest("select, input")) return;
  const frame = 1 / fps(), arrow = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
  if (arrow && allPicked().length > 1) return done(() => { const boxes = freeOnes(pickedBoxes()), by = arrow.map(n => n * (e.shiftKey ? 10 : 1)); if (!S.busy) tryTo(() => shiftBoxes(boxes, boxes.map(() => ({ x: by[0], y: by[1] }))), "Move"); });
  if (arrow && S.pick?.kind === "element" && boxForPick()) return done(() => nudge(...arrow.map(n => n * (e.shiftKey ? 10 : 1))));
  if (arrow?.[0]) return done(() => seek(S.t + arrow[0] * (e.shiftKey ? 1 : frame), !!S.pick));
  if (e.repeat && !",.+-=".includes(e.key)) return;
  const does = {
    ",": () => seek(S.t - frame, !!S.pick), ".": () => seek(S.t + frame, !!S.pick), Home: () => seek(0, !!S.pick), End: () => seek(total(), !!S.pick),
    s: () => split(), n: () => { S.isSnapping = !S.isSnapping; remember(); toast(S.isSnapping ? "Snapping is on" : "Snapping is off", null, "snap"); }, t: () => addText(), r: () => addRect(), a: toggleAnimate, m: addMarker, u: showMoves, g: toggleGraph, i: () => areaHere("from"), o: () => areaHere("to"), x: () => setArea(null), l: loopMove, k: () => e.shiftKey ? toKey(1) : keyHere(), j: () => toKey(-1),
    "[": () => trimToPlayhead("from"), "]": () => trimToPlayhead("to"), Delete: () => e.shiftKey ? closeGap() : deleteItem(), Backspace: () => S.pick && deleteItem(),
    PageUp: () => S.pick?.kind === "element" && shiftLayer(S.pick, 1), PageDown: () => S.pick?.kind === "element" && shiftLayer(S.pick, -1),
    // Zooms what the pointer is over.
    ...Object.fromEntries([["+", 1.5], ["=", 1.5], ["-", 1 / 1.5]].map(([key, by]) => [key, () => S.over === "view" ? zoomView(camera().k * by) : setZoom(zoom() * by)])), "\\": () => { S.zoom = null; render(); },
    Escape: () => { if (S.pop) closePop(); else if (S.loop) stop(); else if (pickedKeys().size) S.keys = new Set(); else if (S.more.length) S.more = []; else if (S.inside) { const group = S.boxes.all.find(box => box.id === S.inside), up = group && parentOf(group); S.inside = up?.id ?? null; if (group) S.pick = itemOfBox(group); } else S.pick = null; render(); },
  };
  const work = does[e.key] ?? does[key];
  if (work) done(work);
};
document.addEventListener("keyup", e => {
  if (e.key !== " " || !S.space) return;
  const { isUsed } = S.space;
  S.space = null;
  document.documentElement.classList.remove("spaced");
  if (!isUsed) { e.preventDefault(); play(); }
});
addEventListener("beforeunload", e => { if (S.drafts.size || S.imports.length) e.preventDefault(); });

$("time").addEventListener("wheel", e => {
  if (!e.ctrlKey && !e.metaKey || !e.target.closest("#lanes")) return;
  e.preventDefault();
  setZoom(zoom() * Math.exp(-e.deltaY * 0.004), e.clientX);
}, { passive: false });
$("files").onchange = e => { const { files } = e.target; if (files.length) importFiles(files); e.target.value = ""; };

const watch = new ResizeObserver(() => { S.view.w = $("time").clientWidth || S.view.w; render(); wantPicture(); });
watch.observe($("view"));
watch.observe($("time"));

render();
serial(load).then(poll);
readAssets();
