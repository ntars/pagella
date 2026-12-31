#!/usr/bin/env python3
"""Generate docs/site/search-index.json from docs markdown (MB-05).

Each entry: {"title", "path", "summary"}. Path is relative to docs/.
"""
import glob
import json
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOCS = os.path.join(ROOT, "docs")

def summarize(path):
    text = open(path, encoding="utf-8").read()
    title = ""
    for line in text.splitlines():
        if line.startswith("# "):
            title = line[2:].strip()
            break
    summary = ""
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#") or line.startswith(">") or line.startswith("|") or line.startswith("```"):
            continue
        summary = line[:160]
        break
    return title or os.path.basename(path), summary

def main():
    entries = []
    patterns = [
        "*.md",
        "manual/*.md",
        "migration/*.md",
        "spec/*.md",
        "adr/*.md",
    ]
    seen = set()
    for pat in patterns:
        for path in sorted(glob.glob(os.path.join(DOCS, pat))):
            rel = os.path.relpath(path, DOCS)
            if rel in seen:
                continue
            seen.add(rel)
            title, summary = summarize(path)
            entries.append({"title": title, "path": rel, "summary": summary})
    out = os.path.join(DOCS, "site", "search-index.json")
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"schema": "pagella.docs-index/v1", "entries": entries}, f, ensure_ascii=False, indent=2)
        f.write("\n")
    print(f"wrote {out} ({len(entries)} entries)")

if __name__ == "__main__":
    main()
