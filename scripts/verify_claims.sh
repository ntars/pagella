#!/usr/bin/env bash
# verify_claims.sh — read-only claim checker (T-01).
# Verifies README / docs claims against implementation facts.
# Exit 0 = consistent, exit 1 = mismatch (details printed).
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
FAIL=0

fail() { echo "FAIL: $1"; FAIL=$((FAIL + 1)); }
ok() { echo "ok: $1"; }

BIN="${PAGELLA_BIN:-$ROOT/target/debug/pagella}"
if [[ ! -x "$BIN" ]]; then
    cargo build -q -p pagella-cli 2>/dev/null || true
fi

# 1. Version consistency.
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
CLI_VERSION="$("$BIN" --version 2>/dev/null | awk '{print $2}')"
if [[ -z "$VERSION" ]]; then
    fail "cannot read workspace version from Cargo.toml"
elif [[ "$VERSION" != "$CLI_VERSION" ]]; then
    fail "version mismatch: Cargo.toml=$VERSION CLI=$CLI_VERSION"
else
    ok "version consistent: $VERSION"
fi
for doc in README.md README.zh-CN.md; do
    if [[ -f "$doc" ]] && grep -q "pagella $VERSION" "$doc"; then
        ok "$doc mentions pagella $VERSION"
    else
        fail "$doc does not mention pagella $VERSION"
    fi
done

# 2. Workspace member count vs docs.
MEMBERS=$(python3 - <<'PY'
import re
text = open('Cargo.toml').read()
m = re.search(r'members\s*=\s*\[(.*?)\]', text, re.S)
print(len(re.findall(r'"[^"]+"', m.group(1))))
PY
)
ARCH_ROWS=$(awk '/^## 6\. Workspace crates/,0' docs/architecture.md | grep -c '^| `')
if [[ "$ARCH_ROWS" == "$MEMBERS" ]]; then
    ok "architecture crate table rows ($ARCH_ROWS) == workspace members ($MEMBERS)"
else
    fail "architecture crate table rows ($ARCH_ROWS) != workspace members ($MEMBERS)"
fi
for doc in README.md README.zh-CN.md; do
    if grep -q "${MEMBERS} workspace crates\|${MEMBERS} 个工作区 crate" "$doc"; then
        ok "$doc crate count matches $MEMBERS"
    else
        fail "$doc crate count does not mention $MEMBERS workspace crates"
    fi
done

# 3. Help text: no M0-skeleton wording and no leftover secret placeholders.
if "$BIN" --help 2>&1 | grep -qE '\{\{SECRET_'; then
    fail "top-level help contains placeholder text"
else
    ok "top-level help clean"
fi
for cmd in $("$BIN" --help 2>&1 | awk '/^COMMANDS:/{f=1;next} f&&NF{print $1} f&&/^$/{exit}'); do
    case "$cmd" in
        help|Run) continue ;;
    esac
    if "$BIN" help "$cmd" 2>&1 | grep -qE '\{\{SECRET_'; then
        fail "help for $cmd contains placeholder text"
    fi
done
ok "per-command help clean"

# 4. Quickstart convert extensions vs the accepted list.
ACCEPTED=$(grep -n 'unsupported convert input extension' -A1 crates/pagella-cli/src/main.rs | grep -o 'expected [a-z, ]*' | head -1)
for ext in docx xlsx pptx epub ofd; do
    if echo "$ACCEPTED" | grep -q "$ext"; then
        :;
    else
        fail "quickstart mentions convert input $ext but accepted list is: $ACCEPTED"
    fi
done
ok "quickstart convert extensions are accepted"

# 5. Forbidden external-truth terminology in gate context.
if grep -rn 'Microsoft 365\|Word\.Application\|vs PDFKit\|veraPDF\|qpdf --check' \
    docs/ README.md README.zh-CN.md 2>/dev/null | grep -v 'legacy/' | head -3 | grep -q .; then
    fail "external truth references found in docs/README"
else
    ok "no external truth terminology in docs/README"
fi

# 6. Crate table in docs/api.md names every workspace crate.
API_TEXT=$(sed -n '/^## 2\. Library Crates/,/^## 3\./p' docs/api.md)
MISSING=""
for member in $(python3 - <<'PY'
import re
text = open('Cargo.toml').read()
m = re.search(r'members\s*=\s*\[(.*?)\]', text, re.S)
for p in re.findall(r'"([^"]+)"', m.group(1)):
    print(p.split('/')[-1])
PY
); do
    if ! echo "$API_TEXT" | grep -q "$member"; then
        MISSING="$MISSING $member"
    fi
done
if [[ -n "$MISSING" ]]; then
    fail "docs/api.md crate table missing:$MISSING"
else
    ok "docs/api.md crate table names every workspace crate"
fi


# 7. docs/api.md command table matches `pagella --help` COMMANDS.
HELP_CMDS=$("$BIN" --help 2>&1 | awk '/^COMMANDS:/{f=1;next} f&&/^$/{exit} f&&NF{print $1}' | sort -u)
API_CMDS=$(awk '/^\| Command \| Milestone \| Status \| Purpose \|/,/^$/' docs/api.md \
    | grep '^| `' | cut -d'|' -f2 | grep -o '`[a-z]*`' | tr -d '`' | sort -u)
if [[ "$HELP_CMDS" == "$API_CMDS" ]]; then
    ok "docs/api.md command table matches pagella --help"
else
    fail "docs/api.md command table differs from pagella --help: $(diff <(echo "$HELP_CMDS") <(echo "$API_CMDS") | tr '\n' ' ')"
fi

# 8. docs/naming.md §5 namespace states are terminal (R-03).
NAMING_BAD=$(awk -F'|' '
  /^## 5\./ { in_section = 1; next }
  in_section && /^## / { exit }
  in_section && /^\|/ {
    item = $2; status = $3;
    gsub(/^[ \t]+|[ \t]+$/, "", item);
    gsub(/^[ \t]+|[ \t]+$/, "", status);
    if (item == "Item" || item ~ /^-+$/ || item == "") next;
    rows++;
    if (status !~ /^(已做|不做|阻塞)/ || status ~ /待/) {
      printf "%s=[%s] ", item, status;
    }
  }
  END { if (rows < 5) printf "row_count=%d ", rows }
' docs/naming.md)
if [[ -n "$NAMING_BAD" ]]; then
    fail "docs/naming.md §5 has non-terminal namespace states: $NAMING_BAD"
else
    ok "docs/naming.md §5 namespace states are terminal (已做/不做/阻塞)"
fi

# 9. Governance / versioning / telemetry docs (MB-09).
if grep -q '^## \[Unreleased\]' CHANGELOG.md; then
    ok "CHANGELOG has an [Unreleased] section"
else
    fail "CHANGELOG is missing the [Unreleased] section"
fi
VTAGS="$(git tag -l 2>/dev/null | grep -E '^[vV]' | head -3 || true)"
if [[ -n "$VTAGS" ]]; then
    fail "tags must not carry a v prefix: $VTAGS"
else
    ok "no tags carry a v prefix"
fi
MISSING_DOCS=""
for doc in docs/governance.md docs/lts.md docs/versioning.md docs/release-process.md docs/telemetry.md docs/compatibility.md docs/rfc/0000-template.md; do
    [[ -f "$doc" ]] || MISSING_DOCS="$MISSING_DOCS $doc"
done
if [[ -n "$MISSING_DOCS" ]]; then
    fail "missing governance docs:$MISSING_DOCS"
else
    ok "governance docs present (governance/lts/versioning/release-process/telemetry/compatibility/rfc template)"
fi
if grep -nE '(^|[[:space:]])(reqwest|ureq|hyper|surf|isahc|attohttpc)[[:space:]]*=' Cargo.toml Cargo.lock >/dev/null 2>&1; then
    fail "a network client crate is listed in Cargo.toml/Cargo.lock (telemetry claim)"
else
    ok "no network client crate in workspace dependencies"
fi

# 10. Packaging / install docs (MB-08).
MISSING_PKG=""
for f in docs/install.md Dockerfile .dockerignore \
    packaging/homebrew/pagella.rb packaging/scoop/pagella.json \
    packaging/debian/control packaging/rpm/pagella.spec packaging/aur/PKGBUILD \
    scripts/build_offline.sh scripts/pagella-up.sh scripts/lint_packaging.sh; do
    [[ -f "$f" ]] || MISSING_PKG="$MISSING_PKG $f"
done
if [[ -n "$MISSING_PKG" ]]; then
    fail "missing packaging/install files:$MISSING_PKG"
else
    ok "packaging + install docs present (packaging/*, Dockerfile, docs/install.md, build_offline/pagella-up/lint_packaging)"
fi

# 11. Docs manual / FAQ / migration / examples (MB-05).
MANUAL_COUNT=$(ls docs/manual/*.md 2>/dev/null | wc -l | tr -d ' ')
if [[ "$MANUAL_COUNT" -ge 10 ]]; then
    ok "docs/manual has $MANUAL_COUNT task docs (>= 10)"
else
    fail "docs/manual has only $MANUAL_COUNT task docs (need >= 10)"
fi
EX_COUNT=$(ls examples/workflows/*.sh 2>/dev/null | wc -l | tr -d ' ')
if [[ "$EX_COUNT" -ge 20 ]]; then
    ok "examples/workflows has $EX_COUNT runnable examples (>= 20)"
else
    fail "examples/workflows has only $EX_COUNT examples (need >= 20)"
fi
FAQ_COUNT=$(grep -c '^\*\*Q[0-9]' docs/faq.md 2>/dev/null || echo 0)
if [[ "$FAQ_COUNT" -ge 20 ]]; then
    ok "docs/faq.md has $FAQ_COUNT Q&A entries (>= 20)"
else
    fail "docs/faq.md has only $FAQ_COUNT Q&A entries (need >= 20)"
fi
MIG_COUNT=$(grep -c '^| [0-9]' docs/migration/word-wps-libreoffice.md 2>/dev/null || echo 0)
if [[ "$MIG_COUNT" -ge 10 ]]; then
    ok "docs/migration/word-wps-libreoffice.md has $MIG_COUNT mappings (>= 10)"
else
    fail "docs/migration/word-wps-libreoffice.md has only $MIG_COUNT mappings (need >= 10)"
fi

# 12. Gongwen templates (MB-10).
TPL_COUNT=$(ls templates/gongwen/*.tpl.json 2>/dev/null | wc -l | tr -d ' ')
if [[ "$TPL_COUNT" -ge 15 ]]; then
    ok "templates/gongwen has $TPL_COUNT template files (>= 15)"
else
    fail "templates/gongwen has only $TPL_COUNT template files (need >= 15)"
fi

# 13. CLI docs: spec, man page, completions (MB-04).
MISSING_CLI=""
for f in docs/spec/cli.md docs/spec/http-api.md docs/embedding.md docs/man/pagella.1 docs/completions/pagella.bash docs/completions/pagella.zsh docs/completions/pagella.fish; do
    [[ -f "$f" ]] || MISSING_CLI="$MISSING_CLI $f"
done
if [[ -n "$MISSING_CLI" ]]; then
    fail "missing CLI docs:$MISSING_CLI"
else
    ok "CLI docs present (spec/cli.md, spec/http-api.md, man/pagella.1, completions bash/zsh/fish)"
fi
if bash scripts/gen_completions.sh --check >/dev/null 2>&1; then
    ok "shell completions up to date"
else
    fail "shell completions are out of date (run bash scripts/gen_completions.sh)"
fi

# 14. Format capability boundary declarations (MB-02).
if grep -q '能力边界与降级声明' docs/spec/formats.md 2>/dev/null; then
    ok "docs/spec/formats.md declares capability boundaries (charts/pivot/OLE unsupported, AcroForm/attachments supported)"
else
    fail "docs/spec/formats.md is missing the capability boundary section"
fi

# 15. Realistic corpus counts (MB-01).
REALISTIC_COUNT=$(python3 -c "import json; print(len(json.load(open('corpus/realistic/golden.json')).get('cases', {})))" 2>/dev/null || echo 0)
if [[ "$REALISTIC_COUNT" -ge 60 ]]; then
    ok "corpus/realistic golden has $REALISTIC_COUNT cases (>= 60)"
else
    fail "corpus/realistic golden has only $REALISTIC_COUNT cases (need >= 60)"
fi
REALISTIC_SUITES=$(ls corpus/realistic/suite 2>/dev/null | wc -l | tr -d ' ')
if [[ "$REALISTIC_SUITES" -ge 60 ]]; then
    ok "corpus/realistic/suite has $REALISTIC_SUITES oracle cases (>= 60)"
else
    fail "corpus/realistic/suite has only $REALISTIC_SUITES oracle cases (need >= 60)"
fi

# 16. C ABI / Python binding files (MB-06).
MISSING_CAPI=""
for f in include/pagella.h crates/pagella-capi/Cargo.toml crates/pagella-capi/src/lib.rs python/pagella/__init__.py examples/embed/capi_smoke.c scripts/capi_smoke.sh go/pagella/pagella.go node/pagella.c node/index.js scripts/go_smoke.sh scripts/node_smoke.sh scripts/wasm_npm_smoke.sh examples/wasm/pkg/package.json; do
    [[ -f "$f" ]] || MISSING_CAPI="$MISSING_CAPI $f"
done
if [[ -n "$MISSING_CAPI" ]]; then
    fail "missing C ABI files:$MISSING_CAPI"
else
    ok "C ABI + Python binding files present"
fi

# 16b. Binding smokes are part of the routine gate (第 75 轮, MB-06).
if [[ -x "$ROOT/scripts/verify_bindings.sh" ]] \
    && grep -q 'verify_bindings' "$ROOT/Makefile" \
    && grep -q 'verify_bindings.sh --smoke' "$ROOT/.github/workflows/ci.yml"; then
    ok "binding smokes gated: verify_bindings.sh wired into make ci + GitHub CI"
else
    fail "binding smokes not wired into make ci / GitHub CI (verify_bindings.sh / ci.yml)"
fi

# 17. MB-10 corpus: ocr-hard >= 100 cases; license kinds >= 6.
OH_COUNT=$(python3 -c "import json; print(len(json.load(open('corpus/cn/ocr-hard/golden.json'))))" 2>/dev/null || echo 0)
if [[ "$OH_COUNT" -ge 100 ]]; then
    ok "corpus/cn/ocr-hard has $OH_COUNT cases (>= 100)"
else
    fail "corpus/cn/ocr-hard has only $OH_COUNT cases (need >= 100)"
fi
LICENSE_KINDS=$(grep -h "<Kind>" corpus/cn/license/license-*.xml 2>/dev/null | sort -u | wc -l | tr -d ' ')
if [[ "$LICENSE_KINDS" -ge 6 ]]; then
    ok "license kinds: $LICENSE_KINDS (>= 6)"
else
    fail "license kinds: only $LICENSE_KINDS (need >= 6)"
fi

# 18. CLI/docs contract drift (第 51 轮): interop summary, schema, unknown
# output extension, and documented command/test counts.
INTEROP_PLAIN="$("$BIN" interop --matrix 2>&1)"
INTEROP_PLAIN_RC=$?
if [[ "$INTEROP_PLAIN_RC" -eq 0 ]] \
    && echo "$INTEROP_PLAIN" | grep -q 'cells' \
    && echo "$INTEROP_PLAIN" | grep -q 'pass' \
    && echo "$INTEROP_PLAIN" | grep -q 'fail'; then
    ok "interop --matrix (non-json) prints summary with cells/pass/fail (rc=0)"
else
    fail "interop --matrix (non-json) failed (rc=$INTEROP_PLAIN_RC): $INTEROP_PLAIN"
fi
INTEROP_DOC_SCHEMA=$(grep '^| `interop`' docs/spec/cli.md | grep -o '`pagella[^`]*`' | tail -1 | tr -d '`')
INTEROP_ACTUAL_SCHEMA=$("$BIN" interop --matrix --json 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin).get("schema",""))' 2>/dev/null || true)
if [[ -n "$INTEROP_DOC_SCHEMA" && "$INTEROP_DOC_SCHEMA" == "$INTEROP_ACTUAL_SCHEMA" ]]; then
    ok "docs/spec/cli.md interop schema matches CLI output ($INTEROP_ACTUAL_SCHEMA)"
else
    fail "docs/spec/cli.md interop schema ($INTEROP_DOC_SCHEMA) != CLI output ($INTEROP_ACTUAL_SCHEMA)"
fi
CONV_TMP="$(mktemp -d)"
printf 'hello\n' > "$CONV_TMP/in.txt"
"$BIN" convert "$CONV_TMP/in.txt" -o "$CONV_TMP/out.bin" >/dev/null 2>"$CONV_TMP/err.log"
CONV_EXT_RC=$?
if [[ "$CONV_EXT_RC" -ne 0 && ! -e "$CONV_TMP/out.bin" ]]; then
    ok "convert rejects unknown output extension .bin (rc=$CONV_EXT_RC, no file)"
else
    fail "convert wrote unknown output extension .bin (rc=$CONV_EXT_RC)"
fi
rm -rf "$CONV_TMP"
XLSX_TMP="$(mktemp -d)"
"$BIN" convert corpus/realistic/xlsx/real-01.xlsx -o "$XLSX_TMP/rt.xlsx" >/dev/null 2>"$XLSX_TMP/err.log"
XLSX_RC=$?
if [[ "$XLSX_RC" -eq 0 && -s "$XLSX_TMP/rt.xlsx" ]] && python3 -c 'import sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); names=z.namelist(); assert "xl/workbook.xml" in names and "xl/worksheets/sheet1.xml" in names and "xl/styles.xml" in names' "$XLSX_TMP/rt.xlsx" 2>/dev/null; then
    ok "convert xlsx -o out.xlsx emits XLSX package"
else
    fail "convert xlsx -o out.xlsx failed (rc=$XLSX_RC): $(cat "$XLSX_TMP/err.log" 2>/dev/null)"
fi
rm -rf "$XLSX_TMP"
DOC_TEST_COUNT=$(grep -oE '[0-9]+ tests' docs/testing.md | head -1 | grep -oE '[0-9]+')
INDEX_TEST_COUNT=$(grep -oE '[0-9]+ 块 / [0-9]+ tests' docs/index.md | head -1 | sed -E 's/.*\/ ([0-9]+) tests/\1/')
ACTUAL_TEST_COUNT=$(cargo test --workspace -- --list 2>/dev/null | grep -c ': test$' || true)
if [[ -n "$DOC_TEST_COUNT" && "$DOC_TEST_COUNT" == "$INDEX_TEST_COUNT" && "$DOC_TEST_COUNT" == "$ACTUAL_TEST_COUNT" ]]; then
    ok "documented test count matches cargo test --list ($ACTUAL_TEST_COUNT)"
else
    fail "test count drift: docs/testing.md=$DOC_TEST_COUNT docs/index.md=$INDEX_TEST_COUNT actual=$ACTUAL_TEST_COUNT"
fi
DOC_CMD_COUNT=$(sed -n 's/^## 3\. 命令表（\([0-9]*\)）.*/\1/p' docs/spec/cli.md | head -1)
ACTUAL_CMD_COUNT=$("$BIN" --help 2>&1 | awk '/^COMMANDS:/{f=1;next} f&&NF{print $1} f&&/^$/{exit}' | wc -l | tr -d ' ')
if [[ -n "$DOC_CMD_COUNT" && "$DOC_CMD_COUNT" == "$ACTUAL_CMD_COUNT" ]]; then
    ok "documented command count matches pagella --help ($ACTUAL_CMD_COUNT)"
else
    fail "command count drift: docs/spec/cli.md=$DOC_CMD_COUNT actual=$ACTUAL_CMD_COUNT"
fi

echo "=== verify_claims: $FAIL failure(s) ==="
exit $((FAIL > 0))
