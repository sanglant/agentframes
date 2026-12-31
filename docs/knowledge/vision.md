---
refs: ["src/vision/mod.rs", "src/vision/motion.rs", "src/vision/face.rs", "src/project/steer.rs", "src/project/media.rs#views"]
tags: []
---

# Looking at videos

Scope: How faces and things are followed and a camera is stabilized, and what keeps the crop on the right frame.

## Decisions

- Only the window that is seen changes with every frame (`Reel::views`); the prepared video stays as it is. So size, place and hold answer at once in the editor, and one video can be shown in several ways.
- Everything is smoothed in the still world (`steer::steadied`): the camera's way is taken out, the window made calm, and the way put back. Smoothing in the picture would follow the shaking.
- A face is found ten times a second, which shakes but does not drift, and followed between, which drifts but does not shake. `vision::fused` weighs both by least squares along the whole shot.
- YuNet is part of the program as plain numbers (`yunet.bin`), and its steps are written in `face.rs`. No file with a structure of its own is read, and there is no library for networks. `pack-yunet.py` makes the file again and checks where it comes from.
- The window of a clip is planned for the whole clip (`Steer::span`), not for the part that an engine scene shows, or the camera would jump where a transition begins.

- Cutouts come from two networks of MediaPipe (`matte.rs`), again as plain numbers. The small one finds people in the whole picture but takes cups and animals for them in a busy one; so `media::cut_out` gives the large one a box around the person whose face is seen, from the hair to the hips. Larger networks (SAM, matting for hair) were too large or had licenses that do not fit.
- A cutout is made once for a clip at its speed, and again when that changes, as two files: the picture with clean edges and a second video that is light where something stays. The engine needs nothing new for that but a mask by light.
- An empty cutout leaves a file with the ending `none` beside it (`media::nothing_left`), so that `cutout-lost` is told again without looking again. For a video that is only known after a render, because `check` cuts nothing out.
- The tests of cuts and speeds read numbers and marks from recordings that code draws (`tests/common/filmed.rs`). The numbers are in Gray code: between two frames only one block changes, so how light it is tells how two frames were mixed.
- New frames for slow motion are made by `vision/flow.rs` and not by ffmpeg's `minterpolate`: that runs on one core and needed 2.4 s for every source frame of 2592x1080, about nine times as much, and showed ghosts around fast things.
- A sound at another speed is made by `project/stretch.rs`, which pins strikes to their place, because the filters of ffmpeg move them by 8 to 60 ms and take no ramps.

## Gotchas

- `vision::camera` counts a frame without a known move as a cut only if the pictures differ. A black picture that goes on, or somebody before an empty wall, says nothing about the camera.
- Several places may want different frames of one video at once (`live::frame`). A reader that somebody waits for must not make room for another one: on a slow computer they replaced each other until the memory was full.

- What is found belongs to frames that count from the start of the file in the film's rate, taken by the same filter as the prepared clip (`media::rate`). The pieces of a reel begin on such a frame. One frame off makes a lock shake.
- A lock whose thing comes near the edge of the recording has to go closer, or it would show nothing there; its size is constant only as far as every frame has room. `edges: "mirror"` keeps the size.
- YuNet finds faces from about 10 to 300 pixels high. They are looked for at half of 960 pixels, and at all of it where there is none.
- Skia takes about eight times as long to read a turned video frame as `effects::window`; it stays only for boxes that are turned themselves.
