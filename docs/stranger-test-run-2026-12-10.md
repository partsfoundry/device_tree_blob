# Stranger run, 2026-12-10

The second run of this repository's stranger test, against the tag `v0.1.0-pre.7` at `98af522`.
This page records what the stranger did, what it found, and what the README and the rustdoc now
say as a result.

## How it was run

- A fresh agent session that had read none of the crate's source, milestones or history. It had
  seen the first run's one-paragraph result on `docs/stranger-test.md`, which this repository's
  protocol puts in front of any operator, and not that run's appendix until after the run.
- Its working directory was a checkout of `v0.1.0-pre.7`, with a scratch crate outside it.
- Its guides were the README and the rustdoc from `cargo doc --no-deps`, which it read as text. The
  tag has no `examples/` directory, so the README's `EXAMPLES` section is the example.
- Task: get the crate building with its tests and proofs passing from the README, and run the
  falsification patches, the fuzz target and the minimum Rust version check. Then write programs
  against the documented interface and compare what they print with what the documentation says.
- Cargo and Kani ran on a machine with 80 cores and 125 GiB, with no memory cap. The falsification
  patches ran in a copy of the tree, one at a time, beside the full `cargo kani` run.

## Result

| Measure | Outcome |
|---|---|
| Tests | passed: 148 tests and 54 doctests, in 12 test binaries |
| Bare metal | `cargo build --lib --target <target>` passed for `x86_64-unknown-none`, `aarch64-unknown-none-softfloat`, `riscv64imac-unknown-none-elf` and `thumbv7em-none-eabi` |
| Documentation | `cargo doc --no-deps` built with no warnings |
| Proofs | passed: `cargo kani`, 14 of 14 harnesses, in 17 minutes 22 seconds of wall time while the falsifications ran beside it, against the README's 16; the last line was `Complete - 14 successfully verified harnesses, 0 failures, 14 total.`; peak memory was not measured |
| Falsifications | all fourteen patches applied, each turned its harness red and exited 1, and each reverted cleanly; the source matched the tag afterwards |
| Minimum Rust version | `cargo +1.88 test` passed |
| 32-bit | the tests passed on `i686-unknown-linux-musl` |
| Fuzzing | `cargo +nightly fuzz run device_tree_blob_walk` for 30 seconds: 21,132 runs, no crash |
| Stack frames | `stack-check/frames` passed on both targets; the three whole-tree lookups showed 2,448 to 2,496 bytes and the three small-stack lookups 544 to 624 |
| The README example | compiled as a `main` in a scratch crate with a git dependency on the tag, with the fixture copied beside it, and its assertions held |
| Its own programs | two programs: a dump of the riscv64 `virt` tree, a too-small output slice, five truncations, a bad magic number, the three `MissingCellCounts` modes on an aarch64 tree, a buffer longer than the blob, the constants, `/chosen`, name lookups and a Peripheral Component Interconnect (PCI) host bridge's windows; every answer matched the documentation |
| Files read beyond README and rustdoc | `CHANGELOG.md`, `Cargo.toml`, `fuzz/README.md`, `stack-check/frames` and `stack-check/known-large` (the first lines, once the README named `stack-check/frames`), and listings of the tree and of `tests/fixtures/` |
| Installed by the stranger | nothing: Kani 0.68.0, cargo-fuzz, the nightly toolchains, 1.88 and every target were already present, so the run did not test the install path |

The fixture's `ns16550a` universal asynchronous receiver-transmitter (UART), the `virtio,mmio` count of 8, the `ReadOptions` setter and the error
offsets all came out as the rustdoc says.

## Questions, from its write-up

1. A passing `cargo kani` printed about 4,000 lines that begin `aborting path on assume(false)`.
   The README names two warnings and the `unreachable code` check results. Are these lines
   expected?
2. `patch` printed `Hunk #1 succeeded at 166 (offset 20 lines)` for a falsification patch. Did the
   patch apply to the right place?
3. The README's Using it section pins `v0.1.0-pre.4` and the tag under test is `v0.1.0-pre.7`.
   Which tag does a stranger take?
4. The README's BUGS names `stack-check/frames` and does not say how to run it, which toolchain it
   needs or where from.
5. `Node`'s rustdoc says none of its methods fails, and `register_regions` returns a `Result` that
   the README says can be `BufferTooSmall`. Which is it?
6. `{:?}` of a register lookup printed `BusAddress(150994944)`, a decimal number, where the tree
   and a datasheet say `0x9000000`.

## Findings, and what changed

1. The README listed two harmless Kani warnings and did not say that a passing run prints about
   4,000 `aborting path on assume(false)` lines. It now says so and says what ends a harness.
2. The README did not say that `patch` may report an offset. It now says the patch applied.
3. The Using it section pinned `v0.1.0-pre.4`. It pins `v0.1.0-pre.7`.
4. The BUGS line about `stack-check/frames` did not say how to run it. It now says to run it from
   the repository root and points to the script's header for its toolchain and targets.
5. `Node`'s rustdoc said none of its methods fails. It now says that no walk meets a malformed
   token, and that a method returning a `Result` fails only on the shape of a value it reads or on
   a full output slice.
6. `Debug` printed an address in decimal. That is a visible change to output, so it is
   [issue 35](https://github.com/partsfoundry/device_tree_blob/issues/35) for the maintainers, not
   a documentation fix here.
