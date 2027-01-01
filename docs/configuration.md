# Configuration

## Deny-list

The `private-names` commands read one TOML file that stays on your machine:

```toml
names = ["Some Client"]                     # whole words, any case
patterns = ['acme-[a-z]+']                  # regular expressions, any case; look-around works
[exceptions]
"infra/services.yaml" = ["Some Client"]     # that file may hold that entry
```

A hit shows its rule as `rule#N` (names first, then patterns, from 1), never the name, so a report can be shared. Exit
code: 0 no hit, 1 a hit, 2 when the list is missing, empty or invalid, or git fails. `tree --apply-exceptions` drops the
content hits that `exceptions` allows (`staged` always does); `tree --files-stdin` reads only the NUL-separated
`name[TAB new name]` items on stdin. Files over 2 MB and binary files are not read by `tree`.

## Private names

`--private-names FILE` holds one repo name (`owner/repo`) per line; blank lines and lines starting with `#` are
ignored, case is ignored. A name found in a tracked file or the history fails `private-paths`, except the checked
repo's own name. The file stays on your
machine: this repo never holds a real list. Without the flag, or with an empty list, a clean `private-paths` is
`unknown`: nothing was looked for.

A name counts only as a whole name: `owner/widget` is not found in `owner/widget-kit` or `not-owner/widget`. It still
counts with any dot behind it (`owner/widget.git`, `owner/widget.yaml`), in `_owner/widget_`, in a URL, and right after an escape or percent code (`\n`, `%3A`).

`--client-names FILE` has the same format, one client name per line (a repo name or a display name; `-`, `_`, a space and nothing between words are the same). `client-names` reports the commit and file, never the name.

## Accepted findings

`--accepted FILE` is a TOML list of findings that a person has read and accepts, such as an invented key in a test. Keep
it outside the checked repo; a list inside it is refused, and so is one with an incomplete entry.

```toml
[[accepted]]
object = "<object id of the file version, 40 characters>"
place = "line 3"
finding = "aws-access-token"
fingerprint = "0123456789abcdef"
reason = "an invented key in a test"

[[accepted]]
object = "<object id of the unread file, 40 characters>"
finding = "not-read"
reason = "a photo, looked at by hand"
```

An entry covers one finding. `history-secrets` lists every finding with its `object` (the full git object id of a file
version, or of the commit or tag of a message or name), `place`, rule (`finding`) and `fingerprint`, the start of the
value's SHA-256; the value is never shown. A changed file, another place or another value is a new finding. `not-read` is
for a file version that was not read in full, has no `place` or `fingerprint`, and counts for all four checks that read
the history.

An entry that matches nothing is named in the detail of `history-secrets` (`skip-unused: ... number 2`, counted from 1
in the file). It is a warning: the state and the exit code do not change. It is only said when the whole history was
read: not with `--quick`, a shallow clone, `origin` not mirrored, a repo `.gitleaks.toml` that does not load, or a
finding that fails the check. An entry for a file version that was not read in full is never called unused.
