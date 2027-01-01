"use strict";

// ---------- A video or picture without its background: who or what of it stays

Object.assign(S, {
  /** A thing that was chosen and has no box yet, by the place where it will be written. */
  thingWant: null,
});

const cutoutOf = value => value == null ? null : isObject(value) ? { on: value.on ?? "person", grow: value.grow ?? 0 } : { on: value, grow: 0 };
const cutoutFrom = ({ on, grow }) => on === "person" && !grow ? "person" : { on, ...(grow && { grow }) };
const GROW = { name: "grow", takes: "number", usual: 0, least: -50, most: 50, soft: [-10, 10], unit: "px", about: "moves the edge outwards, or inwards below 0, which hides a rim of the old background" };

/** The controls, for a clip, a video and a picture. `how` is what a focus has too. */
function viewCutoutPart(how, isImage) {
  const { path } = how.cutout, own = cutoutOf(how.cutout.shown()), isNew = isObject(own?.on) && own.on.since != null, isThing = isObject(own?.on) && !isNew, kind = S.thingWant === path || S.marking?.key === path ? "thing" : !own ? "off" : isNew ? "new" : isThing ? "thing" : "person", now = isImage ? 0 : ms(fileTime(how));
  const send = (change, label = "Change the cutout", base) => sendSteer({ ...how.cutout, ops: () => how.cutout.ops(change(cutoutOf(how.cutout.get()))) }, value => change(cutoutOf(value)), label, base);
  const put = on => now => cutoutFrom({ on, grow: now?.grow ?? 0 });
  const setKind = kind => { S.marking = null; S.thingWant = kind === "thing" ? path : null; if (kind !== "thing") send(kind === "off" ? () => undefined : put(kind === "new" ? { since: now } : "person"), kind === "off" ? "Show the background again" : "Take the background away"); render(); };
  return part("cutout", "Cutout", [
    switchField("What stays", kind, [["off", "Everything", "With its background"], ["person", "Person", "Whoever shows their face most; without a face, all who are seen"], ["thing", "Thing", "Something you mark"], !isImage && ["new", "What is new", "What was not there yet at the moment under the playhead, such as a hand that comes into the picture"]].filter(Boolean), setKind),
    isNew && kind === "new" && h("p", { key: "since", class: "soft" }, `What was not there yet at ${+own.on.since.toFixed(2)} s of the file. `, Math.abs(own.on.since - now) > 0.6 / fps() && h("button", { class: "link", title: "Compare with the moment under the playhead instead", onclick: () => send(put({ ...own.on, since: now })) }, "Compare with this moment")),
    kind === "thing" && h("div", { key: "frame", class: "f" }, viewStage({ key: path, id: "cutout-stage", label: "Box around the thing that stays", src: how.src, t: isImage ? 0 : fileTime(how), kind, on: isThing ? own.on : { box: null }, isWanted: !isThing, hasSecond: !isImage, goTo: goToSecond(how),
      live: on => how.cutout.ops(put(on)(cutoutOf(how.cutout.get()))), end: (on, base) => { S.thingWant = null; return send(put(on), "Mark what stays", base); } })),
    own && numberControl(GROW, { key: `${path}#grow`, path: () => `${path}#grow`, get: () => cutoutOf(how.cutout.shown())?.grow ?? 0, ops: (_, grow) => how.cutout.ops(cutoutFrom({ ...(cutoutOf(how.cutout.get()) ?? { on: "person" }), grow: grow ?? 0 })) }),
    own && viewFaults(({ message, code }) => code === "cutout-lost" && message.startsWith(`${how.told}: `)),
    own && S.picture.slow ? h("p", { key: "slow", class: "lookingat soft", role: "status" }, h("progress", { "aria-hidden": "true" }), "Cutting it out…")
      : own && !isImage && h("p", { key: "about", class: "soft" }, "What lies below it is seen around it. Every second takes some seconds to prepare, and again when its speed changes.")],
  own && h("span", { class: "soft" }, isNew ? "what is new" : isThing ? "a thing" : "a person"));
}

// ---------- What a transition holds on to: the same thing on both sides of a match, and who comes first in a cutout

/** The largest video of a scene that shows at its end or at its start, or picture if that will do. */
function pictureAt(scene, isEnd, withImages) {
  const home = lineScene(scene), out = output(), found = [], isThere = bar => isEnd ? bar.to >= home.to - 1.5 / fps() : bar.from <= home.from + 0.5 / fps();
  const area = item => { const side = (prop, whole) => { const n = read(item, prop); return typeof n === "number" ? n : whole; }; return side("w", out.w) * side("h", out.h); };
  const walk = bars => { for (const bar of list(bars)) { const item = ofScene(scene, bar.id, bar.source); if ((bar.kind === "video" || withImages && bar.kind === "image") && isThere(bar)) found.push({ item, bar, area: area(item) }); walk(bar.inside); } };
  for (const clip of home?.clips ?? []) if (isThere(clip)) found.push({ item: { kind: "clip", id: clip.id, scene }, bar: clip, area: area(ofScene(scene, clip.slot, "layout")) });
  walk(home?.elements);
  return found.sort((a, b) => b.area - a.area)[0] ?? null;
}
/** The videos on both sides of a cut with the seconds of their files that meet there. */
function sidesOf(item, join, withImages) {
  const clip = id => ({ item: { kind: "clip", id, scene: item.scene }, bar: clipBar({ id, scene: item.scene }) });
  const [old, new_] = item.of === "clip" ? [clip(join.before), clip(item.id)] : [pictureAt(join.before, true), pictureAt(item.id, false, withImages)];
  const told = (side, played) => side?.bar && { ...side, name: side.item.id, src: side.bar.src ?? read(side.item, "src"), t: ms(fileAfter(speedAt(side.item), side.bar.in ?? 0, played(side.bar))), isImage: side.bar.kind === "image" };
  // Of the new one that moment can be shown at which the playhead is in it.
  return { old: told(old, bar => join.at - 1 / fps() - bar.from), new: told(new_, () => 0), here: told(new_, bar => clamp(S.t - bar.from, 0, bar.to - bar.from - 1 / fps())) };
}
const joinValues = (item, change) => { const { kind, length, ease, values } = joinOf(item); return write(joinPath(item), joinValue(kind, { length, ease, values: { ...values, ...change } })); };
/** What `match` and `cutout` take besides numbers. */
function viewJoinMarks(item, join) {
  if (!["match", "cutout"].includes(join.kind)) return null;
  const path = joinPath(item), { values } = join, isMatch = join.kind === "match", sides = sidesOf(item, join, !isMatch), names = isMatch ? ["old", "new"] : ["on"], isMarked = isMatch ? values.old != null || values.new != null : isObject(values.on);
  const isThing = isMarked || S.thingWant === path || S.marking?.key.startsWith(`${path}/`), set = (change, label, base) => act(() => joinValues(item, change), label, undefined, base);
  const setKind = kind => { S.marking = null; S.thingWant = kind === "thing" ? path : null; if (kind !== "thing" && isMarked) set(Object.fromEntries(names.map(name => [name, undefined])), "Change what it goes by"); render(); };
  const stage = (name, side, title, words) => h("div", { key: name, class: "f" }, h("span", { class: "lab" }, title), !side ? h("p", { class: "soft" }, "There is no video on this side.")
    : viewStage({ key: `${path}/${name}`, id: `join-${name}`, label: title, src: side.src, t: side.isImage ? 0 : side.t, kind: isMatch ? "place" : "thing", hasSecond: !isMatch && !side.isImage, on: isMatch ? { box: values[name] ?? null } : isObject(values.on) ? values.on : { box: null }, isWanted: isMatch ? values[name] == null : !isObject(values.on), words, live: on => joinValues(item, { [name]: isMatch ? on.box : on }), end: (on, base) => set({ [name]: isMatch ? on.box : on }, "Mark the thing", base) }));
  return h("div", { key: "marks", class: "f" },
    isMatch ? switchField("Goes by", isThing ? "thing" : "face", [["face", "A face", "The largest face on both sides stays in its place and size"], ["thing", "A thing", "Something you mark on both sides"]], setKind)
      : switchField("Comes first", isThing ? "thing" : "person", [["person", "The person", "Whoever shows their face most"], ["thing", "A thing", "Something you mark"]], setKind),
    isThing && (isMatch ? [stage("old", sides.old, `Before the cut, in ${sides.old?.name ?? join.before}`, { first: "Draw a box around it.", second: "Second of the file at the cut" }), stage("new", sides.new, `After the cut, in ${sides.new?.name ?? item.id}`, { first: "Draw a box around the same thing.", second: "Second of the file at the cut" }),
      (values.old == null) !== (values.new == null) && h("p", { key: "half", class: "soft" }, "On the side without a box it takes the largest face.")]
      : stage("on", sides.here, `In ${sides.here?.name ?? item.id}`)));
}
/** What the check says, for this output. What to do about somebody who was not found is a click away here. */
const MARK_IT = { "cutout-lost": "Choose “Thing” and draw a box closely around who or what should stay", "match-lost": "Choose “A thing” and mark it on both sides", "surface-lost": "Mark the corners where the whole surface is seen and sharp, or let the element end before it is hidden" };
const viewFaults = isIt => S.findings.filter(finding => (!finding.outputs.length || finding.outputs.includes(S.out)) && isIt(finding)).map((finding, n) => { const fix = MARK_IT[finding.code] ?? (finding.fix && nameOf(finding.fix)); return h("p", { key: `fault${n}`, class: "lostnote", role: "status", title: finding.fix }, icon("warn"), h("span", null, `${nameOf(bare(finding.message)).trim()}.${fix ? ` ${fix}.` : ""}`)); });
/** Also that no face or person was found, which is told of the video or picture that comes. */
const viewJoinFaults = (item, join) => item.of !== "layer" && viewFaults(({ message, code }) => message.startsWith(`${joinPath(item)}: `)
  || code === { match: "match-lost", cutout: "cutout-lost" }[join.kind] && message.startsWith(item.of === "scene" ? `script/scenes/${item.id}/` : `script/scenes/${item.scene}/clips/${item.id}:`));
/** A sound that is heard over the cut belongs to a clip that is silent unless it is asked for. */
function viewJoinSound(item, join) {
  const id = { "j-cut": item.id, "l-cut": join.before }[join.kind];
  if (!id || item.of !== "clip") return null;
  const path = `script/scenes/${item.scene}/clips/${id}`, src = resolve(`${path}/src`).value;
  return resolve(`${path}/sound`).value === undefined && assetOf(src)?.has_sound && h("button", { key: "heard", disabled: !!S.busy, title: `As loud as in ${fileName(src)}`, onclick: () => act(() => write(`${path}/sound`, 0), `Let ${id} be heard`) }, icon("sound"), `Let ${id} be heard`);
}
