---
refs: ["src/project/tone.rs", "src/project/mixer.rs#treated", "src/project/mixer.rs#sum", "src/project/sound.rs#line", "src/editor/treat.js", "tests/treat.rs"]
tags: []
---

# Tone, evenness and room of sounds

Scope: How a sound is treated beside its volume, where in the mix that happens, and why there.

## Decisions

- Everything that belongs to one sound (`channels`, `tone`, `compress`, `width`, `pan`) is done once to the part of the file that plays, and the result is a file in the cache (`Tape::treated`). Its loudness is then that of what is heard, so more bass does not make a track louder, and the mixer knows nothing of it.
- A room and `under_tone` are made in `Mixer::sum`: they follow the fades and the ducking, which are not in the file. A line with a room is read from so long before a block as its tail lasts, or the tail would change where two blocks meet.
- What the master does comes last in `sum`, before anything is measured, or the film would miss its `lufs`. Its compressor counts from the level of speech, which is known beforehand.
- A tone and `compress` leave a sound as loud as it was without them (`Tape::learned`), by at most 12 dB, also an effect that nothing levels afterwards: otherwise `deep` is mostly louder, and a comparison says nothing. Shorter sounds than the meter needs are measured with silence behind them. `compress` counts from the loudness after the tone. So the same number does the same to a quiet and to a loud file.
- Where a loop turns is taken from the untreated file: a tail or a filter would move it.
- `deep` and `warm` have `body`, overtones of the bass. People watch on phones, whose speakers play nothing below about 300 Hz: more `low` alone made music 4 dB quieter there, because the loudness counts what nobody hears. Judge a change of a tone with everything below 400 Hz cut off, too.
- The mix stays at 16 bits. Measured with ffmpeg 6.1.1, their error is at -96 dB and that of AAC at -67 dB with 320 kbit/s, so 24 bits would change nothing in the film.
- Effects get no other fade in by themselves, because that would change films that exist. Whatever adds an effect writes `"fade_in": 0`.
- New films have values in `sound` (the starter): a clear voice, and music that makes way for it. They give music no tone: the user compared, found the untouched music subtler, and wants `deep` as a choice. Without the key a film sounds as before, sample by sample.
- Dolby Atmos cannot be encoded by ffmpeg.

## Gotchas

- A treated file is `w64` with 32-bit numbers: it may be louder than full scale, and a WAV ends at 4 GB. An hour takes 1.4 GB until `sweep` clears it.
- For an hour of speech the first careful mix takes three times as long as without (60 s against 20 s on four cores). Meanwhile the rough mix treats while it reads (`Tape::live`) and guesses the loudness from the first half minute.
- Two scenes that share a clip are two sounds, each treated from a second before its first frame. The filters fit together there; how loud each part is made may differ a little, as it does with the levels of clips.
- The names of tones stand in `TONES` and again in `treat.js`, for the sliders. Change both.
