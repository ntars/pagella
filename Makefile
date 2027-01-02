.PHONY: fmt lint test bench deny verify-corpus check-wasm fuzz-build cleanroom goal-gate verify-claims release-check ci scale stress capi-smoke go-smoke node-smoke wasm-npm-smoke

fmt:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets -- -D warnings

test:
	cargo test --workspace

bench:
	cargo run -p pagella-cli -- bench --suite smoke --json

deny:
	cargo deny check

verify-corpus:
	cargo run -p pagella-bench --bin pagella-corpus -- verify

platforms:
	bash scripts/check_platforms.sh

check-wasm:
	cargo check --workspace --target wasm32-unknown-unknown

fuzz-build:
	cargo +nightly fuzz build

cleanroom:
	bash scripts/cleanroom_check.sh

goal-gate:
	bash scripts/pagella_goal_gate.sh

verify-claims:
	bash scripts/verify_claims.sh

release-check:
	bash scripts/release_check.sh "$(VERSION)" --dry-run

perf-gate:
	python3 scripts/bench_gate.py --json

scale:
	python3 scripts/bench_gate.py --scale --json

stress:
	bash scripts/stress.sh

capi-smoke:
	bash scripts/capi_smoke.sh

go-smoke:
	bash scripts/go_smoke.sh

node-smoke:
	bash scripts/node_smoke.sh

wasm-npm-smoke:
	bash scripts/wasm_npm_smoke.sh

ci: fmt lint test bench deny check-wasm cleanroom goal-gate verify-claims verify-bindings

verify-bindings:
	bash scripts/verify_bindings.sh
