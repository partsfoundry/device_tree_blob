# Stranger run, 2026-12-01

The first run of this repository's stranger test. This page records what the stranger did, what
it found, and what the README, the rustdoc and the crate now say as a result.

## How it was run

- A fresh agent session. Its instructions said that any project-instruction or memory text in its
  context concerned other projects and that it should ignore that text.
- Its working directory held a fresh clone of `main` from GitHub at `be5978d`. Its instructions
  confined it to that directory and the scratch crate it wrote, and forbade reading anything else.
- The operator withheld the answer key by deleting `docs/stranger-test.md` and committing the
  deletion in the clone.
- Its guides were the README and the rustdoc (from `cargo doc`), and it had to report as a finding
  every other file it read. It opened no source file.
- Task text, in short: get the crate building and its tests and proofs passing from the README;
  then, in a separate crate with a path dependency on the clone, write a program that exercises
  what the docs claim; then write up what the crate is. It was also told to say whenever it
  guessed and to write down every question it would have asked a person.
- Every cargo and Kani command ran under a 12 GiB memory cap, one at a time.

## Result

| Measure | Outcome |
|---|---|
| Tests | passed: 91 tests and 31 doctests |
| Bare metal | `cargo build --lib --target <target>` passed for `x86_64-unknown-none`, `aarch64-unknown-none-softfloat` and `riscv64imac-unknown-none-elf` |
| Documentation | `cargo doc --no-deps` built with no warnings |
| Proofs | passed: `cargo kani`, 11 of 11 harnesses, in 15 minutes 21 seconds at 7.8 GiB of peak memory, against the README's nine harnesses, 6.5 minutes and 6.7 GiB |
| Falsifications | nine patches applied, each turned its harness red and exited 1, and each reverted cleanly; `be32_is_total` printed the failed check `attempt to add with overflow`. The two slow token harnesses were not run against their patches; all eleven patches applied with `--dry-run` |
| Minimum Rust version | 1.88 passed `cargo test`; 1.87 was refused by `rust-version` |
| 32-bit | the tests passed on `i686-unknown-linux-musl` |
| Fuzzing | `cargo +nightly fuzz run device_tree_blob_walk` for 30 seconds: 69,859 runs, no crash |
| Its own program | about 140 checks of the documented refusals, offsets, name and `compatible` matching, cell widths, `/chosen`, `/reserved-memory`, `find_node`, iteration and `from_pointer` |
| Files read beyond README and rustdoc | `fuzz/README.md`, the fixture `tests/fixtures/qemu-riscv64-virt.dts`, and listings of `falsifications/`, `fuzz/` and `tests/fixtures/` |
| Installed by the stranger | nothing: Kani 0.68.0, cargo-fuzz, nightly, 1.88 and every target were already present, so the run did not test the install path |

Kani printed two warnings and still reported success: `use of an unstable feature`
(`#![feature(register_tool)]`), and `Found the following unsupported constructs: caller_location
(1), foreign function (1)`. The README's "lines about unreachable code" are not warnings: they are
check results described as `unreachable code`, each with `Status: SUCCESS`.

## Questions, from its write-up

1. The README says 9 harnesses, 6.5 minutes and 6.7 GiB, but `cargo kani` runs 11 and took 15
   minutes and 7.8 GiB. Which numbers are current, and is 12 GiB the right memory budget?
2. When no ancestor declares `#address-cells` or `#size-cells`, is 2 and 1 the intended default?
   The README sentence about a silent tree suggests the crate differs from the specification
   there, and it does not.
3. Should the crate accept a blob whose empty strings block ends exactly at `totalsize`, as
   libfdt probably does?
4. Are the regions the register lookups return meant to be CPU physical addresses? `ranges` is not
   applied.
5. Should `initial_ramdisk` report an end below its start, or a missing end, as an error rather
   than `None`?
6. Is there a minimum header version? The crate accepts versions 0 to 2.
7. How is the fuzz target run? The main README does not say, and the `corpus/<target>` path in
   `fuzz/README.md` is wrong from the repository root.
8. Why does `from_pointer` being `unsafe` keep weekly fuzzing off, when the target fuzzes
   `from_bytes`?
9. Is the BUGS line about 32-bit still true? The tests pass on `i686-unknown-linux-musl`.

## Findings, and what changed

1. The proof section gave the figures of a nine-harness run. It now gives eleven harnesses, about
   15 minutes and 7.8 GiB with a 12 GiB budget, which harnesses take the time, and the last line
   `Complete - 11 ...`.
2. "What the proofs cover" left out `a_header_refusal_names_a_header_field` and
   `a_token_refusal_names_its_token`. It lists both now.
3. The README said cell widths do not follow the specification's default of 2 and 1. A tree silent
   to the root does use 2 and 1; the difference from the specification is the inheritance through
   a silent parent. The README now says both, and that `reserved_memory_regions` falls back to 2
   and 2, which BUGS lists.
4. `from_bytes` refused a tree with no properties, whose empty strings block starts at
   `totalsize`, as `Truncated` at byte 12. libfdt's `fdt_check_header` accepts an offset equal to
   `totalsize`. The crate now accepts it and refuses an offset past the end at byte 12; a test
   pins both, and the CHANGELOG says so.
5. The rustdoc called a `Region` physical memory, but register lookups do not apply `ranges`. Its
   rustdoc and the README now say a register lookup gives the address as the parent bus sees it.
6. `initial_ramdisk` answers `Ok(None)` when one property is missing or the end is not above the
   start. Its rustdoc and the README now say so, and BUGS lists it as not refused.
7. `boot_arguments` ends the value at its first zero byte. Its rustdoc and the README say so.
8. The README said "versions up to 17" with no lower bound. It now says the crate refuses no
   lower version and how it reads an older blob; `from_bytes`'s rustdoc says the same.
9. Cell counts of 0 give no regions and no error, and a `status` of `okay` without its terminator
   leaves a memory node out. The README now says both.
10. The README did not say how to run the fuzz target or why weekly fuzzing is off. Its Fuzzing
    section now names nightly and cargo-fuzz, points to `fuzz/README.md`, and says the shared
    workflows fuzz weekly only a crate with no `unsafe` code.
11. `fuzz/README.md` used `corpus/<target>` from the repository root and assumed `$TMPDIR`. It now
    uses `fuzz/corpus/<target>` and `mktemp -d`, with a time limit, and its description of the
    cell-count stacks gives their real size, `MAXIMUM_DEPTH + 1` entries.
12. BUGS said nobody had built a 32-bit target. It now says no continuous integration job runs on
    one and the tests pass on `i686-unknown-linux-musl` by hand.
13. The README example used a path relative to the repository and a hidden-line `# Ok` that does
    not compile when pasted. It is now a whole `main` that returns `Result`, and the README says
    where `include_bytes!` looks for the file.
