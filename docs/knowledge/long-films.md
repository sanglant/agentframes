---
refs: ["src/project/kept.rs", "src/project/mixer.rs", "src/project/media.rs#raw", "src/server.rs#later", "tests/direct.rs", "src/project/level.rs", "src/project/ready.rs#make_copies", "src/model.rs#part_key", "src/editor/timeline.js", "src/editor/player.js"]
tags: []
---

# Long films

Scope: What keeps a film of hours with thousands of clips quick to edit, to play and to render again, and what is still slow.

## Decisions

- Only what can be seen on the timeline is made (`inSight`), with half a width beside it. What somebody holds, has selected or has the focus on stays (`isHeld`), because a drag, a menu and the keyboard need the node. While the film plays only the playhead and the clock move (`moveNow`).
- The timeline stays in the DOM. Making and placing nodes was never the cost, describing thousands of bars was, and a canvas would describe them as well and lose focus, menus and titles.
- Zooming out goes to the whole film, however long, and a film opens like that, as in Premiere and Resolve. The user preferred this to a least width of a minute.
- No interlacing in the preview. Reading and drawing a frame costs the same for half of its lines, so a smaller picture, and then fewer frames (`tickRun`), is what helps a busy computer.
- A chunk of a render is named by what can be seen in its frames (`part_key`), so that a change in a long scene draws only those frames again. What moves in time is another picture for everything after it: in a scene of its own a stretch keeps its chunks when others before it change in length.
- The sound is mixed in blocks of 30 s (`mixer::BLOCK`) that stay in the cache. An export joins them, and the editor is served the joined file without anything writing it (`Blocks::send`).
- Play does not wait for the mix of the whole film, which takes minutes the first time (`mixer::Rough`, `hearFrom` in `player.js`). Its blocks are made as the player comes to them, and nothing is listened to as a whole: how loud the film is, is guessed from two places until the careful mix has measured it. A change keeps the guess, or the film would get louder and quieter while somebody works. The careful mix is taken with the next Play, not in the middle of one.
- The careful mix waits while the film plays (`give_way`): together with the copies of a place that nobody has seen yet it would take the whole computer.
- A rough sound begins with the block in which Play was pressed (`zeros` in `player.js`): a browser reads the start of a file before it goes anywhere else in it.
- An export reads the videos themselves (`Raw`), with the filters that a copy is made with, so that it shows the same frames. Decoding, encoding and decoding again was three times the work, and a copy of a film of hours filled the disk. The preview still makes copies, because it is rendered again and again and the editor's picture at rest needs them.
- `Raw` is written into keys but never read from a `film.json`: it holds filters for ffmpeg, which can open any file.
- Loudness and limiter are our own (`level.rs`): ffmpeg's need the whole sound at once. The loudness is added up from the blocks, so that a change in one measures only that one; the gain moves in steps of 0.05 dB, or every block would be made again for a change nobody hears.
- Small copies are made from where somebody looks on, not from the start of the film, and while the film plays only for the next seconds (`make_copies`).
- A film of more than half an hour (`LONG` in `player.js`) gets no preview by itself. It would take the computer for hours.

## Gotchas

- A browser opens only six connections to one server, and the player needs four for frames. What takes long answers at once that it is `working` and is asked again (`later`, `apiLater`); otherwise the sound waits behind it.
- Converting clips costs most in the first preview of a long film, in time and on the disk. Only a file that has the size, the even rate and the colours that are needed goes in as it is (`is_ready`); a phone's uneven rate is enough to be converted. Short clips from long recordings are why pieces are only 5 s long: with 20 s a test film of three hours converted 12 hours of video, now 5.
- The scripts of the page share their names. One that is declared twice keeps the second file from loading, and the page looks almost right. The test `names_of_the_page_are_its_own` finds it.
- Whoever changes `PIECE` changes the names of all full copies. `reel` therefore looks for the pieces of 20 s from before first.
- Small pictures of the scenes wait while the film plays (`wantPicture`). Each starts programs that read videos and has small copies made; with 360 scenes they halved the frames a playing film showed. For the same reason `look_at` does not take them for the place where somebody is.
