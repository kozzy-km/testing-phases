<p align="center">
  <img src="assets/icons/rforge-banner.png" width="560" alt="RForge">
</p>

<h1 align="center">
  <img src="assets/icons/rforge-256.png" width="28" alt="RForge isotype">
  RForge
</h1>

<p align="center">
  <a href="https://github.com/kozzy-km/testing-phases/releases"><img src="https://img.shields.io/badge/download-APK-00A2FF" alt="Download the APK"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue" alt="License: GPL-3.0-or-later"></a>
  <a href="https://discord.gg/uvdFtBcQ2b"><img src="https://img.shields.io/badge/Discord-community-5865F2?logo=discord&logoColor=white" alt="Join the Discord"></a>
</p>

RForge is Roblox Studio for Android, written in Rust. You open a place, edit it,
script it in real Luau and hit Play, all on the phone or tablet in your hand. No
streaming, no remote desktop, no PC sitting in the middle.

It started as a fork of
**Rustudio-Android**, the port that
got Studio running on Android in the first place. That work is the reason this
exists, and it deserves the credit. RForge takes it and reshapes it into something
nicer to live in on a small screen: a cleaner look, your language, and files you
can actually get in and out of the device.

It is still beta. It is not a desktop Studio replacement and it will not pretend
to be one. It just keeps getting better release by release.

---

## Why RForge

Upstream already did the hard part. RForge is about the everyday stuff.

- **It speaks your language.** There is a language picker on first launch and the
  whole app is translated into **10 languages**: English, Español, Português,
  Français, Deutsch, Italiano, Русский, 日本語, 한국어 and 简体中文. That covers the
  Start Page, ribbon, menus, panels, Settings and the boot screen. Change it any
  time in **Settings → Interface → Language**. More in
  [docs/LOCALIZATION.md](docs/LOCALIZATION.md).
- **A look you can stand looking at.** The default theme is **Creator**: near black
  background, white primary buttons, grey secondary ones, and a single blue button
  for the action that matters most on that screen. Same idea as Creator Hub looks
  right now. If you want light instead, **Studio** is one tap away, and there is
  also Dark, Light, a seasonal Christmas theme, and your own imported XML themes.
  All of it in **Settings → Themes**.
- **It sets itself up with you.** The first time you open it, after the assets
  finish downloading, a welcome window walks you through three things: the theme,
  the interface size for your screen, and the on-screen mouse and touchpad. Each
  step has a live animated preview, and you can skip the whole thing if you would
  rather just get in. Run it again any time from **Settings → Interface → Setup
  wizard**.
- **It moves like a real app.** Hover, press, cards, tabs and windows are animated
  across the whole UI, Studio included. The animations only redraw while something
  is actually moving, so a screen sitting still costs no extra frames and no extra
  battery. If you would rather have everything instant, turn it off in
  **Settings → Interface → Interface animations**.
- **Your files are not trapped on the phone.** Share the current `.rbxl` or `.rbxm`
  straight to another app, or send it to a computer on the same Wi-Fi by scanning a
  QR code. Both are in the ribbon next to Share, and in the Start Page card menu.
  No cloud account needed for that part.
- **It installs beside the original.** RForge has its own package identity, so it
  can live next to upstream rustudio on the same device. The in-app updater reads
  RForge's own releases, so an update replaces RForge in place and never installs
  the original next to it.

## What you can do

- **Edit** with Explorer, Properties, Output and script tabs. Move, scale and
  rotate tools with drag to duplicate, terrain brushes, pop-out panels, undo and
  redo.
- **Play and Run** places with separate server and client, remotes, a physics
  solver, R15 and R6 characters, sounds, tweens, and 2D and 3D GUIs.
- **Script** in real Luau with broad engine API coverage. See
  [docs/ENGINE-GAPS.md](docs/ENGINE-GAPS.md) for what is still missing.
- **Build and debug with Ruppy.** Ask Ruppy to inspect your place, patch scripts,
  build checked scene hierarchies, run isolated Luau and verify changes in Play.
  Edits are transactional and undoable, destructive changes require your
  approval by default, and Live Team Create broadcasts stay off unless you
  explicitly enable them. Permissions, sandbox limits and privacy details are in
  [docs/RUPPY.md](docs/RUPPY.md).
- **Touch controls that stay out of the way.** An edit-mode joystick, touch look
  camera and pinch to zoom, with multi-touch isolation so dragging a panel never
  leaks into 3D navigation.
- **Files**: `.rbxl` and `.rbxlx` places, `.rbxm` and `.rbxmx` models, and project
  folders (`*.project.json` with Rojo and Argon sync rules).
- **Roblox cloud**: open your places, save and publish to your experiences, browse
  the Creator Store and your inventory, load assets and avatars, use DataStores and
  join Team Create.
- **Graphics you control**: native Vulkan 1.1+ or OpenGL ES 3.0+, tile-memory
  optimized passes, SSAO, shadows and a live performance overlay. Details in
  [docs/ANDROID.md](docs/ANDROID.md).

## Get RForge

Every push builds one signed APK for **arm64-v8a** — the ABI every 64-bit Android
phone and tablet uses — in [CI](.github/workflows/android-apk.yml). Tagged `v*`
builds publish it to the [Releases page](https://github.com/kozzy-km/testing-phases/releases),
which is also what the in-app updater reads.

1. Download `rforge-v<version>-arm64-release.apk` from Releases.
2. Open it on your device to install, or run `adb install <apk>`.

The file name says which ABI it carries. It used to be called "universal" while
holding arm64-v8a + x86_64 and no 32-bit ARM, which promised more than it delivered;
the x86_64 half only served emulators and Intel Chromebooks and roughly doubled the
download. CI still builds an x86_64 APK as a separate short-lived `raw-apk-x64`
artifact for emulator testing — it is not part of the release.

32-bit Android (`armeabi-v7a`) is not supported yet:
[docs/ANDROID-32BIT.md](docs/ANDROID-32BIT.md) has the feasibility study and which
devices that leaves out.

### Build from source

You need a stable Rust toolchain (1.95+) and the Android NDK and SDK:

```bash
rustup target add aarch64-linux-android
cargo install xbuild
CARGO_PROFILE_RELEASE_LTO=thin x build -p rustudio-android \
  --platform android --arch arm64 --format apk --release
```

The full NDK and SDK setup, the touch architecture and device debugging notes are
in [docs/ANDROID.md](docs/ANDROID.md).

## Signing in

Everything works signed out. If you want to open cloud places or load private
assets, tap the account button in the top right and pick **Sign in with your
browser**. RForge shows you a code to confirm on roblox.com. You can also paste a
`.ROBLOSECURITY` cookie instead. Details in [docs/AUTH.md](docs/AUTH.md).

## What is next

The goal stays the same: a Studio that respects the fact that you are holding the
device you are building for. Smaller screens, touch, and a battery that has to last.
Ideas and bug reports are welcome on the
[Discord](https://discord.gg/8EX6cpgsRx) or in issues.

## Credits

RForge stands on other people's work:

- **Rustudio-Android** by GoyDevv.
  The Android port this project forks and builds on. Thank you.
- [**rustudio**](https://github.com/rustudio-org/rustudio/) by
  [rippelz](https://github.com/rippelz/). The desktop original, now heading to iOS
  too. Go check it out and support that work.

Full asset, license and vendored crate attributions are in
[CREDITS.md](CREDITS.md) and [NOTICE.md](NOTICE.md).

## Roblox Terms of Use and compliance

RForge respects Roblox's Terms of Use. It is for legitimate local editing, local
Play testing, and authorized Roblox Cloud and Team Create workflows. Nothing else.
We do not tolerate unauthorized live-server clients, game ripping (`saveinstance`),
or anti-cheat and DRM circumvention, and we do not associate with forks or
contributors that break those rules.

## Not affiliated with Roblox

RForge is an independent project. It is not made, endorsed or supported by Roblox
Corporation. "Roblox" and "Roblox Studio" are trademarks of Roblox Corporation.
This repository does not redistribute Roblox Studio or its content. Studio's
built-in content (fonts, textures, avatar parts, `ReflectionMetadata.xml`) is
downloaded from Roblox's CDN on first launch and is never redistributed here.

## License

[**GPL-3.0-or-later**](LICENSE). Like upstream Rustudio-Android, RForge is **not**
dual-licensed under MIT. All RForge modifications, the Android port code and the
distributed builds are governed by `GPL-3.0-or-later`. [LICENSE-MIT](LICENSE-MIT)
is kept only to satisfy the original upstream MIT notice for the pre-fork baseline.
Vendored crates in `vendor/` keep their own licenses. See [NOTICE.md](NOTICE.md).
