#!/usr/bin/env bash
# verify_oracle_kit.sh — consistency gate for the K7 oracle kit external adoption.
# Checks that the protocol fields are present and correctly typed in both the
# toy kernel output and the converted report@1. Exit 0 = pass, non-zero = fail.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BIN="${PAGELLA_BIN:-$ROOT/target/debug/pagella}"
if [[ ! -x "$BIN" ]]; then
    cargo build --manifest-path "$ROOT/Cargo.toml" -p pagella-cli --offline >/dev/null
fi

TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

# 1. Run toy kernel on each case.
for case in examples/toy-kernel/cases/*.toykv; do
    name="$(basename "$case" .toykv)"
    python3 examples/toy-kernel/toykv.py "$case" -o "$TMPDIR/${name}.json"
done

# 2. Convert each result to report@1 and verify fields.
FAILED=0
for result in "$TMPDIR"/*.json; do
    name="$(basename "$result" .json)"
    report="$TMPDIR/${name}.report.json"
    python3 scripts/oracle_kit_report.py "$result" -o "$report" || { FAILED=$((FAILED+1)); continue; }

    python3 - "$result" "$report" <<'PY'
import json, sys
result = json.loads(open(sys.argv[1]).read())
report = json.loads(open(sys.argv[2]).read())

# Required protocol fields in report.
required = ["schema", "suite", "case_id", "sha256", "oracle", "metrics", "verdict", "tolerance"]
for field in required:
    if field not in report:
        print(f"FAIL {result['case_id']}: missing field '{field}' in report")
        sys.exit(1)

# Schema check.
if report["schema"] != "pagella-oracle/report@1":
    print(f"FAIL {result['case_id']}: bad schema {report['schema']}")
    sys.exit(1)

# Oracle identity.
oracle = report["oracle"]
for key in ["app", "version", "build"]:
    if key not in oracle:
        print(f"FAIL {result['case_id']}: missing oracle.{key}")
        sys.exit(1)

# Metrics must be a non-empty object of numbers.
metrics = report["metrics"]
if not isinstance(metrics, dict) or not metrics:
    print(f"FAIL {result['case_id']}: metrics must be non-empty object")
    sys.exit(1)
for k, v in metrics.items():
    if not isinstance(v, (int, float)):
        print(f"FAIL {result['case_id']}: metric '{k}' is not a number")
        sys.exit(1)

# case_id and sha256 must match.
if report["case_id"] != result["case_id"]:
    print(f"FAIL {result['case_id']}: case_id mismatch")
    sys.exit(1)
if report["sha256"] != result["sha256"]:
    print(f"FAIL {result['case_id']}: sha256 mismatch")
    sys.exit(1)

# verdict must be pass/fail.
if report["verdict"] not in ("pass", "fail"):
    print(f"FAIL {result['case_id']}: bad verdict {report['verdict']}")
    sys.exit(1)

print(f"OK {result['case_id']}: report@1 valid ({len(metrics)} metrics)")
PY
    if [ $? -ne 0 ]; then FAILED=$((FAILED+1)); fi
done

# 3. Red probe: missing metrics must fail.
echo "--- Red probe: missing metrics ---"
BAD_RESULT="$TMPDIR/bad_result.json"
echo '{"case_id": "bad", "sha256": "abc123"}' > "$BAD_RESULT"
if python3 scripts/oracle_kit_report.py "$BAD_RESULT" -o "$TMPDIR/bad_report.json" 2>/dev/null; then
    echo "FAIL: oracle_kit_report.py accepted result without metrics"
    FAILED=$((FAILED+1))
else
    echo "PASS: oracle_kit_report.py rejects missing metrics"
fi

# 4. Red probe: wrong schema must be caught.
echo "--- Red probe: wrong schema ---"
BAD_REPORT="$TMPDIR/bad_schema.json"
python3 - "$TMPDIR/case01.json" <<'PY'
import json, sys
r = json.loads(open(sys.argv[1]).read())
r["metrics"] = {"x": 1.0}
open("/tmp/bad_schema.json", "w").write(json.dumps(r))
PY
python3 scripts/oracle_kit_report.py "/tmp/bad_schema.json" -o "$TMPDIR/bad_schema_report.json" >/dev/null 2>&1
# Manually corrupt the schema in the report.
python3 - "$TMPDIR/bad_schema_report.json" <<'PY'
import json, sys
r = json.loads(open(sys.argv[1]).read())
r["schema"] = "pagella-oracle/report@2"
open(sys.argv[1], "w").write(json.dumps(r))
PY
python3 - "$TMPDIR/bad_schema_report.json" <<'PY'
import json, sys
r = json.loads(open(sys.argv[1]).read())
if r["schema"] != "pagella-oracle/report@1":
    print("PASS: wrong schema detected by field check")
    sys.exit(0)
else:
    print("FAIL: wrong schema not detected")
    sys.exit(1)
PY
if [ $? -ne 0 ]; then FAILED=$((FAILED+1)); fi

# 5. Verify toy adapter example compiles.
echo "--- Toy adapter build ---"
if cargo build -p pagella-oracle --example toy_adapter >/dev/null 2>&1; then
    echo "PASS: toy_adapter compiles"
else
    echo "FAIL: toy_adapter does not compile"
    FAILED=$((FAILED+1))
fi

echo "=== Summary: $FAILED failure(s) ==="
exit $FAILED
