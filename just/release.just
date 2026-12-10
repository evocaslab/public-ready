# Releases: an annotated tag v<version> after the gate (scripts/release/release.sh).

# Cut a release: tag v<version> = Cargo.toml, CHANGELOG section, green gate; `push` also pushes the tag
[group('release')]
[positional-arguments]
release version *push:
    scripts/release/release.sh "$@"
