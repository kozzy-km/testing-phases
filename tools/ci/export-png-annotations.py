#!/usr/bin/env python3
"""Publish one harness PNG as API-readable GitHub Actions notice annotations.

Usage: export-png-annotations.py <shots-dir> <name>

Artifacts redirect to Azure storage, which API-only agent sandboxes cannot
reach. The opt-in `[export-shots]` matrix gives each picture its own check run
(and therefore its own annotation quota). Decode with
`decode-png-annotations.py`; no generated image is committed to Git.
"""

import base64
import hashlib
from pathlib import Path
import re
import struct
import sys

PREFIX = "RUPPY_PNG"
# Keep messages comfortably below the 64 KiB Checks API ceiling while allowing
# an ~864 KiB PNG within one check run's 50-annotation quota.
CHUNK_CHARS = 24_000
MAX_CHUNKS = 48


def chunks_for(data: bytes) -> tuple[str, list[str]]:
    encoded = base64.b64encode(data).decode("ascii")
    chunks = [encoded[i : i + CHUNK_CHARS] for i in range(0, len(encoded), CHUNK_CHARS)]
    if len(chunks) > MAX_CHUNKS:
        raise ValueError(
            f"PNG needs {len(chunks)} annotations (maximum {MAX_CHUNKS}); "
            "download the ruppy-desktop-harness artifact instead"
        )
    return hashlib.sha256(data).hexdigest(), chunks


def main() -> int:
    if len(sys.argv) != 3 or not re.fullmatch(r"[a-z0-9-]+", sys.argv[2]):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    name = sys.argv[2]
    path = Path(sys.argv[1]) / f"{name}.png"
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n" or len(data) < 24:
        raise ValueError(f"{path}: not a PNG")
    width, height = struct.unpack(">II", data[16:24])
    digest, chunks = chunks_for(data)
    total = len(chunks)
    for index, chunk in enumerate(chunks):
        # Base64 and the validated slug need no workflow-command escaping.
        message = f"{PREFIX}|{name}|{index}|{total}|{len(data)}|{width}x{height}|{digest}|{chunk}"
        print(f"::notice title={PREFIX} {name} {index + 1}/{total}::{message}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
