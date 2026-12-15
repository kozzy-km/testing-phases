#!/usr/bin/env python3
"""Turn a captured cargo log into GitHub Actions error annotations + a step
summary, so failures are readable via the check-runs API even when raw log
download is unavailable. Usage: annotate-errors.py <logfile> [tail_lines].
"""
import os
import re
import sys


def esc(s: str) -> str:
    return s.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def main() -> int:
    path = sys.argv[1]
    tail = int(sys.argv[2]) if len(sys.argv) > 2 else 160
    with open(path, "r", errors="replace") as f:
        raw = f.read().splitlines()
    # CARGO_TERM_COLOR=always: rustc colours "error" and the "[E0063]" bracket
    # separately, so the literal text is "error\x1b[0m\x1b[1m[E0063]" and a
    # regex for "error\[" never matches. Strip the escapes first, or the
    # annotator falls back to the tail and reports field names instead of the
    # error.
    ansi = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
    lines = [ansi.sub("", ln) for ln in raw]

    # Prefer explicit error / panic / assertion lines with a little context.
    idxs = [
        i
        for i, ln in enumerate(lines)
        if re.search(r"error\[|error:|panicked|assertion|FAILED|test result: FAILED|cannot find|mismatched types|expected .*found", ln)
    ]
    chosen: list[str] = []
    if idxs:
        keep: set[int] = set()
        for i in idxs:
            for j in range(max(0, i - 1), min(len(lines), i + 6)):
                keep.add(j)
        chosen = [lines[j] for j in sorted(keep)]
    if not chosen:
        chosen = lines[-tail:]

    # GitHub keeps only ten annotations per step. One multiline annotation
    # preserves rustc's `--> src/file.rs:line` locations and every related
    # diagnostic; splitting headers from context used to drop precisely those
    # locations when more than one error occurred. Bound the payload so a large
    # test suite still keeps both the first failure and the final summary.
    if len(chosen) > 140:
        chosen = chosen[:110] + ["… diagnostics elided; see the step summary …"] + chosen[-29:]
    payload = "\n".join(chosen)
    if len(payload) > 48_000:
        payload = payload[:36_000] + "\n… diagnostics elided; see the step summary …\n" + payload[-11_500:]
    print(f"::error::{esc(payload)}")

    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write("\n### Cargo failure detail\n\n```\n")
            f.write("\n".join(lines[-tail:]))
            f.write("\n```\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
