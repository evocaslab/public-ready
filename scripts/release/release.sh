#!/usr/bin/env bash
# Cut a release: the version equals Cargo.toml, CHANGELOG section, green gate, annotated tag v<version>.
# Usage: scripts/release/release.sh <version> [push]
#   <version>  e.g. 0.1.0, no "v"; must equal the workspace version in Cargo.toml
#   push       also push main and the tag to origin (without it the tag stays local)
# Fails on: a version that differs from Cargo.toml, a dirty tree, a branch other than main, main not equal to
# origin/main, an existing tag, no CHANGELOG.md section "## [<version>]", a red `just q-check`.
# Tags are never moved or deleted: a bad release is superseded by the next patch.
set -euo pipefail

usage() {
    sed -n '3,5s/^# \{0,1\}//p' "${0}" >&2
    exit 2
}

fail() {
    echo "release: $1" >&2
    exit 1
}

[[ "${1:-}" == -h || "${1:-}" == --help || -z "${1:-}" ]] && usage

version="$1"
push="${2:-}"
[[ "${push}" == "" || "${push}" == push ]] || usage
[[ "${version}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "'${version}' is not a version like 0.1.0"
tag="v${version}"

root="$(git rev-parse --show-toplevel)"
cd "${root}"

have="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
[[ "${have}" == "${version}" ]] || fail "Cargo.toml carries version ${have:-none}, not ${version}"

dirty="$(git status --porcelain)"
[[ -z "${dirty}" ]] || fail "the working tree is not clean"
branch="$(git rev-parse --abbrev-ref HEAD)"
[[ "${branch}" == main ]] || fail "on ${branch}, release from main"
git fetch -q origin main
head="$(git rev-parse HEAD)"
upstream="$(git rev-parse origin/main)"
[[ "${head}" == "${upstream}" ]] || fail "main differs from origin/main"
if git rev-parse -q --verify "refs/tags/${tag}" >/dev/null; then
    fail "tag ${tag} already exists"
fi
grep -Fq "## [${version}]" CHANGELOG.md || fail "CHANGELOG.md has no '## [${version}]' section"

just q-check
dirty="$(git status --porcelain)"
[[ -z "${dirty}" ]] || fail "the gate changed files; commit them and run again"

git tag -a "${tag}" -m "Release ${tag}"
echo "release: created tag ${tag} on ${head:0:7}"
if [[ "${push}" == push ]]; then
    git push origin "${tag}"
    echo "release: pushed ${tag}"
else
    echo "release: not pushed; run: git push origin ${tag}"
fi
