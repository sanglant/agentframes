"use strict";

// ---------- Effects, blend modes, masks and motion blur. What there is and which values it takes comes from the server's
// table alone (`GET /api/effects`), so a new effect needs nothing here.

Object.assign(S, {
  /** Effects that are open in the properties, by element and id; the one that was used last; one that is renamed or dragged. */
  fxOpen: new Map(), fxActive: null, fxRenaming: null, fxDrag: null,
});

const kitOf = kind => list(S.kit?.[kind]);
/** A name of the table in the spelling of the page. */
const kitName = name => nameOf(name).replace(/\b([Cc])olor/g, "$1olour").replace(/\b([Gg])ray/g, "$1rey");
const effectSpec = kind => kitOf("effects").find(spec => spec.name === kind);
/** Reads the table, unless another part of the page does. */
async function readTable() {
  if (S.kit !== undefined) return;
  S.kit = null;
  try { S.kit = await api("/api/effects"); } catch { setTimeout(() => { if (!S.kit) { S.kit = undefined; readTable(); } }, 3000); }
  render();
}
setTimeout(readTable);

// ---------- Any value of the table, as a control. `how` says where it is kept: `key`, `path(name)`, `get(name)`,
// `ops(name, value)` and, if it can have keyframes, `track(name)` with `item`.

/** How a number is shown: a share as per cent, and with as many digits as make a difference. */
function wayOf({ usual, least, most, unit, isPart }) {
  const isShare = isPart || !unit && least >= -1 && most <= 1, range = most - least;
  return { factor: isShare ? 100 : 1, unit: isShare ? "%" : unit, digits: isShare ? 0 : unit === "°" ? 0 : range > 100 && Math.abs(usual) >= 3 || range > 1000 ? 0 : range > 20 ? 1 : 2 };
}
/** What a slider goes through. A value without a real end, such as an angle, gets the part that one would want; typing goes further. */
function slideOf({ usual, least, most, unit, soft }, now) {
  let [from, to] = soft ?? [least, most];
  if (!soft && unit === "°" && most - least > 720) [from, to] = usual > 0 ? [0, 360] : [-180, 180];
  else if (!soft && most - least > 20000) { const far = unit === "px" ? Math.round((output()?.w ?? 1920) / 2) : 10; [from, to] = [Math.max(least, usual - far), Math.min(most, usual + far)]; }
  else if (!soft && !unit && least < -1 && most - least > 4) [from, to] = [Math.max(least, usual - 3), Math.min(most, usual + 3)];
  from = Math.min(from, now); to = Math.max(to, now);
  // Small values need more room than large ones: the usual one stands at a third.
  const share = (usual - from) / (to - from), bend = from < 0 ? 1 : share <= 0 ? to - from > 10 ? 2 : 1 : clamp(Math.log(share) / Math.log(0.35), 1, 4);
  return { at: value => clamp((value - from) / (to - from), 0, 1) ** (1 / bend), value: share => from + (to - from) * share ** bend, step: (to - from) / 100 };
}

function numberControl(param, how) {
  const { name, usual, least, most, about } = param, { factor, unit, digits } = wayOf(param), label = param.label ?? kitName(name), key = `${how.key}/${name}`, path = how.path(name), id = `fx-${key}`, draft = S.drafts.get(path);
  const round = shown => +shown.toFixed(digits), now = S.scrub?.key === key ? S.scrub.value : draft && draft.value !== INVALID && draft.value !== undefined ? draft.value : how.get(name), reach = slideOf(param, now), ops = value => how.ops(name, value);
  const wrong = () => new Error(`Write a number from ${round(least * factor)} to ${round(most * factor)}.`), kept = shown => clamp(+(shown / factor).toFixed(5), least, most);
  const parse = raw => { const text = String(raw).trim().replace(",", "."); if (!text) return undefined; let n; try { n = sumOf(text, now * factor) / factor; } catch { throw wrong(); } if (n < least - 1e-6 || n > most + 1e-6) throw wrong(); return kept(n * factor); };
  const how_ = { label, parse, ops, look: () => how.get(name) }, live = value => { S.scrub = { key, value }; tryLive(() => ops(value)); render(); }, set = value => Promise.resolve(act(() => ops(value), `Change ${label.toLowerCase()}`)).then(() => { S.scrub = null; render(); });
  const isOpen = draft?.problem && /[-+*/(.,]\s*$/.test(String(draft.raw)) && document.activeElement?.id === id;
  const nudge = e => {
    const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
    if (!by || e.altKey || e.target.type !== "range" && /Left|Right/.test(e.key)) return;
    e.preventDefault();
    const step = Math.max(10 ** -digits, round(reach.step * factor)) * (e.shiftKey ? 10 : 1);
    type(path, String(round(clamp(now * factor + by * step, least * factor, most * factor))), how_);
  };
  return h("div", { key: name, class: "fxrow", title: S.isDragging ? null : `${label}: ${about}` },
    h("label", { for: id, class: "drag cut", onpointerdown: e => { if (e.button) return; document.activeElement?.blur?.(); dragNumber(e, { value: round(now * factor), step: Math.max(10 ** -digits, round(reach.step * factor / 2)), digits, least: least * factor, most: most * factor, live: shown => live(kept(shown)), commit: shown => act(() => ops(kept(shown)), `Change ${label.toLowerCase()}`), click: () => $(id)?.select() }); } }, label),
    h("input", { type: "range", min: "0", max: "1", step: "0.001", tabindex: "-1", "aria-hidden": "true", value: reach.at(now).toFixed(3), oninput: e => live(kept(round(reach.value(Number(e.target.value)) * factor))), onchange: e => set(kept(round(reach.value(Number(e.target.value)) * factor))), onkeydown: nudge, ondblclick: () => set(undefined) }),
    h("span", { class: "unit" }, h("input", { id, class: "num", inputmode: "decimal", autocomplete: "off", "aria-label": `${label}${how.of ? ` of ${how.of}` : ""}`, value: draft && S.scrub?.key !== key ? String(draft.raw) : String(round(now * factor)), ...described(isOpen ? null : draft, id), oninput: e => type(path, e.target.value, how_), onblur: () => S.drafts.has(path) && save(path), onkeydown: e => e.key === "Enter" ? e.target.blur() : nudge(e) }), unit && h("span", null, unit)),
    how.track && keyButton(how.item, how.track(name)), !isOpen && draft?.problem && underField(null, null, draft, id));
}
const SIGNS = { left: "←", right: "→", up: "↑", down: "↓" };
function paramControl(param, how) {
  const { name, takes, about, words } = param, label = kitName(name), set = value => act(() => how.ops(name, value), `Change ${label.toLowerCase()}`);
  if (takes === "number") return numberControl(param, how);
  if (takes === "color") return h("div", { key: name, class: "fxline", title: `${label}: ${about}` }, colorButton(label, { get: () => how.get(name), make: value => how.ops(name, value) }), how.track && keyButton(how.item, how.track(name)));
  if (takes === "switch") return h("div", { key: name, class: "fxline", title: about }, check(label, how.get(name) === true, isOn => set(isOn)));
  if (list(words).every(word => word in SIGNS)) return h("div", { key: name, class: "ways", role: "group", "aria-label": label, title: about }, h("span", null, label), words.map(word => h("button", { key: word, class: "icon", "aria-pressed": String(how.get(name) === word), "aria-label": `${label}: ${word}`, title: nameOf(word), onclick: () => set(word) }, SIGNS[word])));
  return h("div", { key: name, class: "fxline", title: about }, choiceField(label, how.get(name), list(words).map(word => [word, kitName(word)]), set, { id: `fx-${how.key}/${name}` }));
}
const paramControls = (spec, how) => list(spec?.params).map(param => paramControl(param, how));

// ---------- Keyframes of a value

/** The keyframes of one track in seconds of the film, with the entry of `motion` that each stands in. */
function fxKeys(item, track) {
  const raw = list(read(item, "motion"));
  return motionModel(item).entries.flatMap((own, i) => own.from == null ? [] : list(pick(raw[i]?.tracks)?.[track]).map(([t, v, ease]) => ({ i, at: own.from + t * own.stretch, v, ease }))).sort((a, b) => a.at - b.at);
}
/** The motion without the keyframes of an effect, or with them under its new name; a copy gets the same ones. `null` if nothing
 *  has to change. */
const motionAfter = (item, id, next, isCopy) => motionWith(list(read(item, "motion")), id, next, isCopy);
function motionWith(motion, id, next, isCopy) {
  if (!motion.some(entry => Object.keys(pick(entry.tracks) ?? {}).some(track => track.startsWith(`${id}.`)))) return null;
  const renamed = tracks => Object.fromEntries(Object.entries(tracks).flatMap(([track, keys]) => !track.startsWith(`${id}.`) ? [[track, keys]] : next ? [...(isCopy ? [[track, keys]] : []), [`${next}${track.slice(id.length)}`, keys]] : []));
  const all = structuredClone(motion).map(entry => entry.tracks ? { ...entry, tracks: isChoice(entry.tracks) ? Object.fromEntries(Object.entries(entry.tracks).map(([key, tracks]) => [key, renamed(tracks)])) : renamed(entry.tracks) } : entry).filter(entry => entry.preset || Object.keys(entry.tracks ?? {}).length);
  return all.length ? all : undefined;
}

// ---------- The effects of an element

const effectsOf = item => list(read(item, "effects"));
const canHaveEffects = item => item?.kind === "element" && !item.id.includes("/") && read(item, "kind") !== "cover";
const canHaveChildMask = item => ["group", "rect"].includes(read(item, "kind")) && list(elementOf(item)?.children).length > 0;
/** Where the list is written: to the element, or to the changes of this scene. */
const fxHome = item => { const { base, over } = homeOf(item); return `${over && isOfScene(item) ? over : base}/effects`; };
/** One or more operations on the list, or the whole list where it is not written yet or differs by output. */
const fxListOps = (item, next, ops) => Array.isArray(at(fxHome(item))) && next.length ? [ops].flat() : writes(item, { effects: next.length ? next : undefined });
function fxValueOps(item, id, name, value) {
  const path = `${fxHome(item)}/${id}`, spec = effectSpec(effectsOf(item).find(own => own.id === id)?.kind)?.params.find(param => param.name === name);
  if (Array.isArray(at(fxHome(item)))) return write(`${path}/${name}`, value, { others: () => name === "on" ? true : spec?.usual });
  return writes(item, { effects: effectsOf(item).map(own => { if (own.id !== id) return own; const next = { ...structuredClone(own), [name]: value }; if (value === undefined) delete next[name]; return next; }) });
}
/** A value of an effect as the picture shows it at the playhead. */
function fxNow(item, id, name) {
  const effect = effectsOf(item).find(own => own.id === id), usual = effectSpec(effect?.kind)?.params.find(param => param.name === name)?.usual, own = pick(effect?.[name]) ?? usual, track = `${id}.${name}`;
  return fxKeys(item, track).length ? valueAt(motionModel(item), track, S.t) : own;
}
const fxHow = (item, id) => ({
  key: `${barKey(item)}/${id}`, of: id, item, track: name => `${id}.${name}`, get: name => fxNow(item, id, name),
  // A value that moves belongs to its moment, and so does what somebody is typing for it.
  path: name => `${fxHome(item)}/${id}/${name}${isKeyed(item, `${id}.${name}`) ? `@${Math.round(S.t * fps())}` : ""}`,
  ops: (name, value) => { const spec = effectSpec(effectsOf(item).find(own => own.id === id)?.kind)?.params.find(param => param.name === name), track = `${id}.${name}`; return ["number", "color"].includes(spec?.takes) && value !== undefined && isKeyed(item, track) ? keyOps(item, { [track]: value }) : fxValueOps(item, id, name, value); },
});

const fxKey = (item, id) => `${barKey(item)}/${id}`;
/** One alone is open, and one with a problem. */
const isFxOpen = (item, id, all) => S.fxOpen.get(fxKey(item, id)) ?? (all.length === 1 || !!S.kit && !effectSpec(all.find(own => own.id === id)?.kind));
function openFx(item, id, isOpen = true) { S.fxOpen.set(fxKey(item, id), isOpen); S.fxActive = isOpen ? fxKey(item, id) : null; }
const takenFx = item => new Set(effectsOf(item).map(own => own.id));
/** Adds an effect, for as long as the element shows or with `times` of its own. */
function addEffect(item, kind, times = {}) {
  const id = freeId(kind, takenFx(item)), value = { id, kind, ...clean(times) };
  // The values of the new one are what somebody wants to see now.
  for (const own of effectsOf(item)) S.fxOpen.set(fxKey(item, own.id), false);
  return tryTo(() => fxListOps(item, [...effectsOf(item), value], { op: "insert", path: fxHome(item), value }), `Add ${kitName(kind).toLowerCase()}`, () => { openFx(item, id); if (isTimed(value)) S.fxPick = { key: barKey(item), id }; }).then(seq => { if (seq) setTimeout(() => document.querySelector(`[data-fx="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest" })); return seq; });
}
function removeEffect(item, id) {
  // A layer without effects would do nothing.
  if (isLayer(item) && effectsOf(item).length < 2) return deleteItem(item);
  const next = effectsOf(item).filter(own => own.id !== id), focus = effectsOf(item).findIndex(own => own.id === id);
  tryTo(() => { const motion = motionAfter(item, id); return [...(motion === null ? [] : writes(item, { motion })), ...fxListOps(item, next, { op: "remove", path: `${fxHome(item)}/${id}` })]; }, "Remove the effect")
    .then(seq => { if (!seq) return; toast(`Removed ${id} from ${item.id}.`, undoStep(seq), "info"); setTimeout(() => ([...document.querySelectorAll(".fx .fxname")][Math.min(focus, next.length - 1)] ?? $("fx-add"))?.focus()); });
}
function moveEffect(item, id, to) {
  const all = effectsOf(item), from = all.findIndex(own => own.id === id), rest = all.filter(own => own.id !== id), before = rest[to]?.id;
  if (to < 0 || to > rest.length || to === from) return;
  tryTo(() => fxListOps(item, rest.toSpliced(to, 0, all[from]), { op: "move", path: `${fxHome(item)}/${id}`, ...(before && { before }) }), "Change the order of the effects").then(seq => seq && setTimeout(() => document.querySelector(`[data-fx="${CSS.escape(id)}"] .fxname`)?.focus()));
}
function renameEffect(item, id, name) {
  const next = name.trim();
  S.fxRenaming = null;
  if (!next || next === id) return render();
  if (/[/\s.]/.test(next)) { render(); return toast("A name has no spaces, dots or slashes. Use a dash."); }
  if (takenFx(item).has(next)) { render(); return toast(`${item.id} has an effect called ${next} already.`); }
  const wasOpen = isFxOpen(item, id, effectsOf(item));
  tryTo(() => { const motion = motionAfter(item, id, next); return [...fxListOps(item, effectsOf(item).map(own => own.id === id ? { ...own, id: next } : own), { op: "rename", path: `${fxHome(item)}/${id}`, id: next }), ...(motion === null ? [] : writes(item, { motion }))]; }, "Rename the effect", () => { openFx(item, next, wasOpen); if (S.fxPick?.id === id) S.fxPick.id = next; });
}
/** A copy follows the effect in time if both have room, or else lies at the same time. */
function copyEffect(item, id) {
  const all = effectsOf(item), own = all.find(one => one.id === id), { from, to, last } = fxTimes(item, own), by = isTimed(own) && last - to > Math.min(0.5, to - from) - 1e-3 ? to - from : 0, value = { ...structuredClone(own), id: freeId(id, takenFx(item)), ...(by && clean(fxValues(item, { from: from + by, to: Math.min(to + by, last) }))) }, before = all[all.indexOf(own) + 1]?.id;
  if (by && to + by > last - 1e-3) delete value.to;
  tryTo(() => { const motion = motionAfter(item, id, value.id, true); return [...fxListOps(item, all.toSpliced(all.indexOf(own) + 1, 0, value), { op: "insert", path: fxHome(item), value, ...(before && { before }) }), ...(motion === null ? [] : writes(item, { motion }))]; }, "Duplicate the effect", () => chooseFx(item, value.id));
}
/** All values as they usually are, without keyframes. */
function resetEffect(item, id) {
  const { kind, on } = effectsOf(item).find(own => own.id === id), motion = motionAfter(item, id);
  tryTo(() => [...(motion === null ? [] : writes(item, { motion })), ...writes(item, { effects: effectsOf(item).map(own => own.id === id ? { id, kind, ...(on === undefined ? {} : { on }) } : own) })], "Back to the usual values");
}
const beginRename = id => { S.fxRenaming = id; render(); setTimeout(() => { $("fx-rename")?.focus(); $("fx-rename")?.select(); }); };
function effectMenu(item, id, i, n, x, y) {
  const isKnown = !!effectSpec(effectsOf(item)[i].kind);
  openMenu([["Rename", () => beginRename(id), "F2"], isKnown && ["Duplicate", () => copyEffect(item, id)], isKnown && ["Back to its usual values", () => resetEffect(item, id)], null, ["Move up", () => moveEffect(item, id, i - 1), "Alt ↑", i === 0], ["Move down", () => moveEffect(item, id, i + 1), "Alt ↓", i === n - 1], null, ["Remove", () => removeEffect(item, id), "Del"]], x, y);
}
/** Drags an effect to another place of the list. */
function dragEffect(e, item, id) {
  const all = effectsOf(item);
  let to = null;
  e.preventDefault();
  follow(e, {
    scroller: $("tab-body"), click: () => {}, cancel: () => { S.fxDrag = null; },
    move: ({ e }) => {
      const rows = [...document.querySelectorAll(".fx")], n = rows.filter(row => { const box = row.getBoundingClientRect(); return e.clientY > box.top + box.height / 2; }).length, from = all.findIndex(own => own.id === id);
      to = n > from ? n - 1 : n;
      S.fxDrag = { id, line: to === from ? null : n };
      render();
    },
    end: () => { S.fxDrag = null; if (to != null) moveEffect(item, id, to); },
  });
}

function viewEffect(item, effect, i, all) {
  const { id, kind } = effect, spec = effectSpec(kind), isOpen = isFxOpen(item, id, all), isOn = pick(effect.on) !== false, drag = S.fxDrag, isRenaming = S.fxRenaming === id;
  return h("li", { key: id, class: "fx", "data-fx": id, "data-off": !isOn, "data-lift": drag?.id === id, "data-drop": drag?.line === i ? "before" : drag?.line === all.length && i === all.length - 1 ? "after" : null,
    onfocusin: () => { if (isOpen && S.fxActive !== fxKey(item, id)) { S.fxActive = fxKey(item, id); paint(); } },
    oncontextmenu: e => { if (e.target.closest("input")) return; e.preventDefault(); effectMenu(item, id, i, all.length, e.clientX, e.clientY); },
    onkeydown: e => {
      const does = e.target.closest("input, select") ? null : e.altKey ? { ArrowUp: () => moveEffect(item, id, i - 1), ArrowDown: () => moveEffect(item, id, i + 1) }[e.key] : { Delete: () => removeEffect(item, id), F2: () => beginRename(id) }[e.key];
      if (does) { e.preventDefault(); e.stopPropagation(); if (!S.busy) does(); }
    } },
    h("header", null, h("span", { class: "fxgrip", title: "Drag to change the order (Alt+↑ or Alt+↓)", onpointerdown: e => dragEffect(e, item, id) }, icon("grip")),
      isRenaming ? h("input", { id: "fx-rename", raw: true, value: id, "aria-label": "Name of the effect", spellcheck: "false", onblur: e => S.fxRenaming && renameEffect(item, id, e.target.value), onkeydown: e => { e.stopPropagation(); if (e.key === "Enter") e.target.blur(); else if (e.key === "Escape") { S.fxRenaming = null; render(); } } })
        : h("button", { class: "fxname", "aria-expanded": String(isOpen), title: spec?.about ?? null, ondblclick: () => beginRename(id), onclick: () => { openFx(item, id, !isOpen); render(); } }, icon("next"), h("span", { class: "cut", translate: "no" }, id), !spec && S.kit ? h("span", { class: "mark", "data-kind": "error" }, icon("error")) : kind !== id && h("span", { class: "soft cut" }, kitName(kind)), !isOpen && isTimed(effect) && h("span", { class: "soft num fxwhen" }, `${short(fxTimes(item, effect).from)} – ${short(fxTimes(item, effect).to)}`)),
      h("button", { class: "icon bare tiny", "aria-pressed": String(isOn), "aria-label": isOn ? `Turn ${id} off` : `Turn ${id} on`, title: isOn ? "Turn it off" : "Turn it on", onclick: () => toggleEffect(item, id) }, icon(isOn ? "eye" : "closed")),
      h("button", { class: "icon bare tiny", "aria-label": `More for ${id}`, "aria-haspopup": "menu", title: "Rename, duplicate, move, remove", onclick: e => { const box = e.currentTarget.getBoundingClientRect(); effectMenu(item, id, i, all.length, box.right - 220, box.bottom + 2); } }, icon("more"))),
    isOpen && h("div", { class: "fxvalues" }, spec ? [spec.params.length ? paramControls(spec, fxHow(item, id)) : h("p", { key: "about", class: "soft" }, spec.about), viewFxTime(item, effect)]
      : S.kit ? [h("p", { class: "fault" }, `There is no effect called “${kind}”.`), h("button", { onclick: () => removeEffect(item, id) }, icon("bin"), "Remove it")] : h("p", { class: "soft", role: "status" }, "Reading…")));
}

const FILM_CAMERA = 180;
function viewMotionBlur(how, hint, about) {
  const value = how.look();
  return h("div", { key: "blur", class: "f" }, numberField("Motion blur", { ...how, value, unit: "°", hint, least: 0, most: 720, step: 5, isOptional: true, title: about }),
    value !== FILM_CAMERA && h("button", { class: "link", title: "How far the shutter of a film camera is open: 180°", onclick: () => act(() => how.ops(FILM_CAMERA), "Blur what moves") }, "As a film camera"));
}
/** Where the others of a group are seen, in words. */
const seenWhere = ({ by, invert }) => by === "light" ? `where it is ${invert ? "dark" : "light"}` : invert ? "outside of it" : "inside it";
/** What a mask tells about itself, because on the picture only its shape is seen. */
function viewIsMask(item, group) {
  return h("div", { key: "is", class: "f" }, h("p", { class: "soft" }, `${item.id} is the mask of ${group.id}. It is not shown itself: the others in there are seen only ${seenWhere(read(group, "mask"))}. `, h("button", { class: "link", onclick: () => choose(group) }, `Select ${group.id}`)),
    h("button", { onclick: () => act(() => writes(group, { mask: undefined }), "Take the mask away") }, "Show it as a layer again"));
}
const viewEffectList = (item, clip) => { const all = effectsOf(item); return [all.length > 0 && h("ul", { key: "list", class: "fxlist", "aria-label": `Effects of ${item.id}, the first one runs first` }, all.map((effect, i) => viewEffect(item, effect, i, all))),
  h("button", { key: "add", id: "fx-add", "aria-haspopup": "dialog", disabled: !S.kit, onclick: () => openGallery("effects", item, { clip }) }, icon("plus"), all.length && isLayer(item) ? "Add another effect to it" : "Add an effect")]; };
const viewBlend = item => { const blend = read(item, "blend"); return h("div", { key: "blend", class: "f inline" }, h("span", { class: "lab" }, "Blend"), h("button", { id: "fx-blend", class: "colorfield", "aria-haspopup": "dialog", "aria-label": `Blend: ${blend ? kitName(blend) : "Normal"}`, title: isLayer(item) ? "How the changed picture mixes with the one below" : "How its colours mix with what lies below", disabled: !S.kit, onclick: () => openGallery("blend", item) }, h("span", { class: "cut" }, blend ? kitName(blend) : "Normal"))); };
/** Effects, blending, motion blur and the mask, for the properties of an element. */
function viewEffects(item) {
  if (!canHaveEffects(item)) return null;
  const all = effectsOf(item), mask = read(item, "mask"), kids = list(elementOf(item)?.children).map(child => child.id), film = pick(S.film.script.motion_blur), group = parentGroupOf(item), isMask = isMaskOf(item, group);
  // A child takes the place of a shape, and its values with it.
  const setMask = (change, label) => tryTo(() => { const old = read(item, "mask"), motion = old?.shape ? motionAfter(item, "mask") : null; return [...(motion === null ? [] : writes(item, { motion })), ...writes(item, { mask: change ? { ...(old?.child && old), ...change } : undefined })]; }, label);
  return [part("effects", all.length ? `Effects (${all.length})` : "Effects", [
    viewEffectList(item),
    h("div", { key: "mix", class: "pair" }, viewBlend(item),
      viewMotionBlur(own(item, "motion_blur"), film != null ? String(film) : "0", film != null ? `Blurs it while it moves. Empty: as the film, ${film}°.` : "Blurs it while it moves. 0 to 720°: how far the shutter is open."))]),
  part("mask", "Mask", [isMask && viewIsMask(item, group), viewShapeMask(item), canHaveChildMask(item) && h("div", { key: "own", class: "f" }, choiceField("Shown inside", mask?.child, [["", mask?.shape ? "The shape" : "No mask"], ...kids.map(id => [id, id])], child => (child || mask?.child) && setMask(child ? { child } : null, child ? "Set the mask" : "Take the mask away")),
    mask?.child && [h("div", { key: "how", class: "pair" }, choiceField("By its", mask.by ?? "alpha", [["alpha", "Shape"], ["light", "Light"]], by => setMask({ by }, "Change the mask")), check("Invert", mask.invert === true, isOn => setMask({ invert: isOn }, "Turn the mask round"))),
      kids.includes(mask.child) ? h("p", { key: "about", class: "soft" }, kids.length > 1 ? `${mask.child} is not shown itself: the others are seen only ${seenWhere(mask)}. ` : `${mask.child} is not shown itself, and there is nothing else in here to see. `, h("button", { class: "link", onclick: () => { S.inside = item.id; choose({ ...item, id: mask.child }, { isKept: true }); } }, `Select ${mask.child}`)) : h("p", { key: "about", class: "fault" }, `${mask.child} is not in this group any more. Choose another one.`)])])];
}
/** Motion blur for everything in the film, with the styles. */
function viewFilmBlur() {
  const path = "script/motion_blur", spot = resolve(path);
  return h("section", { key: "film-blur" }, h("h3", { class: "title" }, "Motion blur"), viewMotionBlur({ path: spot.path, look: () => resolve(path).value, ops: value => write(path, value) }, "0"), h("p", { class: "soft" }, "Blurs whatever moves, in the whole film. An element can have its own."));
}

// ---------- Masks from what is selected

/** Two layers become a group in which the lower one is seen only where the upper one is. */
function maskPicked() {
  if (allPicked().length !== 2) return toast("Select two layers: the upper one becomes the mask of the lower one.");
  return groupPicked({ mask: true });
}
const parentGroupOf = item => { const bar = item?.kind === "element" && barsTo(item).at(-2); return bar && ["group", "rect"].includes(bar.kind) ? { ...item, id: bar.id } : null; };
function maskGroupWith(item) {
  const group = parentGroupOf(item), id = item.id.split("/").at(-1);
  tryTo(() => { const old = read(group, "mask"), motion = old?.shape ? motionAfter(group, "mask") : null; return [...(motion === null ? [] : writes(group, { motion })), ...writes(group, { mask: { ...(old?.child && old), child: id } })]; }, "Use it as the mask", () => choose(group));
}
/** Whether an element says where the others of its group are seen, and is not shown itself. */
const isMaskOf = (item, parent) => !!parent && read(parent, "mask")?.child === item.id;

// ---------- Points of an effect on the picture: every pair of values such as `x` and `y`

function pointsOf(spec) {
  const isShare = param => param?.takes === "number" && !param.unit && param.least <= 0 && param.most >= 1;
  return list(spec?.params).filter(param => /(^|_)x$/.test(param.name) && isShare(param)).map(x => [x, spec.params.find(param => param.name === x.name.replace(/x$/, "y"))]).filter(([, y]) => isShare(y));
}
function viewEffectPoints(k, own) {
  const item = fxItemOf(), box = own ?? (item?.isHere && item.scene === S.boxes.scene ? boxOf(item) : null);
  if (!box?.seen || !S.fxActive || S.more.length || S.move || S.writing || S.tool !== "select" || !canHaveEffects(item)) return [];
  const effect = effectsOf(item).find(own => fxKey(item, own.id) === S.fxActive);
  if (!effect || pick(effect.on) === false || S.shut.has("effects")) return [];
  const how = fxHow(item, effect.id), matrix = shapeOf(box).matrix;
  return pointsOf(effectSpec(effect.kind)).map(([x, y]) => {
    const key = `${how.key}/${x.name}`, now = S.scrub?.key === key ? S.scrub.point : [how.get(x.name), how.get(y.name)], p = point(matrix, box.x + now[0] * box.w, box.y + now[1] * box.h), name = nameOf(x.name.replace(/_?x$/, "") || "middle").toLowerCase();
    const ops = ([a, b]) => { const kept = param => value => clamp(ms(value), param.least, param.most); return fxPointOps(item, effect.id, [[x.name, kept(x)(a)], [y.name, kept(y)(b)]]); };
    const nudge = e => { const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]; if (!by || S.busy) return; e.preventDefault(); e.stopPropagation(); const step = e.shiftKey ? 0.1 : 0.01; act(() => ops([now[0] + by[0] * step, now[1] + by[1] * step]), `Move the ${name}`); };
    return h("b", { key: `fx-${x.name}`, class: "fxpoint", role: "slider", tabindex: "0", "aria-label": `${nameOf(name)} of ${effect.id}`, "aria-valuetext": `${Math.round(now[0] * 100)} % across, ${Math.round(now[1] * 100)} % down`, title: S.isDragging ? null : `${nameOf(name)} of ${effect.id}. Drag it.`, style: `left:${p.x * k}px;top:${p.y * k}px`, onkeydown: nudge,
      onpointerdown: e => {
        if (e.button) return;
        e.stopPropagation(); e.preventDefault();
        const back = matrix.inverse(), base = S.film.revision;
        follow(e, {
          click: () => {}, cancel: () => { S.scrub = null; endLive(false); },
          move: ({ e }) => { const place = inFilm(e), own = point(back, place.x, place.y), snap_ = v => S.isSnapping && !e.altKey ? [0, 0.5, 1].find(line => Math.abs(line - v) < 0.015) ?? v : v; S.scrub = { key, point: [snap_((own.x - box.x) / (box.w || 1)), snap_((own.y - box.y) / (box.h || 1))] }; const now = S.scrub.point; tryLive(() => ops(now)); render(); },
          end: () => { const now = S.scrub?.point; if (now) act(() => ops(now), `Move the ${name}`, null, base).then(() => { S.scrub = null; render(); }); },
        });
      } });
  });
}
/** Two values in one edit. */
function fxPointOps(item, id, pairs) {
  if (pairs.some(([name]) => isKeyed(item, `${id}.${name}`))) return keyOps(item, Object.fromEntries(pairs.map(([name, value]) => [`${id}.${name}`, value])));
  return Array.isArray(at(fxHome(item))) ? pairs.flatMap(([name, value]) => fxValueOps(item, id, name, value)) : writes(item, { effects: effectsOf(item).map(own => own.id === id ? { ...structuredClone(own), ...Object.fromEntries(pairs) } : own) });
}

// ---------- Something is used that is not there

/** For a finding about an effect that does not exist: the way to be rid of it. */
function viewLostEffect(finding) {
  const path = /^(\S+\/effects\/[^/\s:]+): there is no effect/.exec(finding.message)?.[1];
  return path && at(path) && h("div", { class: "acts" }, h("button", { onclick: () => act(() => [{ op: "remove", path }], "Remove the effect") }, icon("bin"), "Remove the effect"));
}
