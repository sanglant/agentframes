"use strict";

// ---------- Skills: how the agent should work on this film, and what it may read of what came with it

const chosenSkills = () => list(pick(S.film?.script.agent)?.skills);
const asksFor = () => [...list(S.skills?.skills).filter(one => one.state === "asks" && chosenSkills().includes(one.name)), ...[S.skills?.own].filter(one => one?.state === "asks")];
async function readSkills() { try { S.skills = await api("/api/skills"); } catch { S.skills ??= { skills: [] }; } render(); }

function setSkill(name, isOn) {
  const next = isOn ? [...chosenSkills(), name] : chosenSkills().filter(one => one !== name);
  return act(() => write("script/agent", next.length ? { skills: next } : undefined), isOn ? `Use the skill ${name}` : `Leave out the skill ${name}`).then(seq => { const one = list(S.skills?.skills).find(one => one.name === name); if (seq && isOn && one?.state === "asks") openSkill(one); });
}
/** Shows the text of a skill, or another of its files. */
async function openSkill(one, file) {
  try {
    const told = await api(`/api/skill?name=${encodeURIComponent(one.name)}${file ? `&file=${encodeURIComponent(file)}` : ""}`);
    // What was read before counts only while nothing has changed.
    if (!file || S.skillOpen?.hash !== told.hash) S.skillSeen = new Set();
    S.skillOpen = told;
    S.skillSeen.add(told.file);
  } catch (e) { toast(`${one.name}: ${reason(e)}`); }
  render();
}
async function allowSkill({ name, hash }) {
  try { S.skills = await api("/api/skill", { allow: name, hash }); S.skillOpen = null; } catch (e) { toast(reason(e)); readSkills(); S.skillOpen = null; }
  render();
}

function viewSkillsButton() {
  if (S.skills === undefined) { S.skills = null; readSkills(); }
  const n = chosenSkills().length, asks = asksFor().length;
  return h("button", { key: "skills", "data-asks": asks > 0, title: asks ? "Something that came with this film waits for your permission" : "How the agent should work on this film", onclick: e => { S.skillOpen = null; readSkills(); openPop({ kind: "skills" }, e.currentTarget.getBoundingClientRect()); } }, icon(asks ? "warn" : "help"), n ? plural(n, "skill") : "Skills");
}
function viewSkillsPop() {
  const open = S.skillOpen, all = list(S.skills?.skills), own = S.skills?.own, close = iconButton("x", "Close", { onclick: closePop });
  if (open) {
    const isFolder = open.name === ".folder", unseen = open.files.filter(file => !S.skillSeen.has(file));
    return [h("header", { key: "head", class: "pophead" }, iconButton("back", "All skills", { onclick: () => { S.skillOpen = null; render(); } }), h("b", { class: "cut", translate: "no" }, isFolder ? "In the folder of the film" : open.name), close),
      open.files.length > 1 && h("div", { key: "files", class: "tongues" }, open.files.map(file => h("button", { key: file, class: "mono", "aria-pressed": String(file === open.file), onclick: () => openSkill(open, file) }, file))),
      h("pre", { key: "text", class: "skilltext", tabindex: "0" }, open.text ?? "This file is no text, or too long to show."),
      open.state === "asks" && h("div", { key: "ask", class: "f" }, h("p", { class: "soft" }, "This came with the film. An agent that follows it may run commands on this computer, so read it first. If it changes, you are asked again."), unseen.length > 0 && h("p", { class: "fault" }, `Not looked at yet: ${unseen.join(", ")}`), h("div", { class: "acts" }, h("button", { class: "main", onclick: () => allowSkill(open) }, "Allow it")))];
  }
  const row = one => h("li", { key: one.name }, h("label", { class: "choice" }, h("input", { type: "checkbox", checked: chosenSkills().includes(one.name), disabled: !!S.busy, onchange: e => setSkill(one.name, e.target.checked) }), h("span", null, h("b", { translate: "no" }, one.name), h("span", { class: one.trouble ? "fault" : "soft" }, ` ${one.trouble ?? one.description}`))),
    one.state === "asks" && h("span", { class: "mark", "data-kind": "warning" }, icon("warn"), "came with the film"), h("button", { class: "link", onclick: () => openSkill(one) }, one.state === "asks" ? "Read and allow" : "Read"));
  const lost = chosenSkills().filter(name => S.skills && !all.some(one => one.name === name));
  return [h("header", { key: "head", class: "pophead" }, h("b", null, "How the agent works"), close),
    h("p", { key: "why", class: "soft" }, "A skill is a text that tells the agent how to go about a film: its manner, its steps, what to ask you."),
    all.length + lost.length > 0 ? h("ul", { key: "list", class: "skills" }, all.map(row), lost.map(name => h("li", { key: name }, h("label", { class: "choice" }, h("input", { type: "checkbox", checked: true, onchange: () => setSkill(name, false) }), h("span", null, h("b", null, name), h("span", { class: "fault" }, " is not on this computer"))))))
      : h("p", { key: "none" }, "There is none yet. Put a folder with a file SKILL.md here:"),
    h("p", { key: "where", class: "path mono" }, S.skills?.folder),
    own && h("div", { key: "own", class: "note f" }, h("p", null, h("b", null, own.state === "asks" ? "Kept from the agent: " : "Also read by the agent: "), own.files.join(", ")), h("p", { class: "soft" }, own.state === "asks" ? "These files lie in the folder of the film, and an agent would follow them by itself. Until you allow it, it starts without them." : "You have allowed these files of the film's folder."), h("div", { class: "acts" }, h("button", { onclick: () => openSkill(own) }, own.state === "asks" ? "Read and allow" : "Read")))];
}
