#!/usr/bin/env python3
"""C3 + adaptive font-atlas startup, replayed without a GPU.

Models `gui_input::atlas_prewarm_plan`, epaint's initial atlas and the
speculative pool's byte cost. Keeps the original C3 assertion separate from
the newer startup/demand rules, and never adds CPU and GPU bytes into a fake
RSS figure.
"""
MB = 1024 * 1024
MAX_PREWARM_TEXELS = 16 * 1024 * 1024
ATLAS_PREWARM_FILL = 0.55  # mech::ATLAS_PREWARM_FILL
INITIAL_ROWS = 128


def key_bytes(w, h, mips):
    total = 0
    for _ in range(max(1, mips)):
        total += max(1, w) * max(1, h) * 4
        if w == 1 and h == 1:
            break
        w = max(1, w // 2)
        h = max(1, h // 2)
    return total


def mip_levels(w, h):
    return max(w, h, 1).bit_length()


def font_atlas_key(w, h):
    return key_bytes(w, h, 1)


def mip_copy_key(w, h):
    return key_bytes(w, h, mip_levels(w, h))


def initial_atlas(width):
    return width, max(32, min(INITIAL_ROWS, max(32, width)))


def legacy_initial_atlas(width):
    h = max(32, min(width, (8 * 1024 * 1024) // max(1, width)))
    p = 1
    while p < h:
        p *= 2
    return width, min(p, width)


def want_next(width, height, allocated_fill):
    texels = width * height
    return (
        height > 0
        and height < width
        and texels <= MAX_PREWARM_TEXELS // 2
        and allocated_fill >= ATLAS_PREWARM_FILL
    )


def pool_bytes(width, height, allocated_fill, *, c3=True, world_gui=True):
    texels = width * height
    total = 0
    if world_gui and 0 < texels <= MAX_PREWARM_TEXELS:
        total += mip_copy_key(width, height)
    nxt = want_next(width, height, allocated_fill) if c3 else (
        height > 0 and height < width and texels <= MAX_PREWARM_TEXELS // 2
    )
    if nxt:
        total += font_atlas_key(width, height * 2)
        if world_gui:
            total += mip_copy_key(width, height * 2)
    return total


checks = []


def check(name, ok, detail=""):
    checks.append((name, ok, detail))


for width in (8192, 16384):
    w, h = initial_atlas(width)
    check(
        f"{width}: adaptive startup uses 128 rows",
        (w, h) == (width, 128),
        f"{w}x{h} = {w*h/2**20:.1f}M texels, {font_atlas_key(w,h)/MB:.1f} MB per RGBA copy",
    )
    check(
        f"{width}: ScreenGUI-only startup holds no mip-copy speculation",
        pool_bytes(w, h, 0.05, world_gui=False) == 0,
    )
    hot = pool_bytes(w, h, 0.80, world_gui=False)
    check(
        f"{width}: a filling editor atlas still prewarms its next font texture",
        hot == font_atlas_key(w, h * 2),
        f"{hot/MB:.1f} MB",
    )
    world = pool_bytes(w, h, 0.05, world_gui=True)
    check(
        f"{width}: world GUI prepares only the current mip copy when cold",
        world == mip_copy_key(w, h),
        f"{world/MB:.1f} MB",
    )

# Original C3, evaluated at the old 8M-texel starting point so its historical
# 149.3 MB result stays regression-tested instead of being silently relabelled.
w, h = legacy_initial_atlas(8192)
old = pool_bytes(w, h, 0.05, c3=False)
c3 = pool_bytes(w, h, 0.05, c3=True)
saved = old - c3
check("legacy startup really was 8192x1024 (8M texels)", (w, h) == (8192, 1024))
check(
    "original C3 saves only the next doubling's textures",
    saved == font_atlas_key(w, h * 2) + mip_copy_key(w, h * 2)
    and 140 * MB <= saved <= 160 * MB,
    f"{saved/MB:.1f} MB GPU",
)
check("C3 alone still retained the unconditional current mip copy", c3 == mip_copy_key(w, h), f"{c3/MB:.1f} MB")

# New phone baseline, with CPU and device memory kept in their own ledgers.
nw, nh = initial_atlas(8192)
old_cpu = font_atlas_key(w, h)
old_gpu = old_cpu + c3
new_cpu = font_atlas_key(nw, nh)
new_gpu = new_cpu + pool_bytes(nw, nh, 0.05, world_gui=False)
check(
    "8192 phone, no world GUI: CPU atlas drops 32 -> 4 MB",
    (old_cpu, new_cpu) == (32 * MB, 4 * MB),
    f"-{(old_cpu-new_cpu)/MB:.1f} MB CPU",
)
check(
    "8192 phone, no world GUI: GPU atlas + cold pool drops 74.7 -> 4 MB",
    new_gpu == 4 * MB and old_gpu - new_gpu > 70 * MB,
    f"{old_gpu/MB:.1f} -> {new_gpu/MB:.1f} MB GPU (-{(old_gpu-new_gpu)/MB:.1f})",
)
world_gpu = new_cpu + pool_bytes(nw, nh, 0.05, world_gui=True)
check(
    "8192 phone with world GUI still stays far below the old cold baseline",
    world_gpu < 10 * MB,
    f"{world_gpu/MB:.1f} MB GPU including current mip chain",
)

# Growth lifecycle and ceiling.
w2, h2 = nw, nh * 2
check(
    "after a real doubling, world GUI prepares the new current mip copy",
    pool_bytes(w2, h2, 0.10, world_gui=True) == mip_copy_key(w2, h2),
    f"{mip_copy_key(w2,h2)/MB:.1f} MB",
)
check("small texture limits never start taller than wide", initial_atlas(64) == (64, 64) and initial_atlas(16) == (16, 32))
check(
    "past the texel cap nothing is prewarmed",
    pool_bytes(8192, 8192, 0.99, world_gui=True) == 0,
)
check("the fill gate opens well before overflow", ATLAS_PREWARM_FILL < 0.9)
used_rows = 72
check(
    "prewarm uses allocated-row fill, not maximum-capacity fill",
    want_next(8192, 128, used_rows / 128)
    and not want_next(8192, 128, used_rows / 8192)
    and all(
        not want_next(8192, h, (h - 1) / 8192) and want_next(8192, h, (h - 1) / h)
        for h in (128, 256, 512, 1024)  # next doubling still fits the 16M-texel cap
    ),
    "72/128 = 56.25% allocated; 72/8192 = 0.88% global",
)

bad = [c for c in checks if not c[1]]
for name, ok, detail in checks:
    print(("ok   " if ok else "FAIL ") + name + (f"   [{detail}]" if detail else ""))
print(f"\n{len(checks)-len(bad)}/{len(checks)}")
raise SystemExit(1 if bad else 0)
