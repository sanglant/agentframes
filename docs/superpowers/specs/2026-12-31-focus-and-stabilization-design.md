# Focus that follows, and stabilization

The user asked for stabilized pictures, a focus on faces and on things in a video, and a hard lock that keeps for example a face in one place while every frame is fitted to the viewport.

## What a person or an agent writes

On a clip, and on an element of the kind `video`. All times are seconds of the file, so they stay right when a clip is cut or moved.

- `"stabilize": true`, a number from 0 to 1 (`true` is 0.5), or `"lock"`, which holds the camera still as on a tripod.
- `"focus"` stays the point it is, `[0.5, 0.5]`, or becomes one of these, or a list of them with times:
  - `"face"`: the crop follows the face.
  - `{"on": "face"}`, `{"on": {"face": [0.3, 0.4], "at": 2}}` for one of several faces, `{"on": {"box": [x, y, w, h], "at": 2}}` for any thing that is there at that second, `{"on": {"box": [x, y, w, h]}}` for a place that does not move, such as a button in a recording of a screen. Boxes and points are shares of the picture's width and height.
  - `hold`: `"follow"` (a calm camera that goes along) or `"lock"` (the thing stays at one place, in one size and upright, and the world moves).
  - `size`: the height of the thing as a share of the box's height. Without it `follow` shows as much as fits, and `lock` as much as can be shown in every frame.
  - `place`: where in the box its middle is, `[0.5, 0.5]`.
  - `level`: whether `lock` also turns the picture so that the thing stays upright, `true`.
  - `edges`: `"zoom"` (closer where the picture would end) or `"mirror"` (the size stays, and what is missing is mirrored).
  - `from`, `to`: when it holds; before and after, the camera glides from and to what comes next, in `glide` seconds (0.8).

## How it works

1. The prepared video of the element is the one that is shown already (`media::reel`). It is not converted again: only the window that is seen of it changes with every frame, `Reel::follow`. So size, place and hold answer at once in the editor.
2. `vision/` looks at the frames once, small and in grey, and keeps what it found in `.agentframes/cache/vision`: the way of the camera, and the box of each thing that is followed. `vision/face.rs` is YuNet (MIT, 53 000 numbers), whose numbers are part of the program; nothing is downloaded. `vision/motion.rs` finds points, follows them from frame to frame and fits a move, a turn and a scale to them.
3. `project/steer.rs` turns that into a window for every frame. All smoothing happens in the still world: the camera's way is taken out, the wanted window is smoothed there, and the way is put back. So stabilizing and following are one thing with different windows.
4. No window reaches out of the picture unless `edges` allows it.

## Left out

A camera over the whole scene that goes to an element of the film (a text, a picture) is something else, and rolling shutter and perspective are not corrected.
