.PHONY: fmt lint test bench deny verify-corpus check-wasm fuzz-build ci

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

check-wasm:
	cargo check --workspace --target wasm32-unknown-unknown

fuzz-build:
	cargo +nightly fuzz build

ci: fmt lint test bench deny
