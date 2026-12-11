# device_tree_blob benchmarks

An unpublished crate that times the lookups on the three fixtures in `../tests/fixtures/` and on
one large tree built in memory. It has no dependency beyond `device_tree_blob` itself, so it adds
nothing to the published package or the crate's dependency graph.

Run it from the repository root:

```sh
cargo run --release --manifest-path benchmarks/Cargo.toml
```

It prints one line per operation, `fixture,operation,nanoseconds_per_call`. Each number is the
fastest of seven samples of a loop, which is the sample the host interrupted least, with the crate
built in release mode with fat link-time
optimization and one code-generation unit, as `stack-check/` builds it. The large tree is a root
with 64 buses and 128 devices under each bus, 8,257 nodes in all, and it is timed at its first and
last device, so a lookup there pays for the tree's size the way it would on a real board.

`README.md` in the repository root states the numbers from one run and the machine class they were
taken on. Compare rows within one run: absolute times move with the host, the toolchain and the
build.
