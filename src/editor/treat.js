"use strict";

// ---------- What is done to a sound beside its volume: tone, evenness, room and sides, heard while it is changed

const TONE_NAMES = [["none", "None"], ["clear-voice", "Clear voice"], ["warm", "Warm"], ["deep", "Deep"], ["bright", "Bright"], ["phone", "Phone"]];
/** The same numbers as `TONES` in tone.rs. */
const TONE_KEYS = ["low", "mid", "presence", "high", "body", "low_cut", "high_cut"], TONE_VALUES = { none: [0, 0, 0, 0, 0], "clear-voice": [-1, -2, 4, 2.5, 0, 80], warm: [2, 0, -1.5, -2, 0.4, 30], deep: [2, -1, 0, 1, 0.7, 28], bright: [-1, 0, 2, 4, 0], phone: [0, 4, 0, 0, 0, 350, 3200] };
const TONE_BANDS = [["low", "Bass", "Around 100 Hz. A phone does not play it"], ["mid", "Middle", "Around 1000 Hz"], ["presence", "Presence", "Around 3500 Hz, where speech is understood"], ["high", "Treble", "Above 8000 Hz"]];
/** Says no to everything, also to what the film does with such sounds. */
const UNTREATED = { tone: "none", compress: 0, room: 0, width: 1, pan: 0, channels: "stereo" };
const withoutEmpty = value => { const kept = Object.entries(value).filter(([, one]) => one != null); return kept.length ? Object.fromEntries(kept) : undefined; };
const toneNumbers = tone => isObject(tone) ? tone : Object.fromEntries(TONE_KEYS.map((key, i) => [key, TONE_VALUES[tone ?? "none"]?.[i]]).filter(([, value]) => value != null));
const inDb = value => `${value > 0 ? "+" : ""}${value.toFixed(1)} dB`, inShare = value => `${Math.round(value * 100)}%`;

/** A place of the film that plays over and over while its sound is worked on. */
const trial = new Audio();
let trialNumber = 0;
async function hearTrial({ key, t, isWithout }, ops) {
  const number = ++trialNumber, isOn = S.trialSound?.key === key, at_ = isOn && !trial.paused ? trial.currentTime + S.trialSound.zero : t;
  if (S.playing) stop();
  S.trialSound = { ...S.trialSound, key, t, isWithout, zero: S.trialSound?.zero ?? 0, isWaiting: true };
  render();
  try {
    const told = await api("/api/sound", { output: S.out, now: at_, ops });
    if (number !== trialNumber) return;
    if (!told.src) throw new Error("nothing can be heard here");
    Object.assign(S.trialSound, { zero: told.from, isWaiting: false });
    trial.src = told.src;
    trial.currentTime = Math.max(0, at_ - told.from);
    await trial.play();
  } catch (e) {
    if (number !== trialNumber || e.name === "AbortError") return;
    endTrialSound();
    toast(`It cannot be played: ${reason(e)}`);
  }
  render();
}
function endTrialSound() { trialNumber++; trial.pause(); S.trialSound = null; render(); }
trial.ontimeupdate = () => { const own = S.trialSound; if (own && !own.isWaiting && trial.currentTime + own.zero > own.t + 12) trial.currentTime = Math.max(0, own.t - own.zero); };
trial.onended = () => { if (S.trialSound) endTrialSound(); };

/** `get` reads the treatment, `make` gives the operations for another one, and `t` is a second at which it can be heard. */
function viewTreat(key, get, make, { kind, t, usual = {} }) {
  const value = get() ?? {}, own = S.trialSound?.key === key ? S.trialSound : null, isFilm = kind === "film", hear = (ops, isWithout = own?.isWithout) => hearTrial({ key, t, isWithout }, ops), fresh = changes => () => make(withoutEmpty({ ...get(), ...changes }));
  const put = (changes, label = "Change the sound") => Promise.resolve(act(fresh(changes), label)).then(() => { S.scrub = null; render(); if (own && !own.isWithout && S.trialSound?.key === key) hear([]); });
  const slide = (name, label, now, [least, most, rest], words, change, title) => {
    const scrub = `${key}/${name}`, shown = S.scrub?.key === scrub ? S.scrub.value : now ?? rest;
    return h("label", { key: name, class: "slide", title }, h("span", null, label), h("input", { type: "range", min: String(least), max: String(most), step: "any", value: String(shown), "data-auto": now == null, "aria-valuetext": words(shown), oninput: e => { S.scrub = { key: scrub, value: Number(e.target.value) }; if (own && !own.isWithout) { clearTimeout(S.trialSound.timer); S.trialSound.timer = setTimeout(() => S.trialSound?.key === key && hear(fresh(change(round2(Number(e.target.value))))()), 180); } render(); }, onchange: e => put(change(round2(Number(e.target.value)))), ondblclick: () => put(change(undefined)) }), h("b", { class: "num" }, words(shown)));
  };
  const tone = value.tone, name = tone == null ? "" : isObject(tone) ? "own" : tone, numbers = toneNumbers(tone ?? usual.tone), toneWord = tone => tone == null ? null : isObject(tone) ? "own" : TONE_NAMES.find(([id]) => id === tone)?.[1].toLowerCase();
  const tones = [["", isFilm ? "As it is" : `As the film${toneWord(usual.tone) ? ` (${toneWord(usual.tone)})` : ""}`], ...TONE_NAMES.filter(([id]) => !(isFilm && id === "none")), ["own", "Own"]];
  return h("div", { class: "f looks" },
    h("div", { key: "hear", class: "acts" }, h("button", { disabled: t == null, onclick: () => own ? endTrialSound() : hear([], false) }, icon(own ? "pause" : "play"), own ? "Stop" : "Listen"),
      own && h("button", { "aria-pressed": String(!!own.isWithout), title: "The same place without any of this, as loud as with it", onclick: () => own.isWithout ? hear([], false) : hear(make(isFilm || kind.startsWith("usual") ? undefined : { ...UNTREATED, ...(kind === "music" && { under_tone: 0 }) }), true) }, "Without"), own?.isWaiting && h("span", { class: "soft", role: "status" }, "Mixing…")),
    h("div", { key: "tones", class: "lookrow", role: "group", "aria-label": "Tone" }, tones.map(([id, label]) => h("button", { key: id || "film", "aria-pressed": String(name === id), onclick: () => put({ tone: id === "own" ? { ...numbers } : id || undefined }, "Change the tone") }, label))),
    name === "own" && TONE_BANDS.map(([band, label, title]) => slide(band, label, numbers[band], [-12, 12, 0], inDb, n => ({ tone: withoutEmpty({ ...toneNumbers(get()?.tone ?? numbers), [band]: n ?? 0 }) }), title)),
    name === "own" && slide("body", "Bass on phones", numbers.body, [0, 1, 0], inShare, n => ({ tone: withoutEmpty({ ...toneNumbers(get()?.tone ?? numbers), body: n ?? 0 }) }), "Overtones of the bass, by which one hears it on small speakers"),
    slide("compress", "Evenness", value.compress ?? (isFilm ? undefined : usual.compress), [0, 1, 0], inShare, n => ({ compress: n }), "Loud parts get quieter and quiet ones louder"),
    !isFilm && slide("room", "Room", (value.room ?? usual.room)?.amount ?? value.room ?? usual.room, [0, 1, 0], inShare, n => ({ room: n ? { ...(isObject(get()?.room) && get().room), amount: n } : n === 0 && usual.room ? 0 : undefined }), "How much of a room is heard around it"),
    !isFilm && roomOf(value.room ?? usual.room).amount > 0 && slide("size", "Room size", roomOf(value.room ?? usual.room).size, [0, 1, 0.4], inShare, n => ({ room: { ...roomOf(get()?.room ?? usual.room), size: n } })),
    (kind === "music" || kind === "usual-music") && slide("under_tone", "Clear for speech", value.under_tone ?? usual.under_tone, [-24, 0, 0], n => `${n.toFixed(1)} dB`, n => ({ under_tone: n }), "While someone speaks, only the tones of speech go down, so the music keeps its bass"),
    !isFilm && (value.behind != null || usual.behind != null || exportChoice().surround) && slide("behind", "Behind you, in 5.1", value.behind ?? usual.behind ?? USUAL_BEHIND[kind.replace("usual-", "")], [0, 1, 0], inShare, n => ({ behind: n }), "How much comes from the speakers behind in the film with 5.1 sound. Listen plays stereo, where this changes nothing"),
    !isFilm && slide("width", "Width", value.width ?? usual.width, [0, 2, 1], inShare, n => ({ width: n }), "0% is the same on both sides. Deep tones stay in the middle"),
    !isFilm && !kind.startsWith("usual") && slide("pan", "Left or right", value.pan, [-1, 1, 0], n => Math.abs(n) < 0.01 ? "middle" : `${n < 0 ? "left" : "right"} ${Math.round(Math.abs(n) * 100)}%`, n => ({ pan: n && Math.abs(n) < 0.02 ? undefined : n })),
    !isFilm && !kind.startsWith("usual") && choiceField("Channels", value.channels ?? "stereo", [["stereo", "As recorded"], ["left", "Only the left, on both sides"], ["right", "Only the right, on both sides"], ["swap", "Swapped"], ["mono", "The same on both sides"]], channels => put({ channels: channels === "stereo" ? undefined : channels }, "Change the channels")));
}
/** What comes from behind unless the film says otherwise, as in surround.rs. */
const USUAL_BEHIND = { music: 0.5, ambience: 0.3, background: 0.3 };
const roomOf = room => isObject(room) ? room : { amount: room ?? 0 };
const round2 = n => Math.round(n * 100) / 100;

// ---------- Where it belongs

const filmSound = () => pick(S.film.script.sound) ?? {};
function viewTrackTreat(path, track, bar, role) {
  const isMusic = role === "music";
  return viewTreat(`${path}/treat`, () => resolve(`${path}/treat`).value, value => write(`${path}/treat`, value), { kind: isMusic ? "music" : "effect", t: bar?.from == null ? null : Math.max(0, isMusic ? clamp(S.t, bar.from, Math.max(bar.from, bar.to - 1)) : bar.from - 0.5), usual: isMusic ? filmSound().music ?? {} : {} });
}
const viewVoiceTreat = scene => { const path = `script/scenes/${scene}/voice/treat`, voice = lineScene(scene)?.voice; return viewTreat(path, () => resolve(path).value, value => write(path, value), { kind: "voice", t: voice?.from ?? null, usual: filmSound().speech ?? {} }); };
/** For the sound of a clip or video, which is one value with its role and volume. */
function viewClipTreat(key, get, make, bar) {
  const { role, treat } = soundOf(get());
  return !!role && viewTreat(`${key}/treat`, () => soundOf(get()).treat, value => { const now = soundOf(get()); return make(soundFrom(now.role, now.volume, value)); }, { kind: role === "speech" ? "voice" : "clip", t: bar ? Math.max(bar.from, Math.min(S.t, bar.to - 1)) : null, usual: role === "speech" ? filmSound().speech ?? {} : {} });
}

/** The usual treatment of all speech and all music, and what is done to the film as a whole. */
function viewFilmSound() {
  const shown = S.soundOfFilm ?? "speech", tab = (id, name) => h("button", { key: id, "aria-pressed": String(shown === id), onclick: () => { S.soundOfFilm = id; if (S.trialSound) endTrialSound(); render(); } }, name), voice = S.line?.scenes.find(scene => scene.voice && !scene.voice.planned)?.voice, music = S.line?.audio.find(bar => bar.role === "music" && bar.from != null);
  // `null` switches the level of the film off, and then there is nothing to change.
  const master = resolve("script/master").value, isLevel = master !== null, of = () => withoutEmpty({ tone: resolve("script/master").value?.tone, compress: resolve("script/master").value?.compress });
  const toMaster = value => { const { tone, compress, ...rest } = resolve("script/master").value ?? {}; return write("script/master", withoutEmpty({ ...rest, ...value })); };
  return h("section", { key: "film-sound" }, h("h3", { class: "title" }, "Sound of the film"), h("div", { class: "switch", role: "group", "aria-label": "Which sound" }, tab("speech", "Speech"), tab("music", "Music"), tab("film", "Everything")),
    h("p", { class: "soft" }, { speech: "For all voices, and for clips in which someone speaks.", music: "For all music.", film: "For all of it together, before it is brought to its loudness." }[shown]),
    shown === "film" ? isLevel ? viewTreat("script/master", of, toMaster, { kind: "film", t: S.t }) : h("p", { class: "soft" }, "This film keeps the levels of its files.")
      : [viewTreat(`script/sound/${shown}`, () => resolve(`script/sound/${shown}`).value, value => write(`script/sound/${shown}`, value), { kind: `usual-${shown}`, t: (shown === "speech" ? voice?.from : music && Math.max(music.from, Math.min(S.t, music.to - 1))) ?? null }),
        shown === "music" && plainNumber("script/sound/under", "All of it, while someone speaks", { unit: "dB", hint: "-10", isOptional: true })]);
}
