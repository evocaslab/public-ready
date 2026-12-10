# Run and build the tool.

# Run the checker: `just dev-run check <folder> [--private-names FILE] [--offline]`
[group('dev')]
[positional-arguments]
dev-run *args:
    cargo run --locked -q -p evocaslab-public-ready -- "$@"

# Build the release binary (target/release/public-ready)
[group('dev')]
dev-build:
    cargo build --release --locked -p evocaslab-public-ready
