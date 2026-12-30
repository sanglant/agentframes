"use strict";

// ---------- Layers: everything in a scene and over the film as one tree, the front on top

/** The elements on the uppermost level of a scene, lowest first: those of its layout with the scene's own between them. */
function stackIn(scene) {
  const own = list(sceneOf(scene)?.elements).filter(extra => extra?.element), known = new Set(), all = [];
  const put = (element, source) => { all.push({ element, source }); known.add(element.id); for (const extra of own) if (extra.after === element.id && !known.has(extra.element.id)) put(extra.element, "scene"); };
  for (const element of list(layoutsOf()[pick(sceneOf(scene)?.layout)]?.elements)) put(element, "layout");
  for (const extra of own) if (!known.has(extra.element.id)) put(extra.element, "scene");
  return all;
}
/** The scene that the picture shows. */
const sceneNow = () => sceneAt(S.t) ?? (sceneOf(S.sel) ? S.sel : scenes()[0]?.id);
/** One node of the tree. The rows of a list come from the timeline, because the film only has one model for all of them. */
function nodeOf(element, source, scene, isOff = false) {
  const item = source === "film" ? ofFilm(element.id) : ofScene(scene, element.id, source), isHidden = read(item, "hidden") === true, kind = read(item, "kind");
  const bar = kind === "repeat" && barsTo(item).at(-1), rows = bars => list(bars).map(own => ({ item: { ...item, id: own.id }, kind: own.kind, text: own.text, isRow: true, isOff: isOff || isHidden, kids: rows(own.inside) }));
  const words = kind === "text" ? barsTo(item).at(-1)?.text ?? wordsShown(item) : null;
  return { item, kind, text: words, isHidden, isOff, kids: bar ? rows(bar.inside) : list(element.children).map(child => nodeOf(child, source, scene, isOff || isHidden)) };
}
function wordsShown(item) {
  const field = read(item, "field"), scene = item.scene ?? S.sel;
  return field ? plain(sceneOf(scene)?.fields?.[field] ?? "") : list(read(item, "content")).map(part => pick(part?.text) ?? plain(sceneOf(scene)?.fields?.[part?.field] ?? "")).join("");
}
const treeOf = scene => ({ film: list(S.film.script.elements).map(element => nodeOf(element, "film")), scene: sceneOf(scene) ? stackIn(scene).map(({ element, source }) => nodeOf(element, source, scene)) : [] });

// ---------- Locked: cannot be taken on the picture. Kept in the browser, because it says nothing about the film.

const lockKey = item => `${item.source === "film" ? "" : item.source === "layout" ? `layout:${pick(sceneOf(item.scene)?.layout)}` : item.scene}/${item.id}`;
const isLocked = item => !!item && (S.locked.has(lockKey(item)) || barsTo(item).slice(0, -1).some(bar => S.locked.has(lockKey({ ...item, id: bar.id }))));
function toggleLock(items = allPicked()) {
  const isOn = items.every(item => S.locked.has(lockKey(item)));
  for (const item of items) isOn ? S.locked.delete(lockKey(item)) : S.locked.add(lockKey(item));
  remember();
  render();
}
const toggleHidden = item => act(() => writes(item, { hidden: read(item, "hidden") === true ? undefined : true }), read(item, "hidden") === true ? "Show" : "Hide");

// ---------- Lists that elements lie in, and moving from one to another

/** The list that holds an element, with the element around it. */
function holderOf(item) {
  const { base } = homeOf(item), id = base.split("/").pop(), root = item.source === "film" ? "script/elements" : base.startsWith("template/") ? base.replace(/\/elements\/[^/]+$/, "/elements") : `script/scenes/${item.scene}/elements`;
  const find = (elements, path, parent) => { for (const entry of list(elements)) { const element = entry?.element ?? entry; if (element?.id === id) return { path, parent, isWrapped: !!entry.element, ids: elements.map(idOf) }; const own = find(element?.children, `${root}/${element?.id}/children`, element); if (own) return own; } };
  return find(at(root), root, null);
}
/** What an element looks like in every format, in pixels of the film, wherever it lies. */
async function placesOf(items) {
  const found = {};
  for (const format of formats()) {
    const out = format === output().format ? output() : S.film.outputs.find(out => out.format === format && out.language === output().language) ?? S.film.outputs.find(out => out.format === format), scene = items.find(item => item.scene)?.scene, time = scene ? S.film.scenes.find(own => own.id === scene)?.times?.[out.name] : null;
    if (scene && !time) continue;
    const told = await api(`/api/boxes?output=${encodeURIComponent(out.name)}&t=${(out === output() ? S.t : (time?.start ?? 0) + (time?.seconds ?? 1) / 2).toFixed(4)}`);
    found[format] = new Map(told.elements.map(box => [`${box.source === "film" ? "film" : "scene"}/${box.id}`, box]));
  }
  return { format: found, of: (format, item) => found[format]?.get(`${item.source === "film" ? "film" : "scene"}/${item.id}`) };
}
/** A number for every format, or one if they agree. */
function perFormat(make) {
  const all = formats().map(format => [format, make(format)]).filter(([, value]) => value != null && Number.isFinite(value)).map(([format, value]) => [format, Math.round(value)]);
  return !all.length ? undefined : all.every(([, value]) => value === all[0][1]) ? all[0][1] : Object.fromEntries(all);
}
const inTemplate = "This comes from the template. Switch to “Whole template” to change its groups for every scene.";
const canMoveIn = item => homeOf(item).over ? S.scope === "template" : true;

/** Puts the selected elements into a new group. They stay where they are. */
async function groupPicked({ mask } = {}) {
  const items = allPicked();
  if (!items.length) return toast("Select what belongs together first.");
  const holders = items.map(holderOf);
  if (items.some(item => !canMoveIn(item)) || holders.some(holder => !holder)) return toast(inTemplate);
  if (holders.some(holder => holder.path !== holders[0].path)) return toast("Only things that lie in the same place can be grouped: all over the film, all in the scene, or all in one group.");
  const places = await placesOf(items), order = items.map((item, i) => ({ item, n: holders[0].ids.indexOf(item.id.split("/").pop()) })).sort((a, b) => a.n - b.n).map(({ item }) => item), id = freeElement("group"), parent = holders[0].parent && { ...items[0], id: holders[0].parent.id };
  if (order.some(item => formats().some(format => places.format[format] && !places.of(format, item)))) return toast("Something hidden cannot be grouped. Show it first.");
  const isArranged = holders[0].parent && (holders[0].parent.row || holders[0].parent.column);
  if (isArranged) return toast(`${holders[0].parent.id} places these in a row or column. A group inside would change that.`);
  const around = format => { const all = order.map(item => places.of(format, item)).filter(Boolean); return { l: Math.min(...all.map(box => box.x)), t: Math.min(...all.map(box => box.y)), r: Math.max(...all.map(box => box.x + box.w)), b: Math.max(...all.map(box => box.y + box.h)) }; };
  const base = format => { const box = parent && places.of(format, parent); return box ? { x: box.x, y: box.y } : { x: 0, y: 0 }; };
  tryTo(() => {
    const elements = order.map(item => { const element = structuredClone(elementOf(item)); return { ...element, x: perFormat(format => places.of(format, item)?.x - around(format).l), y: perFormat(format => places.of(format, item)?.y - around(format).t), ...(element.w === "fill" && { w: perFormat(format => places.of(format, item)?.w) }), ...(element.h === "fill" && { h: perFormat(format => places.of(format, item)?.h) }) }; });
    const group = { id, kind: "group", x: perFormat(format => around(format).l - base(format).x), y: perFormat(format => around(format).t - base(format).y), w: perFormat(format => around(format).r - around(format).l), h: perFormat(format => around(format).b - around(format).t), children: elements, ...(mask && { mask: { child: order.at(-1).id } }) };
    const last = holders[0].ids.indexOf(order.at(-1).id), next = holders[0].ids.slice(last + 1).find(other => !order.some(item => item.id === other)), entry = holders[0].isWrapped ? at(`${holders[0].path}/${order.at(-1).id}`) : null, after = entry?.after && !order.some(item => item.id === entry.after) ? entry.after : null;
    return [...(holders[0].isWrapped ? order.flatMap(item => unfollow(item.scene, item.id)).filter(op => !order.some(item => op.path.includes(`/elements/${item.id}/`))) : []), ...order.map(item => ({ op: "remove", path: `${homeOf(item).base}` })),
      { op: "insert", path: holders[0].path, value: holders[0].isWrapped ? { ...(after && { after }), element: group } : group, ...(next && { before: next }) }];
  }, mask ? "Use it as the mask" : "Group", () => { S.inside = holders[0].parent?.id ?? null; choose({ ...items[0], id }, { isKept: true }); S.openLayers.add(lockKey({ ...items[0], id })); });
}
/** Takes a group apart; what was in it stays where it is. */
async function ungroupPicked() {
  const item = S.pick, group = item?.kind === "element" && elementOf(item);
  if (group?.kind !== "group") return toast("Select a group to take it apart.");
  if (!canMoveIn(item)) return toast(inTemplate);
  if (list(read(item, "motion")).length || read(item, "rotation") || (read(item, "scale") ?? 1) !== 1) return toast(`${item.id} moves or is turned as a whole, so it cannot be taken apart. Take its motion and turn away first.`);
  const holder = holderOf(item), kids = list(group.children).map(child => ({ ...item, id: child.id })), places = await placesOf([item, ...kids]), next = holder.ids[holder.ids.indexOf(item.id) + 1], entry = holder.isWrapped ? at(`${holder.path}/${item.id}`) : null, parent = holder.parent && { ...item, id: holder.parent.id };
  if (kids.some(kid => !places.of(output().format, kid))) return toast("Something in it is hidden. Show it first.");
  const base = format => { const box = parent && places.of(format, parent); return box ? { x: box.x, y: box.y } : { x: 0, y: 0 }; };
  tryTo(() => [...(holder.isWrapped ? unfollow(item.scene, item.id) : []), { op: "remove", path: homeOf(item).base }, ...kids.map((kid, i) => {
    const element = { ...structuredClone(group.children[i]), x: perFormat(format => places.of(format, kid)?.x - base(format).x), y: perFormat(format => places.of(format, kid)?.y - base(format).y) };
    for (const [key, side] of [["w", "w"], ["h", "h"]]) if (typeof element[key] === "string" || key === "w" && element.w == null) element[key] = perFormat(format => places.of(format, kid)?.[side]);
    for (const key of ["from", "to"]) if (group[key] != null && element[key] == null) element[key] = group[key];
    return { op: "insert", path: holder.path, value: holder.isWrapped ? { ...(entry?.after && { after: entry.after }), element } : element, ...(next && { before: next }) };
  })], "Ungroup", () => { choose(kids.at(-1)); S.more = kids.slice(0, -1); });
}
/** Moves an element into a group, or out of one to another place. It stays where it is on the picture. */
async function moveInto(item, to) {
  const from = holderOf(item);
  if (!from || !canMoveIn(item) || to.group && !canMoveIn(to.group)) return toast(inTemplate);
  const target = to.group ? elementOf(to.group) : null, path = to.group ? `${homeOf(to.group).base}/children` : to.isFilm ? "script/elements" : `script/scenes/${to.scene}/elements`;
  if (to.group && !homeOf(to.group).base.startsWith(from.path.split("/").slice(0, 3).join("/"))) return toast("Move it into this scene first, then into the group.");
  const places = await placesOf([item, ...(to.group ? [to.group] : [])]), isArranged = target && (target.row || target.column);
  if (!places.of(output().format, item)) return toast(`${item.id} is hidden. Show it first.`);
  tryTo(() => {
    const element = structuredClone(elementOf(item)), base = format => { const box = to.group && places.of(format, to.group); return box ? { x: box.x, y: box.y } : { x: 0, y: 0 }; };
    if (isArranged) { delete element.x; delete element.y; } else { element.x = perFormat(format => places.of(format, item)?.x - base(format).x); element.y = perFormat(format => places.of(format, item)?.y - base(format).y); }
    for (const key of ["w", "h"]) if (element[key] === "fill" && !isArranged) element[key] = perFormat(format => places.of(format, item)?.[key]);
    const isWrapped = !to.group && !to.isFilm;
    return [...(from.isWrapped ? unfollow(item.scene, item.id) : []), { op: "remove", path: homeOf(item).base }, { op: "insert", path, value: isWrapped ? { ...(to.after && { after: to.after }), element } : element, ...(to.before && { before: to.before }) }];
  }, to.group ? `Move into ${to.group.id}` : "Move out of the group", () => { S.inside = to.group?.id ?? null; choose({ ...item, source: to.group ? to.group.source : to.isFilm ? "film" : "scene", scene: to.isFilm ? null : item.scene }, { isKept: true }); });
}

// ---------- The tree

const isArrangedBy = node => { const element = elementOf(node.item); return !!(element?.row || element?.column); };
/** Where a row would go: above or below another one, or into a group. */
function layerSpot(e, item) {
  const row = document.elementFromPoint(e.clientX, e.clientY)?.closest?.(".layer-row[data-key]"), node = row && S.layerRows?.get(row.dataset.key);
  if (!node || node.isRow || isSame(node.item, item)) return null;
  const box = row.getBoundingClientRect(), y = (e.clientY - box.top) / box.height, isGroup = node.kind === "group" && !isSame(node.item, item);
  return { node, key: row.dataset.key, side: isGroup && y > 0.28 && y < 0.72 ? "in" : y < 0.5 ? "above" : "below" };
}
function dropLayer(item, { node, side }) {
  const other = node.item, from = holderOf(item), to = holderOf(other);
  if (side === "in") return moveInto(item, { group: other });
  if (!from || !to) return;
  const ids = to.ids.filter(id => id !== item.id), n = ids.indexOf(other.id) + (side === "above" ? 1 : 0);
  if (from.path === to.path && !(from.parent == null && item.source === "scene")) return tryTo(() => { if (!canMoveIn(item)) throw new Error(inTemplate); return [{ op: "move", path: homeOf(item).base, ...(ids[n] && { before: ids[n] }) }]; }, "Change the order");
  // In a scene its own elements lie between those of the layout.
  const stack = other.source === "film" ? null : stackIn(other.scene).map(({ element }) => element.id).filter(id => id !== item.id), above = stack && !to.parent ? stack[stack.indexOf(other.id) - (side === "above" ? 0 : 1)] ?? null : null;
  if (!to.parent && item.source === "film" && other.source !== "film") return tryTo(() => toScene(item, other.scene, { above }), "Put it into the scene", () => choose(ofScene(other.scene, item.id)));
  if (!to.parent && item.source === "scene" && other.source === "film" && from.parent == null) return tryTo(() => toFilm(item, { above: side === "above" ? other.id : ids[n - 1] ?? null }), "Show it over the film", () => choose(ofFilm(item.id)));
  if (from.parent == null && to.parent == null) return tryTo(() => layerOps(item, above), "Change the order");
  if (to.parent) return moveInto(item, { group: { ...other, id: to.parent.id }, before: ids[n] });
  const { after, before } = other.source === "film" ? { before: ids[n] } : ownPlace(other.scene, item.id, above);
  return moveInto(item, { isFilm: other.source === "film", scene: other.scene, after, before });
}
function dragLayer(e, node) {
  if (e.target.closest("button, input") || node.isRow) return;
  const isMore = e.shiftKey || e.ctrlKey || e.metaKey;
  follow(e, {
    click: () => {
      const inside = barsTo(node.item).at(-2)?.id ?? null;
      if (isMore) return toggleMore(node.item);
      S.inside = inside;
      choose(node.item, { isKept: true });
      const { begin, stop } = timesOfItem(node.item);
      if (node.item.scene && node.item.scene !== sceneAt(S.t)) seek(middle(node.item.scene), true); else if (stop > begin && (S.t < begin || S.t >= stop) && !node.isHidden) seek((begin + stop) / 2, true);
    },
    cancel: () => { S.layerDrop = null; },
    move: ({ e }) => { S.layerDrop = { from: lockKey(node.item), ...layerSpot(e, node.item) }; render(); },
    end: () => { const spot = S.layerDrop; S.layerDrop = null; if (spot?.node) dropLayer(node.item, spot); },
  });
}

function renameLayer(item, name) {
  S.renaming = null;
  const next = name.trim();
  if (!next || next === item.id) return render();
  if (/[/\s]/.test(next)) return toast("A name has no spaces and no slashes. Use a dash.");
  const { base } = homeOf(item);
  tryTo(() => [{ op: "rename", path: base, id: next }], "Rename").then(seq => seq && base.startsWith("template/") && toast(`${item.id} is called ${next} in every scene with this layout.`, undoStep(seq), "info"));
}

function viewLayers() {
  if (!S.film || !S.line) return [h("div", { key: "none", class: "none" }, h("p", { class: "soft" }, "The layers appear when the errors are fixed."))];
  const scene = sceneNow(), { film, scene: own } = treeOf(scene), rows = S.layerRows = new Map();
  const row = (node, depth, parent) => {
    const { item } = node, key = `${item.source === "film" ? "f" : "s"}/${item.id}`, isOpen = node.kids.length > 0 && (S.openLayers.has(lockKey(item)) || S.pick?.kind === "element" && barsTo(S.pick).slice(0, -1).some(bar => bar.id === item.id)), isPickedRow = isPicked(item), lock = S.locked.has(lockKey(item)), isRenaming = S.renaming && isSame(S.renaming, item), drop = S.layerDrop?.key === key ? S.layerDrop.side : null;
    rows.set(key, node);
    const name = node.isRow ? item.id.split("/").slice(-2).join(" ") : item.id;
    return [h("li", { key, class: "layer-row", role: "treeitem", tabindex: isPickedRow ? "0" : "-1", "aria-level": String(depth + 1), "aria-selected": String(isPickedRow), "aria-expanded": node.kids.length ? String(isOpen) : null, "data-key": key, "data-off": node.isHidden || node.isOff, "data-drop": drop, "data-from": item.source, "data-lift": S.layerDrop?.from === lockKey(item), style: `--depth:${depth}`,
      onpointerdown: e => dragLayer(e, node), ondblclick: e => { if (!node.isRow && !e.target.closest("button, input")) { S.renaming = item; render(); setTimeout(() => { $("rename")?.focus(); $("rename")?.select(); }); } },
      oncontextmenu: e => { e.preventDefault(); if (!isPicked(item)) choose(item); openMenu(layerEntries(item), e.clientX, e.clientY); },
      onpointerenter: () => { const box = item.source === "film" || item.scene === S.boxes.scene ? boxOf(item) : null; S.hover = box ?? null; paint(); }, onpointerleave: () => { S.hover = null; paint(); }, onkeydown: e => layerKeys(e, node, isOpen) },
      node.kids.length ? h("button", { class: "twisty", tabindex: "-1", "aria-label": isOpen ? `Close ${name}` : `Open ${name}`, "data-open": isOpen, onclick: () => { isOpen ? S.openLayers.delete(lockKey(item)) : S.openLayers.add(lockKey(item)); if (isOpen && S.pick?.kind === "element" && barsTo(S.pick).slice(0, -1).some(bar => bar.id === item.id)) choose(item); render(); } }, icon("next")) : h("i", { class: "twisty" }),
      icon(KIND_ICON[node.kind] ?? "rect"),
      isRenaming ? h("input", { id: "rename", raw: true, value: item.id, "aria-label": "Name", spellcheck: "false", onblur: e => S.renaming && renameLayer(item, e.target.value), onkeydown: e => { e.stopPropagation(); if (e.key === "Enter") e.target.blur(); else if (e.key === "Escape") { S.renaming = null; render(); } } })
        : h("span", { class: "grow cut", title: item.source === "layout" ? `${item.id}, from the template` : item.id }, h("span", { translate: "no" }, name), node.text && h("span", { class: "soft" }, ` ${node.text}`)),
      isMaskOf(item, parent) && h("span", { class: "sign", title: `Says where the others of ${parent.id} are seen` }, icon("mask")), !node.isRow && effectsOf(item).length > 0 && h("span", { class: "sign", title: plural(effectsOf(item).length, "effect") }, icon("effect")),
      !node.isRow && [h("button", { class: "tiny", tabindex: "-1", "data-on": lock, "aria-label": lock ? `Unlock ${item.id}` : `Lock ${item.id}`, title: lock ? "Unlock" : "Lock: it cannot be taken on the picture", onclick: () => toggleLock([item]) }, icon(lock ? "lock" : "unlock")),
        h("button", { class: "tiny", tabindex: "-1", "data-on": node.isHidden, "aria-label": node.isHidden ? `Show ${item.id}` : `Hide ${item.id}`, title: node.isHidden ? "Show" : "Hide", onclick: () => toggleHidden(item) }, icon(node.isHidden ? "closed" : "eye"))]),
      isOpen && node.kids.toReversed().map(kid => row(kid, depth + 1, item))];
  };
  return [h("div", { key: "tree", class: "scroll layers" },
    h("h3", { key: "hf" }, "Over the film"), film.length ? h("ul", { key: "film", role: "tree", "aria-label": "Layers over the film" }, film.toReversed().map(node => row(node, 0))) : h("p", { key: "nof", class: "soft" }, "Nothing. Drag a layer here to show it across scenes."),
    scene && h("h3", { key: "hs" }, "In ", h("span", { translate: "no" }, scene)), scene && h("ul", { key: "scene", role: "tree", "aria-label": `Layers in ${scene}` }, own.toReversed().map(node => row(node, 0))))];
}
function layerKeys(e, node, isOpen) {
  const all = [...document.querySelectorAll(".layer-row")], i = all.indexOf(e.currentTarget), go = next => { const own = next && S.layerRows.get(next.dataset.key); if (own) { choose(own.item, { isKept: true }); setTimeout(() => document.querySelector(`.layer-row[data-key="${CSS.escape(next.dataset.key)}"]`)?.focus()); } };
  const does = { ArrowDown: () => go(all[i + 1]), ArrowUp: () => go(all[i - 1]), ArrowRight: () => { if (!isOpen && node.kids.length) { S.openLayers.add(lockKey(node.item)); render(); } else go(all[i + 1]); }, ArrowLeft: () => { if (isOpen) { S.openLayers.delete(lockKey(node.item)); choose(node.item); } }, Enter: () => { if (!node.isRow) { S.renaming = node.item; render(); setTimeout(() => { $("rename")?.focus(); $("rename")?.select(); }); } }, F2: () => { S.renaming = node.item; render(); setTimeout(() => $("rename")?.focus()); } }[e.key];
  if (!does || e.target.closest("input") || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault();
  e.stopPropagation();
  does();
}
