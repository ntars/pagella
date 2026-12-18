# Corpus

The corpus is the project's **asset #0**: every parser, renderer, and
benchmark is measured against registered documents with known provenance,
licenses, and hashes.

## Layout

```
corpus/
  manifest.json          # committed: one entry per document
  manifest.schema.json   # JSON Schema for manifest.json
  registry.json          # committed: source registry and license notes
  files/                 # gitignored: downloaded document bytes
```

Document bytes are **not** committed. `manifest.json` records the SHA-256 and
size of every file so that `pagella-corpus verify` can prove a local cache is
exactly the registered corpus.

## Manifest entry

| Field | Meaning |
|---|---|
| `id` | Stable unique identifier (`<source-id>-NNNN`) |
| `path` | Path relative to the corpus root (`corpus/`) |
| `sha256` | Lowercase hex SHA-256 of the file bytes |
| `bytes` | File size in bytes |
| `format` | `pdf` / `docx` / `epub` / `ofd` |
| `category` | `pdf-regression`, `docx`, `epub`, `ofd`, ... |
| `lang` | Primary language tag (`zh`, `en`, `und`) |
| `source_id` | Source registry id |
| `source_url` | Canonical upstream URL of the file |
| `license` | License identifier; see `registry.json` for caveats |
| `redistributable` | Whether the file may be redistributed in the repo |
| `purpose` | What the file is used for |
| `notes` | Provenance / caveats |

## License policy

- A file is only marked `redistributable: true` when its own license is
  verified, not merely the repository's license.
- Test fixtures from mixed-provenance suites (pdf.js, POI, OFDRW) are
  registered as local-only (`redistributable: false`) until per-file
  provenance is cleared.
- AGPL/GPL-only corpora are never linked or bundled; they may only be used as
  external test references.

## Tooling

```sh
# register every file under a directory (hashes + sizes computed locally)
cargo run -p pagella-bench --bin pagella-corpus -- scan \
  --manifest corpus/manifest.json --root corpus --dir corpus/files/pdfjs \
  --source-id pdfjs-test-pdfs --source-url-base https://github.com/mozilla/pdf.js/blob/master/test/pdfs \
  --license Apache-2.0 --redistributable false --purpose "PDF parser/renderer regression" \
  --category pdf-regression --lang und

# register files from a TSV list (path, url, optional category, optional lang)
cargo run -p pagella-bench --bin pagella-corpus -- import \
  --manifest corpus/manifest.json --root corpus --list corpus/files/pdfjs/SOURCES.tsv \
  --source-id pdfjs-test-pdfs --license Apache-2.0 --redistributable false \
  --purpose "PDF parser/renderer regression"

# verify hashes and sizes of the local cache
cargo run -p pagella-bench --bin pagella-corpus -- verify

# print counts by format / category / license
cargo run -p pagella-bench --bin pagella-corpus -- stats
```

## Reproducible fetch

```sh
bash scripts/fetch-corpus.sh            # all sources
bash scripts/fetch-corpus.sh pdfjs poi  # selected sources
```

The script sparse-clones the upstream repositories into `corpus/cache/`,
copies the document files into `corpus/files/<source>/`, writes a
`SOURCES.tsv`, and imports entries into `corpus/manifest.json`. Re-running it
is idempotent (existing paths are skipped).

## De-identification

`scripts/corpus-pii-scan.sh` scans filenames and extracted text strings for
common personal-data patterns (email addresses, Chinese resident ID numbers,
phone numbers) and prints hits. Files with hits are reviewed before being
marked redistributable; full content redaction is a writer-layer capability
(M2) and is tracked in the checklist.
