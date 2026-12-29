# Copyright the iplore contributors
# SPDX-License-Identifier: MIT
# /// script
# dependencies = ["fonttools[woff]"]
# ///
"""Writes the letters of the site's fonts as outlines for src/draw.rs."""

import json
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

BASIC = [chr(code) for code in range(32, 127)]
LATIN = [chr(code) for code in range(0xC0, 0x180)] + list("·–…’©")
FONTS = {
    "text": ("familjen-grotesk", 500, BASIC + LATIN),
    "bold": ("familjen-grotesk", 700, BASIC + LATIN),
    "mono": ("martian-mono", 500, [*BASIC, "…"]),
}
SITE = Path(__file__).parent


def outlines(file: str, weight: int, letters: list[str]) -> dict[str, list]:
    font = TTFont(SITE / f"static/s/{file}.woff2")
    font = instantiateVariableFont(font, {"wght": weight})
    scale = 1000 / font["head"].unitsPerEm
    names, glyphs, found = font.getBestCmap(), font.getGlyphSet(), {}
    for letter in letters:
        if ord(letter) not in names:
            continue
        glyph = glyphs[names[ord(letter)]]
        pen = SVGPathPen(glyphs, lambda number: str(round(number)))
        glyph.draw(TransformPen(pen, (scale, 0, 0, scale, 0, 0)))
        found[letter] = [round(glyph.width * scale), pen.getCommands()]
    return found


text = json.dumps(
    {name: outlines(*font) for name, font in FONTS.items()},
    ensure_ascii=False,
    separators=(",", ":"),
)
(SITE / "src/glyphs.json").write_text(text)
