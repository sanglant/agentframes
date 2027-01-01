---
refs: ["src/hdr.rs", "src/frame/hdr.rs", "src/effects/light.rs", "src/project/media.rs#light_of", "tests/hdr.rs"]
tags: []
---

# HDR export

Scope: How a film becomes an HDR one, and why it is drawn twice.

## Decisions

- HDR is a switch of an export (`--hdr`), because it says something about the file and not about the film. What makes a film HDR is its encoder alone (`Encoder::Hdr`), so nothing can contradict it.
- The output is HLG in HEVC with 10 bits. Phones record it, it needs no numbers about the whole film, which would have to be known before the first chunk, and layers that one sees through look most like those of the usual film. PQ would need such numbers, and would make them too dark.
- Everything is drawn in the colours of the usual film and becomes HLG when it is finished. So texts, effects, blends and SDR clips look as they always do. White is 75% of HLG, 203 nits.
- An HDR clip is drawn as two pictures with 8 bits: the one of an SDR film, and its light, which is the difference to the clip. The light is a second plate (`Assets::light`) in which everything else is a silhouette of the level for no difference (`hdr::NONE`). Fading, covering, moving and blurring do the same to both, so the sum is right, and the light also makes up for the steps of the picture. The level lies in the middle and not at black, because strong colours outside of BT.709 need less of a channel, not more.
- Every clip of an HDR film is drawn, none is copied. Copied clips differ by up to 80 of 1023 levels under a panel that one sees through, which would jump where a transition ends.
- What an effect does to the light is in `effects/light.rs`: it moves it, or the light gets darker as the picture does. New effects do the second by themselves. What an effect or transition paints by itself never counts as light.
- A thing that was cut out takes its light from the whole clip (`Reel::light`), or it would be darker than the same clip behind it.
- HDR in 4K misses the target of 12 s, which was set for x264.

## Gotchas

- The last `scale` of a copy keeps the size: only then does ffmpeg spread over the pixels what gets lost from 10 to 8 bits (`media::copied`).
- `scale` calls the matrix `bt2020`, the tags call it `bt2020nc`. Version 7 refuses the other name.
- The tags have to stand before the input too (`Encoder::open`), or versions from 7 on write a file that does not say it is HDR.
- HDR has no `zscale` in its way: it works out each channel alone, which makes strong colours wrong, and in 6.1.1 it hangs when it refuses a colour.
- `exp2` and `log2` stand in `hdr.rs` once more, faster. Those in `rows.rs` must not change: their last digit is in every film.
- x265 takes about 1 GB for a piece in 4K, more than twice as much as x264, so fewer pieces are made at once (`render::jobs_for`).
- Nobody has tried a clip of a real phone yet, or looked at a film on an HDR screen. Dolby Vision 8.4 is read as the HLG that it contains.

## Limits

- Highlights under things that one sees through, and in fades, are dimmer than in a film that is mixed in light.
- Under `glitch`, `vhs`, `crt`, `sphere`, `cylinder` and `page-turn` the light does not follow the movement. A clip with a blend mode of its own loses its light. What is brighter than 1000 nits in PQ is cut off.
