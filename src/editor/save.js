"use strict";

// ---------- Talking to the server. Edits and reads of the film run one after the other.

async function api(path, body) {
  let answer;
  try {
    answer = await fetch(path, body && { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  } catch {
    throw Object.assign(new Error("the server does not answer"), { isOffline: true });
  }
  const told = await answer.json();
  if (!answer.ok) throw Object.assign(new Error(told.message || told.error), { status: answer.status, told });
  return told;
}

/** For what takes long: the server works on without a connection, and is asked now and then. */
async function apiLater(path) {
  for (;;) {
    const told = await api(`${path}&later=1`);
    if (!told.working) return told;
    await pause(400);
  }
}

let chain = Promise.resolve();
const serial = work => { const done = chain.then(work); chain = done.catch(() => {}); return done; };

/** Everything over time, or nothing while the film has errors that stop it. */
const readLine = out => api(`/api/timeline${out ? `?output=${encodeURIComponent(out)}` : ""}`).catch(e => { if (e.isOffline) throw e; return null; });

async function load() {
  const asked = S.out;
  let film, check, history, line;
  // The check looks at a video that is followed or stabilized, which can take seconds the first time. Nobody waits for that.
  const checking = api("/api/check").catch(error => ({ error }));
  try {
    [film, history, line] = await Promise.all([api("/api/film"), api(`/api/history?count=${S.reach}`), readLine(S.out)]);
    check = await Promise.race([checking, pause(S.film ? 250 : 1500)]);
    if (check?.error) throw check.error;
  } catch (e) {
    if (e.isOffline) S.offline = true; else S.broken = e.message;
    return render();
  }
  const first = !S.film, wasAt = S.changes.at(-1)?.seq ?? 0, before = timesOf(S.sel), changed = S.film?.revision !== film.revision, view = S.pick?.kind === "view" ? viewsIn(S.pick.scene)[Number(S.pick.id)] : null;
  S.changes = history.changes;
  // Every undo adds an entry, so a long chain of them reaches back behind the ones that were read. More are slow to read.
  const seqs = new Set(S.changes.map(change => change.seq));
  if (S.changes.length >= S.reach && S.reach < 1000 && (S.changes.some(change => change.undoes != null && !seqs.has(change.undoes)) || !nextUndo(steps()))) {
    S.reach = 1000;
    S.changes = (await api(`/api/history?count=${S.reach}`).catch(() => history)).changes;
  }
  // From here to the choice of the output nothing may wait, or a picture would be asked of an output that is not there.
  Object.assign(S, { film, line, findings: check?.findings ?? S.findings, checking: check ? null : film.revision, broken: null, offline: false });
  if (!check) checking.then(late => { if (S.checking !== film.revision) return; S.checking = null; if (late.revision === S.film.revision) S.findings = late.findings; render(); });
  if (changed) { S.blocked.clear(); S.playError = null; }
  // Selecting something new waits for the film that has it.
  if (view) keepView(view);
  const landing = S.landing;
  S.landing = null;
  landing?.();
  if (!film.outputs.some(out => out.name === S.out)) S.out = film.outputs[0]?.name ?? null;
  const news = first ? [] : history.changes.filter(change => change.seq > wasAt);
  for (const op of news.flatMap(change => change.ops)) if (op.op === "rename") keepUp(op);
  if (first) boot();
  // The output that was shown can be gone, and its timeline with it.
  if (asked && asked !== S.out || S.line && S.line.output !== S.out) S.line = await readLine(S.out);
  if (S.pick && !isThere(S.pick)) S.pick = S.inside = null;
  S.more = S.pick ? S.more.filter(isThere) : [];
  if (S.sel == null || !sceneOf(S.sel)) S.sel = sceneAt(S.t) ?? scenes()[0]?.id ?? null;
  const now = timesOf(S.sel);
  // The picture stays at the same moment of the same scene when scenes before it change.
  if (!first && !S.playing && before && now && S.t >= before.start && S.t < before.start + before.seconds) S.t = now.start + Math.min(S.t - before.start, now.seconds);
  if (!S.playing) S.t = snap(S.t);
  if (changed && S.run) refreshRun(); else if (changed && S.playing && S.reel.to === Infinity && !isCurrent()) drawOn(); else if (changed && S.loop && S.playing) loopAgain();
  settle();
  tellOthers(news.filter(change => change.author !== "editor"));
  render();
  wantPicture();
}

/** Keeps the selection and unsaved texts on a scene that someone renamed. */
function keepUp({ path, id }) {
  const renamed = path.slice(0, path.lastIndexOf("/") + 1) + id;
  if (path === `script/scenes/${S.sel}`) S.sel = id;
  if (S.pick && path === `script/scenes/${S.pick.scene}`) S.pick = { ...S.pick, scene: id };
  else if (S.pick && /\/(elements|clips|audio)\/[^/]+$/.test(path) && path.endsWith(`/${S.pick.id}`)) S.pick = { ...S.pick, id };
  for (const [old, draft] of [...S.drafts]) if (old.startsWith(path + "/")) {
    S.drafts.delete(old);
    draft.path = renamed + old.slice(path.length);
    S.drafts.set(draft.path, draft);
  }
}

function tellOthers(changes) {
  if (!changes.length) return;
  const who = changes.every(change => change.author === "outside") ? "The files were changed outside the editor" : "The agent changed the film";
  const touched = [...new Set(changes.flatMap(change => change.touched).map(path => /^script\/scenes\/([^/]+)/.exec(path)?.[1]).filter(sceneOf))];
  const what = changes.length === 1 ? describe(changes[0]) : plural(changes.length, "change");
  for (const id of touched) { S.fresh.set(id, changes.at(-1).seq); setTimeout(() => { S.fresh.delete(id); render(); }, 2500); }
  const other = touched.find(id => id !== S.sel);
  toast(`${who}: ${what}`, other && touched.length === 1 ? ["Show", () => select(other)] : ["History", () => show("history")], "others");
}

async function poll() {
  try {
    await serial(async () => {
      const { revision, notes: notesKey } = await api("/api/revision");
      const wasAway = S.offline;
      S.offline = false;
      if (S.broken || wasAway || revision !== S.film?.revision) await load();
      // Whether a note's scene is gone, and how much was changed by hand, follow from the film.
      const known = `${notesKey}/${S.film?.revision}`;
      if (known !== S.notesKey) await readNotes(known);
      if (wasAway) flush();
    });
  } catch (e) {
    const known = e.isOffline ? S.offline : S.broken === e.message;
    if (e.isOffline) S.offline = true; else S.broken = e.message;
    if (!known) render();
  }
  setTimeout(poll, 1000);
}

// ---------- Unsaved values. A draft holds what the user sees in a field until the server has it.

const INVALID = Symbol("invalid");

/** `parse` turns what was typed into the value, `undefined` to take it away, or throws what is wrong with it. A value that
 *  is written in more than one place, or read from another one, brings `ops` and `look`; `done` gets the step once it is saved. */
function type(path, raw, { label, parse = raw => raw, delay = 500, ops, look, done }) {
  const draft = S.drafts.get(path) || { path, was: look ? look() : at(path), state: "typing", ops, look, done };
  Object.assign(draft, { raw, label, problem: null });
  try { draft.value = parse(raw); } catch (e) { Object.assign(draft, { value: INVALID, problem: e.message }); }
  S.drafts.set(path, draft);
  clearTimeout(draft.timer);
  if (draft.state !== "clash") {
    if (draft.state === "refused") draft.state = "typing";
    if (draft.state === "typing" && same(draft.value, draft.was)) S.drafts.delete(path);
    else if (!draft.problem) draft.timer = setTimeout(save, delay, path);
  }
  // The picture shows what is typed at once; it is written a moment later.
  if (!draft.problem) S.drafts.size ? tryLive(draftOps) : endLive(false);
  render();
}

const save = path => {
  clearTimeout(S.drafts.get(path)?.timer);
  return serial(() => saving(path));
};

async function saving(path, isRetry) {
  const draft = S.drafts.get(path);
  if (!draft || draft.problem || draft.state !== "typing") return;
  clearTimeout(draft.timer);
  const sent = draft.value;
  draft.state = "saving";
  render();
  try {
    const ops = draft.ops ? draft.ops(sent) : [sent === undefined ? { op: "remove", path } : { op: "set", path, value: sent }];
    const told = ops.length ? await api("/api/edit", { base: S.film.revision, ops }) : null;
    if (told) { S.own.add(told.seq); fields.set(told.seq, path); }
    Object.assign(draft, { was: sent, state: "typing" });
    await load();
    tellSlipped(told?.slipped);
    if (told) draft.done?.(told.seq);
    if (S.drafts.has(path) && draft.state === "typing" && !draft.problem) draft.timer = setTimeout(save, 500, path);
  } catch (e) {
    if (e.isOffline) { S.offline = true; draft.state = "typing"; }
    else if (e.status === 409) {
      draft.state = "typing";
      await load();
      if (!isRetry) await saving(draft.path, true);
    } else Object.assign(draft, { state: "refused", problem: reason(e) });
  }
  settleLive();
  render();
  wantPicture();
}

/** Compares every draft with what the film says now. */
function settle() {
  for (const [path, draft] of [...S.drafts]) {
    const theirs = draft.look ? draft.look() : at(path), holder = /^(script\/scenes\/[^/]+|script\/(?:audio|elements)\/[^/]+|template\/tokens\/[^/]+\/[^/]+)\//.exec(path)?.[1];
    draft.isGone = !!holder && at(holder) === undefined;
    if (!draft.isGone && same(theirs, draft.value)) { clearTimeout(draft.timer); S.drafts.delete(path); }
    else if (!draft.isGone && same(theirs, draft.was)) { if (draft.state === "clash") { draft.state = "typing"; draft.timer = setTimeout(save, 0, path); } }
    else { clearTimeout(draft.timer); Object.assign(draft, { state: "clash", theirs }); }
  }
}

function useMine(path) {
  const draft = S.drafts.get(path);
  Object.assign(draft, { was: draft.look ? draft.look() : at(path), state: "typing" });
  save(path);
}
const useTheirs = path => { S.drafts.delete(path); render(); };
/** Arrow keys change a value many times: `live` or something else shows it at once, and `write` sends it when they rest. */
function restKeys(key, write, live) {
  if (S.rest && S.rest.key !== key) endRest();
  clearTimeout(S.rest?.timer);
  S.rest = { key, write, live, timer: setTimeout(endRest, REST) };
}
function endRest() {
  const { rest } = S;
  if (!rest) return;
  clearTimeout(rest.timer);
  S.rest = null;
  return rest.write();
}
/** Also what the arrow keys have changed and is waiting for them to rest. */
const flush = () => Promise.all([S.marking?.timer && endMarking(), endRest(), ...[...S.drafts.values()].filter(draft => draft.state === "typing" && !draft.problem).map(draft => save(draft.path))]);
const reason = e => e.told?.details?.[0]?.message ? bare(e.told.details[0].message) : e.message;
const bare = message => message.replace(/^(script|template)\/\S+: (?=\S)/, "");

/** A change by a button or a pointer. `make` gets the newest film and returns the operations. A pointer gives as `base` the
 *  revision it started from, so that nobody else's change of the same value is overwritten. */
async function act(make, label, after, base) {
  const active = document.activeElement, field = active?.matches("input:not([type=checkbox])") ? active : {};
  S.busy++;
  await flush();
  return serial(async () => {
    let ops = null;
    try {
      ops = make();
      if (!ops?.length) return;
      render();
      // What this page itself has saved since then is no conflict. An undo gives a film its old revision back, so the last counts.
      const from = S.changes.findLastIndex(change => change.revision === base), isOwn = from >= 0 && S.changes.slice(from + 1).every(change => S.own.has(change.seq));
      const told = await api("/api/edit", { base: base && !isOwn ? base : S.film.revision, ops });
      S.own.add(told.seq);
      fields.set(told.seq, field);
      S.clash = null;
      S.landing = after;
      await load();
      tellSlipped(told.slipped);
      return told.seq;
    } catch (e) {
      if (e.isOffline) S.offline = true;
      else if (e.status === 409) { S.clash = { make: () => ops, label, after, paths: list(e.told.details).map(item => place(item.path)) }; await load(); }
      else if (e.told?.error === "in_use") toast(`${label}: not possible, it is still used at ${list(e.told.details).map(place).join(", ")}`);
      else toast(`${label}: ${reason(e)}`);
    } finally {
      S.busy--;
      if (!S.busy) S.live = S.rest?.live ?? null;
      settleLive();
      render();
      wantPicture();
    }
  });
}

// ---------- Scenes

function duplicate(id) {
  const copy = freeId(id), all = scenes(), next = all[all.findIndex(scene => scene.id === id) + 1]?.id;
  act(() => [{ op: "insert", path: "script/scenes", value: { ...structuredClone(sceneOf(id)), id: copy }, ...(next && { before: next }) }],
    "Duplicate scene", () => { S.sel = copy; S.jump = true; }).then(land);
}
function remove(id) {
  const all = scenes(), i = all.findIndex(scene => scene.id === id), next = (all[i + 1] || all[i - 1])?.id;
  act(() => [{ op: "remove", path: `script/scenes/${id}` }], "Delete scene", () => { S.sel = next ?? null; S.jump = true; }).then(seq => {
    land();
    if (!seq) return;
    toast(`Deleted scene ${id}`, ["Undo", () => takeBack(steps().find(step => step.active.includes(seq)))]);
    document.querySelector(".scene[data-on=true] .pick")?.focus();
  });
}
/** Goes to the selected scene once the film with it has been read. */
function land() {
  if (!S.jump) return;
  S.jump = false;
  select(S.sel, true);
}
function move(id, before) {
  if (before !== id) act(() => [{ op: "move", path: `script/scenes/${id}`, ...(before && { before }) }], "Move scene");
}
function step(id, by) {
  const all = scenes(), i = all.findIndex(scene => scene.id === id);
  if (i + by >= 0 && i + by < all.length) move(id, all[i + (by < 0 ? by : by + 1)]?.id);
}
function changeLayout(id, layout) {
  act(() => {
    const extra = missingFields(layout, sceneOf(id));
    return [{ op: "set", path: `script/scenes/${id}/layout`, value: layout }, ...Object.entries(extra).map(([name, value]) => ({ op: "set", path: `script/scenes/${id}/fields/${name}`, value }))];
  }, "Change layout");
}
function select(id, isForced) {
  S.sel = id;
  S.pick = S.inside = null;
  S.more = [];
  if (S.tab !== "styles") S.tab = "props";
  const isInside = sceneAt(S.t) === id;
  if ((!isInside || isForced) && middle(id) != null) seek(middle(id), true);
  render();
  wantPicture();
}
const show = tab => { S.tab = tab; render(); };

// ---------- History. Saves of one field while typing are one step for the user.

/** What each save of this page came from: the path of what was typed, the slider or field in use, or else something of its own. */
const fields = new Map();
function steps() {
  const by = new Map(S.changes.map(change => [change.seq, change]));
  const undoers = seq => S.changes.filter(change => change.undoes === seq);
  const isUndone = seq => undoers(seq).some(change => !isUndone(change.seq));
  const depth = change => change.undoes == null ? 0 : 1 + (by.has(change.undoes) ? depth(by.get(change.undoes)) : 0);
  const root = change => by.has(change.undoes) ? root(by.get(change.undoes)) : change;
  const group = new Map(), found = [];
  S.changes.forEach((change, i) => {
    const last = S.changes[i - 1];
    const isTyping = last && [last, change].every(({ author, undoes }) => author === "editor" && undoes == null) && change.at - last.at < 20000 && fields.get(last.seq) === fields.get(change.seq)
      && (typeof fields.get(change.seq) === "string" || [last, change].every(({ ops }) => ops.length === 1 && ops[0].op === "set") && same(last.touched, change.touched));
    group.set(change.seq, isTyping ? group.get(last.seq) : change.seq);
  });
  for (const change of S.changes) {
    const own = root(change), id = `${group.get(own.seq)}/${depth(change)}`, last = found.at(-1);
    if (last?.id === id) last.members.push(change); else found.push({ id, depth: depth(change), author: change.author, root: own, members: [change] });
  }
  for (const step of found) {
    step.active = step.members.filter(change => !isUndone(change.seq) && change.ops.length).map(change => change.seq);
    step.last = step.members.at(-1);
    if (step.depth && !same(step.root, step.last)) step.root = root(step.members[0]);
  }
  return found.reverse();
}
const nextUndo = all => all.find(step => step.author === "editor" && step.depth % 2 === 0 && step.active.some(seq => !S.blocked.has(seq)));
function nextRedo(all) {
  for (const step of all.filter(step => step.author === "editor")) {
    if (step.depth === 0) return null;
    if (step.depth % 2 && step.active.length) return step;
  }
}

/** Takes back a step, or the one that a function finds once all changes before have been read: two quick undos are two steps. */
async function takeBack(given) {
  await flush();
  await serial(async () => {
    const step = typeof given === "function" ? given(steps()) : given;
    if (!step) return;
    S.busy++;
    render();
    for (const seq of step.active.toReversed()) {
      try {
        S.own.add((await api("/api/undo", { seq })).seq);
      } catch (e) {
        if (e.isOffline) S.offline = true;
        else if (e.status === 409) toast(`Not undone: ${list(e.told.details).map(item => place(item.path)).join(", ") || "it"} has changed since`, ["History", () => show("history")]);
        else toast(`Not undone: ${reason(e)}`);
        await load();
        S.blocked.add(seq);
        break;
      }
    }
    await load();
    S.busy--;
    const scene = /^script\/scenes\/([^/]+)/.exec(step.root.touched[0])?.[1];
    if (scene && scene !== S.sel && sceneOf(scene) && S.pick?.scene !== scene) select(scene);
    render();
    wantPicture();
  });
}
const undo = () => takeBack(nextUndo);
const redo = () => takeBack(nextRedo);

/** A path in the words of the page. */
function place(path) {
  const [root, kind, id, ...rest] = path.replace(/\/\/\w+$/, "").split("/");
  const tail = rest.filter(step => !["fields", "elements", "overrides", "clips"].includes(step)).join(" · ");
  if (root === "script" && kind === "scenes" && rest[0] === "camera") return `the camera of ${id}`;
  if (root === "script" && kind === "scenes") return id ? `${id}${tail ? " · " + tail : ""}` : "the order of scenes";
  if (root === "template" && kind === "tokens") {
    const [name, ...inner] = rest;
    return `${{ colors: "colour", text: "text style", fonts: "font" }[id] || id} ${name ?? ""}${inner.length ? " · " + inner.join(" · ") : ""}`.trim();
  }
  if (root === "template" && kind === "layouts") return `layout ${id}${tail ? " · " + tail : ""}`;
  if (root === "script" && kind === "elements" || kind === "audio") return id ? `${id}${tail ? " · " + tail : ""}` : kind === "audio" ? "the sounds" : "the layers";
  return [kind, id, ...rest].filter(Boolean).join(" · ") || root;
}
const shown = value => typeof value === "string" ? quoted(value) : typeof value === "number" ? String(value) : Array.isArray(value) ? plural(value.length, "row") : "";
function describe({ ops }) {
  if (!ops.length) return "Start of the history";
  const [op] = ops, words = { from: "start", to: "end", in: "start in the file", out: "end in the file", w: "width", h: "height", at: "start" }, isScene = /^script\/scenes(\/[^/]+)?$/.test(op.path), id = op.path.split("/").pop();
  const more = ops.length > 1 ? ` and ${ops.length - 1} more` : "";
  if (op.op === "insert") return (isScene ? `added scene ${op.value?.id}` : `added ${idOf(op.value) ?? "an item"} to ${place(op.path)}`) + more;
  if (op.op === "remove") return (isScene ? `deleted scene ${id}` : `removed ${place(op.path)}`) + more;
  if (op.op === "move") return (isScene ? `moved scene ${id}` : `moved ${place(op.path)}`) + more;
  if (op.op === "rename") return `renamed ${place(op.path)} to ${op.id}${more}`;
  const value = shown(op.value);
  return `${place(op.path).replace(/[^ ]+$/, last => words[last] ?? last)}${value && ` → ${value}`}${more}`;
}

