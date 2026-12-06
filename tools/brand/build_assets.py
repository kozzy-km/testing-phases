#!/usr/bin/env python3
"""Derive every RForge brand asset from the brand sources in assets/brand.

The source art is a white mark on a near-black plate (bimodal: background ~18,
mark ~254), so the mark extracts cleanly by luminance. We keep two flavours:

* **Transparent white marks** (`rforge-crab/monogram/wordmark.png`) for in-app
  use. White + alpha means egui can tint them to the theme's text colour, so the
  same asset reads correctly on both the dark and light themes.
* **Opaque app icons** (`rforge-<size>.png`) on a solid brand plate, for the
  launcher / packaging paths that need a real square icon. RForge ships Android
  only, so there is no Windows `.ico` to produce.

`rforge.svg` is a genuine vector trace of the crab (marching squares -> chained
loops -> Douglas-Peucker), not an embedded raster, so the scalable Linux icon
stays crisp at any size.

`src/brand_paths.rs` is generated too: the wordmark's outlines as polylines, in
height-normalised coordinates, so the Android startup splash can stroke them on
screen like a pen drawing the logo. Each connected piece is kept separate (the
R's swash, the RF ligature, the crab-o and its eyes, r, g, e) with its bounding
box and perimeter, which is what the stagger and the pen speed are derived from.

Run from the repo root:  python3 tools/brand/build_assets.py
Requires Pillow.
"""

import pathlib
import sys

from PIL import Image, ImageDraw

ROOT = pathlib.Path(__file__).resolve().parents[2]
BRAND = ROOT / "assets" / "brand"
OUT = ROOT / "assets" / "icons"

# The Creator theme's canvas, so the icon plate matches the app's own background.
PLATE = (0x11, 0x12, 0x17)
SIZES = [16, 24, 32, 48, 64, 128, 256, 512, 1024]

# Luminance ramp for the alpha mask. The faint grid in the source sits below 60,
# so a low edge of 80 drops it entirely while keeping antialiased mark edges.
LO, HI = 80.0, 210.0


def extract_mark(path):
    """White RGB + luminance-derived alpha, trimmed to the mark's bounding box."""
    im = Image.open(path).convert("L")
    w, h = im.size
    src = im.load()
    mask = Image.new("L", (w, h))
    dst = mask.load()
    for y in range(h):
        for x in range(w):
            v = src[x, y]
            if v <= LO:
                a = 0
            elif v >= HI:
                a = 255
            else:
                t = (v - LO) / (HI - LO)
                # Smoothstep: softer shoulder than a linear ramp.
                a = int(round(255 * t * t * (3 - 2 * t)))
            dst[x, y] = a
    bbox = mask.point(lambda a: 255 if a > 8 else 0).getbbox()
    mask = mask.crop(bbox)
    mark = Image.new("RGBA", mask.size, (255, 255, 255, 0))
    mark.putalpha(mask)
    return mark


def fit_square(mark, canvas, fill_ratio):
    """Centre a mark inside a square transparent canvas at the given fill ratio."""
    side = max(mark.size)
    target = int(round(canvas * fill_ratio))
    scale = target / side
    nw, nh = max(1, int(round(mark.width * scale))), max(1, int(round(mark.height * scale)))
    m = mark.resize((nw, nh), Image.LANCZOS)
    out = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
    out.paste(m, ((canvas - nw) // 2, (canvas - nh) // 2), m)
    return out


def app_icon(mark, size):
    """Opaque brand plate + isotype. The mark grows a little at tiny sizes so the
    silhouette stays readable at 16px, and a wide mark (the isotype is ~2:1)
    scales up to fill the square instead of leaving half the icon empty."""
    ratio = 0.74 if size <= 32 else 0.70
    aspect = max(mark.size) / min(mark.size)
    if aspect > 1.5:
        ratio = min(0.90, ratio + 0.18)
    fg = fit_square(mark, size, ratio)
    out = Image.new("RGBA", (size, size), PLATE + (255,))
    out.alpha_composite(fg)
    return out.convert("RGB")


# ------------------------------------------------------------------ vector trace


def trace_loops(mask, threshold=128):
    """Marching squares on the pixel grid: every filled/empty boundary becomes a
    directed unit edge, then edges are chained into closed loops."""
    w, h = mask.size
    px = mask.load()
    solid = [[px[x, y] >= threshold for x in range(w)] for y in range(h)]

    def filled(x, y):
        return 0 <= x < w and 0 <= y < h and solid[y][x]

    edges = {}
    for y in range(h):
        for x in range(w):
            if not solid[y][x]:
                continue
            # Wind so the filled cell is on the left of each directed edge.
            if not filled(x, y - 1):
                edges.setdefault((x, y), []).append((x + 1, y))
            if not filled(x + 1, y):
                edges.setdefault((x + 1, y), []).append((x + 1, y + 1))
            if not filled(x, y + 1):
                edges.setdefault((x + 1, y + 1), []).append((x, y + 1))
            if not filled(x - 1, y):
                edges.setdefault((x, y + 1), []).append((x, y))

    loops = []
    for start in list(edges):
        while edges.get(start):
            loop = [start]
            cur = edges[start].pop()
            while cur != start:
                loop.append(cur)
                nxt = edges.get(cur)
                if not nxt:
                    break
                cur = nxt.pop()
            if len(loop) >= 8:
                loops.append(loop)
    return loops


def rdp(points, eps):
    """Douglas-Peucker on a closed loop (anchored at its two extreme points)."""
    if len(points) < 3:
        return points

    def perp(p, a, b):
        ax, ay = a
        bx, by = b
        px_, py_ = p
        dx, dy = bx - ax, by - ay
        if dx == 0 and dy == 0:
            return ((px_ - ax) ** 2 + (py_ - ay) ** 2) ** 0.5
        t = ((px_ - ax) * dx + (py_ - ay) * dy) / (dx * dx + dy * dy)
        t = max(0.0, min(1.0, t))
        return ((px_ - ax - t * dx) ** 2 + (py_ - ay - t * dy) ** 2) ** 0.5

    def simplify(pts):
        if len(pts) < 3:
            return pts
        a, b = pts[0], pts[-1]
        idx, best = 0, -1.0
        for i in range(1, len(pts) - 1):
            d = perp(pts[i], a, b)
            if d > best:
                idx, best = i, d
        if best <= eps:
            return [a, b]
        return simplify(pts[: idx + 1])[:-1] + simplify(pts[idx:])

    # Split the ring at its farthest pair so RDP cannot collapse the whole loop.
    i0 = min(range(len(points)), key=lambda i: (points[i][1], points[i][0]))
    i1 = max(range(len(points)), key=lambda i: (points[i][1], points[i][0]))
    if i0 == i1:
        return points
    lo, hi = min(i0, i1), max(i0, i1)
    a = simplify(points[lo : hi + 1])
    b = simplify(points[hi:] + points[: lo + 1])
    return a[:-1] + b[:-1]


def write_svg(loops, src_size, out_path, view=512):
    scale = view / max(src_size)
    parts = []
    for loop in loops:
        pts = rdp(loop, 0.9)
        if len(pts) < 3:
            continue
        d = "M " + " L ".join(f"{x * scale:.2f} {y * scale:.2f}" for x, y in pts) + " Z"
        parts.append(d)
    path = " ".join(parts)
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {view} {view}" '
        f'width="{view}" height="{view}" role="img" aria-label="RForge">\n'
        f'  <title>RForge</title>\n'
        f'  <rect width="{view}" height="{view}" fill="#111217"/>\n'
        f'  <path fill="#ffffff" fill-rule="evenodd" d="{path}"/>\n'
        f'</svg>\n'
    )
    out_path.write_text(svg, encoding="utf-8")
    return parts


def verify_trace(parts, src_size, mark, view=512):
    """Rasterise the traced polygons back and compare against the source mask."""
    scale = view / max(src_size)
    img = Image.new("L", (view, view), 0)
    dr = ImageDraw.Draw(img)
    for d in parts:
        nums = [float(v) for v in d.replace("M", "").replace("L", "").replace("Z", "").split()]
        pts = list(zip(nums[0::2], nums[1::2]))
        dr.polygon(pts, fill=255)
    # evenodd holes: re-draw with XOR so inner loops subtract.
    img = Image.new("L", (view, view), 0)
    for d in parts:
        nums = [float(v) for v in d.replace("M", "").replace("L", "").replace("Z", "").split()]
        pts = list(zip(nums[0::2], nums[1::2]))
        layer = Image.new("L", (view, view), 0)
        ImageDraw.Draw(layer).polygon(pts, fill=255)
        img = Image.composite(Image.eval(img, lambda v: 255 - v), img, layer)
    ref = fit_square(mark, view, 1.0).split()[3]
    a = img.point(lambda v: 1 if v > 127 else 0)
    b = ref.point(lambda v: 1 if v > 127 else 0)
    pa, pb = a.load(), b.load()
    inter = union = 0
    for y in range(view):
        for x in range(view):
            u, v = pa[x, y], pb[x, y]
            inter += u and v
            union += u or v
    return inter / union if union else 0.0


def components(mask, threshold=128, min_area=200):
    """8-connected components of the solid mask, left to right.

    Letters in this wordmark overlap in x (the R and F are a ligature), so
    clustering by bounding box would merge them. Connectivity separates them
    correctly, and a letter's counters stay with it as inner loops.
    """
    w, h = mask.size
    px = mask.load()
    solid = [[px[x, y] >= threshold for x in range(w)] for y in range(h)]
    lab = [[-1] * w for _ in range(h)]
    found = []
    for y in range(h):
        for x in range(w):
            if not solid[y][x] or lab[y][x] >= 0:
                continue
            k = len(found)
            stack = [(x, y)]
            lab[y][x] = k
            cells = []
            while stack:
                cx, cy = stack.pop()
                cells.append((cx, cy))
                for dx in (-1, 0, 1):
                    for dy in (-1, 0, 1):
                        nx, ny = cx + dx, cy + dy
                        if 0 <= nx < w and 0 <= ny < h and solid[ny][nx] and lab[ny][nx] < 0:
                            lab[ny][nx] = k
                            stack.append((nx, ny))
            if len(cells) >= min_area:
                found.append(cells)
    found.sort(key=lambda c: min(x for x, _ in c))
    return found, (w, h)


def ink_loops(mark, eps=0.7):
    """Every outline of the wordmark, in height-normalised coordinates.

    Returns (loops, view) where each loop is (points, x0, x1, perimeter) and
    view is (width / height, 1.0). Each ring is rotated to start at its topmost
    point so the pen begins where a person would.
    """
    mask = mark.split()[3]
    w, h = mask.size
    cells_groups, _ = components(mask)
    out = []
    for cells in cells_groups:
        m = Image.new("L", (w, h), 0)
        mp = m.load()
        for x, y in cells:
            mp[x, y] = 255
        for ring in trace_loops(m, 128):
            pts = rdp(ring, eps)
            if len(pts) < 3:
                continue
            top = min(range(len(pts)), key=lambda i: (pts[i][1], pts[i][0]))
            pts = pts[top:] + pts[:top]
            norm = [(x / h, y / h) for x, y in pts]
            per = 0.0
            for i in range(len(norm)):
                ax, ay = norm[i]
                bx, by = norm[(i + 1) % len(norm)]
                per += ((bx - ax) ** 2 + (by - ay) ** 2) ** 0.5
            x0 = min(x for x, _ in norm)
            x1 = max(x for x, _ in norm)
            out.append((norm, x0, x1, per))
    out.sort(key=lambda l: (l[1], l[2]))
    return out, (w / h, 1.0)


def write_ink_paths(loops, view, out_path):
    """Emit the compile-time polyline table the splash strokes."""
    lines = [
        "//! Generated by `tools/brand/build_assets.py`. Do not edit by hand.",
        "//!",
        "//! The RForge wordmark as outlines, in height-normalised coordinates",
        "//! (y goes 0..1, x goes 0..`WORDMARK_VIEW.0`). The Android startup splash",
        "//! strokes these like a pen drawing the logo, then blooms the real",
        "//! wordmark texture in underneath.",
        "//!",
        "//! Regenerate with `python3 tools/brand/build_assets.py`.",
        "",
        "/// Width / height of the wordmark's own bounding box.",
        f"pub const WORDMARK_VIEW: (f32, f32) = ({view[0]:.6}, {view[1]:.6});",
        "",
        "/// One closed outline: its points, horizontal extent and perimeter.",
        "/// The extent drives the left-to-right stagger; the perimeter drives how",
        "/// long the pen spends on it, so a big ligature is not rushed.",
        "pub struct InkLoop {",
        "    pub pts: &'static [(f32, f32)],",
        "    pub x0: f32,",
        "    pub x1: f32,",
        "    pub len: f32,",
        "}",
        "",
        f"/// {len(loops)} outlines, ordered left to right.",
        "pub const WORDMARK_LOOPS: &[InkLoop] = &[",
    ]
    for pts, x0, x1, per in loops:
        lines.append("    InkLoop {")
        lines.append(f"        x0: {x0:.5}, x1: {x1:.5}, len: {per:.5},")
        lines.append("        pts: &[")
        row = []
        for x, y in pts:
            row.append(f"({x:.5}, {y:.5}),")
            if len(row) == 4:
                lines.append("            " + " ".join(row))
                row = []
        if row:
            lines.append("            " + " ".join(row))
        lines.append("        ],")
        lines.append("    },")
    lines.append("];")
    lines.append("")
    out_path.write_text("\n".join(lines), encoding="utf-8")


def main():
    if not BRAND.is_dir():
        sys.exit(f"missing {BRAND}")
    OUT.mkdir(parents=True, exist_ok=True)

    crab = extract_mark(BRAND / "rforge-isotype.png")
    mono = extract_mark(BRAND / "rforge-monogram.jpg")
    word = extract_mark(BRAND / "rforge-wordmark.jpg")
    print(f"extracted: crab{crab.size} monogram{mono.size} wordmark{word.size}")

    # Transparent marks for in-app tinting.
    fit_square(crab, 512, 0.92).save(OUT / "rforge-crab.png")
    fit_square(mono, 512, 0.92).save(OUT / "rforge-monogram.png")
    wh = 256
    ww = max(1, int(round(word.width * wh / word.height)))
    word.resize((ww, wh), Image.LANCZOS).save(OUT / "rforge-wordmark.png")
    print(f"wordmark png: {ww}x{wh}")

    # README hero: the wordmark on an opaque plate. The transparent marks are
    # white, which would vanish on GitHub's light theme, so documentation uses
    # this banner instead (visible on both light and dark).
    pad_x, pad_y = 90, 60
    banner = Image.new("RGB", (ww + pad_x * 2, wh + pad_y * 2), PLATE)
    wm = word.resize((ww, wh), Image.LANCZOS)
    banner.paste(wm, (pad_x, pad_y), wm)
    banner.save(OUT / "rforge-banner.png")
    print(f"readme banner: {banner.size[0]}x{banner.size[1]}")

    # Opaque app icons.
    for s in SIZES:
        app_icon(crab, s).save(OUT / f"rforge-{s}.png")
    print(f"app icons: {SIZES}")

    # Vector crab for the scalable Linux icon.
    sq = fit_square(crab, 512, 1.0)
    loops = trace_loops(sq.split()[3])
    parts = write_svg(loops, (512, 512), OUT / "rforge.svg")
    iou = verify_trace(parts, (512, 512), crab)
    print(f"svg: {len(parts)} loops, {sum(len(p) for p in parts)} chars, IoU vs source = {iou:.4f}")
    if iou < 0.97:
        print("WARNING: trace fidelity below 0.97", file=sys.stderr)

    # Wordmark outlines for the Android startup draw-on animation.
    loops, view = ink_loops(word)
    write_ink_paths(loops, view, ROOT / "src" / "brand_paths.rs")
    print(
        f"ink paths: {len(loops)} loops, {sum(len(l[0]) for l in loops)} points, "
        f"view {view[0]:.4}x{view[1]:.1f}"
    )


if __name__ == "__main__":
    main()
