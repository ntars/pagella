#!/usr/bin/env bash
# 10 Chinese end-to-end workflows (U6): each runs the CLI on self-authored
# corpus inputs and checks observable output. Exit 0 = all pass.
#
# NOTE: CLI output is captured to a file before grep instead of piping into
# `grep -q`. With `set -o pipefail`, `cmd | grep -q` is racy: grep exits on
# the first match, the writer gets SIGPIPE (141) and the pipeline fails.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
BIN="${PAGELLA_BIN:-$ROOT/target/debug/pagella}"
if [[ ! -x "$BIN" ]]; then
    cargo build -q -p pagella-cli >/dev/null
fi
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
PASS=0
FAIL=0

check() { # check <name> <condition-exit-code>
    local name="$1" rc="$2"
    if [[ "$rc" -eq 0 ]]; then
        echo "PASS $name"
        PASS=$((PASS + 1))
    else
        echo "FAIL $name"
        FAIL=$((FAIL + 1))
    fi
}

# 1. 公文 docx→OFD→PDF
"$BIN" convert "$(ls corpus/selfhosted/files/first/docx/公文/*.docx | head -1)" -o "$TMP/w1.ofd" >/dev/null 2>&1 \
    && "$BIN" convert "$TMP/w1.ofd" -o "$TMP/w1.pdf" >/dev/null 2>&1 \
    && "$BIN" text "$TMP/w1.pdf" > "$TMP/w1.txt" 2>/dev/null \
    && grep -q '。' "$TMP/w1.txt"
check "workflow-1 gongwen docx->ofd->pdf" $?

# 2. 发票字段抽取
"$BIN" invoice extract corpus/cn/invoice/invoice-001.xml --json > "$TMP/w2.json" 2>/dev/null \
    && grep -q '"number"' "$TMP/w2.json"
check "workflow-2 invoice extract" $?

# 3. 电子证照抽取
"$BIN" license extract corpus/cn/license/license-001.xml --json > "$TMP/w3.json" 2>/dev/null \
    && grep -q '"name"' "$TMP/w3.json"
check "workflow-3 license extract" $?

# 4. CAJ→PDF
"$BIN" convert corpus/cn/caj/caj-001.caj -o "$TMP/w4.pdf" >/dev/null 2>&1 \
    && "$BIN" text "$TMP/w4.pdf" > "$TMP/w4.txt" 2>/dev/null \
    && grep -q '中原能源集团' "$TMP/w4.txt"
check "workflow-4 caj->pdf" $?

# 5. 表格 xlsx→PDF
"$BIN" convert "$(ls corpus/selfhosted/files/first/xlsx/*/*.xlsx | head -1)" -o "$TMP/w5.pdf" >/dev/null 2>&1 \
    && "$BIN" text "$TMP/w5.pdf" > "$TMP/w5.txt" 2>/dev/null \
    && grep -q 'Sheet:' "$TMP/w5.txt"
check "workflow-5 xlsx->pdf" $?

# 6. 扫描件 OCR→Markdown
"$BIN" ocr corpus/cn/ocr/ocr-001.png -o "$TMP/w6.md" >/dev/null 2>&1 \
    && [[ -s "$TMP/w6.md" ]]
check "workflow-6 scanned png->ocr md" $?

# 7. PDF 加密解析（inspect + 口令解密 + 错口令拒绝）
PW="$(python3 - <<'PY'
import json
g=json.load(open('corpus/reverse/pdf/golden.json'))
print(g['enc-r6-26.pdf']['user_password'])
PY
)"
"$BIN" reverse inspect corpus/reverse/pdf/enc-r6-26.pdf > "$TMP/w7.json" 2>/dev/null \
    && grep -q '"encrypted":true' "$TMP/w7.json" \
    && "$BIN" text corpus/reverse/pdf/enc-r6-26.pdf --password "$PW" > "$TMP/w7.txt" 2>/dev/null \
    && grep -q 'Encrypted sample' "$TMP/w7.txt"
check "workflow-7 encrypted pdf inspect+decrypt" $?

# 8. OFD 盖章 + 验签
"$BIN" ofd sign "$TMP/w1.ofd" -o "$TMP/w8.ofd" --secret "0707070707070707070707070707070707070707070707070707070707070707" >/dev/null 2>&1 \
    && "$BIN" ofd verify-sign "$TMP/w8.ofd" > "$TMP/w8.json" 2>/dev/null \
    && grep -q '"valid":true' "$TMP/w8.json"
check "workflow-8 ofd sign+verify" $?

# 9. 竖排书页 OCR
"$BIN" ocr corpus/cn/ocr/ocr-vertical-001.png --vertical -o "$TMP/w9.md" >/dev/null 2>&1 \
    && [[ -s "$TMP/w9.md" ]]
check "workflow-9 vertical scan ocr" $?

# 10. 公式论文（LaTeX → PDF）
"$BIN" math '\frac{a}{b}' -o "$TMP/w10.pdf" --math latex >/dev/null 2>&1 \
    && "$BIN" info "$TMP/w10.pdf" > "$TMP/w10.txt" 2>/dev/null \
    && grep -q 'pages=1' "$TMP/w10.txt"
check "workflow-10 formula pdf" $?

# 11. EPUB→PDF（附加入口）
"$BIN" convert corpus/selfhosted-epub/epub-001.epub -o "$TMP/w11.pdf" >/dev/null 2>&1 \
    && "$BIN" text "$TMP/w11.pdf" > "$TMP/w11.txt" 2>/dev/null \
    && grep -q '[^[:space:]]' "$TMP/w11.txt"
check "workflow-11 epub->pdf" $?

echo "workflows_cn: $PASS passed, $FAIL failed"
[[ "$FAIL" -eq 0 ]]
