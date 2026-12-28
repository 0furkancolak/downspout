#!/usr/bin/env python3
"""Makes every logo file from the one shape below: `python3 brand/logo/make.py`.

Needs fonttools and brotli, and rsvg-convert and convert (ImageMagick) in PATH.
"""

import struct
import subprocess
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

# A gutter, and the pipe that leads the water down and out, on a square of 100.
MARK = "M10 12H90A40 34 0 0 1 60 44.5V60A12 12 0 0 0 72 72H88V90H68A28 28 0 0 1 40 62V44.5A40 34 0 0 1 10 12Z"
NAME = "Downspout"
LIGHT, DARK = "#F2F2F2", "#121212"

folder = Path(__file__).parent
root = folder.parent.parent


def svg(file, width, height, content):
    head = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:g} {height:g}" role="img" aria-label="{NAME}">'
    (folder / file).write_text(f"{head}{content}</svg>\n")


def wordmark():
    """The name as a path, 72 high at the capitals, and its width."""
    font = TTFont(folder.parent / "fonts/outfit-latin-wght-normal.woff2")
    font = instantiateVariableFont(font, {"wght": 500})
    glyphs, letters, scale = font.getGlyphSet(), font.getBestCmap(), 72 / font["OS/2"].sCapHeight
    pen, x = SVGPathPen(glyphs, lambda number: f"{number:.2f}".rstrip("0").rstrip(".")), 0
    for letter in NAME:
        glyph = glyphs[letters[ord(letter)]]
        glyph.draw(TransformPen(pen, (scale, 0, 0, -scale, x * scale, 72)))
        x += glyph.width
    return pen.getCommands(), x * scale


def icon_set(png):
    """An .icns file is a list of PNG files with a name of four letters each."""
    kinds = {b"icp4": 16, b"icp5": 32, b"ic07": 128, b"ic08": 256, b"ic09": 512, b"ic10": 1024}
    kinds |= {b"ic11": 32, b"ic12": 64, b"ic13": 256, b"ic14": 512}
    entries = b"".join(kind + struct.pack(">I", len(png(size)) + 8) + png(size) for kind, size in kinds.items())
    return b"icns" + struct.pack(">I", len(entries) + 8) + entries


word, word_width = wordmark()
for suffix, color in {"": "currentColor", "-light": DARK, "-dark": LIGHT}.items():
    svg(f"mark{suffix}.svg", 100, 100, f'<path fill="{color}" d="{MARK}"/>')
    svg(f"wordmark{suffix}.svg", word_width, 98, f'<path fill="{color}" d="{word}"/>')
    mark = f'<path fill="{color}" d="{MARK}"/>'
    svg(f"lockup{suffix}.svg", 120 + word_width, 114, f'{mark}<path fill="{color}" transform="translate(118 14)" d="{word}"/>')
gradient = '<linearGradient id="g" x2="0" y2="1"><stop stop-color="#2A2A2A"/><stop offset="1" stop-color="#0C0C0C"/></linearGradient>'
back = '<rect x="100" y="100" width="824" height="824" rx="185" fill="url(#g)"/>'
svg("app-icon.svg", 1024, 1024, f'<defs>{gradient}</defs>{back}<path fill="{LIGHT}" transform="translate(257 257) scale(5.1)" d="{MARK}"/>')

rendered = {}


def png(size):
    if size not in rendered:
        command = ["rsvg-convert", "-w", str(size), "-h", str(size), folder / "app-icon.svg"]
        rendered[size] = subprocess.run(command, check=True, capture_output=True).stdout
    return rendered[size]


(folder / "app-icon-1024.png").write_bytes(png(1024))
(folder / "Downspout.icns").write_bytes(icon_set(png))
for size in [16, 32, 48, 128]:
    (root / f"extension/icon-{size}.png").write_bytes(png(size))
sizes = "icon:auto-resize=256,64,48,32,16"
subprocess.run(["convert", folder / "app-icon-1024.png", "-define", sizes, root / "packaging/windows/icon.ico"], check=True)
