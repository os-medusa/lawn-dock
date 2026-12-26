#!/usr/bin/env python3
"""Verify actual original Dock source captures, not synthetic reference images."""
import csv
import hashlib
import json
import math
import sys
import xml.etree.ElementTree as ET
from pathlib import Path
from PIL import Image

root = Path(sys.argv[1])
captures = root / "captures"
source = "b9331feaf41b332672d4f0d4302056552a5a8323"
assert (root / "source-revision.txt").read_text().strip() == source
tests = {case.attrib["name"]: case for case in ET.parse(root / "original-tests.xml").iter("testcase")}
expected_tests = {
    "TheDockSitsAlongTheBottomOnItsGlassAndReservesItsStrip",
    "LawnDockReferenceExport",
    "TheDockedStyleSitsFlushOnEachEdgeWithInnerCornersOnly",
    "TheDockMagnifiesUnderThePointerAndKeepsItsRestGeometry",
}
assert set(tests) == expected_tests, tests.keys()
for name, test in tests.items():
    assert test.get("status") == "run" and test.get("result", "completed") == "completed", name
    assert all(test.find(tag) is None for tag in ("failure", "error", "skipped")), name

cases = {
    "floating-bottom-light", "floating-bottom-dark", "docked-bottom-light", "docked-bottom-dark",
    "floating-left-light", "floating-right-dark", "docked-left-light", "docked-right-dark",
    "floating-bottom-opaque-light", "floating-bottom-opaque-dark",
    "floating-bottom-large", "floating-bottom-magnified",
}
scales = {"1": 1.0, "1.5": 1.5, "2": 2.0}
icons = ("launchpad", "files", "terminal", "trash")
with (captures / "cases.tsv").open() as f:
    case_rows = list(csv.DictReader(f, delimiter="\t"))
assert len(case_rows) == 36
assert {(r["case"], r["scale"]) for r in case_rows} == {(c, s) for c in cases for s in scales}
files = {captures / "cases.tsv"}
report = {"original_commit": source, "tests": sorted(tests), "glass_pixels": "not captured; compositor material declarations only", "captures": []}
for row in case_rows:
    name, suffix = row["case"], row["scale"]
    scale = scales[suffix]
    prefix = captures / f"{name}@{suffix}x"
    paths = {
        "window": Path(f"{prefix}.png"), "content": Path(f"{prefix}-content.png"),
        "regions": Path(f"{prefix}.regions.tsv"), "material": Path(f"{prefix}.material.tsv"),
    }
    assert all(p.is_file() and p.stat().st_size > 0 for p in paths.values()), paths
    files.update(paths.values())
    full, content = (Image.open(paths[k]).convert("RGBA") for k in ("window", "content"))
    width, height = int(row["pixel_width"]), int(row["pixel_height"])
    assert full.size == content.size == (width, height), (name, full.size, content.size)
    alpha = content.getchannel("A")
    assert alpha.getextrema()[0] == 0 and alpha.getextrema()[1] > 0, (name, "expected transparent Dock content and actual ink")
    with paths["regions"].open() as f:
        rect_rows = list(csv.DictReader(f, delimiter="\t"))
    assert len({r["component"] for r in rect_rows}) == len(rect_rows)
    regions = {}
    for r in rect_rows:
        logical = [float(r[k]) for k in ("x", "y", "width", "height")]
        pixel = [int(r[k]) for k in ("pixel_x", "pixel_y", "pixel_width", "pixel_height")]
        assert all(math.isfinite(v) for v in logical)
        assert logical[2] >= 0 and logical[3] >= 0
        regions[r["component"]] = {
            "logical_rect": logical, "pixel_rect": pixel, "running": r["running"] == "1",
            "magnification": float(r["magnification"]), "icon": r["icon"],
        }
    required = {"window_screen", "panel_rest", "panel_drawn", "primary_screen", "blur", "divider"} | {
        f"{prefix_}_{icon}" for icon in icons for prefix_ in ("slot", "base", "icon")
    }
    assert required <= set(regions), (name, required - set(regions))
    with paths["material"].open() as f:
        material = {r["property"]: float(r["value"]) for r in csv.DictReader(f, delimiter="\t")}
    assert all(math.isfinite(v) for v in material.values())
    assert material["glass_enabled"] == 1
    assert material["ignores_opaque_backdrop"] == int(row["opaque_backdrop"])
    assert abs(material["blur_sigma"] - (30 if row["opaque_backdrop"] == "1" else 1)) <= 0.01, (name, material)
    assert abs(material["tint_alpha"] - (0.7 if row["opaque_backdrop"] == "1" else (0.29 if row["dark"] == "1" else 0.25))) <= 1 / 256 + 0.001
    assert material["edge_gap"] == (0 if row["style"] == "1" else 5)
    rest = regions["panel_rest"]["logical_rect"]
    drawn = regions["panel_drawn"]["logical_rect"]
    win = regions["window_screen"]["logical_rect"]
    assert abs(win[2] * scale - width) <= 1 and abs(win[3] * scale - height) <= 1
    icon_size = int(row["icon_size"])
    scaled = lambda n: max(1, math.floor(n * icon_size / 54 + 0.5))
    pitch = icon_size + scaled(16)
    section = math.floor(scaled(16) * 1.5 + 0.5)
    length = 3 * pitch + section + icon_size + 2 * scaled(16)
    thickness = scaled(4) + scaled(4) + scaled(8) + icon_size + scaled(16)
    horizontal = row["direction"] == "1"
    assert abs(rest[2 if horizontal else 3] - length) <= 1, (name, rest, length)
    assert abs(rest[3 if horizontal else 2] - thickness) <= 1, (name, rest, thickness)
    if int(row["magnification_size"]):
        assert drawn[2 if horizontal else 3] > rest[2 if horizontal else 3], (name, rest, drawn)
        assert abs(regions["icon_files"]["logical_rect"][2] - 96) <= 0.01
    else:
        assert rest == drawn, (name, rest, drawn)
    for icon in icons:
        actual = regions[f"icon_{icon}"]
        assert actual["running"] == (icon == "terminal"), (name, icon, actual)
        assert actual["icon"], (name, icon, "missing actual asset name")
        if not int(row["magnification_size"]):
            assert abs(actual["logical_rect"][2] - icon_size) <= 0.01
            assert abs(actual["logical_rect"][3] - icon_size) <= 0.01
        px, py, pw, ph = actual["pixel_rect"]
        box = (max(0, px), max(0, py), min(width, px + pw), min(height, py + ph))
        assert box[0] < box[2] and box[1] < box[3], (name, icon, box)
        ink = alpha.crop(box).getbbox()
        assert ink is not None, (name, icon, "original icon has no rendered content", actual["icon"])
        actual["ink_pixel_rect"] = [box[0] + ink[0], box[1] + ink[1], ink[2] - ink[0], ink[3] - ink[1]]
    # Look for actual rendered running-dot pixels in a bounded region
    # outside the terminal artwork. Source metrics give only the ROI;
    # the measured ink comes from the captured alpha channel.
    x, y, w, h = regions["base_terminal"]["logical_rect"]
    dot, gap = scaled(4), scaled(8)
    if horizontal:
        dx, dy = x + (w - dot) / 2, y + h + gap
    elif row["direction"] == "0":
        dx, dy = x - gap - dot, y + (h - dot) / 2
    else:
        dx, dy = x + w + gap, y + (h - dot) / 2
    box = (max(0, math.floor(dx * scale) - 1), max(0, math.floor(dy * scale) - 1),
           min(width, math.ceil((dx + dot) * scale) + 1), min(height, math.ceil((dy + dot) * scale) + 1))
    ink = alpha.crop(box).getbbox()
    assert ink is not None, (name, "running dot invisible", box)
    dot_box = [box[0] + ink[0], box[1] + ink[1], ink[2] - ink[0], ink[3] - ink[1]]
    assert abs(dot_box[2] - dot * scale) <= 3 and abs(dot_box[3] - dot * scale) <= 3, (name, dot_box)
    report["captures"].append({"case": name, "scale": scale, "dimensions": [width, height], "regions": regions, "material": material, "running_dot_pixel_rect": dot_box})

assert set(captures.iterdir()) == files and len(files) == 145, "Unexpected or missing original evidence files"
(root / "reference-report.json").write_text(json.dumps(report, indent=2) + "\n")
with (root / "reference-sha256.txt").open("w") as out:
    for p in sorted(files):
        out.write(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(root)}\n")
(root / "reference-result.txt").write_text("PASS: actual original DockWindow: 4 source/fixture tests; 36 window and 36 content captures, 36 measured regions and 36 material declarations. Glass shader pixels are not claimed.\n")
print((root / "reference-result.txt").read_text(), end="")
