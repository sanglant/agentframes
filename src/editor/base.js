"use strict";

// ---------- A small renderer: descriptions of nodes in, the least change of the page out, so a focused field stays as it is.

const $ = id => document.getElementById(id);
const SVG = new Set(["svg", "use", "path", "polygon", "line", "circle"]);
const LIVE = new Set(["value", "checked", "disabled", "open", "indeterminate"]);
const h = (tag, props, ...kids) => ({ tag, props: props || {}, kids });
const icon = name => h("svg", { class: "i", "aria-hidden": "true" }, h("use", { href: "#i-" + name }));

function patch(parent, all) {
  const kids = all.flat(Infinity).filter(kid => kid != null && kid !== false && kid !== "");
  const keyed = new Map(), loose = [];
  for (const node of parent.childNodes) node.key != null ? keyed.set(node.key, node) : loose.push(node);
  const nodes = kids.map(kid => {
    const tag = typeof kid === "object" ? kid.tag : "#text";
    const key = kid.props?.key;
    let node = key != null ? keyed.get(key) : loose.find(node => node.kind === tag);
    if (node?.kind !== tag) node = null;
    if (key != null) node && keyed.delete(key); else node && loose.splice(loose.indexOf(node), 1);
    if (!node) {
      node = tag === "#text" ? document.createTextNode("") : SVG.has(tag) ? document.createElementNS("http://www.w3.org/2000/svg", tag) : document.createElement(tag);
      node.kind = tag;
      node.key = key;
      node.props = {};
    }
    return node;
  });
  for (const node of [...keyed.values(), ...loose]) node.remove();
  let place = parent.firstChild;
  nodes.forEach((node, i) => {
    if (node === place) place = place.nextSibling; else parent.insertBefore(node, place);
    const kid = kids[i];
    if (node.kind === "#text") { if (node.data !== String(kid)) node.data = kid; return; }
    if (!kid.props.raw) patch(node, kid.kids);
    for (const name of new Set([...Object.keys(node.props), ...Object.keys(kid.props)])) {
      const value = kid.props[name];
      if (name === "key" || name === "raw") continue;
      // No browser has a property for this one, so it needs a listener.
      if (name === "onfocusin") { if (value && !node.hearsFocus) { node.hearsFocus = true; node.addEventListener("focusin", e => node.props.onfocusin?.(e)); } }
      else if (name.startsWith("on")) node[name] = value || null;
      // What somebody is typing stays, unless the page has a new value for the field.
      else if (name === "value" && node === document.activeElement && value === node.props.value && node.kind !== "select") continue;
      // A choice that is being saved stays as the user made it.
      else if (LIVE.has(name)) { if (node[name] !== (value ?? "") && !(S.busy && value === node.props[name] && (node.kind === "select" || name === "checked"))) node[name] = value ?? ""; }
      else if (value === node.props[name]) continue;
      else if (value == null || value === false) node.removeAttribute(name);
      else node.setAttribute(name, value === true && !name.startsWith("aria-") && !name.startsWith("data-") ? "" : value);
    }
    node.props = kid.props;
  });
}

// ---------- State

/** The timeline takes two fifths of the window until someone resizes it. */
function clampHeight() { return Math.round(Math.min(Math.max(innerHeight * 0.415, 300), 560)); }

const S = {
  film: null, line: null, findings: [], changes: [], reach: 60, broken: null, offline: false,
  out: null, sel: null, t: 0, tab: "props", adding: false, drag: null, drop: null,
  mode: "montage", side: "scenes",
  /** What is selected besides the scene `sel`: `{kind, id, scene, source}`; `kind` is element, clip, voice or audio. */
  pick: null, inside: null, scope: "scene",
  boxes: { key: null, scene: null, all: [] },
  /** What a pointer is changing right now, or has just changed until the film with it has been read; what arrow keys are changing. */
  live: null, rest: null, move: null, trial: null, trialBend: null, trialEase: null, curve: null, ghost: null, spot: null, guides: [], writing: null, hover: null,
  /** Keyframes that are selected on the lanes; `anim` is there while changes on the picture become keyframes. */
  keys: new Set(), anim: null, pop: null, clip: null,
  /** The tool in the hand, what is being drawn with it, and the points of the pen. */
  tool: "select", drawing: null, pen: null,
  /** Widths that somebody gave the panels, whether they are hidden, and the search. */
  widths: null, isBare: false, find: null,
  /** Closed sections of the properties, and the look and moves that were copied. */
  shut: new Set(["file"]), copiedLook: null, copiedMove: null, speech: undefined,
  /** Open lanes by their layer, the graph, the work area, and the number that is dragged or typed. */
  openLanes: new Map(), graph: null, graphNow: null, graphFixed: null, area: null, scrub: null, editing: null,
  /** Layers that cannot be taken on the picture, open groups in the tree, and what is being renamed or dragged there. */
  locked: new Set(), openLayers: new Set(), renaming: null, layerDrop: null,
  /** The camera on the picture, `null` while all of it fits, and where the pointer is. */
  cam: null, over: null, space: null, isAlt: false,
  zoom: null, height: clampHeight(), isSnapping: true, view: { x: 0, y: 0, w: 1000 },
  assets: null, lacking: [], unusable: [], unlisted: 0, libraryAt: null, isOwnShelf: false, hearing: null, platforms: undefined, zonesOn: false, zonesOver: null, isOverZone: false, skills: undefined, skillOpen: null, skillSeen: null, styles: undefined, styleSaves: 0, newStyle: null, templates: undefined, newTemplate: null, styleTried: null, trialSound: null, soundOfFilm: "speech", suggestions: [], imports: [], carry: null, isDropping: false,
  drafts: new Map(), clash: null, busy: 0, own: new Set(), fresh: new Map(), blocked: new Set(),
  playing: false, wantPlay: false, loop: null, hold: false, previews: {}, playError: null,
  job: null, exportOf: "", scale: 1, exported: null, exportError: null, copied: false,
  /** What is selected besides `pick`, files chosen in the media panel and those its buttons are shown for, taps for markers, and whether changes stay in this output. */
  more: [], ghosts: null, band: null, files: [], filesFor: [], each: 3, taps: [], only: false,
  /** Notes to the agent, what is known about it, and the version of both; the note that is looked at, written, or changed. */
  notes: null, agent: null, notesKey: undefined, notesFault: null, note: null, noting: null, noteDrag: null, noteField: null,
  /** Texts for the agent that were not added or sent yet, answers that somebody has seen, and what is shown in full. */
  noteTexts: new Map(), sendText: "", sendTo: null, isSending: false, heard: {}, runSeen: null, oldNotes: new Set(), longTexts: new Set(), isAllAnswers: false,
  picture: { key: null, error: null, slow: false }, thumbs: new Map(), toasts: [],
};

const same = (a, b) => {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || !a || !b || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every(key => key in b && same(a[key], b[key]));
};
const isObject = value => !!value && typeof value === "object" && !Array.isArray(value);
const list = value => Array.isArray(value) ? value : [];
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
const quoted = (text, longest = 60) => `“${text.length > longest ? text.slice(0, longest - 1) + "…" : text}”`;
const clamp = (value, least, most) => Math.min(Math.max(value, least), Math.max(least, most));
const ms = seconds => Math.round(seconds * 1000) / 1000;
const px = value => Math.round(value * 10) / 10;
const fileName = src => String(src ?? "").replace(/^user:/, "").split("/").pop();
/** A path of this computer, which has `\\` on Windows and is otherwise compared and cut as text. */
const slashed = path => /^([A-Za-z]:|\\\\)/.test(path ?? "") ? path.replaceAll("\\", "/") : path;
const nameOf = name => name[0].toUpperCase() + name.slice(1).replace(/[_-]/g, " ");
const cutText = (text, longest) => text.length > longest ? text.slice(0, longest - 1) + "…" : text;

/** Follows a pointer from its press on: `move` once it has gone 3 pixels, then `end`, or `click` if it never did. A
 *  `scroller` moves on by itself while the pointer waits near one of its sides, which counts as distance. */
function follow(e, { move, end, click, cancel, scroller, isFree }) {
  if (e.button) return;
  const x = e.clientX, y = e.clientY;
  const left = scroller?.scrollLeft ?? 0, top = scroller?.scrollTop ?? 0;
  let isMoving = false, last = e;
  const held = () => ({ dx: last.clientX - x + (scroller?.scrollLeft ?? 0) - left, dy: last.clientY - y + (scroller?.scrollTop ?? 0) - top, e: last });
  const push = (value, from, to) => value < from + 28 ? -Math.min(24, (from + 28 - value) / 2) : value > to - 28 ? Math.min(24, (value - to + 28) / 2) : 0;
  const scroll = isMoving => {
    if (!S.isDragging) return;
    const box = scroller.getBoundingClientRect(), before = [scroller.scrollLeft, scroller.scrollTop];
    if (isMoving()) {
      scroller.scrollLeft += push(last.clientX, box.left + LABEL, box.right);
      if (Math.abs(last.clientY - y) > 12) scroller.scrollTop += push(last.clientY, box.top + 60, box.bottom);
      if (before[0] !== scroller.scrollLeft || before[1] !== scroller.scrollTop) move?.(held());
    }
    requestAnimationFrame(() => scroll(isMoving));
  };
  const moved = next => {
    last = next;
    if (!isMoving && Math.hypot(next.clientX - x, next.clientY - y) < 3) return;
    // A change that is still being saved would make this one start from old numbers, unless it `isFree` of them.
    if (!isMoving && S.busy && !isFree) return;
    isMoving = true;
    move?.(held());
  };
  const done = isKept => {
    removeEventListener("pointermove", moved);
    removeEventListener("pointerup", up);
    removeEventListener("pointercancel", stopped);
    removeEventListener("keydown", key, true);
    removeEventListener("keyup", key, true);
    document.documentElement.classList.remove("dragging");
    S.isDragging = false;
    if (!isKept) cancel?.(); else if (isMoving) end?.(held()); else click?.(last);
    render();
  };
  const up = next => { last = next; done(true); };
  const stopped = () => done(false);
  const key = e => {
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); done(false); }
    else if (["Shift", "Alt", "Control"].includes(e.key) && isMoving) { e.preventDefault(); last = { clientX: last.clientX, clientY: last.clientY, shiftKey: e.shiftKey, altKey: e.altKey, target: last.target }; move?.(held()); }
    // An undo or a delete under a pointer that is dragging would change what it holds, and its end would write the old state again.
    else if (e.type === "keydown" && isMoving) { e.preventDefault(); e.stopPropagation(); }
  };
  S.isDragging = true;
  gesture++;
  document.documentElement.classList.add("dragging");
  addEventListener("pointermove", moved);
  addEventListener("pointerup", up);
  addEventListener("pointercancel", stopped);
  addEventListener("keydown", key, true);
  addEventListener("keyup", key, true);
  if (scroller) scroll(() => isMoving);
}
