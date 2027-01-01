---
refs: ["src/vision/mod.rs", "src/vision/motion.rs", "src/vision/face.rs", "src/vision/surface.rs", "src/vision/room.rs", "src/vision/fresh.rs", "src/project/steer.rs", "src/project/pin.rs", "src/project/media.rs#views", "src/draw.rs#lay"]
tags: []
---

# Looking at videos

Scope: How faces, things and flat surfaces are followed and a camera is stabilized, and what keeps the crop on the right frame.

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

- A surface (`vision/surface.rs`) is compared with how it looked where it was marked, never with the frame before, so nothing drifts. The `Tracker` of a thing goes ahead of it, because it finds things again but knows no perspective. A look also has a rim of three cells around the surface: an empty board is known by its edges alone.
- How strongly the last place of a surface pulls (`surface::LOOSE`) grows with what the picture leaves unexplained. Without that, the hidden corners of a board fly off while somebody stands before it.
- What is pinned belongs to the node of the video (`Node::pins`) and not to a layer of its own. So crop, focus, camera, motion, masks and transitions of the video apply to it without knowing about it. `Painter::lay_pins` puts it there after all elements are painted, because it may be listed before or after its video.
- Its corners are kept in shares of the recording and mapped at the moment of drawing (`draw::on_video`), so one way of following serves every crop and size.
- It is painted flat and then read in perspective by our own loops (`draw::lay`), instead of giving Skia a canvas in perspective: effects, shadows, blurs and kept pictures all ask the canvas for one scale, which there is none of in perspective. Its size goes in steps of √2: what rests is painted once, and letters, which are set on whole pixels, do not tremble while the camera comes closer.

- What hangs in the room (`pin` without `corners`, `vision/room.rs`) goes by two measurements: the step from frame to frame, and every frame against the marked one. Steps alone drift and are lost where a hand covers the camera; comparisons alone pull at the element, because near and far things move apart when the camera goes anywhere. So a comparison counts as 25 times less exact (`LOOK_OFF`) and only keeps the steps from drifting.
- The room is followed by clear edges alone (`motion::background`). In the smooth parts of a dark phone recording the encoder leaves noise that stands still while the camera moves, and points there say that nothing moved.
- It becomes corners of the element's own box, so drawing, cuts and transitions are those of a surface (`pin::hung`, `pin::carried`).
- A cutout of what is new (`{"since": second}`, `vision/fresh.rs`) compares with an older frame that is moved along with the room. The networks of the other cutouts do not know a hand right before the lens, and a box around a hand gives the whole person. The gain of the light is the one that most pixels agree on, not the median: a light hand fills the picture while the camera makes all the rest darker.

## Gotchas

- A surface seen from one side only does not tell its proportions for sure (`plane::proportions`): a wide board close by looks as a narrow one farther away through another lens. In a strong perspective in both directions they are exact.
- Reading the frames takes several times as long as following a surface in them, so its grey frames stay in memory (`vision::remembered`), up to a length: whoever corrects a corner in the editor waits about a second and not for the whole recording again.
- A clip on which something is pinned is drawn and not copied (`Painter::held`).
- `vision::camera` counts a frame without a known move as a cut only if the pictures differ. A black picture that goes on, or somebody before an empty wall, says nothing about the camera.
- Several places may want different frames of one video at once (`live::frame`). A reader that somebody waits for must not make room for another one: on a slow computer they replaced each other until the memory was full.

- What is found belongs to frames that count from the start of the file in the film's rate, taken by the same filter as the prepared clip (`media::rate`). The pieces of a reel begin on such a frame. One frame off makes a lock shake. A file with about the film's rate (phones: 29.8 frames a second, unevenly) is therefore read in the film's own rate also when it plays at another speed (`media::own_rate`).
- A lock whose thing comes near the edge of the recording has to go closer, or it would show nothing there; its size is constant only as far as every frame has room. `edges: "mirror"` keeps the size.
- YuNet finds faces from about 10 to 300 pixels high. They are looked for at half of 960 pixels, and at all of it where there is none.
- Skia takes about eight times as long to read a turned video frame as `effects::window`; it stays only for boxes that are turned themselves.
