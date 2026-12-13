#!/usr/bin/env python3
"""Publish one Ruppy or floating-panel harness PNG through the Checks API.

Usage: export-png-annotations.py <shots-dir> <name>

Requires GH_TOKEN with `checks: write`, plus GITHUB_REPOSITORY, GITHUB_SHA,
GITHUB_RUN_ID and EXPORT_CHECK_NAME. Artifacts redirect to Azure storage, which
API-only agent sandboxes cannot reach. The opt-in `[export-shots]` matrix gives
each picture its own check run. Decode with `decode-png-annotations.py`; no
generated image is committed to Git.

Workflow commands (`::notice`) are deliberately not used: the Actions runner
truncates their messages to 4,096 characters and retains only ten annotations
per step. The Checks API accepts 64 KiB messages and 50 annotations per update.
"""

import base64
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys

PREFIX = "RUPPY_PNG"
ANNOTATION_PATH = ".github/workflows/android-apk.yml"
# Keep messages comfortably below the 64 KiB Checks API ceiling while allowing
# an ~864 KiB PNG within one update's 50-annotation quota.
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


def annotations_for(data: bytes, name: str) -> tuple[str, list[dict]]:
    if data[:8] != b"\x89PNG\r\n\x1a\n" or len(data) < 24:
        raise ValueError("not a PNG")
    width, height = struct.unpack(">II", data[16:24])
    digest, chunks = chunks_for(data)
    total = len(chunks)
    annotations = []
    for index, chunk in enumerate(chunks):
        # Base64 and the validated slug need no workflow-command escaping.
        message = f"{PREFIX}|{name}|{index}|{total}|{len(data)}|{width}x{height}|{digest}|{chunk}"
        if len(message.encode("utf-8")) >= 65_535:
            raise ValueError("annotation exceeds the Checks API message limit")
        annotations.append({
            "path": ANNOTATION_PATH,
            "start_line": 1,
            "end_line": 1,
            "annotation_level": "notice",
            "title": f"{PREFIX} {name} {index + 1}/{total}",
            "message": message,
        })
    return digest, annotations


def gh_json(*args: str, input_json: dict | None = None) -> dict:
    command = ["gh", "api", *args]
    if input_json is not None:
        command += ["--input", "-"]
    result = subprocess.run(
        command,
        input=json.dumps(input_json) if input_json is not None else None,
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        raise RuntimeError(f"gh api exited {result.returncode}: {detail[-4000:]}")
    return json.loads(result.stdout)


def own_check_run() -> tuple[str, int]:
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    sha = os.environ.get("GITHUB_SHA", "")
    run_id = os.environ.get("GITHUB_RUN_ID", "")
    check_name = os.environ.get("EXPORT_CHECK_NAME", "")
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com").rstrip("/")
    if not re.fullmatch(r"[^/]+/[^/]+", repo) or not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError("invalid or missing GITHUB_REPOSITORY/GITHUB_SHA")
    if not run_id.isdigit() or not check_name or not os.environ.get("GH_TOKEN"):
        raise ValueError("GITHUB_RUN_ID, EXPORT_CHECK_NAME and GH_TOKEN are required")
    payload = gh_json(f"repos/{repo}/commits/{sha}/check-runs?filter=latest&per_page=100")
    run_url = f"{server}/{repo}/actions/runs/{run_id}"
    matches = []
    for run in payload.get("check_runs", []):
        details = (run.get("details_url") or "").rstrip("/")
        if (
            run.get("name") == check_name
            and (details == run_url or details.startswith(run_url + "/"))
            and run.get("status") == "in_progress"
        ):
            matches.append(run)
    if len(matches) != 1:
        raise ValueError(f"expected exactly one in-progress check run for {check_name!r}, found {len(matches)}")
    return repo, int(matches[0]["id"])


def publish(data: bytes, name: str) -> dict:
    digest, annotations = annotations_for(data, name)
    repo, check_run_id = own_check_run()
    endpoint = f"repos/{repo}/check-runs/{check_run_id}"
    existing = gh_json(f"{endpoint}/annotations?per_page=100")
    previous = {
        item.get("message") for item in existing
        if (item.get("message") or "").startswith(f"{PREFIX}|{name}|")
    }
    expected = {item["message"] for item in annotations}
    if previous:
        if previous != expected:
            raise ValueError(f"check run {check_run_id} already has different/incomplete {PREFIX} chunks")
        return {"check_run_id": check_run_id, "name": name, "chunks": len(annotations), "sha256": digest, "already_published": True}
    gh_json(
        endpoint,
        "--method", "PATCH",
        input_json={
            "output": {
                "title": f"{PREFIX} {name}",
                "summary": f"Original {name}.png: {len(data)} bytes, SHA-256 {digest}, {len(annotations)} verified chunks.",
                "annotations": annotations,
            }
        },
    )
    return {"check_run_id": check_run_id, "name": name, "chunks": len(annotations), "sha256": digest, "already_published": False}


def main() -> int:
    if len(sys.argv) != 3 or not re.fullmatch(r"[a-z0-9-]+", sys.argv[2]):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    name = sys.argv[2]
    path = Path(sys.argv[1]) / f"{name}.png"
    try:
        report = publish(path.read_bytes(), name)
    except Exception as error:
        text = str(error).replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
        print(f"::error::{text[:4000]}")
        return 1
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
