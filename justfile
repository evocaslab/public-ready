# The root justfile only imports modules: one module per area in just/<module>.just.
# `just` lists every recipe with its one-line description.

import 'just/quality.just'
import 'just/dev.just'
import 'just/release.just'

# List all recipes
[private]
@default:
    just --list --unsorted --justfile {{ justfile() }}
