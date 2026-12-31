---
refs: ["src/video.rs#middle", "src/video.rs#TAGS", "src/project/media.rs#filters", "src/project/media.rs#tone_map", "src/frame.rs#to_yuv", "tests/colours.rs"]
tags: []
---

# Versions of ffmpeg

Scope: What differs between ffmpeg 5.1 and 9.1 in what the project uses, and how it gets the same picture from all of them.

## Decisions

- The colours of a 4:2:0 picture lie in the middle of their four pixels, everywhere: `frame::to_yuv` takes the mean of the four, and every `scale` that reads or makes 4:2:0 is told so by `video::middle`. Players take untagged H.264 for `left`, so they show the colours of drawn things half a pixel too far left. Changing it would change the look of every film, so it stays.
- A clip that goes through RGB or 4:4:4 and back keeps its colours where they were, whatever place its file means, because both ways take the same one.

## Gotchas

- Up to version 8 `scale` takes the middle whatever the file says. Version 9 reads the place from the file (H.264 always says `left` unless told otherwise) but writes raw 4:2:0 to the middle, so every round moved the colours by half a pixel; from 4:1:1 by more than one.
- `in_h_chr_pos` and its three siblings are understood by all versions, `in_chroma_loc` only by new ones. In 6.1 they also move the colours of a side that has one for every pixel, so `middle` gives nothing there.
- A conversion that ffmpeg puts in by itself (`-pix_fmt`, `format=`) cannot be told the place. Write it out as `scale=flags=bicubic`, which gives the same pixels.
- Encoders in version 9 ask the filters before them for the place in `-chroma_sample_location`, so this option moves colours and does not only name a place.
- Since version 7 `-color_primaries` and `-color_trc` for the output are lost if the picture itself says nothing. They have to stand before the input too (`video::TAGS`), or in `setparams` (`video::TAGGED`).
- Full-range 4:2:0 comes out up to a few levels different since version 8, which rounds the range better. Colours of HDR that BT.709 cannot hold differ with the version of zimg: the new one cuts negative light off. Greys and all other colours are the same.
