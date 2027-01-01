"use strict";

// ---------- Export: which output, how large, how many pictures a second, under which name and where

const RATES = [24, 25, 30, 50, 60, 120];
const exportKey = () => `${memory()}:export`;
/** The last choice for this film. */
function exportChoice() {
  if (S.choice) return S.choice;
  let kept = {};
  try { kept = JSON.parse(localStorage.getItem(exportKey())) ?? {}; } catch { /* the usual */ }
  return S.choice = { of: S.out, scale: 1, fps: null, name: "", folder: "", surround: false, hdr: false, ...kept };
}
function choose_(change) {
  Object.assign(exportChoice(), change);
  try { localStorage.setItem(exportKey(), JSON.stringify(S.choice)); } catch { /* private window */ }
  if ("folder" in change || S.places === undefined) lookInto(S.choice.folder);
  render();
}
/** The folders and films at a place, to choose from and to see what is there already. */
async function lookInto(path) {
  const asked = S.askedPlace = path || "out";
  try { const told = await api(`/api/folders?path=${encodeURIComponent(asked)}`); if (S.askedPlace === asked) S.places = told; }
  catch (e) { if (S.askedPlace === asked) S.places = { ...S.places, path: undefined, parent: S.places?.path ?? S.places?.parent, error: reason(e), folders: [], films: [] }; }
  render();
}
function openExport() {
  if (!S.film) return;
  const choice = exportChoice();
  if (choice.of !== "all" && !S.film.outputs.some(out => out.name === choice.of)) choice.of = S.out;
  S.isBrowsing = false;
  lookInto(choice.folder);
  $("export").showModal();
  render();
}
const isExporting = () => S.job?.export || waiting.some(job => job.export);
const isRate = fps_ => fps_ && Math.abs(fps_ - fps()) > 1e-6;
/** Only a film with an HDR clip has something to show in HDR. */
const isHdr = () => { const { of, hdr } = exportChoice(); return !!hdr && S.film.outputs.some(out => out.hdr && (of === "all" || out.name === of)); };
/** The names of the files, as the server gives them. */
function exportNames() {
  const { of, name, fps: rate, surround } = exportChoice(), outs = of === "all" ? S.film.outputs.map(out => out.name) : [of], own = name.trim().replace(/\.mp4$/i, "");
  return outs.map(out => own ? outs.length > 1 ? `${own}-${out}` : own : `${out}${isRate(rate) ? `-${rate}fps` : ""}`).map(one => isHdr() ? `${one}-hdr` : one).flatMap(one => surround ? [`${one}.mp4`, `${one}-5.1.mp4`] : [`${one}.mp4`]);
}
const nameFault = name => /[/\\:*?"<>|]/.test(name) ? "A name cannot have any of / \\ : * ? \" < > |" : /^\.+$/.test(name.trim()) ? "Write a name." : null;

function viewFolders() {
  const { places } = S;
  if (!places) return h("p", { class: "soft", role: "status" }, "Looking…");
  const go = path => choose_({ folder: path });
  return h("div", { class: "folders" }, h("div", { class: "folderbar" }, h("button", { disabled: !places.parent, title: "One folder up", "aria-label": "One folder up", class: "icon", onclick: () => go(places.parent) }, icon("up")), h("span", { class: "mono cut grow", title: places.path }, places.path ?? S.askedPlace), places.home && h("button", { class: "link", onclick: () => go(places.home) }, "Home"), list(places.drives).map(drive => h("button", { key: drive, class: "link", onclick: () => go(drive) }, drive.slice(0, 2))), h("button", { class: "link", onclick: () => go("") }, "The film's folder")),
    places.error ? h("p", { class: "fault" }, places.error) : h("ul", null, places.folders.map(name => h("li", { key: name }, h("button", { ondblclick: () => go(`${slashed(places.path).replace(/\/$/, "")}/${name}`), onclick: () => go(`${slashed(places.path).replace(/\/$/, "")}/${name}`) }, icon("folder"), h("span", { class: "cut" }, name)))), !places.folders.length && h("li", { key: "none", class: "soft" }, "No folders in here.")));
}

function viewExport() {
  const choice = exportChoice(), outs = S.film.outputs, wanted = outs.filter(out => choice.of === "all" || out.name === choice.of), errors = errorsIn(choice.of === "all" ? null : choice.of);
  const big = wanted.find(out => out.w), unsaved = [...S.drafts.values()].filter(draft => draft.state === "clash" || draft.problem).length;
  const close = () => $("export").close(), size = scale => big ? `${big.w * scale} × ${big.h * scale}` : `${scale} ×`, names = exportNames(), alike = name => S.places?.drives ? name.toLowerCase() : name, there = names.filter(name => S.places?.films?.some(film => alike(film) === alike(name))), fault = nameFault(choice.name), rate = isRate(choice.fps) ? choice.fps : null;
  const head = h("div", { key: "top", class: "top" }, h("h2", null, "Export"), iconButton("x", "Close", { onclick: close }));
  if (isExporting()) {
    const share = shareOf(S.job), isWaiting = S.job && !S.job.export;
    return [h("div", { class: "sheet" }, head,
      h("div", { key: "busy", class: "f", role: "status" }, h("p", null, isWaiting ? "Waiting for the preview to finish…" : `${share == null ? "Preparing" : "Rendering"} ${S.job?.output && S.job.output !== "all" ? S.job.output : "the film"}${share == null ? "…" : `, ${share}%`}`),
        h("progress", { max: "100", value: share ?? undefined, "aria-label": "Export progress", ...(share == null && { key: "open" }) }),
        S.job?.export && h("p", { class: "soft num" }, `${Math.round((Date.now() - S.job.since) / 1000)} s so far. You can close this and keep editing; the export stays as it was when it started.`)))];
  }
  const voices = voiceSums();
  return [h("div", { class: "sheet" }, head,
    S.exported && h("div", { key: "done", class: "f exported" }, h("b", { class: "mark", "data-kind": "ok" }, icon("ok"), "Exported"),
      S.exported.films.map(film => h("div", { key: film.file, class: "f" }, h("p", { class: "path mono" }, film.file), film.surround && h("p", { class: "path mono" }, film.surround), [film.subtitles, film.chapters].some(Boolean) && h("p", { class: "soft" }, `Beside it: ${[film.subtitles && "subtitles", film.chapters && "chapters"].filter(Boolean).join(" and ")}`))),
      list(S.exported.findings).filter(one => /^(surround|hdr)/.test(one.code)).map(one => h("p", { key: one.code, class: "mark", "data-kind": "warning" }, icon("warn"), h("span", null, one.message.replace(/^script\S*: /, "")))),
      h("div", { class: "acts" }, h("button", { onclick: () => api("/api/reveal", {}).catch(e => toast(`The folder could not be opened: ${reason(e)}`)) }, icon("folder"), "Open the folder"),
        h("button", { onclick: () => navigator.clipboard.writeText(S.exported.films.flatMap(film => [film.file, film.surround]).filter(Boolean).join("\n")).then(() => { S.copied = true; render(); }, () => toast("The browser did not allow copying")) }, S.copied ? [icon("ok"), "Copied"] : "Copy path"),
        S.exported.films.length === 1 && slashed(S.exported.films[0].file).startsWith(`${slashed(S.film.dir)}/out/`) && h("button", { onclick: () => open(`/films/out/${encodeURIComponent(fileName(slashed(S.exported.films[0].file)))}`, "_blank") }, icon("play"), "Watch")),
      S.exported.revision !== S.film.revision && h("p", { style: "color:var(--warn)" }, "The film has changed since this export.")),
    S.exportError && h("div", { key: "failed", class: "f", role: "alert" }, h("b", { class: "fault" }, "The export did not work"),
      h("p", null, S.exportError.error === "invalid_film" ? plural(list(S.exportError.details).filter(finding => finding.severity === "error").length, "error") + " in the film." : S.exportError.message)),
    viewExportPlatforms(choice),
    outs.length > 1 && h("div", { key: "which", class: "f" }, h("label", { for: "which" }, "Output"),
      h("select", { id: "which", value: choice.of, onchange: e => choose_({ of: e.target.value }) }, h("option", { key: "", value: "all" }, `All ${outs.length} outputs`), outs.map(out => h("option", { key: out.name, value: out.name }, out.name)))),
    h("div", { key: "how", class: "pair" }, h("div", { class: "f" }, h("label", { for: "ex-size" }, "Size"), h("select", { id: "ex-size", class: "num", value: String(choice.scale), onchange: e => choose_({ scale: Number(e.target.value) }) }, [1, 2].map(scale => h("option", { key: scale, value: String(scale) }, `${size(scale)}${scale === 2 ? ", takes longer" : ""}`)))),
      h("div", { class: "f" }, h("label", { for: "ex-fps" }, "Pictures a second"), h("select", { id: "ex-fps", class: "num", value: rate ? String(rate) : "", onchange: e => choose_({ fps: e.target.value ? Number(e.target.value) : null }) }, h("option", { key: "", value: "" }, `${+fps().toFixed(2)}, as the film`), RATES.filter(isRate).map(n => h("option", { key: n, value: String(n) }, `${n}`))))),
    wanted.some(out => out.hdr) && h("div", { key: "hdr", class: "f" }, check("In HDR", !!choice.hdr, isOn => choose_({ hdr: isOn }), "a file of its own"), choice.hdr && h("p", { class: "soft" }, "For YouTube and phones with an HDR screen; takes longer. HDR clips are clearly brighter beside texts than in the preview, so give texts over bright clips a dark panel or an outline. Export the usual film too, for TikTok and for other screens.")),
    h("div", { key: "surround", class: "f" }, check("Also with 5.1 sound", !!choice.surround, isOn => choose_({ surround: isOn }), "a second file"), choice.surround && h("p", { class: "soft" }, "For YouTube, Vimeo and televisions with speakers around you. On phones and laptops it is no better than the usual one, and other apps may refuse it.")),
    h("div", { key: "name", class: "f" }, h("label", { for: "ex-name" }, "Name"), h("span", { class: "unit" }, h("input", { id: "ex-name", value: choice.name, placeholder: wanted.length > 1 ? "Each output keeps its name" : names[0].replace(/\.mp4$/, ""), spellcheck: "false", autocomplete: "off", "aria-invalid": fault ? "true" : null, oninput: e => choose_({ name: e.target.value }) }), wanted.length > 1 && choice.name.trim() ? `-${wanted[0].name}….mp4` : ".mp4"), fault && h("p", { class: "fault", role: "alert" }, fault)),
    h("div", { key: "where", class: "f" }, h("label", { for: "ex-folder" }, "Folder"), h("span", { class: "unit" }, h("input", { id: "ex-folder", class: "mono", value: choice.folder, placeholder: `${S.film.dir}/out`, spellcheck: "false", autocomplete: "off", onchange: e => choose_({ folder: e.target.value.trim() }) }), h("button", { "aria-expanded": String(!!S.isBrowsing), onclick: () => { S.isBrowsing = !S.isBrowsing; render(); } }, icon("folder"), "Choose")), S.isBrowsing ? viewFolders() : S.places?.error && h("p", { class: "soft" }, S.places.error)),
    there.length > 0 && h("p", { key: "there", class: "mark", "data-kind": "warning" }, icon("warn"), h("span", null, `${there.join(", ")} ${there.length > 1 ? "are" : "is"} there already and will be replaced.`)),
    errors.length > 0 && h("div", { key: "errors", class: "f" }, h("p", { class: "fault" }, `Fix ${plural(errors.length, "error")} before exporting.`)),
    voices.missing + voices.unchecked + voices.near > 0 && h("div", { key: "voices", class: "f" }, h("b", null, "Voices and captions"), viewVoiceSums()),
    unsaved > 0 && h("p", { key: "unsaved", style: "color:var(--warn)" }, `${plural(unsaved, "change")} not saved yet will not be in the film.`),
    h("div", { key: "acts", class: "acts" },
      errors.length ? h("button", { class: "main", onclick: () => { close(); show("problems"); } }, "Show problems")
        : h("button", { class: "main", disabled: !!fault, onclick: async () => { await flush(); Object.assign(S, { exported: null, exportError: null, copied: false, isBrowsing: false }); startRender({ export: true, output: choice.of, scale: choice.scale, ...(rate && { fps: rate }), ...(choice.name.trim() && { name: choice.name.trim().replace(/\.mp4$/i, "") }), ...(choice.folder && { folder: choice.folder }), ...(choice.surround && { surround: true }), ...(isHdr() && { hdr: true }) }); } }, there.length ? "Replace" : S.exported ? "Export again" : "Export"),
      h("button", { onclick: close }, "Close")))];
}

// ---------- What has slipped: things with a time of the film that lie over another moment since a scene changed

function tellSlipped(slipped) {
  if (!slipped?.length) return;
  const all = slipped.filter(one => at(one.path)), names = all.map(one => one.path.split("/").pop());
  if (!all.length) return;
  const along = () => act(() => all.flatMap(({ path, keep, at: was }) => {
    const own = at(path), by = keep - was;
    if (path.startsWith("script/audio/")) return [{ op: "set", path: `${path}/at`, value: ms(Math.max(0, keep)) }];
    const item = ofFilm(own.id), to = read(item, "to");
    return writes(item, { from: ms(Math.max(0, keep)), ...(to != null && { to: ms(Math.max(keep + 0.1, to + by)) }) });
  }), "Move along");
  toast(all.length === 1 ? `${names[0]} stays at ${short(all[0].at)} of the film: before that was ${all[0].was}, now it is ${all[0].is}.` : `${names.join(", ")} stay at their seconds of the film, but the scenes below have moved.`, [["Move along", along], ["Leave it", () => {}]], "slipped");
}
