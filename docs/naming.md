# Pagella Naming Specification

> What this file solves: Records the project name, its rationale, the uniqueness checks performed before adoption, and the naming and metadata conventions applied across the repository.

## 1. Project Name

| Field | Value |
| --- | --- |
| Name | `pagella` |
| Repository | `https://github.com/ntars/pagella` |
| Type | Latin noun (Italian *pagella*: a page, also a report card) |
| Characters | Lowercase ASCII letters only, 7 characters |
| Rationale | A page is the unit the engine produces and measures; "report card" also fits the benchmark-first evidence model |
| Display name | No Chinese display name is used in the repository name or package metadata |

The name was adopted on 2026-12-18 after collision checks. Alternatives retained if `pagella` ever has to be renamed: `paginula`, `pagellina`.

## 2. Uniqueness Checks (2026-12-18)

| Namespace | Result |
| --- | --- |
| GitHub org/user `pagella` | Free (no profile) |
| crates.io `pagella` | Free |
| npm `pagella` | Free |
| PyPI `pagella` | Free |
| `.com` domain | Registered by an unrelated party |
| GitHub repository `ntars/pagella` | Created 2026-12-18 as the canonical home |

## 3. Repository Metadata Rules

- **Description (bilingual merged format)**: English first (primary audience), then Simplified Chinese, separated by ` | `.
  `A CJK-first document engine in one binary: PDF/OFD/DOCX/EPUB read, typeset, write, rasterize | 单二进制中文优先文档引擎：PDF/OFD/DOCX/EPUB 读取、排版、写入与栅格化`
- **Topics** (lowercase English, hyphenated, maximum 20): `cjk`, `cli`, `document-engine`, `docx`, `epub`, `mit-license`, `ocr`, `ofd`, `pdf`, `rust`, `typesetting`.
- The README header block, the GitHub About description, and this file must state the same description and topics.

## 4. File and Document Conventions

| Item | Convention |
| --- | --- |
| Primary README | `README.md` (English, primary audience) |
| Secondary README | `README.zh-CN.md` (Simplified Chinese) |
| Root community files | `LICENSE`, `THIRD-PARTY.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `CHANGELOG.md` |
| Architecture and process docs | `docs/architecture.md`, `docs/api.md`, `docs/naming.md`, `docs/release.md`, `docs/adr/` |
| Issue/PR templates | `.github/ISSUE_TEMPLATE/*.yml`, `.github/PULL_REQUEST_TEMPLATE.md` |
| Crates | `pagella-<layer>` under `crates/pagella-<layer>/` |
| Version strings | Pure `major.minor.patch` for releases; `-alpha.N`, `-beta.N`, `-rc.N` for pre-releases; tags carry no `v` prefix |

## 5. Namespace / Registration Decisions (R-03, 2026-12-31)

> 状态词只能取 `已做` / `不做` / `阻塞`（`阻塞（…）` 可带原因）。不得出现「待」或空白；
> `scripts/verify_claims.sh` 对此表做断言。

| Item | Status | Detail |
| --- | --- | --- |
| GitHub org `pagella` | 不做 | Repository remains `ntars/pagella`; no org migration planned |
| crates.io `pagella` | 阻塞（缺 crates.io token） | Publishing needs a crates.io API token with publish scope (`CARGO_REGISTRY_TOKEN`) and a verified crates.io account email; neither is available in this workspace. With a token: `cargo publish --workspace` on the `1.0.0` tag |
| npm `pagella` | 不做 | No JS package is published; reserved for a future WASM package (W-15) |
| PyPI `pagella` | 不做 | No Python package is published (project is no-Python by design) |
| `pagella.dev` / `pagella.io` domains | 不做（人工决定） | Domain registration needs an external registrar account; decision: no domain is registered |
| Trademark search | 不做（人工决定） | Formal trademark search/registration needs human legal review; decision: not pursued for now |
