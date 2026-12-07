# 32-bit Android support: feasibility study

Status: **research only, nothing implemented.** This document records what was
checked in the tree and in the pinned toolchain, what blocks a 32-bit build today,
and what a real attempt would involve.

Question: can RForge ship an APK for 32-bit Android devices (`armeabi-v7a`, and
optionally 32-bit `x86`) instead of only `arm64-v8a` + `x86_64`?

Short answer: **yes in principle, but it is not a build flag.** The Rust code is
mostly portable, the packaging pipeline already knows how to merge extra ABIs, and
the two hard blockers are outside our source: the pinned `xbuild` has 32-bit ARM
disabled, and every prebuilt native blob we ship is arm64-only. The biggest
long-term risk is address space, not compilation.

---

## 0. Which devices this actually leaves out (asked before deciding)

The question was whether 32-bit support is worth doing at all. What the ecosystem
looks like now:

- **Modern hardware cannot run 32-bit code at all.** ARMv9 cores dropped AArch32
  at EL0, so from Android 14 onwards many current devices have no 32-bit path —
  an app without a 64-bit build simply fails to install there. 64-bit is not
  optional, and we already have it.
  ([Uptodown, Apr 2026](https://support.uptodown.com/hc/en-us/articles/45222668378125-How-to-run-legacy-32-bit-Android-apps-and-games-on-modern-devices))
- **Google Play stopped serving 32-bit-only apps to 64-bit devices in August 2021**,
  after requiring a 64-bit build alongside 32-bit from August 2019. That does not
  bind us — we sideload from GitHub Releases — but it is why the remaining
  32-bit population is small and shrinking.
  ([background](https://medium.com/@iam_azhar/the-android-32-bit-to-64-bit-transition-of-2019-the-migration-that-broke-half-the-play-store-f94e82fc1014))
- **Who is left:** truly 32-bit-only phones (roughly pre-2016), and — the larger
  group — **64-bit phones running a 32-bit userspace, typically entry-level
  Android Go devices on Android 8 to 12**. That is exactly our `min_sdk_version: 26`
  window, so they are in range on paper.
  ([a real-world instance of this exact decision](https://github.com/IITA-AKILIMO/akilimo-mobile/issues/598))

So the honest answer: **the devices left out are low-end Android Go phones and
pre-2016 hardware** — the same devices that would hit the address-space ceiling in
section 4 and run the GLES path in section 3. Adding the ABI would let them
*install*; whether they can *run* a medium place is the open question, and it is a
memory-budget project rather than a build flag.

Two things follow for the plan:

1. Optimisation comes first, exactly as asked. The per-pixel work (G) and the
   per-frame work (A–D) lower the floor for every device including these, and a
   reduced budget is a prerequisite for a 32-bit build being useful at all.
2. When we do it, **option B** below (a separate, clearly-labelled
   `armeabi-v7a` APK) is still the recommendation — now for a second reason: the
   release APK is single-ABI arm64 and honestly named, and folding a 32-bit
   library into it would recreate the "universal" file whose name promised more
   than it delivered.

## 1. Which targets we would actually use

| ABI | Rust target | Notes |
|---|---|---|
| `armeabi-v7a` | `armv7-linux-androideabi` | The one that matters. ARMv7-A + NEON/VFPv3. |
| `x86` | `i686-linux-android` | Optional. Old emulators and a few Intel tablets. |

Both are tier-2 targets with prebuilt `std`, so no `build-std` / nightly is needed.

### The trap: `arm-linux-androideabi` is the wrong target

Verified against `rustc_target`'s target specs:

| Target | `max_atomic_width` |
|---|---|
| `armv7-linux-androideabi` | **64** |
| `arm-linux-androideabi` | **32** |
| `i686-linux-android` | 64 |

This matters a lot here. The tree uses `AtomicU64` / `AtomicI64` in **155 places**
(audio loop counters, autosave sequence numbers, content generation counters,
theme generation, and more). On `arm-linux-androideabi` (ARMv5te) 64-bit atomics do
not exist, so all of those would fail to compile. On `armv7-linux-androideabi` they
are fine, because ARMv7 has `LDREXD`/`STREXD`.

So any attempt must use `armv7-linux-androideabi`, **not** the legacy
`arm-linux-androideabi` name. This is not a theoretical concern, see blocker 2.

## 2. Blocker: the pinned `xbuild` has 32-bit ARM commented out

CI installs `xbuild` from a pinned revision
(`e67b501cbe0e9ca5436c223aa7ec0fe5e27544d1`). In that revision,
`xbuild/src/lib.rs`:

```rust
pub enum Arch {
    //Arm,
    Arm64,
    X64,
    //X86,
}
```

and the triple mapping is disabled too:

```rust
//Arch::Arm => "arm-linux-androideabi",
```

plus `xbuild/src/devices/adb.rs`:

```rust
//"armeabi-v7a" => Arch::Arm,
```

Two consequences:

1. `x build --arch arm` is not accepted at all today.
2. Even if we just uncommented it, the triple it maps to is the **legacy**
   `arm-linux-androideabi`, i.e. exactly the 32-bit-atomics target that would break
   the 155 `AtomicU64` sites. A fork would have to fix the triple to
   `armv7-linux-androideabi` as well.

Ways around it, cheapest first:

- **Bypass `xbuild` for this ABI.** Build the `.so` directly with
  `cargo build --target armv7-linux-androideabi` plus the NDK linker env vars, then
  inject it into the APK. CI already does per-ABI zip injection (see section 5), so
  this needs no `xbuild` change at all. This is the option I would try first.
- **Fork `xbuild`**, re-enable `Arch::Arm` with the correct triple, and point
  `XBUILD_REV` at the fork. More maintainable long term, but we would own a fork of
  the build tool.
- Upstream a PR to `xbuild`. Slowest, and not something to depend on.

## 3. Blocker: every prebuilt native blob is arm64-only

These are downloaded or fetched at build time, not compiled from our source, so a
32-bit build cannot produce them:

| Blob | Where | ABIs available today | In the shipped APK? |
|---|---|---|---|
| Turnip (custom Adreno Vulkan driver) | `tools/android/fetch-turnip.sh` | `arm64-v8a` only (`dest=.../libs/arm64-v8a`) | No |
| libadrenotools | same script | `libadrenotools-arm64-v8a.zip` | No |
| panvk / Mali shim | same script | arm64 | No |

`crates/rustudio-android/libs/` on disk contains exactly `arm64-v8a/` and
`x86_64/`, and `manifest.yaml` pulls them in with `runtime_libs: [libs]`.

What this means for a 32-bit build, in order of how much it actually matters:

- **Turnip / adrenotools / panvk are not a release blocker.** Worth being precise
  here: `fetch-turnip.sh` is a local developer tool, CI never runs it, and the
  universal-APK verifier actively *rejects* any `turnip` / `freedreno` / `panvk` /
  `adrenotools` `.so`. Released builds already use the device's own driver. So a
  32-bit build loses nothing here that a 64-bit release build has. It only means a
  local 32-bit dev build could not use the custom-driver path.
- Either way the graphics floor is the device's own Vulkan or GLES driver. The
  fallback already exists (native OpenGL ES 3 when Vulkan is unusable), so this is
  a capability question, not a crash. Old 32-bit devices are exactly the ones with
  weak drivers, so expect the GLES path to be the common one there.

## 4. Risk: address space, not compilation

This is the part I would worry about most.

A 32-bit Android process gets roughly 3 GB of virtual address space, and in
practice noticeably less usable contiguous space. RForge simultaneously holds:

- the Roblox reflection database,
- the place DOM (`rbx_dom_weak`) plus undo history,
- decoded textures, avatar parts and audio,
- GPU staging buffers and the light grid,
- a Luau VM per running context,
- Team Create / cloud buffers.

`docs/ANDROID.md` already documents `reason=3 (LOW_MEMORY)` kills with a big place
open **on 64-bit**. On 32-bit the ceiling arrives much earlier, and fragmentation
can fail a single large allocation (a big texture, a big `Vec` growth) even when
total free memory looks adequate.

Realistically a 32-bit build would need its own budget: lower texture caps, a
smaller light grid, tighter cache limits, and probably a reduced default quality
preset. That is a product decision, not just a port.

## 5. What is already in our favour

- **Packaging is ABI-generic.** The universal-APK step in
  `.github/workflows/android-apk.yml` merges native libs by walking
  `lib/<abi>/` entries in each per-arch APK and writing them into the output zip.
  Adding a third ABI is a loop change, not a redesign.
- **`min_sdk_version: 26`** already covers the 32-bit devices we would target.
- **The Java/DEX layer is ABI-independent.** One `classes.dex` serves all ABIs.
- **The code is already portable across pointer widths** in the sense that it
  builds for `x86_64` and `aarch64` and uses no `target_pointer_width` gates that
  assume 64 bits. The `AtomicU64` question is answered above (fine on armv7).
- Google Play's 64-bit requirement does not apply to us: we distribute sideloaded
  APKs from GitHub Releases.
- **The release APK is now single-ABI arm64** (`rforge-v<version>-arm64-release.apk`).
  The repack walks one input APK, and the verifier asserts `lib/arm64-v8a/` is the
  only ABI folder — so option C would have to relax that assertion deliberately,
  which is the point of having it.

Things that would still need touching:

- The APK verifier step asserts `arm64-v8a` is the *only* ABI present; it would
  need to accept/require the new ABI.
- Page alignment: the 16 KB alignment requirement is a 64-bit concern; 32-bit libs
  stay at 4 KB. The zipalign/apksigner step would need per-ABI handling.
- APK size grows by roughly one more copy of `librustudio_android.so`.

## 6. Unknowns that only a real compile can settle

I could not compile in this environment (no cargo/rustc/NDK), so these are open:

1. Does the full dependency graph build for `armv7-linux-androideabi`? The ones to
   watch are `wgpu` / `naga` / `ash`, `mlua` + the vendored `luau0-src` (C++ through
   the NDK), `zstd`, `blake3` (NEON paths), and `rustls`'s crypto backend.
2. Does Luau behave correctly on a 32-bit `lua_Number` / pointer configuration in
   the way we configure it? Luau supports 32-bit platforms, but our vendored patches
   would need a check.
3. Does the app actually survive a medium place on a real 32-bit device without
   `LOW_MEMORY`?

The cheap first experiment, before committing to anything:

```bash
rustup target add armv7-linux-androideabi
# with the NDK toolchain on PATH and the usual CC_/AR_/LINKER_ env vars
cargo build --release --target armv7-linux-androideabi -p rustudio-android
```

If that links, the port is mostly a packaging and memory-budget job. If it does
not, the errors will tell us whether the problem is a dependency we can patch or a
fundamental one.

## 7. Options, and what I would recommend

| Option | What it costs | What you get |
|---|---|---|
| **A. Do nothing** | 0 | Keeps the single arm64 APK. 32-bit devices stay unsupported. |
| **B. Separate 32-bit APK** | Medium. One extra CI job, direct cargo build, own memory budget. | 64-bit APK unchanged and lean; older devices get a clearly-labelled build. |
| **C. Add the ABI to the release APK** | Medium-high. Same work as B, plus a bigger download for every phone, more per-ABI packaging care, and relaxing the single-ABI assertion. | One file that installs anywhere — and a name that has to be honest about it this time. |

My recommendation, if we decide to do this: **option B**, a separate
`rforge-v<version>-armeabi-v7a-release.apk`, built by bypassing `xbuild` for that
ABI, with a reduced graphics/memory preset. It
keeps the main APK untouched and makes the tradeoffs explicit instead of silently
degrading the 64-bit experience.

Before any of that, run the compile spike in section 6. It is cheap and it decides
whether the rest is worth planning.
