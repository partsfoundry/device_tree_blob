# device_tree_blob benchmarks

An unpublished crate that times the lookups on the three fixtures in `../tests/fixtures/` and on
two trees built in memory, one large and one deep, and on one node four levels deep. It has no
dependency beyond `device_tree_blob` itself, so it adds nothing to the published package or the crate's dependency graph.

Run it from the repository root:

```sh
cargo run --release --manifest-path benchmarks/Cargo.toml
```

It prints one line per operation, `fixture,operation,nanoseconds_per_call`. Each number is the
fastest of seven samples of a loop, which is the sample the host interrupted least, with the crate
built in release mode with fat link-time
optimization and one code-generation unit, as `stack-check/` builds it. The large tree is a root
with 64 buses and 128 devices under each bus, 8,257 nodes in all. It is timed at its first and last
device, so a lookup there pays for the tree's size the way it would on a real board. The deep tree
is the same buses and devices with a chain of three `bridge` nodes between each bus and its
devices, so a device is six levels deep, 8,449 nodes in all; it is timed at its first and last
device under `deep-first-device` and `deep-last-device`. The row
`jh7110-starfive-visionfive-2-v1.3b-usb` times the JH7110 node `/soc/usb@10100000/usb@0`, four
levels deep.

`README.md` in the repository root states the numbers from one run and the machine class they were
taken on. Compare rows within one run: absolute times move with the host, the toolchain and the
build.
