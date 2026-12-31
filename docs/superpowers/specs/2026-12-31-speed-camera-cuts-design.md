# Speed, a camera over the scene, and cuts of social video

The user wants to go to an element with the camera, to speed audio and video up and slow them down (for edits to music), and the transitions whip pan, match cut, punch in, J cut and hard cut.

## Speed

`speed` on a clip, a `video` element and a track of `audio`:

- `0.5`, or `{"rate": 0.85, "pitch": "follow", "frames": "flow"}`; `rate` is a number from 0.1 to 10 or a list of points `[{"at": 2, "rate": 1}, {"at": 2.6, "rate": 0.3, "ease": "power2InOut"}]`, whose `at` are seconds of the file. Between two points the rate glides, before the first and after the last it stays.
- `pitch`: `"keep"` or `"follow"` (as a record that is slowed down).
- `frames`: `"sharp"` (the nearest frame), `"blend"` (the mean of the frames that pass: blurred when fast, mixed when slow), `"flow"` (slow parts get new frames by the movement in the picture).

`in`, `out`, `focus` and points of speed stay seconds of the file, so a ramp stays on the moment that it was made for. How long a clip shows is how long its part of the file takes at its speeds. `project/pace.rs` maps between both times and changes the sound; the picture is prepared once per clip as a file in the film's rate, from the frames of the source, so that a recording of 120 pictures a second is really slow.

`velocity` (command, tool and button) writes such points for a clip from the beats of a track: slow on the beat, fast between, with the same mean speed.

## Camera

`camera` of a scene: `[{"on": "title", "at": 1, "length": 0.8, "size": 0.6, "ease": "power2InOut"}, {"on": "all", "at": 4}]`. `on` is the id of an element, `{"box": [x, y, w, h]}` in pixels of the film, or `"all"`. The camera stays there until the next entry. It never shows what lies beside the picture, and leaves captions and the film's own elements alone.

## Cuts

- `whip-pan` and `hard-cut` are other names for `whip` and `cut`.
- `punch-in`: a hard cut to a closer view (`scale` 1.3, around `x`, `y`), reached in `length` (0.12 s), which stays until the next cut.
- `match`: a hard cut on which the thing in the new video stands where the one in the old video was, in the same size, and then goes to its own framing in `length` (0.8 s). `on` is `"face"`, or `old` and `new` are boxes in shares of each recording.
- `j-cut`: the picture cuts, the sound of the new clip begins `length` (0.6 s) before. `l-cut`: the sound of the old one goes on for so long.
