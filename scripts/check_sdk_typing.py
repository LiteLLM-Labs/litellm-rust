#!/usr/bin/env python3
"""Enforce 100% static typing inside the SDK / translation layer.

The translation layer under ``src/sdk/`` is the core of the gateway: it
decides which upstream model a request maps to and shapes the bytes sent to
providers. Untyped JSON escape hatches there are silent LLM-translation
bugs waiting to happen, so this script bans them in CI.

Rules enforced (see ``CODING_STANDARDS.md`` → "Core SDK typing"):

* No ``serde_json::Value`` / ``serde_json::Map`` / bare ``::Value`` imports
  or paths inside ``src/sdk/``.
* No ``Box<dyn Any>`` / ``dyn Any`` / ``Box<dyn std::any::Any>``.
* No ``serde_json::from_slice::<Value>`` style untyped deserialization.
* No ``HashMap<String, Value>`` / ``HashMap<String, serde_json::Value>``
  untyped maps.

Allow-list:

* ``src/sdk/types.rs`` — the single module that may declare typed
  passthrough containers built on ``serde_json::Map<String, Value>``.

Run locally with ``python3 scripts/check_sdk_typing.py``.
"""

from __future__ import annotations

import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


SDK_ROOT = Path("src/sdk")
ALLOWLIST: frozenset[Path] = frozenset({Path("src/sdk/types.rs")})

# Each pattern is a (regex, human-friendly description) pair. Patterns use
# word boundaries / anchors so they catch the real escape hatch without
# tripping on identifiers that merely contain "value".
FORBIDDEN_PATTERNS: list[tuple[re.Pattern[str], str]] = [
    (
        re.compile(r"\bserde_json::Value\b"),
        "serde_json::Value (use a typed struct in src/sdk/types.rs)",
    ),
    (
        re.compile(r"\bserde_json::Map\b"),
        "serde_json::Map (use a typed struct in src/sdk/types.rs)",
    ),
    (
        re.compile(r"\bserde_json::value::RawValue\b"),
        "serde_json::value::RawValue (use a typed struct in src/sdk/types.rs)",
    ),
    (
        re.compile(r"\buse\s+serde_json::\{?[^;]*\bValue\b"),
        "untyped serde_json::Value import",
    ),
    (
        re.compile(r"\bdyn\s+Any\b"),
        "dyn Any (use a typed enum or trait)",
    ),
    (
        re.compile(r"\bBox<\s*dyn\s+std::any::Any"),
        "Box<dyn std::any::Any> (use a typed enum or trait)",
    ),
    (
        re.compile(r"::from_slice::<\s*serde_json::Value\s*>"),
        "from_slice::<Value> (deserialize into a typed struct)",
    ),
    (
        re.compile(r"::from_str::<\s*serde_json::Value\s*>"),
        "from_str::<Value> (deserialize into a typed struct)",
    ),
]


@dataclass(frozen=True)
class Violation:
    path: Path
    line_no: int
    line: str
    reason: str


def tracked_sdk_files() -> list[Path]:
    output = subprocess.check_output(
        ["git", "ls-files", "--", f"{SDK_ROOT}/*.rs"],
        text=True,
    )
    return [Path(line) for line in output.splitlines() if line]


def strip_line_comment(line: str) -> str:
    # Block comments inside translation code are vanishingly rare; line
    # comments are not. Strip ``//`` content so a documentation comment that
    # *mentions* ``serde_json::Value`` does not trip the check.
    in_string = False
    escape = False
    for i, ch in enumerate(line):
        if escape:
            escape = False
            continue
        if ch == "\\" and in_string:
            escape = True
            continue
        if ch == '"':
            in_string = not in_string
            continue
        if not in_string and ch == "/" and i + 1 < len(line) and line[i + 1] == "/":
            return line[:i]
    return line


def scan_file(path: Path) -> list[Violation]:
    violations: list[Violation] = []
    text = path.read_text(encoding="utf-8")
    for line_no, raw in enumerate(text.splitlines(), start=1):
        code = strip_line_comment(raw)
        if not code.strip():
            continue
        for pattern, reason in FORBIDDEN_PATTERNS:
            if pattern.search(code):
                violations.append(
                    Violation(path=path, line_no=line_no, line=raw.rstrip(), reason=reason)
                )
                break
    return violations


def main() -> int:
    files = tracked_sdk_files()
    if not files:
        print(f"warning: no rust files found under {SDK_ROOT}", file=sys.stderr)
        return 0

    violations: list[Violation] = []
    for path in files:
        if path in ALLOWLIST:
            continue
        violations.extend(scan_file(path))

    if not violations:
        print(f"OK: {len(files)} file(s) under {SDK_ROOT} are fully typed.")
        return 0

    print(
        "Core SDK typing check failed — `src/sdk/` must be 100% statically\n"
        "typed (see CODING_STANDARDS.md → 'Core SDK typing').\n",
        file=sys.stderr,
    )
    for v in violations:
        print(
            f"  {v.path}:{v.line_no}: {v.reason}\n    {v.line.strip()}",
            file=sys.stderr,
        )
    print(
        f"\nMove typed wrappers into {ALLOWLIST_DESC} or deserialize into a\n"
        "concrete struct from `src/sdk/types.rs` instead of touching\n"
        "`serde_json::Value` directly.",
        file=sys.stderr,
    )
    return 1


ALLOWLIST_DESC = ", ".join(sorted(str(p) for p in ALLOWLIST))


if __name__ == "__main__":
    sys.exit(main())
