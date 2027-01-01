"use strict";

// ---------- Reading the film

const scenes = () => list(S.film?.script?.scenes);
const sceneOf = id => itemIn(scenes(), id);
const output = () => S.film?.outputs.find(output => output.name === S.out) || S.film?.outputs[0];
const total = () => output()?.seconds || 0;
const fps = () => { const [n, d] = String(S.film?.fps ?? 30).split("/").map(Number); return n / (d || 1) || 30; };
const timesOf = id => itemIn(list(S.film?.scenes), id)?.times?.[S.out];
const middle = id => { const time = timesOf(id); return time ? snap(time.start + time.seconds / 2) : null; };
const snap = t => Math.min(Math.max(0, Math.round(t * fps())), Math.max(0, Math.round(total() * fps()) - 1)) / fps();
const sceneAt = t => S.film?.scenes.find(({ times }) => { const time = times?.[S.out]; return time && t >= time.start - 1e-6 && t < time.start + time.seconds - 1e-6; })?.id;
const clock = t => { const c = Math.round(t * 100); return `${Math.floor(c / 6000)}:${String(Math.floor(c / 100) % 60).padStart(2, "0")}.${String(c % 100).padStart(2, "0")}`; };
const folder = () => (S.film?.dir || "").split(/[\\/]/).filter(Boolean).pop() || "Film";

const idOf = item => item?.id ?? item?.element?.id;
/** The item of a list with this id. Where each stands is kept, because the timeline asks for every one of thousands; the answer is checked. */
const places = new WeakMap();
function itemIn(all, id) {
  if (all.length < 24) return all.find(item => idOf(item) === id);
  let known = places.get(all);
  if (!known) { known = new Map(); all.forEach((item, i) => { if (!known.has(idOf(item))) known.set(idOf(item), i); }); places.set(all, known); }
  const found = all[known.get(id)];
  return found && idOf(found) === id ? found : all.find(item => idOf(item) === id);
}
const insides = element => [...list(element?.children), ...(isObject(element?.item) ? [element.item] : [])];
/** An element in a list by its id, however deep it lies. A scene's own element stands in an entry with its place. */
function elementIn(elements, id) {
  for (const item of list(elements)) {
    if (idOf(item) === id) return item;
    const found = elementIn(insides(item?.element ?? item), id);
    if (found) return found;
  }
}
const allElements = elements => list(elements).filter(isObject).map(item => item.element ?? item).flatMap(element => [element, ...allElements(insides(element))]);

/** Goes to a value as the server does. With `isDeep` it also chooses the variant of this output on the way. */
function go(path, isDeep, out = output()) {
  const steps = path.split("/"), root = steps.shift(), taken = [root];
  let value = root === "script" ? S.film?.script : S.film?.template, last = root;
  const choose = () => {
    if (!isDeep || !isChoice(value)) return;
    const key = chosenKey(value, out);
    if (key == null) return;
    taken.push(key);
    value = value[key];
  };
  while (steps.length && value !== undefined) {
    if (!["fields", "overrides", "layouts", "colors", "text", "fonts", "presets"].includes(last)) choose();
    let step = steps.shift();
    if (Array.isArray(value)) value = ["elements", "children"].includes(last) ? elementIn(value, step) : itemIn(value, step);
    else if (isObject(value)) {
      if (last === "overrides") {
        // The change of an item in a repeat stands under a name with slashes.
        const all = [step, ...steps], count = all.map((_, i) => all.length - i).find(n => all.slice(0, n).join("/") in value) ?? 1;
        step = all.slice(0, count).join("/");
        steps.splice(0, count - 1);
      }
      if (!value.id && value.element && !["after", "element"].includes(step)) value = value.element;
      value = value[step];
    } else value = undefined;
    taken.push(step);
    last = step;
  }
  return { path: [...taken, ...steps].join("/"), value };
}
const at = path => go(path).value;

/** The dimensions of variants, with their names. */
function dimensions() {
  const script = S.film?.script || {};
  return [["language", list(script.languages)], ["cut", list(script.cuts)], ["format", list(script.formats).map(format => format.name)]];
}
function isChoice(value) {
  if (!isObject(value) || !Object.keys(value).length) return false;
  const names = new Set(dimensions().flatMap(([, names]) => names));
  return Object.keys(value).every(key => key === "*" || key.split("+").every(name => names.has(name)));
}
/** The entry that an output gets: the one that names the most dimensions. */
function chosenKey(value, out) {
  const own = [out?.language, out?.cut, out?.format];
  const weight = key => key === "*" ? 0 : key.split("+").length;
  return Object.keys(value).filter(key => key === "*" || key.split("+").every(name => own.includes(name))).sort((a, b) => weight(b) - weight(a))[0];
}
const pick = (value, out = output()) => isChoice(value) ? value[chosenKey(value, out)] : value;

/** Where the value of this output stands, and which other outputs share it. */
function resolve(path) {
  const way = go(path, true), whole = way.value, outs = S.film?.outputs || [];
  path = way.path;
  if (!isChoice(whole)) return { path, value: whole, key: null, whole, shared: outs.filter(out => out !== output()) };
  const key = chosenKey(whole, output()) ?? output()?.language;
  return { path: `${path}/${key}`, value: whole[key], key, whole, shared: outs.filter(out => out !== output() && chosenKey(whole, out) === key) };
}

/** The texts and pictures that a scene's layout shows, in the order of its elements. */
function fieldsOf(layout, scene) {
  const found = new Map();
  const walk = (elements, into, rowsOnly) => {
    for (const element of list(elements).filter(isObject)) {
      if (element.kind === "captions") continue;
      const name = pick(element.field), items = pick(element.items), content = pick(element.content);
      if (!rowsOnly && typeof name === "string" && !into.has(name)) into.set(name, { kind: ["image", "svg"].includes(element.kind) ? "path" : "text" });
      if (!rowsOnly) for (const part of list(content)) if (typeof part?.field === "string" && !into.has(part.field)) into.set(part.field, { kind: "text" });
      if (element.kind === "repeat" && isObject(items) && items.field) {
        const rows = new Map();
        walk([element.item], rows);
        into.set(items.field, { kind: "rows", keys: rows });
      }
      walk(element.children, into, rowsOnly);
    }
  };
  walk(S.film.template.layouts?.[layout]?.elements, found);
  walk(list(scene?.elements).map(extra => extra?.element), found);
  // A list of the film's scenes shows fields of other scenes.
  const each = elements => list(elements).filter(isObject).flatMap(element => [element, ...each(element.children)]);
  for (const other of Object.values(S.film.template.layouts || {})) {
    for (const element of each(other?.elements)) {
      if (element.kind === "repeat" && element.items === "scenes" && (!element.where?.layout || [element.where.layout].flat().includes(layout))) walk([element.item], found);
    }
  }
  return found;
}

const placeholder = (name, field) => field.kind === "rows"
  ? [Object.fromEntries([...field.keys].map(([key, inner]) => [key, placeholder(key, inner)]))]
  : field.kind === "path" ? undefined : name[0].toUpperCase() + name.slice(1);

/** Values for the fields that a layout needs and the scene lacks. A picture is borrowed from a scene that has one. */
function missingFields(layout, scene) {
  const lacking = [...fieldsOf(layout, scene)].filter(([name]) => scene?.fields?.[name] === undefined);
  const value = ([name, field]) => [name, placeholder(name, field) ?? scenes().find(other => other.layout === layout && other.fields?.[name] !== undefined)?.fields[name]];
  return Object.fromEntries(lacking.map(value).filter(([, value]) => value !== undefined));
}

/** A name that no format, language or cut has. Unlike ids these may have no hyphen. */
function freeFormat(name) {
  const { formats, languages, cuts } = S.film.script, taken = new Set([...list(formats).map(format => format.name), ...list(languages), ...list(cuts)]);
  let free = name;
  for (let n = 2; taken.has(free); n++) free = `${name}_${n}`;
  return free;
}
function freeId(wanted, taken = new Set(scenes().map(scene => scene.id))) {
  const stem = wanted.replace(/-\d+$/, "");
  if (!taken.has(wanted)) return wanted;
  for (let n = 2; ; n++) if (!taken.has(`${stem}-${n}`)) return `${stem}-${n}`;
}

/** The scenes that show a colour or a text style. */
function usersOf(kind, name) {
  const styles = S.film.template.tokens?.text || {}, inside = new Set(["fill", "color", "stroke", "shadow", "layers"]);
  const shows = (value, key, isColor) => {
    if (typeof value === "string") {
      if (kind === "text") return key === "style" && value === name;
      return (isColor && value === name) || (key === "style" && shows(styles[value]?.color, "color", true));
    }
    if (!value || typeof value !== "object") return false;
    return Object.entries(value).some(([inner, item]) => shows(item, Array.isArray(value) ? key : inner, isColor || inside.has(inner)));
  };
  return scenes().filter(scene => shows(S.film.template.layouts?.[scene.layout]) || shows(scene.overrides) || shows(scene.elements)).map(scene => scene.id);
}

// ---------- Elements: where one is written, what it has, and how to write to it

const takenElements = () => new Set([...allElements(S.film.script.elements), ...scenes().flatMap(scene => allElements(scene.elements)),
  ...Object.values(S.film.template.layouts || {}).flatMap(layout => allElements(layout?.elements))].map(element => element.id));
const freeElement = wanted => freeId(wanted.toLowerCase().replace(/\.[^.]*$/, "").replace(/[^\p{L}\p{N}_-]+/gu, "-").replace(/^-+|-+$/g, "") || "item", takenElements());

const ownElement = (scene, id) => elementIn(sceneOf(scene)?.elements, id);
/** `base` is the element itself, `over` the changes that only this scene makes to an element of its layout. */
function homeOf({ id, scene, source }) {
  const steps = id.split("/"), lists = source === "film" ? "script/elements" : `script/scenes/${scene}/elements`;
  // An item of a repeat is called `points/1/text`; of captions, `captions/3`.
  const last = steps.toReversed().find(step => source === "layout" ? !/^\d+$/.test(step) : at(`${lists}/${step}`)) ?? id;
  if (source === "film" || at(`${lists}/${last}`)) return { base: `${lists}/${last}`, over: null };
  return { base: `template/layouts/${pick(sceneOf(scene)?.layout)}/elements/${last}`, over: `script/scenes/${scene}/overrides/${id}` };
}
const elementOf = item => { const found = at(homeOf(item).base); return found?.element ?? found; };
/** A property as this output shows it: the scene's change, or what the element has. */
function read(item, prop, out = output()) {
  const { base, over } = homeOf(item), changed = over && pick(go(`${over}/${prop}`, true, out).value, out);
  return changed !== undefined && changed !== null || over && changed === null ? changed ?? undefined : pick(go(`${base}/${prop}`, true, out).value, out);
}

const PER_FORMAT = new Set(["x", "y", "w", "h"]);
const isListed = prop => prop === "motion" || prop === "effects";
const formats = () => [...new Set(S.film.outputs.map(out => out.format))];

/** Operations that give this output a value. Places and sizes differ by format, so the others keep what they have. */
function write(path, value, { isPerFormat, others = () => undefined } = {}) {
  const way = go(path, true), whole = way.value, out = output();
  if (value === undefined) return whole === undefined ? [] : [{ op: "remove", path: way.path }];
  if (S.only && S.film.outputs.length > 1) {
    const key = ownKey(out);
    if (isChoice(whole)) return [{ op: "set", path: `${way.path}/${key}`, value }];
    const rest = whole ?? others(out) ?? (way.path.includes("/overrides/") ? null : { x: 0, y: 0, rotation: 0, opacity: 1, scale: 1, from: 0, blend: null, mask: null, motion_blur: null, focus: [0.5, 0.5], stabilize: false, speed: 1, cutout: null, pin: null, camera: [] }[way.path.split("/").pop()]);
    if (rest === undefined) throw new Error("Give it a value in all outputs first. Then this output can have its own.");
    return [{ op: "set", path: way.path, value: { "*": rest, [key]: value } }];
  }
  const shares = isPerFormat && formats().length > 1;
  if (!isChoice(whole)) {
    if (!shares) return [{ op: "set", path: way.path, value }];
    const each = formats().map(name => [name, name === out.format ? value : whole ?? others(S.film.outputs.find(other => other.format === name)) ?? null]);
    return [{ op: "set", path: way.path, value: each.every(([, one]) => same(one, value)) ? value : Object.fromEntries(each) }];
  }
  const key = chosenKey(whole, out) ?? "*", isOwn = key.split("+").includes(out.format);
  if (!shares || isOwn || !S.film.outputs.some(other => other.format !== out.format && chosenKey(whole, other) === key)) return [{ op: "set", path: `${way.path}/${key}`, value }];
  const names = key === "*" ? Object.keys(whole).some(other => other !== "*" && !formats().includes(other)) ? [out.language] : [] : key.split("+");
  return [{ op: "set", path: `${way.path}/${[...names, out.format].join("+")}`, value }];
}

/** Writes properties of an element: to itself, or for one of a layout to this scene's changes or to the whole template.
 *  `placed` names more properties that differ by format. */
function writes(item, values, placed = []) {
  const { base, over } = homeOf(item), isScene = over && S.scope === "scene", ops = [], rest = { ...(over && at(over)) };
  for (const [prop, given] of Object.entries(values)) {
    const isPerFormat = PER_FORMAT.has(prop) || placed.includes(prop), isUnset = given === undefined;
    if (isScene) {
      if (isUnset && at(`${base}/${prop}`) === undefined) { delete rest[prop]; ops.push(...write(`${over}/${prop}`, undefined)); }
      else ops.push(...write(`${over}/${prop}`, isUnset ? null : given, { isPerFormat, others: out => read(item, prop, out) ?? (isListed(prop) ? [] : undefined) }));
      continue;
    }
    const others = out => read(item, prop, out) ?? (prop === "x" || prop === "y" ? 0 : isListed(prop) ? [] : prop === "w" || prop === "h" ? "fill" : undefined);
    ops.push(...write(`${base}/${prop}`, given, { isPerFormat, others }));
    // A change of the scene would hide what the template now says.
    if (over && rest[prop] !== undefined) { ops.push({ op: "remove", path: `${over}/${prop}` }); delete rest[prop]; }
  }
  if (over && at(over) && !Object.keys(rest).length && !isScene) return [...ops.filter(op => !op.path.startsWith(`${over}/`)), { op: "remove", path: over }];
  return ops;
}

const isSame = (a, b) => !!a && !!b && a.kind === b.kind && a.id === b.id && (a.scene ?? null) === (b.scene ?? null);
const ofFilm = id => ({ kind: "element", id, scene: null, source: "film" });
const ofScene = (scene, id, source = "scene") => ({ kind: "element", id, scene, source });
const isPicture = kind => ["image", "svg", "video", "clip"].includes(kind);

/** Whether what is selected is still in the film. */
function isThere(item) {
  if (item.kind === "cut") return !!joinOf(item);
  if (item.kind === "view") return !!viewsIn(item.scene)[Number(item.id)];
  if (item.kind === "marker") return !!markerAt(item.id);
  if (item.kind === "audio") return !!at(`script/audio/${item.id}`);
  if (item.kind === "element" && item.source === "film") return !!elementOf(item);
  const scene = sceneOf(item.scene);
  if (!scene) return false;
  if (item.kind === "clip") return !!at(`script/scenes/${item.scene}/clips/${item.id}`);
  if (item.kind === "voice") return !!scene.voice;
  return !!elementOf(item);
}

/** What is known about a file. A sound that was made from notes is no file of the project, but the timeline tells its length. */
const assetOf = src => S.assets?.find(asset => asset.src === src) ?? madeOf(src);
const madeOf = src => { const bar = S.line?.audio?.find(bar => bar.synth && bar.src === src); return bar && { src, kind: "sound", seconds: bar.seconds, bytes: 0 }; };
/** Seconds a video or sound can still play from this moment of its file on. */
const leftIn = (src, from = 0, speed) => assetOf(src)?.seconds != null ? lastsFor(speed, from, assetOf(src).seconds) : Infinity;
