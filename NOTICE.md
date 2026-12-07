# NOTICE — RForge

This repository (**RForge**, `kozzy-km/testing-phases`) is a fork of
**Rustudio-Android** by GoyDevv (`GoyDevv/Rustudio-Android`), which is itself the
Android port of the desktop **rustudio** project by rippelz
(`rustudio-org/rustudio`).

## License

RForge is free software: you can redistribute it and/or modify it
under the terms of the **GNU General Public License as published by the Free
Software Foundation, either version 3 of the License, or (at your option) any
later version** (`GPL-3.0-or-later`). See [LICENSE](LICENSE).

This program is distributed in the hope that it will be useful, but WITHOUT ANY
WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A
PARTICULAR PURPOSE. See the GNU General Public License for more details.

Because the upstream work is GPL-3.0-or-later, this fork and all of its
modifications (the RForge package identity, the first-launch language picker,
the localization system, and any other changes) are likewise governed by
`GPL-3.0-or-later`. The fork is **not** dual-licensed under MIT.

## Upstream attribution

- **rustudio (desktop)** — Copyright (c) 2026 rustudio contributors. The
  pre-fork baseline was MIT-licensed; [LICENSE-MIT](LICENSE-MIT) is retained
  solely to satisfy that original copyright and permission notice. It does not
  re-license the Android port or this fork.
- **Rustudio-Android (Android port)** — Copyright (c) 2026 GoyDevv. The Android
  port and its modifications are GPL-3.0-or-later.
- **RForge (this fork)** — Copyright (c) 2026 kozzy-km and RForge
  contributors. Modifications are GPL-3.0-or-later.

Vendored crates in `vendor/` retain their own licenses (see each crate and
[CREDITS.md](CREDITS.md)). The optional Discord Social SDK, when fetched at
build time, is under its own proprietary terms and is covered by the GPLv3
Section 7 linking exception noted in the upstream README.

## Vendored components

- **QR Code generator (Rust)** — `src/qrcodegen.rs`, vendored from
  [nayuki/QR-Code-generator](https://github.com/nayuki/QR-Code-generator) v1.8.0.
  Copyright (c) Project Nayuki, MIT License. The full MIT permission notice is
  retained in the file header. Used by the local-file handoff
  (`src/handoff.rs`) to render the "Send to PC" QR code. It is a single-file,
  dependency-free generator and is not a `vendor/` crate.

## Trademark disclaimer

RForge is an independent project and is not made, endorsed, or
supported by Roblox Corporation. "Roblox" and "Roblox Studio" are trademarks of
Roblox Corporation. This repository does not redistribute Roblox Studio or its
content; Studio's built-in content is downloaded from Roblox's CDN on first
launch and is never redistributed here.
