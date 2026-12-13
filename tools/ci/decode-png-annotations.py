#!/usr/bin/env python3
"""Rebuild and verify PNGs published by export-png-annotations.py.

Usage: decode-png-annotations.py <owner/repo> <check-run-id> <output-dir>
Requires an authenticated `gh`; reads only the check run's public API data.
"""

import base64
import hashlib
import json
from pathlib import Path
import re
import struct
import subprocess
import sys

PREFIX = "RUPPY_PNG"


def decode_annotations(annotations: list[dict], output_dir: Path) -> list[dict]:
    groups: dict[str, dict] = {}
    for annotation in annotations:
        message = annotation.get("message", "")
        if not message.startswith(PREFIX + "|"):
            continue
        fields = message.split("|", 7)
        if len(fields) != 8:
            raise ValueError("truncated/malformed RUPPY_PNG annotation header")
        _, name, index, total, byte_len, dimensions, digest, chunk = fields
        if not re.fullmatch(r"[a-z0-9-]+", name):
            raise ValueError(f"unsafe PNG name: {name!r}")
        meta = (int(total), int(byte_len), dimensions, digest)
        group = groups.setdefault(name, {"meta": meta, "chunks": {}})
        if group["meta"] != meta:
            raise ValueError(f"{name}: inconsistent chunk metadata")
        index = int(index)
        if not 0 <= index < meta[0] or index in group["chunks"]:
            raise ValueError(f"{name}: duplicate/out-of-range chunk {index}")
        group["chunks"][index] = chunk
    if not groups:
        raise ValueError("check run has no RUPPY_PNG annotations")

    output_dir.mkdir(parents=True, exist_ok=True)
    written = []
    for name, group in sorted(groups.items()):
        total, byte_len, dimensions, digest = group["meta"]
        chunks = group["chunks"]
        if set(chunks) != set(range(total)):
            missing = sorted(set(range(total)) - set(chunks))
            raise ValueError(f"{name}: missing/truncated chunks {missing}")
        try:
            data = base64.b64decode("".join(chunks[i] for i in range(total)), validate=True)
        except ValueError as error:
            raise ValueError(f"{name}: invalid/truncated base64 payload") from error
        if len(data) != byte_len or hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"{name}: byte length or SHA-256 mismatch")
        if data[:8] != b"\x89PNG\r\n\x1a\n" or len(data) < 24:
            raise ValueError(f"{name}: decoded payload is not a PNG")
        width, height = struct.unpack(">II", data[16:24])
        if dimensions != f"{width}x{height}":
            raise ValueError(f"{name}: PNG dimensions do not match metadata")
        path = output_dir / f"{name}.png"
        path.write_bytes(data)
        written.append({"path": str(path), "bytes": len(data), "window": [width, height], "sha256": digest})
    return written


def main() -> int:
    if len(sys.argv) != 4 or not re.fullmatch(r"[^/]+/[^/]+", sys.argv[1]):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    repo, check_run_id, output_dir = sys.argv[1], int(sys.argv[2]), Path(sys.argv[3])
    result = subprocess.run(
        ["gh", "api", f"repos/{repo}/check-runs/{check_run_id}/annotations?per_page=100"],
        check=True,
        capture_output=True,
        text=True,
    )
    written = decode_annotations(json.loads(result.stdout), output_dir)
    print(json.dumps(written, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
