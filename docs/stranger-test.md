# The stranger cadence

The release's whole claim is that a stranger, given this repository and nothing else, can build
the crate and run its proofs from the README alone. A real agent runs that check on a
cadence, and the weekly `stranger cadence` job fails when the
last run is past 28 days.

What a run is:

1. Clone the repository fresh.
2. Follow the README and nothing else: build, test, and run the proofs.
   The README must name the build and test commands (with any feature a test target needs), the
   bare-metal build with `rustup target add`, the Kani install before the first `cargo kani`, how
   long the proofs take and how to run one harness, what a passing run prints that looks alarming,
   how to run and revert one falsification patch, and how to check the minimum Rust version.
   Each one it lacks is a finding.
3. Note every place the README lied, omitted, or assumed. Those are findings against the README,
   not against the stranger.
4. Record the date on the line below.

Last run: 2026-12-01

Result of that run: the stranger passed 91 tests and 31 doctests, built the crate for the three
bare-metal targets and at Rust 1.88, proved all eleven Kani harnesses in about 15 minutes at 7.8
GiB of peak memory, turned nine harnesses red with their falsification patches and reverted them,
ran the tests on a 32-bit target and the fuzz target for 30 seconds, and made about 140 checks of
its own against the documentation, without reading any source file. Kani, the toolchains, the
targets and cargo-fuzz were already present, so the run did not show whether an install from the
README works. It found one wrong answer from the crate: `from_bytes` refused a tree with no properties. It
found twelve gaps in the README, the rustdoc and `fuzz/README.md`, among them proof figures from
an older run and a wrong sentence about cell widths. The change that recorded the run fixed the
refusal and all twelve gaps. The full record is in
[the run appendix](stranger-test-run-2026-12-01.md).
