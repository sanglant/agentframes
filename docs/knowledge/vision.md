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

## Gotchas

- What is found belongs to frames that count from the start of the file in the film's rate, taken by the same filter as the prepared clip (`media::rate`). The pieces of a reel begin on such a frame. One frame off makes a lock shake.
- A lock whose thing comes near the edge of the recording has to go closer, or it would show nothing there; its size is constant only as far as every frame has room. `edges: "mirror"` keeps the size.
- YuNet finds faces from about 10 to 300 pixels high. They are looked for at half of 960 pixels, and at all of it where there is none.
- Skia takes about eight times as long to read a turned video frame as `effects::window`; it stays only for boxes that are turned themselves.
