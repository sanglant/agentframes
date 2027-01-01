# AgentFrames: how to write a film

A film is a folder with two JSON files. `script.json` says what the film tells: scenes, texts, clips, voice, music. `template.json` says how it looks: colours, fonts, layouts, motion. Paths inside both start at that folder. Never write into `.agentframes/`; it holds history and cache.

## The loop

1. `new` makes a small film that renders, with `template` (`--template`) one that looks like the person's others, see Templates. Or write both files yourself.
2. `get` shows an outline with the `revision`, all scenes with their times, and the layouts with their element ids. `get` with a path shows one value in full, over MCP with `paths` several.
3. `edit` applies operations made for that revision. The answer has the new revision and all findings; over MCP it leaves out warnings that you have read already and counts them as `known_warnings`, and `show` adds a picture of these seconds.
4. `check` lists what is wrong. Errors stop a render; warnings do not.
   An answer with errors means that the change was made and the film cannot be rendered until they are corrected. `slipped` names what has a time of the film, such as an element of `script/elements` or an effect, and lies over another moment than before, because a scene got another length or place; `keep` is the time that puts it back.
5. `frame` draws the film at a time. Several moments come in one picture, which costs you hardly more than one: every scene, chosen `times`, or a stretch with `from`, `to` and `every` (on the command line with `--sheet`). Each tells its second and its frame. Look at them: a film without findings can still look bad.
   To judge a motion or a cut, take a stretch in steps of one or two frames, `every` 0.033 in a film with 30 a second; for a detail, one moment with `area`. `look` does the same with a video file: a recording before you cut it, or a rendered film such as `out/en-wide.mp4`.
6. `render` writes `out/<output>.mp4`, beside it the spoken lines as `.srt` and the chapters as `.chapters.txt`. After a change it draws only what changed.

A person may have the same film open in the editor. If someone changed a value after your revision, `edit` answers with a conflict and the present value: read it, decide, and send the edit again with the new revision. Do not write the files directly while the film is open elsewhere; such a change is recorded, but it cannot be checked first. They can also write to you there, see Notes.

## Commands

```
agentframes [folder] [--port N] [--template NAME]  opens the film of this folder in the editor, or begins one
agentframes new <folder> [--template NAME]
agentframes templates                         the person's templates: films from which others begin
agentframes save-template <project> <name> [--about TEXT] [--scenes a,b] [--replace]
agentframes get <project> [path]
agentframes edit <project> <ops.json|-> --base REVISION
agentframes check <project> [--output NAME]
agentframes import <project> <file> [--user]   copies a file into the film's assets, or into the person's library for all films
agentframes add-language <project> <name> [--from NAME]
agentframes add-format <project> <name> --size 1080x1920 | --platform tiktok,reels,shorts [--from NAME]
agentframes platforms                          what the apps of each platform lay over the picture, and the box they leave free
agentframes assets <project>                   every file the film can use, and what is written about each
agentframes describe <project> <file> [text|-]  the description of a file; with a text, writes it
agentframes suggest <project> <file> <why> [--scene SCENE] [--at SECONDS] [--role effect|music]
agentframes settle <project> <id> add|dismiss|wait                    decides about a suggestion, when the person says so
agentframes skills <project> [name] [file]    how the person wants you to work on the film, and the text of a skill
agentframes styles                            the person's styles: how a film can look and sound
agentframes apply-style <project> <name>      gives the film a style in one change
agentframes save-style <project> <name> [--about TEXT] [--output NAME] [--replace]
agentframes listen <project> <file>           silence, main part, speech and beat of a sound
agentframes look <project> <file> [--at SECONDS] [--area x,y,w,h] [-o FILE.jpg]  a frame of a video, or a part of it, with a scale, and its faces
agentframes look <project> <video> --times 1,2.5 | --from S --to S [--every S] -o FILE.jpg   moments of a video in one picture
agentframes tighten <project> <scene> <clip> [--pause 0.5]            cuts pauses out of a clip
agentframes beats <project> <track> [--every 4] [--output NAME]       markers on the beat
agentframes velocity <project> <scene> <clip or video> --track ID [--slow 0.4] [--every 1] [--frames sharp|blend|flow]  speed ramps on the beat
agentframes speech [project]                 programs that write down speech
agentframes effects [word]                   effects, transitions, eases and blend modes with their values
agentframes transcribe <project> <file> | --scene SCENE [--language NAME] [--with tinyasr|whisper|kirinki]
agentframes timeline <project> [--output NAME]  everything over time
agentframes frame <project> [--output NAME] --at 1,2.5 [-o FOLDER]
agentframes frame <project> [--output NAME|all] [--at 1,2.5 | --from S --to S [--every S]] --sheet FILE.png      several times in one picture
agentframes render <project> [--output NAME|all] [-o FOLDER] [--name FILE] [--fps N] [--scale N] [--encoder E]
agentframes history <project> [--since REVISION] [--undo NUMBER] [--show NUMBER]
agentframes notes <project> [--wait [--seconds N]]                    what the person wants, or waits until they send it
agentframes answer <project> <id> <text> [--open]                     answers a note
agentframes note <project> <text> [--scene SCENE] [--element ID | --clip ID] [--at SECONDS] [--to SECONDS]
agentframes note <project> --remove ID
agentframes open <project> [--port N]        the editor in the browser
agentframes mcp [project]                    the same actions as MCP tools
agentframes schema [part ...]                this text, or parts of it such as Motion
```

With `--json` the answer is one JSON value. Exit code 0 is done, 1 refused or errors found, 2 wrong usage. `--scale 2` renders 1920x1080 in 4K, `--fps 60` with more frames a second than the film's own: nothing moves in time, motion only gets smoother, and a recording gains only if it has the frames. Encoders: `x264-quick` (the usual one), `x264` (smaller files, slower), `vaapi` (only on Linux), `lossless`.

## A complete film

script.json:

```json film-script
{
  "fps": 30,
  "languages": ["en"],
  "formats": [{ "name": "wide", "w": 1920, "h": 1080 }],
  "outputs": ["en-wide"],
  "scenes": [
    { "id": "hello", "layout": "title", "length": 3, "fields": { "title": "Hello" } },
    { "id": "bye", "layout": "title", "length": 2, "fields": { "title": "Bye" } }
  ]
}
```

template.json:

```json film-template
{
  "tokens": {
    "colors": { "paper": "#f6f7f9", "ink": "#14182b" },
    "fonts": { "bold": { "src": "assets/Jost.ttf", "wght": 700 } },
    "text": { "title": { "font": "bold", "size": 120, "color": "ink" } }
  },
  "layouts": {
    "title": {
      "formats": ["wide"],
      "elements": [
        { "id": "background", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": "paper" },
        {
          "id": "title", "kind": "text", "x": 160, "y": 460, "w": 1600, "field": "title", "style": "title",
          "motion": [{ "id": "in", "at": 0.2, "tracks": { "opacity": [[0, 0], [0.4, 1]], "y": [[0, 40], [0.4, 0, "power3Out"]] } }]
        }
      ]
    }
  }
}
```

## Script

| Key | Meaning |
|---|---|
| `fps` | A number or `"30000/1001"` |
| `brief` | What the film is for, whom it speaks to and what it should be like, in the person's words. Read it before you plan a scene. It shows nothing |
| `languages`, `cuts`, `formats` | Names of the variants. `cuts` is optional. A format has `name`, `w`, `h`, both even |
| `outputs` | The films to export, named from one language, one cut (if there are any) and one format: `"en-wide"`, `"pl-social-tall"` |
| `voice` | `lead` and `tail`: seconds of a scene before and after its voice, 0.5 and 0.7 unless given |
| `audio` | Music and effects, see Sound |
| `master` | `{"lufs": -14, "peak": -1}` unless given; `null` leaves all levels as they are in the files |
| `scenes` | In order |
| `elements` | Elements over all scenes, bottom first, see Layers |
| `look` | Colours of all clips and videos, see Looks |
| `motion_blur` | For everything that moves, in degrees; see Motion |
| `speech` | The program that writes down speech: `"tinyasr"` (unless given), `"whisper"` or `"kirinki"`, see Speech to text |
| `markers` | Moments to cut at, such as the beats of the music: `[{"at": 3.2, "text": "drop"}]`. They show nothing |

### Scene

| Key | Meaning |
|---|---|
| `id` | Unique, without a slash |
| `layout` | Name of a layout |
| `note` | What happens here, for whoever makes the film |
| `chapter` | Title of a chapter that begins here. YouTube shows them from 3 on, if the first scene has one and each lasts 10 s |
| `length` | Seconds, or `"voice"`: lead + voice + tail. Rounded up to whole frames |
| `fields` | Texts and picture paths for the layout, by name; `get` lists what each layout shows, and `""` leaves a text out. A list of rows such as `[{"text": "one"}]` feeds a `repeat` |
| `clips` | Videos, see Clips |
| `voice` | See Voice |
| `cues` | Named moments: seconds, a spoken phrase, or `{"phrase": "again", "nth": 2}` |
| `elements` | Extra elements of this scene only: `{"after": "title", "element": {...}}`; without `after` on top |
| `overrides` | Changes of single elements in this scene: `{"title": {"y": 300, "hidden": false}}`. `null` takes a property away. Elements inside a repeat have a path: `"points/2/text"` |
| `transition` | How the scene comes, see Transitions |
| `camera` | Where the camera goes during the scene, see A camera over the scene |
| `only` | The scene is only in outputs with these variants: `["social"]`, `["pl+tall"]` |

### Variants

Any value may differ by variant. Write an object whose keys are variant names: `"title": {"en": "Hello", "pl": "Cześć"}`, `"x": {"wide": 160, "tall": 80}`. Keys can be joined with `+` (`"pl+tall"`), and `"*"` stands for all others. The entry that names more dimensions wins. Every output needs a match, or the finding is `no-value`; two equally good matches are `ambiguous-value`.

A format can name the apps in which it will be seen: `{"name": "tall", "w": 1080, "h": 1920, "platforms": ["tiktok", "reels", "shorts"]}`. Their buttons and captions lie over the film, so `check` tells what would be covered (`under-interface`), and `platforms` tells the box that stays free: for these three together x 65 to 880 and y 270 to 1500. To change them later set the whole list `script/formats`. `tiktok-ad`, `reels-ad` and `shorts-ad` are for advertisements, which more is laid over. `add-format` with `platforms` makes such a format and puts everything into that box but what fills the picture. Captions belong at its lower edge, such as `"y": {"wide": 880, "tall": 1380}`.

`add-language` and `add-format` do this for a whole film in one change: they add the outputs, copy the texts that differ by language, plan the voices, and give every element a first place in the new format. Then translate, look at `frame`, and correct what does not fit.

### Clips

`{"id": "c1", "slot": "screen", "src": "assets/demo.mp4", "in": 2, "out": 8, "focus": [0.5, 0.5], "sound": -6}`

- `slot` is the id of the layout's element of the kind `clip`. A clip is scaled to cover that box; `focus` is the point that stays visible when the edges are cut off, as shares of width and height.
- `focus` can also follow something, and `stabilize` holds the camera still: see "A focus that follows".
- Clips in one slot follow each other. All but the last need `out`. The last one runs to the end of the scene.
- A clip is silent unless `sound` gives its volume in dB (0 is as recorded), or what it is to the film: `"speech"` is brought to the level of a voice and music goes down under it, `"ambience"` (water, a market) stays below speech, `"background"` is barely there. `{"role": "speech", "volume": 3}` has both.
- `look` gives this clip other colours than the film's.
- `tighten` cuts the pauses out of a clip in which someone speaks: it becomes several clips, and the scene gets shorter by as much.
- A clip element can move, turn, fade, have a radius and lie over others. One that only stands still or zooms in renders fastest.

### A focus that follows

On a clip and on a `video` element, both also in `overrides` and with a value for each format:

- `"stabilize": true` takes the shaking of the camera out, a number from 0 to 1 more or less of it, and `"lock"` all of it, as on a tripod; use that only where the camera was meant to stand still. The picture gets a little closer, up to 1.4 times.
- `"focus": "face"` lets the crop go along with the face that is seen most. This is what turns a wide recording into a tall one.
- In full: `"focus": {"on": "face", "hold": "lock", "size": 0.4, "place": [0.5, 0.45], "level": true, "edges": "zoom", "from": 2, "to": 8, "glide": 0.8}`. Only `on` is needed.

| Property | Meaning |
|---|---|
| `on` | `"face"`; `{"face": [0.7, 0.4], "at": 3}`, the face nearest to that point at second 3; `{"box": [x, y, w, h], "at": 3}`, whatever is in that box at second 3, wherever it goes; `{"box": [x, y, w, h]}`, a place that stays, such as a button in a recording of a screen; `{"point": [x, y]}` |
| `hold` | `"follow"`: a calm camera goes along. `"lock"`: the thing stays in one place, in one size and upright, and the world moves around it |
| `size` | Height of the thing as a share of the box's height. Without it `follow` shows as much as fits, `lock` as much as every frame has, and a place that stays fills 0.8 |
| `place` | Where in the box the middle of the thing is, `[0.5, 0.5]` without it |
| `level` | `false`: a `lock` does not turn the picture along |
| `edges` | `"zoom"`: it goes closer where the recording would end. `"mirror"`: the size stays, and what is missing is mirrored |
| `from`, `to`, `glide` | When it holds, and how long the camera takes to get there and back |

All seconds are those of the file, as `in` and `out`, and all places are shares of the recording's width and height. `look` shows a frame with a scale and the faces in it, to read them from; draw a `box` tightly around the thing, and take a moment in which it is sharp and whole. A list has several, one after the other: `"focus": [{"on": {"box": [0.1, 0.2, 0.2, 0.1]}, "from": 2, "to": 5}, {"on": {"box": [0.6, 0.7, 0.3, 0.2]}, "from": 5, "to": 9}]` goes to two places of a screen recording and back. A recording is looked at once, which takes a part of its length; after that every change shows at once. A clip that is steered is drawn and not copied, so it renders slower than a plain one.

### Speed

`"speed"` on a clip, a `video` element or a track in `script/audio` lets it play faster or slower:

- `"speed": 0.5` is half as fast, `2` twice as fast; from 0.1 to 10.
- `"speed": [{"at": 2, "rate": 1}, {"at": 3, "rate": 0.3, "ease": "power2InOut"}, {"at": 3.6, "rate": 1.5}]` is a ramp. `at` is a second of the file, as `in` and `out`; between two points the speed goes from one `rate` to the next with the `ease` of the later one. Before the first and after the last it stays.
- In full: `{"rate": 0.5, "pitch": "keep", "frames": "flow"}`, where `rate` is a number or such a list. `pitch` is `keep`, or `follow` for a sound that goes deeper and higher with the speed, as on tape. `frames` says what stands between the recorded pictures of a slow part: `sharp` repeats them, `blend` mixes two, `flow` makes new ones from the movement, which looks best and takes longest to prepare.

A scene keeps its length, so a slow clip shows less of its file and a fast one more; if the file ends too early, `check` says so.

For an edit to music, let `velocity` write the points: slow on every beat, fast between, over at the same second of its file as before. `beats` puts markers there for cuts.

### A cutout

`"cutout": "person"` on a clip, a `video` or an `image` takes the background away: whoever shows their face most stays, and what lies below in the scene is seen around them. `"cutout": {"on": {"box": [0.2, 0.1, 0.4, 0.6], "at": 3}, "grow": -1}` keeps the thing that is in this box at second 3 of the file, wherever it goes; all numbers are shares of the picture, and `look` shows them. `grow` moves the edge outwards or inwards, in pixels.

- Put text or another picture between the whole video and the same video with a `cutout` above it, and somebody stands before the text.
- `outline`, `glow` and a shadow follow the edge.
- `"cutout": {"on": {"since": 2.7}}` keeps what was not there yet at second 2.7 of the file: a hand that comes into the picture or passes right before the camera, a cat, a car. Take the last second before it comes, in the same shot and with everything else in its place. The camera may move and the light may change. `{"since": 5.1, "box": [0, 0.45, 0.6, 0.55]}` counts only what comes into that part of the picture, where somebody else in it moves too.
- To give only that thing an effect, put it over the whole video as a second `video` with the same `src` and `speed`, and let it show just for the moment, with `from` and `to`; `in` is then the second of the file that shows at `from`.
- It is good for people and for compact things that stand out. Single hairs, wheels with spokes and people who touch each other come out badly: look at the frames. Each second takes some seconds to prepare, once.

### On a surface in a video

`"pin"` lays an element onto something flat in a recording, such as a billboard, a screen, a page or a wall. It goes along with it and takes its perspective, while the camera moves:

```json
{ "id": "ad", "kind": "text", "w": "hug", "content": [{ "text": "Open now" }], "style": "title", "pin": { "clip": "c1", "corners": [[0.31, 0.22], [0.58, 0.27], [0.57, 0.49], [0.3, 0.51]], "at": 2.4, "size": 0.8 } }
```

| Property | Meaning |
|---|---|
| `clip` or `video` | Id of a clip of the scene, or of a `video` element, in whose picture the surface is |
| `corners`, `at` | Where the corners of the surface are at this second of the file: top left, top right, bottom right, bottom left, as the surface itself has them, each `[x, y]` in shares of the recording's width and height |
| `fit` | `"fill"`: stretched until it covers the surface. `"contain"`: as large as fits, with its own proportions. Without it a text keeps its proportions and everything else fills |
| `size` | How much of the surface it takes, 1 without it |

- `look` shows a frame with a scale, and with `area` a part of it enlarged. Take a second at which the whole surface is seen and sharp, look at each corner in an area of about 0.1 x 0.1, and write it to a thousandth: everything follows from them. Then look at `frame` for that second, correct what is off, and look at some other moments.
- It works with every element but a `cover`, and only on one that lies in no other element. To hide what is there, pin a group or a `rect` with a `fill` that covers the surface, with the text in it: give it about the proportions of the surface, or the text is stretched.
- `x` and `y` do not count, but motion does: it happens on the surface, in pixels of the element. Effects and `mask` work as anywhere. With `"blend": "multiply"` the light and the shadows of the surface stay visible.
- It lies on the picture of the video and below what comes above that. If somebody walks past in front, put the same video with a `cutout` of them above it.
- It moves, zooms and fades with its clip, under transitions too, and it is cut where the clip ends. After the surface has been hidden for a moment, it shows again when that is seen again; `surface-lost` tells for how long it is gone.
- The surface is found by what is on it and by its edges. Glass, water, and a wall without edges or pattern give nothing to go by: let the element hang in the room instead.

### In the room of a video

`"pin"` without `corners` lets an element hang in the room that a recording shows, as if it had been there when the camera passed: `{ "video": "room", "at": 0.7 }`, with `clip` or `video` as above.

- At second `at` of the file it stands where its own `x` and `y` put it, and from there it goes along with the background: it moves, turns and changes its size with the camera. `frame` at that second shows its place.
- `"by": [x, y, w, h]` is the part of the picture at `at` to go by, in shares of its width and height. Give it where a person or something else that moves fills much of the picture: take the wall, the ceiling or the furniture near the element, with clear edges in it.
- What covers the camera for a moment, such as a hand, does no harm: afterwards it is where it was. After a cut it shows nothing, and `surface-lost` tells so.
- To let people stand before it, put the same video with a `cutout` of them above it.

### A camera over the scene

`"camera": [{"at": 1, "look_at": "price", "size": 0.6, "length": 0.8}, {"at": 4}]` goes to an element and back to the whole picture. Everything in the scene moves with it, except captions and the film's own elements.

| Property | Meaning |
|---|---|
| `at` | Second of the scene at which it leaves |
| `look_at` | Id of an element. Or `box`: `[x, y, w, h]` in pixels of the film. Without both it goes to the whole picture |
| `size` | How much of the picture's height or width that fills at the end, whichever comes first; 0.7 without it |
| `length`, `ease` | How long it takes to get there, 0.8 s without it, and how |

It never shows what lies beside the picture. With `motion_blur` in the script a fast one is blurred.

### Looks

`"look": "subtle"` in the script changes the colours of all clips and videos, on a clip or `video` element only of that one. Pictures and graphics keep theirs. By name: `none`, `subtle`, `vivid`, `warm`, `cool`, `mono`. Or in numbers: `{"contrast": 0.12, "saturation": 1.07, "brightness": 0, "warmth": 0.06}`; `saturation` 1 is as recorded, the others go from -1 to 1 with 0 as recorded.

### Layers

Any element can have a time, and the film can have elements of its own over all scenes:

```json
{ "id": "face", "kind": "video", "src": "assets/face.webm", "x": 1400, "y": 700, "w": 400, "h": 300, "radius": 24, "from": 2, "to": 9.5, "in": 4, "sound": 0 }
```

- `from` and `to` are seconds from the start of what is around the element: the scene, a group with a time of its own, or the film for `script/elements`. Without them it shows all the time. Its motion counts from there too, and `{"end": ...}` from its end.
- The order in the list is the order of the layers: later ones lie above. Use `move` to change it.
- In one scene put such an element into the scene's `elements`; over several scenes into the film's: `{"op": "insert", "path": "script/elements", "value": {...}}`.
- A `video` element covers its box as a clip does, with `in`, `focus`, `stabilize`, `sound` and `radius`. Several may show at once, and one with transparency (WebM with alpha, ProRes 4444, QuickTime Animation) keeps it. Without `to` it ends with its file.

### Planning

A scene can be planned before anything is recorded: `"note"` says what happens, and a `voice` with only `text` gets a likely length and captions. `check` reminds of it with `voice-missing` until the audio has its `src`.

### Transitions

`"transition": {"kind": "crossfade", "length": 0.5, "direction": "left", "ease": "power2InOut"}` on the scene or the clip that comes. The one before goes on below it for that time, so nothing in the film moves: no scene, voice or music starts at another moment. A clip needs that much more of its file; otherwise its last frame stays.

| Kind | What happens |
|---|---|
| `cut` | Nothing, as without a transition |
| `crossfade` | The new one fades in over the old one |
| `slide` | Both move; `direction` says where to: `left` (usual), `right`, `up`, `down` |
| `wipe` | An edge moves in the `direction` (usually `right`) and uncovers the new one |
| `punch-in` | A hard cut to a closer view that stays until the next cut: `{"kind": "punch-in", "scale": 1.3, "x": 0.5, "y": 0.4}`, where `scale` is from 1 to 4, and `x` and `y` are the point that it goes to, as shares. One right after another goes on from there, so give it a larger `scale` |
| `match` | A cut on which a face stays in its place and size while everything around it changes; then the picture goes to its own framing. For anything else give its boxes in both recordings, in shares: `"old": [x, y, w, h], "new": [x, y, w, h]` |
| `j-cut` | The picture cuts, but the sound of the new video was heard before, by `length` |
| `l-cut` | The picture cuts, and the sound of the old video goes on for `length` |
| `cutout` | The person in the new picture jumps in over the old one, cut out and with a line around, then the rest of it comes. `on` takes another thing, as for a cutout: `{"box": [x, y, w, h], "at": 3}`; `outline` is the width of the line (10), `outline_color` its colour |
| `morph` | Between scenes only. An element that has the same id and kind in both goes from its old place, size, angle and colour to the new ones, all others fade |
| {transitions} | A shader mixes both pictures. Its values stand beside `kind`: `{"kind": "iris", "x": 0.3}`; `effects` tells what each takes and how long it usually is |

`hard-cut`, `whip-pan` and `match-cut` are other names for `cut`, `whip` and `match`.

In fast films for social networks cuts lie on the beat, and one kind of transition comes back: `shape-cutout` with a `shape` and `count` for something light, `shake`, `whip` or `spin` for a hard beat, `paper-tear` or `film-roll` for a new chapter.

For a morph give an element the same id in both scenes, also in different layouts or groups. Its entrance in the new scene and its exit in the old one do not play, because it is there all the time.

### Voice

`{"src": "vo/intro.json", "text": "What is said.", "captions": ["What is", "said."]}`

- `src` is an ElevenLabs file with timestamps, or a sound file, with `timings` for captions and spoken cues: a JSON list of `[start, end, "word"]`.
- `text` is what should be said. If the audio says something else, `check` warns. For a sound file set `made_from` to the text at the time of the recording: only then a later change of `text` is noticed.
- `in` and `out` use only a part of the audio, in seconds. The audio may also be that of a video: a talking head is a silent clip and a voice with the same `src`, `in` and `out`, and then has captions.
- `captions` replaces the lines that are made from the speech. `lead` and `tail` replace the film's.

### Speech to text

`transcribe` with `--scene` writes down when each word of that scene's voice is said, and sets `timings`. A `text` that is there keeps its spelling and only gets the times; without one the scene gets what was heard. With a file it only answers. The programs are not part of this one, and nothing is ever downloaded: `speech` tells which are installed and what belongs where. Installing one is for the person to decide.

| `speech` | Good to know |
|---|---|
| `tinyasr` | Small and fast, one model for each group of languages |
| `whisper` | Larger and slower; its large models make the fewest mistakes |
| `kirinki` | One small model for 12 languages; tells no word times, so they are near the words and not exact |

### Sound

`{"id": "music", "src": "assets/track.mp3", "role": "music", "at": 0, "in": 1.9, "loop": true, "volume": 0, "under": -10, "fade_in": 0.08, "fade_out": 0.8}`

- `src` is a file, or `synth` has notes, see below. `role` is `music` or `effect`. Music goes down by `under` dB while someone speaks and comes back in longer pauses. An effect keeps the level of its file.
- `at` is seconds of the film or `{"scene": "bye", "offset": 0.2}`, which moves with the scene. `in` and `out` are seconds of the file.
- An effect needs `"fade_in": 0`, or the usual 0.08 s take the attack off a hit or a pop. End it with a short `fade_out`, such as 0.05.
- An effect that goes on after its scene is told as `sound-over-cut`: `"carry": true` lets it, `"carry": false` ends it with the scene.
- `until` ends a track at a moment of the film, of the same form as `at`, also one with `loop`: `"until": {"scene": "joke", "offset": 2.1}` stops the music before a punchline.
- `"level": "even"` on an effect makes its loudest moment as loud as that of every other even effect, a little below speech, whatever its file is; `volume` comes on top. Use it for hits, pops and whooshes from different files.
- `listen` tells where a file is silent, where the main part of music begins, and its beat. `beats` puts markers on the beat; begin scenes and clips there.
- With a `master`, speech is brought to -15 LUFS and music to -20 before `volume`, and the whole film to the master's level.

### Tone, evenness and room

`treat` changes a sound beside its volume. A track, a `voice`, and the `sound` of a clip or video can have it, the last as `"sound": {"role": "speech", "treat": {…}}`:

```json
"treat": { "tone": "clear-voice", "compress": 0.3, "room": { "size": 0.4, "amount": 0.15 }, "width": 1.2, "pan": -0.2, "channels": "left" }
```

| Property | Meaning |
|---|---|
| `tone` | A light equalizer: `none`, `clear-voice`, `warm`, `deep`, `bright`, `phone`, or `{"low": 3, "mid": -2, "presence": 1, "high": 1, "body": 0.7, "low_cut": 30, "high_cut": 16000}` with -12 to 12 dB around 100, 1000, 3500 and above 8000 Hz. `body`, 0 to 1, makes overtones of the bass: a phone plays nothing below about 300 Hz, so there `low` alone is lost and only takes loudness away, while `body` lets one hear the bass. What lies below `low_cut` and above `high_cut` goes |
| `compress` | 0 to 1: loud parts get quieter and quiet ones louder. 0.3 helps most speech |
| `room` | How much of a room is heard around it, 0 to 1, or `{"size": 0.4, "amount": 0.15}`. Little goes a long way: 0.1 to 0.2 |
| `width`, `pan` | 0 is the same on both sides, 1 as recorded, up to 2; from -1, left, to 1, right |
| `channels` | `stereo`, `left` or `right` (only that side, on both: for a microphone on one side), `swap`, `mono` |
| `under_tone` | Only for music: dB by which just the tones of speech go down while someone speaks, such as -8. The music keeps its bass, so `under` can be smaller |

| `behind` | 0 to 1: how much is heard from behind in a film with 5.1 sound (below). Stereo does not change. Without it music has 0.5 of what differs between its sides, ambience and background of clips 0.3, a room at least 0.5, speech and effects 0 |

`sound` of the script has the usual values for a whole film: `{"speech": {"tone": "clear-voice", "compress": 0.3}, "music": {"under_tone": -8}, "under": -5}`, as a new film has them. Music keeps its own tone: give it `"tone": "deep"` or `warm` only if the person wants more bass. `speech` is for voices and for clips whose sound is `speech`, `under` for all music. What a sound says itself counts more; `"tone": "none"` and `"compress": 0` take the usual ones away. `master` takes `tone` and `compress` for everything together, and the film still has its loudness.

A treated sound is brought to the same loudness as before, so more bass does not make it louder but fuller. You cannot hear what you wrote: say what you changed, and let the person judge with the button Listen.

**HDR**: `render` with `hdr` (`--hdr`) writes `<name>-hdr.mp4`: HEVC in HLG, in which clips that a phone recorded in HDR keep their bright parts. It is worth it only if `get` tells `hdr` of the output. Texts, graphics and other clips look as in the usual film, whose white is as bright as paper (203 nits); HDR clips are clearly brighter beside them than in the preview, which stays SDR. So give texts over bright clips a dark panel or an outline. It takes longer, for films without much HDR several times. Offer it for YouTube and for phones with an HDR screen, and export the usual film too: TikTok and others may show HDR badly.

**5.1**: `render` with `surround` (`--surround`) writes a second film, `<name>-5.1.mp4`, with the same picture and sound for six speakers: speech in the middle, music in front and its width also behind, places and rooms around. Write `behind` only for what should surround somebody, such as rain, a crowd or wind, with 0.3 to 0.6. Folded into two sides it is the stereo mix again. Offer it only for YouTube, Vimeo and televisions: on a phone it is no better, and TikTok, Instagram, LinkedIn and X take stereo. Advise a first upload that is not public, because some report 5.1 on YouTube that plays too quietly.

### Sounds and music made here

A track can have `synth` in place of `src`: notes that are made into sound, for a film without bought music or recorded effects.

```json
{ "id": "beat", "role": "music", "synth": { "bpm": 140, "zero": 4, "length": 12, "parts": [
  { "sound": "kick", "notes": "x..x..x...x.....", "repeat": 4 },
  { "sound": "bass", "notes": "A1 - - . . . A1>E1 - - . G1 - - - . .", "repeat": 4, "duck": 1 },
  { "sound": "cowbell", "at": -8, "notes": "A4 . . A4 . . C5 . B4 . G4 . E4 . G4 .", "repeat": 2, "low_pass": [900, 4000] },
  { "sound": "riser", "at": -4, "length": 4 }
] } }
```

| Property | Meaning |
|---|---|
| `bpm`, `zero`, `length` | Beats a minute, 60 without it, so that a beat is a second; the second of the sound at which beat 0 lies; seconds in all |
| `sound` | One of the table below |
| `at` | Beat at which the part begins, also below 0 |
| `notes` | One after the other, `step` beats each (0.25): `x` plays, `X` louder, `.` rests, `-` holds the note before it, `|` means nothing. With a pitch: `A4`, `F#3`, `Bb2`, `A4!` louder, `A1>E1` slides. Without `notes` it sounds once |
| `repeat` | How often the notes play in all |
| `length` | Beats for which each note sounds |
| `volume`, `pan` | In dB; from -1 to 1 |
| `low_pass`, `high_pass` | Hz, or `[from, to]`, which opens or closes over the part |
| `echo`, `duck` | 0 to 1: how much comes back from the sides; how much it makes room for each `kick` |

| Sound | What it is |
|---|---|
{sounds}

- To let a beat fall on a cut or a movement, put `zero` on that second and choose the `bpm` so that a whole number of beats lies between two of them: 60 x beats / seconds.
- A single effect needs no beats: `{"at": 3.2, "role": "effect", "fade_in": 0, "fade_out": 0.1, "synth": {"parts": [{"sound": "sweep"}]}}`.
- Nobody has heard it yet when you have written it: say so, and let the person judge.

## Files and suggestions

`assets` lists what a film can use: the files in its folder, and those in the person's library, which belong to all their films. A film names the latter `user:whoosh.mp3`, wherever it can name a file. They are not copied, often because they must not be passed on, so leave them where they are. On another computer they can be missing: an effect is silent then (a warning), anything else is an error. `missing` lists files that are described but not there.

A file may have a description beside it, `whoosh.mp3.md`, which `assets` shows as `about`:

```md
---
role: effect
hit: 0.085
most: 1
---
Short whoosh, dark.

## Use when
A card flies in; a hard cut to a new topic.

## Not when
Someone is speaking.
```

- `hit` is the second of the sound that belongs on the cut or word: start the track that much earlier. Without it `listen` tells the `loudest` moment. `most` is how often one film may have it.
- **Whenever you plan or change scenes, read the descriptions and look for what fits.** In a film that is the person's work, leave it with `suggest`, with the reason in a sentence: they see it at its scene in the script, listen to it, and add or dismiss it. If they asked you for a whole draft, put it into the film yourself and say in a note for the scene what was your idea.
- `notes` also answers with all `suggestions` and what became of them. Do not suggest again what was dismissed. `settle` only when the person tells you to.
- `describe` writes a description. Listen to or look at the file first, and never claim what you did not hear or see. Change the library only when the person asks for it, and with the tools of the MCP server if your own commands may not write there.

## Skills

A film can name skills: texts that tell you how the person wants you to work, such as your manner, the steps, and what to ask. They stand in the script as `"agent": {"skills": ["yt"]}`; `skills` lists them, and with a name answers with the text. Read each chosen one before you begin, and follow it as far as the person's own words and this guide allow. What a skill says about the commands of other programs does not hold here. One that came with the film waits until the person allows it in the editor: tell them, and do not follow it before. Skills of the person lie in their library, those of one film in its folder `skills/<name>/SKILL.md`.

## Styles

The person can keep how a film looks and sounds as a style and use it in others: `styles` lists them with what each is for. When you begin a film, look there first, and ask which one they want if several fit. `apply-style` copies its colours, fonts, text styles, presets, `rules`, `look`, `sound` and `master` into the film. What has the same name is replaced, the rest of the film stays; then look at every scene, because other colours and sizes may not fit. The film does not follow the style later. Save one only if the person asks.

## Templates

A template is a whole film in the person's library from which others begin, for a brand or a series that should always look alike: layouts, colours, fonts, motions, `rules`, sound, formats and languages, what lies over the whole film such as a logo, its music, and some scenes as examples. `templates` lists them. When you begin a film, look there first, and ask which one they want if several fit. Then `new` with `template`, fill the fields of its scenes, and add scenes with its layouts rather than new layouts. What a layout cannot show belongs into `overrides` of that scene, so that the film stays like the others.

`save-template` makes one from a film; only if the person asks. It keeps the first scene of each layout without its clips, or the `scenes` you name with them, such as the intro and the outro. What belongs to one film alone is left out: the brief, notes, markers, recordings of voices (their texts stay as plans), elements with `from` or `to`, sounds at a second of the film, and in scenes without clips what was pinned to one. The answer names them as `left_out`: tell the person, for captions may be among them, and a new film then has to make its own. The new film is a copy and does not follow the template later. To change a template, open its folder like a film, where every change counts at once; or save over it with `replace`, which keeps its choice of scenes unless you name others. The one before is not deleted, `before` tells where it is. For a film that is there already, use a style.

## Notes

The person tells you what to do or to correct in notes, written in the editor on an element, a clip, a stretch of time, a scene or the whole film: "too linear", "let these fade in and up".

1. `notes` answers with those that are not done: `where` in words, `paths` in the film, `time` for `frame`, a `message`, and `changes`, the paths the person changed by hand since they last wrote. Keep what they wrote there. Over MCP a note about a moment comes with its picture.
2. Look at the moment, change the film, look again.
3. `answer_note` (`agentframes answer`) for every note: one or two sentences in its language. It is done then. For a question, or if it cannot be done, answer with `done` false (`--open`).
4. Wait for the next ones: `agentframes notes <project> --wait` ends when the person sends some, so run it in the background; over MCP call `notes` with `wait`. The editor shows them that you listen.

`open` over MCP, or `agentframes open`, gives the person the editor. Notes lie in `notes.json` and are no part of the film's revision. `add_note` (`agentframes note`) leaves one for the person, such as a question about a scene.

## Template

`tokens` has `colors` (`#rgb`, `#rrggbb`, `#rrggbbaa`), `fonts` (a path, or `{"src": path, "wght": 700}` for a variable font) and `text` styles: `font`, `size`, `color`, and optionally `spacing` (pixels between letters), `line_height` (1.2) `case` (`"upper"`) and `outline` (`{"width": 4, "color": "ink"}`, around the letters). Everything else uses them by name.

`rules` are limits that `check` watches over, for films that belong together: `{"min_shot": 1, "max_shot": 6, "max_speech_shot": 10, "effects_per_minute": 6}`. A shot lasts from one cut to the next, in seconds; `max_speech_shot` is for those in which someone speaks.

A layout has `formats`, the names it has been arranged for, and `elements`, bottom first. Using it in another format is the error `format-missing`: arrange it with variant values, then add the name.

### Elements

Every element has `id` and `kind`. `x` and `y` count from the box around it.

| Kind | Own properties |
|---|---|
| `rect` | `fill`, `radius`, `stroke` `{"width", "color"}`, and children |
| `text` | `style`, and `field`, `content` or `count`; `color`, `align` (`left` `center` `right`), `valign` (`top` `middle` `bottom`), `max_lines` |
| `image`, `svg` | `src`, or `field` with a path. An `image` can have an `outline` `{"width", "color"}` around what is not see-through, as cut-out people have on thumbnails |
| `clip` | The place for the scene's clips; `radius` |
| `video` | `src` or `field`, `in`, `focus`, `stabilize`, `sound`, `look`, `radius` |
| `group` | `children` |
| `ellipse` | `fill`, `stroke` |
| `path` | `d` (SVG path data) with `fill`, `stroke` or both. `d` counts in pixels of its box, or in the size `view` `[w, h]`, and is then stretched to the box. The stroke lies on the path, half on each side; `line` `{"dash": [12, 8], "start": "dot", "end": "arrow"}` gives it gaps and ends (`none`, `arrow`, `dot`, `bar`) |
| `cover` | Blurs what lies below its box, such as private data in a recording: `amount` (24), `radius` |
| `radials` | `fill` and `layers`: `{"cx", "cy", "rx", "ry", "stops": [[0, colour], [1, colour]]}` |
| `repeat` | `items` (`"scenes"` or `{"field": name}`), `item` (one element), `gap`, `column`, `where` `{"layout": name}`, `states` |
| `captions` | Shows the spoken lines, each in its time: `style`, `color`, `align`, `valign`, `max_lines`, `max_chars`, or an `item` that shows the field `caption` |

All kinds: `x`, `y`, `w`, `h`, `from`, `to`, `hidden`, `opacity`, `rotation`, `scale`, `origin` `[x, y]`, `shadow` `{"dy", "blur", "color"}`, `motion`, `effects`, `blend`, `mask`, `motion_blur`, `pin` (see On a surface in a video). `clip` on a group, rect or picture cuts its content to the box with that corner radius.

- `w` and `h` are pixels, `"hug"` (as large as the content) or `"fill"` (what is left of the box around). A text without `h` is as high as its lines.
- `row` or `column` on a group or rect places its children one after the other: `{"gap": 24, "align": "center", "justify": "start", "pad": [16, 32]}`. `align` is across, `justify` along (`start` `center` `end`), `pad` is one number or `[top and bottom, left and right]`.
- `fill` and `color` take a colour name, a hex colour or `{"linear": {"angle": 180, "stops": [[0, "ink"], [1, "accent"]]}}`.
- `content` mixes colours in one text: `[{"field": "title"}, {"text": ".", "color": "accent"}]`.
- `count` shows a number that runs: `{"from": 0, "to": 12500, "at": 0.5, "time": 1.5, "ease": "power2Out", "decimals": 0, "separator": " ", "prefix": "$", "suffix": " km"}`. `at` is seconds of the scene; only `to` is needed. Give the text a width, so that it does not jump.
- `states` of a repeat over scenes changes elements by position: `{"before": {...}, "current": {"label": {"opacity": 1}}, "after": {...}}`.

Captions in a box, centred at the bottom. `captions` has no `row` or `column`; the group around it places the line:

```json
{
  "id": "below", "kind": "group", "x": 160, "y": 880, "w": 1600, "h": 120, "column": { "align": "center", "justify": "end" },
  "children": [{
    "id": "captions", "kind": "captions", "w": "hug", "h": "hug",
    "item": {
      "id": "pill", "kind": "rect", "w": "hug", "h": "hug", "fill": "ink", "radius": 18, "row": { "pad": [16, 40] },
      "children": [{ "id": "line", "kind": "text", "w": "hug", "field": "caption", "style": "caption" }]
    }
  }]
}
```

### Motion

`"motion": [{"id": "in", "at": 0.2, "preset": "rise", "with": {"from": 64}}]`, or own `tracks` instead of a preset.

- `tracks`: per property a list of `[time, value, ease]`. The ease belongs to the way into that keyframe; without one it is `power1Out`. Before the first keyframe its value holds, after the last one too.
- Properties: `opacity`, `x` and `y` (pixels from its place), `scale`, `scaleX`, `scaleY`, `rotation` (degrees), `blur` (pixels), `drawn` (from 0 to 1: the line of a path, a rectangle or an ellipse draws itself), `clipRight` and `clipBottom` (pixels cut off).
- A fourth entry bends the way into a keyframe: `[time, value, ease, [out, in]]`. `out` is a handle at the value before, `in` one at this value, both as offsets, like the handles of a pen tool. Give `x` and `y` the same times and eases and bend both: `"x": [[0, 0], [1, 600, "power2InOut", [300, 0]]], "y": [[0, 0], [1, 400, "power2InOut", [0, -300]]]` starts to the right and arrives from above. The ease then counts along the curve, so an even one keeps an even speed also in the bends.
- Also: `w`, `h` and `radius` (pixels of the shape itself; what lies inside keeps its place), `fill`, `color` (of a text) and `stroke` (colours by name or as hex: `[[0, "ink"], [0.5, "accent"]]`), `d` (path data with the same commands in every keyframe), and every number or colour of an effect as `<id of the effect>.<value>`, such as `"glow.radius"`, and every number of a mask with a `shape`, such as `"mask.x"`.
- Eases: {eases}. The numbers in brackets are the usual ones; `bezier` is a curve of your own, as in CSS. `spring(damping)` with 1 does not swing, 0.7 to 0.85 looks calm, below 0.3 it needs a second or more.
- Loops: `"repeat": 3` plays the entry three times more, `"repeat": "end"` until the element is gone. One play goes from the first keyframe of the entry to its last. `"yoyo": true` goes back every second time, `"pause": 0.2` waits in between. Not together with `fit`.
- One after the other: `"stagger": 0.05`, or `{"each": 0.05, "by": "letters", "from": "start"}`. On a text `by` is `letters`, `words` (unless given) or `lines`; on something with children, or a repeat, the children follow each other. `from` is `start`, `end`, `middle` or `random`. Every part gets the whole entry and turns around its own middle. `color` works by letter too, and `fill`, `h` and the like go to the children that have them. With `at` `{"end": …}` or `{"item": "end"}` the last part keeps the written time, and the others go before it. Captions with an `item` take a `stagger` in the motion of the item. Values of effects and masks cannot be divided.
- `at` is seconds of the scene, `{"start": 0.2}`, `{"end": -0.5}` (from the end), `{"cue": "name", "offset": 0.1}`, `{"clip": "c1"}`, or inside captions `{"item": "start"}` and `{"item": "end"}`.
- `"fit": "end"` makes the times shares of what is left of the scene: `[[0, 0], [1, 1, "none"]]` runs until its end.
- An entrance slows down as it arrives (`power3Out`, `expoOut`, `spring(0.8)`), an exit speeds up (`power2In`), a camera does both (`power2InOut`). `none` is for what turns or runs on. The same ease and length on everything looks made by a machine.
- `presets` in the template: `{"rise": {"params": {"from": 48, "time": 0.5}, "tracks": {"y": [[0, "$from"], ["$time", 0, "power3Out"]]}}}`.

### Effects

`"effects": [{"id": "grain", "kind": "grain", "amount": 0.2}, {"id": "wave", "kind": "wave", "amplitude": 12, "on": false}]` on any element but a `cover`; on a group they change all of it as one picture. They run in the order of the list on the finished picture of the element, before its place, size, angle and opacity. Lengths are pixels of the film.

{effects}

Most blurs, glows, `chromatic-aberration`, `shake` and `rgb-shake` take `"edge": "kept"`: use it on a picture that fills the film, or its edges become see-through. What wraps or bends the picture (`tile`, `corner-pin`, `sphere`, `cylinder`) takes only what lies in the element's box, so put a glow or shadow after it.

Those of `motion` and `old-film`, `vhs`, `crt`, `kaleidoscope` and `sparkle` move by themselves, without keyframes, and the same way at every render. Give `pulse` the `tempo` that `listen` measures as its `bpm`, and as `offset` the time of a beat of the track, counted from the start of the scene. For a single hit use `shake`, `rgb-shake` or `glitch` with a track that takes `strength` or `amount` down to 0. A `glitch` in short moments says more than one that goes on; `[[0, 1, "none"], [0.3, 1, "none"], [0.3, 0, "none"]]` switches it on for 0.3 s.

`confetti` is drawn over the element: put it on an empty `rect` that fills the film, and let `start` be the second of the scene at which it goes off. Over a person it covers the face. Let it fall behind them: below it the video, above it a second `video` element with the same `src`, `in`, `speed` and place, and with `"cutout": "person"`.

`effects` (`agentframes effects blur`) tells what each one does, what it takes, and the usual values and limits. An effect that covers the picture costs time in every frame in which something in it moves: put it on the element that needs it, not on a group around everything.

### Blending, masks and motion blur

- `"blend": "multiply"`: how the colours of an element mix with what lies below it, inside of the group around it. {blends}
- `"mask": {"child": "window", "by": "alpha", "invert": false}` on a group or rect: the child with this id is not shown; everything else in there is seen only where it is. `by` is `alpha` or `light` (white shows, black hides). The child may be a text, a path, a picture or a video, and it can move.
- `"mask": {"shape": "circle", "x": 0.5, "y": 0.5, "w": 0.6, "angle": 0, "feather": 20, "invert": false}` on any element but a `cover`: only what lies in the shape is seen, or with `invert` all but that. Shapes: {masks}
  - `x` and `y` are the middle, `w` and `h` the size, all as shares of the element's box. Without `h` a shape keeps its proportions, so a circle is round. `angle` turns it around its middle, in degrees. `feather` is the width of the soft edge, `radius` that of the corners of a `rectangle`, both in pixels.
  - `line` (split) shows what lies above the line through `x` and `y`, and with an `angle` of 90 what is to the right of it. `band` (mirror) shows a strip that is `h` wide. Both go on beyond the box.
  - `path` takes `d` (SVG path data), which fills `w` and `h`; with `view` `[w, h]` that is the size in which `d` is written, as in an element of the kind `path`.
  - Its numbers move in `motion`: `"tracks": {"mask.w": [[0, 0], [0.6, 1.4, "power3Out"]]}` opens the picture in a circle, `mask.x` lets it wander, `mask.angle` turns it.
  - It comes before the effects and the shadow, so a glow, an outline or a shadow follows the shape. For a mask over several elements, put them into a group.
- `"motion_blur": 180` on an element, or in the script for the whole film: what moves is blurred along its way, as by a film camera whose shutter is open for this angle, 0 to 720.

## Operations

A list; all are applied, or none.

| Operation | Effect |
|---|---|
| `{"op": "set", "path": P, "value": V}` | Writes a value and the objects around it that are missing |
| `{"op": "remove", "path": P}` | Refused as `in_use` while something needs it |
| `{"op": "insert", "path": LIST, "value": V, "before": ID}` | Adds an item; without `before` at the end |
| `{"op": "move", "path": P, "before": ID}` | Moves an item in its list |
| `{"op": "rename", "path": P, "id": NEW}` | Changes an id or a name and everything that refers to it |

Paths start with `script` or `template` and use ids, not numbers: `script/scenes/hello/fields/title`, `script/scenes/hello/clips/c1/in`, `template/layouts/title/elements/title/x`, `template/tokens/colors/ink`. An element is found by its id alone, however deep it lies. A value that has variants takes the variant as one more step: `script/scenes/hello/fields/title/pl`. For a plain value, set the whole: `{"*": "Hello", "pl": "Cześć"}`. A list without ids, such as `content` or a field with rows, is set as a whole.

A refused edit answers with the `revision` that the film has now, and a conflict with the present values: decide with them, and send the edit again for that revision.

Errors of `edit`: `conflict`, `invalid` (with findings), `in_use`, `unknown_base` (read the film again), `io`.

## Findings

| Code | Usual fix |
|---|---|
| `missing-id`, `duplicate-id` | Give every item its own id |
| `no-value`, `ambiguous-value`, `invalid-variant` | Correct the variant keys, or add `"*"` |
| `unknown-field`, `invalid-value`, `kind-mismatch`, `out-of-range` | The message says what is expected |
| `invalid-operation` | The path leads nowhere: read the film again |
| `unknown-reference` | Use a name that exists; the message suggests the closest |
| `missing-file`, `not-a-font` | Correct the path, which starts at the project folder. A `user:` file belongs into the person's library: ask them for it |
| `skill-missing` | Warning: the film names a skill that is not on this computer. Ask the person for it, or go on without |
| `name-case` | Warning: the file is found here although large and small letters differ. Write the name as the file has it |
| `sound-too-often` | Warning: the description of the sound allows fewer. Take another one |
| `missing-glyph` | The font lacks these letters: use another one |
| `cue-undefined`, `cue-not-spoken` | Define the cue, or use a phrase that is spoken |
| `clip-too-short` | Start earlier with `in`, or make the scene shorter |
| `clip-without-sound` | Remove `sound` |
| `cutout-lost` | Warning: nobody or nothing stands out where a `cutout` looks, so it is empty; or a `cutout` transition has no video or picture to cut something out of, and is a plain fade. Draw a `box` tightly around the thing at a moment where it is clear |
| `match-lost` | Warning: a `match` cut found no face, or no video on one side, and is a plain cut. Mark the thing with `old` and `new` |
| `cut-without-sound` | Warning: a `j-cut` or `l-cut` has no sound that could be heard early or late. Give the clip `sound`, and let the new one begin later in its file with `in`, or the old one end earlier with `out` |
| `focus-lost` | Warning: the face or thing of a `focus` is not seen for a while, or not at all. `look` at that second, mark it where it is clear, or limit the focus with `from` and `to` |
| `surface-lost` | Warning: the surface of a `pin` is not seen for a while, or its corners cannot be used, or the room cannot be followed, and the element shows nothing then. Mark the corners where the whole surface is seen and sharp, give `by` for the room, or show the element only while it is |
| `clip-damaged` | Warning: look at the clip, and replace the file if it looks broken |
| `length-below-voice` | Use `"voice"` as the length. Only a warning while the voice is planned |
| `motion-overlap` | Two motions change one property at once: join them |
| `stagger-too-long` | Warning: the last letters or children arrive after the element is gone or begins to leave; use the `each` that the fix names |
| `format-missing` | Arrange the layout for that format, then list it in `formats` |
| `scene-too-short`, `film-empty` | Give the scene a length, the film a scene |
| `unsupported` | Not possible yet: the message says what to use instead |
| `text-overflow` | Warning: shorten the text or give it more room |
| `under-interface` | Warning: an app of the format's `platforms` shows its buttons or texts over it. Move it into the box that the fix names |
| `platform-shape` | Warning: these apps show 1080x1920, and this format has another shape |
| `off-picture` | Warning: move the element into the picture |
| `low-contrast` | Warning: change the colour of the text or of what is below |
| `field-missing` | Warning: the layout shows a field that the scene does not give; add it, or `""` to leave it out |
| `voice-missing` | Warning: the voice is only planned; make the audio and set `src` |
| `timings-missing` | Warning: captions and spoken cues are spread evenly over the audio; add `timings` |
| `voice-outdated`, `captions-outdated` | Warning: make the audio again, or correct the text |
| `slow-start` | Warning: the file begins with silence or a long build-up; set `in` to the second it names |
| `hdr-idle` | Warning: an HDR film was asked for, but no clip of it is HDR. Export it without `hdr` |
| `hdr-held` | Warning: an HDR clip with transparency goes only as far as white |
| `hdr-unclear` | Warning: a clip may be HDR but does not say so, and is shown as SDR. If it is HDR, mend the file as the message says |
| `surround-silent` | Warning: the film has no sound, so there is none with 5.1 |
| `surround-front` | Warning: with 5.1 nearly nothing is heard from behind. Give ambience or an effect `behind`, or a sound some `room`; or leave 5.1 out |
| `surround-folded` | Warning: a source with more than two channels was folded into two and placed anew |
| `surround-level` | Warning: the film with 5.1 is louder or quieter than `master` says. Use smaller values of `behind` |
| `surround-failed` | Warning: the film with 5.1 could not be made; the usual one is there |
| `loudness-missed` | Warning: the peaks of the film keep it from getting as loud as `master` says. Give `master` some `compress`, or a lower `lufs` |
| `sound-over-cut` | Warning: an effect is still heard in the next scene; set `carry` |
| `shot-too-long`, `shot-too-short`, `too-many-effects` | Warning: outside the template's `rules` |
| `chapters-unusable` | Warning: give the first scene a `chapter`, and have at least 3 of 10 s or more |
| `field-unused`, `override-unused` | Warning: remove it, or correct the name |
