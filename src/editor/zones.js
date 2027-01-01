"use strict";

// ---------- What apps lay over an upright film: shown over the picture, never in the film

/** Zones of the platforms over the picture: those that are kept on, and those that a pointer rests on. */
const platformOf = key => S.platforms?.platforms.find(one => one.key === key);
const formatNow = () => list(S.film?.script.formats).find(format => format.name === output()?.format);
const isUpright = () => { const out = output(); return !!out?.w && Math.abs(out.w / out.h / (9 / 16) - 1) <= 0.01; };
const madeFor = () => list(formatNow()?.platforms);
const ZONE_WORDS = { header: "Header", caption: "Name, caption and sound", buttons: "Buttons", edge: "" };
async function readPlatforms() { if (S.platforms !== undefined) return; S.platforms = null; try { S.platforms = await api("/api/platforms"); } catch { S.platforms = undefined; } render(); }

/** The box that all platforms of a format leave free, in shares, or nothing if it is for none. */
function freeIn(format) {
  const all = list(list(S.film.script.formats).find(own => own.name === format)?.platforms).map(key => platformOf(key)?.free).filter(Boolean);
  if (!all.length) return null;
  const x = Math.max(...all.map(box => box[0])), y = Math.max(...all.map(box => box[1]));
  return [x, y, Math.min(...all.map(box => box[0] + box[2])) - x, Math.min(...all.map(box => box[1] + box[3])) - y];
}

const shownZones = () => !isUpright() ? [] : S.zonesOver ? [S.zonesOver].flat() : S.zonesOn ? madeFor().length ? madeFor() : ["tiktok"] : S.isOverZone ? madeFor() : [];
/** The layer has its own place below the marks, so that it stays while the film plays. */
function viewZones() {
  const keys = shownZones();
  if (S.mode !== "montage" || !keys.length || !S.platforms) return [];
  return keys.flatMap(key => list(platformOf(key)?.zones).map((zone, i) => h("i", { key: `${key}${i}`, "data-what": zone.what, style: zone.box.map((share, n) => `${["left", "top", "width", "height"][n]}:${(share * 100).toFixed(3)}%`).join(";") }, keys.length === 1 && ZONE_WORDS[zone.what] && h("b", null, ZONE_WORDS[zone.what]))));
}
const drawZones = () => patch($("zones"), viewZones());
const overZones = keys => ({ onpointerenter: () => { S.zonesOver = keys; drawZones(); }, onpointerleave: () => { S.zonesOver = null; drawZones(); } });
function keepZones(isOn) { S.zonesOn = isOn; try { localStorage.setItem("agentframes:zones", isOn ? "1" : ""); } catch { /* private window */ } render(); }
try { S.zonesOn = !!localStorage.getItem("agentframes:zones"); } catch { /* private window */ }

/** Whether what is being dragged lies under one of the apps that the film is for. */
function watchZones() {
  const to = S.ghost?.to, was = S.isOverZone, out = output(), isHit = !!to && !S.ghost.isDone && S.platforms && madeFor().some(key => list(platformOf(key)?.zones).some(({ box: [x, y, w, high] }) => { const all = boundsOf(cornersOf(to)); return all.l < (x + w) * out.w - 6 && all.r > x * out.w + 6 && all.t < (y + high) * out.h - 6 && all.b > y * out.h + 6; }));
  S.isOverZone = isHit;
  if (isHit !== was) drawZones();
}

function setPlatforms(keys) {
  const { name } = formatNow();
  // Formats have names and no ids, so the list is written as a whole.
  return act(() => [{ op: "set", path: "script/formats", value: S.film.script.formats.map(({ platforms, ...own }) => own.name === name ? { ...own, ...(keys.length && { platforms: keys }) } : { ...own, ...(platforms && { platforms }) }) }], "Change the platforms");
}
const PLATFORM_ORDER = ["tiktok", "reels", "shorts", "tiktok-ad", "reels-ad", "shorts-ad"];
function viewZonesButton() {
  if (!isUpright()) return null;
  readPlatforms();
  const own = madeFor();
  return h("button", { key: "zones", class: "bare", "aria-pressed": String(!!S.zonesOn), title: "What TikTok, Reels and Shorts lay over the film. Rest here to see it, click to choose", ...overZones(own.length ? own : ["tiktok"]), onclick: e => openPop({ kind: "zones" }, e.currentTarget.getBoundingClientRect()) }, icon("phone"), own.length ? plural(own.length, "platform") : "Platforms");
}
function viewZonesPop() {
  const own = madeFor(), all = list(S.platforms?.platforms), row = ({ key, name, source }) => h("li", { key, ...overZones([key]) }, h("label", { class: "choice", title: source }, h("input", { type: "checkbox", checked: own.includes(key), disabled: !!S.busy, onfocus: () => { S.zonesOver = [key]; drawZones(); }, onblur: () => { S.zonesOver = null; drawZones(); }, onchange: e => setPlatforms(PLATFORM_ORDER.filter(one => one === key ? e.target.checked : own.includes(one))) }), h("span", null, name)));
  return [h("header", { key: "head", class: "pophead" }, h("b", null, "Where it will be seen"), iconButton("x", "Close", { onclick: () => { S.zonesOver = null; closePop(); } })),
    h("p", { key: "why", class: "soft" }, "You are warned when a text or a picture lies under what these apps show. Rest on a name to see it."),
    h("ul", { key: "posts", class: "apps" }, all.filter(one => !one.key.endsWith("-ad")).map(row)),
    h("h3", { key: "ads", class: "lab" }, "As an advertisement", h("span", { class: "soft" }, " more is covered")), h("ul", { key: "adlist", class: "apps" }, all.filter(one => one.key.endsWith("-ad")).map(row)),
    check("Keep the zones on the picture", !!S.zonesOn, keepZones, "also while it plays, never in the film")];
}

// ---------- An output for a platform

const addForPlatform = (key, name) => addOutput("/api/format", { name: freeId("tall", new Set(list(S.film.script.formats).map(format => format.name).concat(list(S.film.script.languages)))), platforms: [key], from: output().format }, name);
function viewPlatformShapes() {
  readPlatforms();
  return h("div", { class: "tongues" }, list(S.platforms?.platforms).map(({ key, name }) => h("button", { key, title: "1080 × 1920, with everything where the app leaves it free", onclick: () => addForPlatform(key, name) }, name)));
}
/** Chooses the output by where it goes, or makes one for it. */
function viewExportPlatforms(choice) {
  readPlatforms();
  const now = S.film.outputs.find(out => out.name === choice.of), forNow = out => list(list(S.film.script.formats).find(format => format.name === out?.format)?.platforms);
  return h("div", { key: "apps", class: "f" }, h("span", { class: "lab" }, "For"), h("div", { class: "tongues", role: "group", "aria-label": "Where it will be seen" }, list(S.platforms?.platforms).filter(one => !one.key.endsWith("-ad")).map(({ key, name }) => {
    const fits = S.film.outputs.filter(out => forNow(out).includes(key)), best = fits.find(out => out.language === now?.language) ?? fits[0];
    return h("button", { key, "aria-pressed": String(forNow(now).includes(key)), title: best ? `The output ${best.name}` : `Adds an upright output for ${name}, to look through before you export it`, onclick: () => best ? choose_({ of: best.name }) : ($("export").close(), addForPlatform(key, name)) }, !best && icon("plus"), name);
  })));
}
