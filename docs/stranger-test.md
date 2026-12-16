# The stranger cadence

The release's whole claim is that a stranger, given this repository and nothing else, can build
the crate and run its proofs from the README alone. A real agent runs that check on a
cadence, and the weekly `stranger cadence` job fails when the
last run is past 28 days.

What a run is:

1. Clone the repository fresh.
2. Follow the README and nothing else: build, test, and run the proofs.
   The README must name the build and test commands (with any feature a test target needs), the
   bare-metal build with `rustup target add`, and the Kani install before the first `cargo kani`.
   It must also say how long the proofs take and how to run one harness, what a passing run prints
   that looks alarming, how to run and revert one falsification patch, and how to check the
   minimum Rust version. Each one it lacks is a finding.
3. Note every place the README lied, omitted, or assumed. Those are findings against the README,
   not against the stranger.
4. Record the date on the line below.

Last run: 2026-12-10

Result of that run: the stranger passed 148 tests and 54 doctests, and built the crate for the four
bare-metal targets, at Rust 1.88 and on a 32-bit target. The stranger proved all fourteen Kani
harnesses in 17 minutes, turned all fourteen red with their falsification patches and reverted
them, ran the fuzz target for 30 seconds, and ran `stack-check/frames`. It wrote two programs
against the README and the rustdoc alone. It read no source file of the crate. It found five gaps in the README and the
rustdoc and one suggestion that needs code. The change that recorded the run fixed the five and
filed the sixth as [issue 35](https://github.com/partsfoundry/device_tree_blob/issues/35). The full
record is in [the run appendix](stranger-test-run-2026-12-10.md).
