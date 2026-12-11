# Fuzz targets of `device_tree_blob`

The targets use cargo-fuzz and need a nightly toolchain. From the repository root:

```sh
cargo install --locked cargo-fuzz
cargo +nightly fuzz list
cargo +nightly fuzz build
```

`.github/workflows/fuzz.yml` runs every target for five minutes each Tuesday at 06:45 UTC, and on dispatch, from `fuzz/corpus/<target>`. A crash, hang, out-of-memory or leak turns the run red, and the input is kept as the run's `fuzz-artifacts` artifact. To run one by hand, give libFuzzer a scratch directory first, so that what it finds does not land among the committed inputs. From the repository root, for 30 seconds:

```sh
work=$(mktemp -d)
cargo +nightly fuzz run <target> "$work" fuzz/corpus/<target> -- -max_total_time=30
```

Each `fuzz/corpus/<target>` directory holds the inputs a run starts from. A crash input is not committed: it becomes a regression test in the crate, beside the code it broke.

`fuzz/corpus/device_tree_blob_walk` also holds copies of the inputs in `tests/fixtures`.

## `device_tree_blob_walk`

The walkers are where the parser's state lives: a depth counter, two per-depth cell-count stacks of
`MAXIMUM_DEPTH + 1` entries, and a slot for the node being walked. Each is indexed by a number the blob controls. A
walker is an unbounded loop over a symbolic blob, which is where bounded model checking stops, so the
Kani harnesses deliberately stay with the leaf readers.

A blob that parses is not a blob that is safe to walk, and a program that parses a blob at boot
may call every accessor on it. So the target calls them all. The count grows with the parser; the rule is
that the target tracks the parser's public surface.
