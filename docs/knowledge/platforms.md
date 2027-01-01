---
refs: ["src/platform.rs", "src/project/standing.rs", "src/project/grow.rs#format", "src/editor/zones.js", "tests/platforms.rs"]
tags: []
---

# What apps lay over an upright film

Scope: Where the zones of `platform.rs` come from, how sure they are, and how a film is checked against them.

## Where the values come from

All in pixels of 1080x1920, collected at the end of 2026. Change an entry when its source changes.

| Entry | Source | How sure |
|---|---|---|
| `shorts-ad` | Google's own diagram for vertical video ads: 288 top, 672 bottom, 48 left, 192 right | Read from the file itself |
| `reels-ad` | Meta Ads Guide: 14% top, 35% bottom, 6% at the sides | Several people quote the page alike; Meta gives no size for the buttons |
| `tiktok-ad` | TikTok's template for In-Feed ads, 720x1280, times 1.5; the column of buttons lies inside of the right margin | Several people measured the template alike. With a product link the bottom is 812 to 1014, by the lines of the caption |
| `tiktok`, `reels`, `shorts` | No platform publishes anything for ordinary posts. Careful values from people who measured screenshots: github.com/AnotherPerspective/SafeZones, github.com/ahzab/safezone and others | They differ by up to 100 pixels at the bottom, with the phone, the app and the length of the caption |

## Decisions

- Posts and advertisements are entries of their own. The zone of an advertisement covers a third of the picture at the bottom, which would warn about almost every ordinary post.
- An element is judged in the middle of the time in which it shows, with everything around it. At rest it would be wrong for what moves and stays, and at its end for what leaves through a zone.
- One finding for each element, however many captions and platforms it concerns, or a film with captions would have hundreds.
- Nobody is asked about backgrounds: only texts, and pictures that fill less than half of the film.
- A new format for platforms puts everything into the free box but what fills the picture in both directions. Without that, captions of a wide film land below the buttons.

## Gotchas

- `#zones` in the page lies below `#marks` and is drawn by itself (`drawZones`): `#marks` is empty while the film plays.
- Formats have names and no ids, so a path such as `script/formats/tall` leads nowhere. Write the whole list.
