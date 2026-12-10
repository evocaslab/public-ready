# Rust workspace: format, lint, docs, tests and the full quality gate.

# Fast edit loop: cargo fmt, then clippy over every target
[group('quality')]
q-fast:
    cargo fmt --all
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

# Full gate before claiming done: fmt check, clippy, doc, nextest, doc tests, cargo-deny, then the other hooks
[group('quality')]
q-check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features --locked
    cargo nextest run --workspace --all-features --locked
    cargo test --doc --workspace --all-features --locked
    cargo deny check
    prek run --all-files

# Rust tests only (cargo nextest, then the doc tests nextest skips)
[group('quality')]
q-test *args:
    cargo nextest run --workspace --all-features --locked {{ args }}
    cargo test --doc --workspace --all-features --locked

# Clippy over the workspace, every target, warnings are errors
[group('quality')]
q-clippy:
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

# Advisories, licenses, bans and sources of the dependencies (cargo-deny; fetches the advisory database)
[group('quality')]
q-deny:
    cargo deny check

# Bulwark (now ommascan) public-profile scan; needs `ommascan` on PATH and OMMASCAN_RULES set to its rules
[group('quality')]
q-bulwark:
    ommascan scan static . --rules "${OMMASCAN_RULES:?set OMMASCAN_RULES to the ommascan rules directory}" --preset public --format result

# Scan the whole git history for leaked secrets (gitleaks; monthly and when adopting)
[group('quality')]
q-secrets:
    prek run gitleaks-history --hook-stage manual --all-files
