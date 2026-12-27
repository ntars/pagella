#!/usr/bin/env python3
"""Freezes a self-rendered PNG/SHA-256 baseline for 100 formula cases (W-08).

For each generated LaTeX case: `pagella math` -> PDF -> `pagella render`
-> PNG bytes SHA-256. The hashes are stored in
corpus/golden-render/formula/baseline.json and re-checked by
scripts/verify_formula_baseline.py.
"""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "debug" / "pagella"
OUT = ROOT / "corpus" / "golden-render" / "formula" / "baseline.json"


def cases() -> list[tuple[str, str]]:
    out = []
    for index in range(100):
        v = index % 25 + 1
        kind = index // 25
        if kind == 0:
            src = rf"\frac{{a_{{{v}}}}}{{b^{{{v}}}}}"
        elif kind == 1:
            src = rf"\sqrt[{v}]{{x_{v}}}"
        elif kind == 2:
            src = rf"\sum_{{i=1}}^{{{v}}} a_i"
        else:
            src = rf"\begin{{matrix}} {v} & {v+1} \\ {v+2} & {v+3} \end{{matrix}}"
        out.append((f"formula-{index:03d}", src))
    # Multi-line aligned/cases environments (W-08 multi-line capability).
    multiline = [
        r"\begin{aligned} a &= b + c \\ d &= e \end{aligned}",
        r"\begin{cases} x & x > 0 \\ -x & x \le 0 \end{cases}",
        r"\begin{align} a & = b \\ c & = d \end{align}",
        r"\begin{aligned} x &= 1 \\ y &= 2 \\ z &= 3 \end{aligned}",
    ]
    for index, src in enumerate(multiline):
        out.append((f"formula-multiline-{index:02d}", src))
    return out


def main() -> int:
    if not BIN.exists():
        print("pagella binary not found", file=sys.stderr)
        return 2
    OUT.parent.mkdir(parents=True, exist_ok=True)
    baseline = {}
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        for name, src in cases():
            pdf = tmp / f"{name}.pdf"
            r = subprocess.run([str(BIN), "math", src, "-o", str(pdf)], capture_output=True, text=True)
            if r.returncode != 0:
                print(f"FAIL {name}: math: {r.stderr.strip()}", file=sys.stderr)
                return 1
            pages = tmp / f"pages-{name}"
            pages.mkdir()
            r = subprocess.run([str(BIN), "render", str(pdf), "-o", str(pages), "--dpi", "72"], capture_output=True, text=True)
            if r.returncode != 0:
                print(f"FAIL {name}: render: {r.stderr.strip()}", file=sys.stderr)
                return 1
            png = pages / "page-0001.png"
            if not png.exists():
                print(f"FAIL {name}: no png", file=sys.stderr)
                return 1
            baseline[name] = hashlib.sha256(png.read_bytes()).hexdigest()
    OUT.write_text(json.dumps(baseline, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {len(baseline)} formula baseline hashes to {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
