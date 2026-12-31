# Minimal container image (MB-08): static musl binary on scratch.
#
# Build:  bash scripts/build_static.sh x86_64-unknown-linux-musl
#         docker build -t pagella:test .
# Run:    docker run --rm pagella:test --version
FROM scratch
COPY target/x86_64-unknown-linux-musl/release/pagella /usr/local/bin/pagella
ENTRYPOINT ["/usr/local/bin/pagella"]
