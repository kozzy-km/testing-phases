# RForge brand assets

Three marks, one source of truth.

| Mark | Source | Used for |
| --- | --- | --- |
| Isotype (crab) | `assets/brand/rforge-isotype.png` | App icon, boot screen, About dialog |
| Monogram (RF) | `assets/brand/rforge-monogram.jpg` | Start Page header, Studio menu bar |
| Wordmark (RForge) | `assets/brand/rforge-wordmark.jpg` | Boot screen, README banner |

## Regenerating

```sh
python3 -m pip install Pillow
python3 tools/brand/build_assets.py     # from the repository root
python3 tools/brand/check_assets.py     # verify every reference still resolves
```

`build_assets.py` reads the three brand sources (isotype PNG, monogram and wordmark JPEGs) and writes everything in `assets/icons`:

- `rforge-crab.png`, `rforge-monogram.png`, `rforge-wordmark.png`: the marks as
  **white with alpha**, so `src/icons.rs` can tint them to the active theme's
  text colour. One asset therefore works on both the dark and light themes.
- `rforge-<size>.png` for 16 through 1024: the **opaque** app icon on the Creator
  canvas plate (`#111217`). The OS wants a real square icon, so these are not
  tinted. RForge ships Android only, so no Windows `.ico` is generated.
- `rforge.svg`: a real vector trace of the crab (marching squares plus
  Douglas-Peucker), gated on an IoU of at least 0.97 against the raster source so
  a bad trace fails the build instead of shipping.
- `rforge-banner.png`: the wordmark on an opaque plate, for the README. The
  transparent marks are white and would be invisible on GitHub's light theme.

The extraction is luminance based: pixels brighter than the threshold become the
mark, everything else becomes transparent. Adjust `LO` / `HI` at the top of the
script if new source art has a different background.

## Placement rules

- In app, always go through `src/icons.rs` (`logo`, `monogram`, `wordmark`,
  `paint_logo`, `paint_wordmark`). Never `include_bytes!` the art elsewhere, and
  never paint a mark without a tint, or it will disappear on the light theme.
- Below about 24 px use the **monogram**. The crab has too much detail to read.
- The **installed** Linux icon is still named `rustudio.png` / `rustudio.svg`,
  because `assets/linux/rustudio.desktop` declares `Icon=rustudio` and
  `tools/linux/test-package.py` asserts those paths. Only the source filenames
  changed. Same for the macOS `rustudio.icns`.

`check_assets.py` runs in CI and checks the Rust embeds, `build.rs`, the Android
manifest, `install.sh`, `bundle.sh` and the README against the files on disk, so
a rename cannot silently break a build that no unit test covers.
