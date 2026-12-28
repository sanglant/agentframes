"""Unpack the brand's woff2 fonts to TTF, which Skia reads. Needs fonttools and brotli."""
import pathlib
from fontTools.ttLib import TTFont

here = pathlib.Path(__file__).parent
(here / "fonts").mkdir(exist_ok=True)
for src in (here / "../grank-videos/global-dashboard-linkedin/assets/brand/fonts").glob("*.woff2"):
    font = TTFont(src)
    font.flavor = None
    font.save(here / "fonts" / f"{src.stem}.ttf")
