# device_tree_blob

[![crates.io](https://img.shields.io/crates/v/device_tree_blob.svg)](https://crates.io/crates/device_tree_blob)
[![docs.rs](https://img.shields.io/docsrs/device_tree_blob)](https://docs.rs/device_tree_blob)
[![check](https://github.com/partsfoundry/device_tree_blob/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/partsfoundry/device_tree_blob/actions/workflows/ci.yml?query=branch%3Amain)
[![proofs](https://github.com/partsfoundry/device_tree_blob/actions/workflows/proofs.yml/badge.svg?branch=main)](https://github.com/partsfoundry/device_tree_blob/actions/workflows/proofs.yml?query=branch%3Amain)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/partsfoundry/device_tree_blob#license)
[![minimum Rust version](https://img.shields.io/badge/rust-1.88%2B-blue.svg)](https://github.com/partsfoundry/device_tree_blob/blob/main/Cargo.toml)

A flattened device tree parser: bytes in, memory regions, register regions and property values out.
The device tree blob is the machine describing itself, handed over by firmware (a bootloader, a Unified Extensible Firmware
Interface (UEFI) loader or QEMU). The crate reads it as untrusted input. It checks every offset and bounds every
walk, and a malformed blob is an `Error`, never a panic. It is `no_std`, has no allocator and no
dependencies, and reads the flattened format of chapter 5 of the Devicetree Specification
(release 0.4), version 17. It checks the header at least as strictly as libfdt's `fdt_check_header`
and dtoolkit do. It refuses a version below 17 or below the blob's own last compatible version. It
also refuses blocks that start inside the header, sit off their alignment, run out of the
specification's order or overlap.

## EXAMPLES

Add the crate to a project:

```sh
cargo add device_tree_blob
```

Then:

```rust
use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob, Error, Region};

fn main() -> Result<(), Error> {
    // A tree dumped from QEMU's riscv64 `virt` machine, kept in this repository at
    // `tests/fixtures/qemu-riscv64-virt.dtb`. Point the path at your own copy.
    let blob = include_bytes!("qemu-riscv64-virt.dtb");
    let tree = DeviceTreeBlob::from_bytes(blob)?;

    let mut ram = [Region::default(); 4];
    let banks = tree.memory_regions(&mut ram)?;
    assert_eq!(&ram[..banks], [Region::new(0x8000_0000, 0x800_0000)]);

    // A device found by what it is. Its `reg` is an address on the bus it sits on.
    let serial = tree.find_compatible("ns16550a").expect("QEMU's UART");
    let mut uart = [BusRegion::default(); 1];
    let found = serial.register_regions(&mut uart)?;
    assert_eq!(&uart[..found], [BusRegion::new(BusAddress::new(0x1000_0000), 0x100)]);

    // Translated through every `ranges` above it, it is a processor physical address.
    assert_eq!(serial.translate_to_root(uart[0])?, Region::new(0x1000_0000, 0x100));

    // Every CPU node, with the hardware ID that names it to the firmware and the clock that
    // times it. On RISC-V the ID is the hart ID.
    let cpu = tree.cpus().next().expect("QEMU writes /cpus");
    assert_eq!(cpu.hardware_ids()?.next(), Some(0));
    assert_eq!(cpu.timebase_frequency_hertz()?, Some(10_000_000));
    // A node named by an alias from `/aliases` (section 3.3), as `/chosen` may name its console.
    assert_eq!(tree.alias_path("serial0")?, Some(&b"/soc/serial@10000000"[..]));
    let console = tree.find_device_path("serial0")?.expect("the alias names the UART");
    assert_eq!(console.name(), serial.name());
    Ok(())
}
```

`include_bytes!` reads a path relative to the source file that names it, so this compiles with the
fixture copied beside that file. The same lookups run as doctests on `memory_regions`,
`find_compatible`, `alias_path`, `find_device_path`, `Node::translate_to_root` and `cpus`.

## What it reads

| To read | Call |
|---|---|
| The memory banks | `memory_regions` |
| The memory reservation block | `memory_reservations` |
| The children of `/reserved-memory` | `reserved_memory_regions` |
| The register regions of a node, by name or of a node in hand (from `find_compatible`, say) | `node_register_regions`, `Node::register_regions` |
| A register region as a processor physical address, through every `ranges` above it | `Node::translate_to_root` |
| The node a pointer handle names, and one property of it | `find_pointer_handle`, `pointer_handle_property` |
| One property of a node | `node_property`, `node_property_inherited`, `node_property_compatible`, `parent_property_compatible`, `node_properties` |
| A property's value as a typed value: one cell, one integer, a string, a string list, or cells | `Property::to_u32`, `Property::to_u64`, `Property::to_str`, `Property::to_str_list`, `Property::to_cells` |
| A node's own property, by name, as a typed value | `Node::property_u32`, `Node::property_u64`, `Node::property_str`, `Node::property_str_list`, `Node::property_cells` |
| The `/chosen` node, and the console its `stdout-path` names | `initial_ramdisk`, `boot_arguments`, `stdout`, then `Stdout::node`, `Stdout::options` |
| The CPU nodes, their hardware identifiers (IDs), `status`, `enable-method` and frequencies | `cpus`, then `Cpu::hardware_ids`, `Cpu::status`, `Cpu::enable_method`, `Cpu::timebase_frequency_hertz`, `Cpu::clock_frequency_hertz` |
| The path an alias names, and the node a device path that starts with one names | `alias_path`, `find_device_path` |
| Any node, by path, by `compatible` or by walking the tree, and its children and properties | `root`, `nodes`, `find_node`, `find_compatible`, `compatible_nodes`, then `Node::children`, `Node::properties`, `Node::property` |
| The windows of a Peripheral Component Interconnect (PCI) host bridge, its `ranges` | `Node::pci_host_bridge_ranges` |
| A node's interrupts and their parents | `Node::interrupts` |
| The interrupts a nexus node maps, its `interrupt-map`, and the parent one maps to | `Node::interrupt_map`, `Node::find_interrupt_map_entry` |

Build a tree with `DeviceTreeBlob::from_bytes`, or with `DeviceTreeBlob::from_pointer` or
`from_pointer_with_options`, the crate's `unsafe` functions, when firmware hands over only an
address.

A lookup that takes a node name, a path or a `compatible` entry takes `impl AsRef<[u8]>`, so a
`&str` reads as well as the bytes: `find_node("/soc/serial")` and `find_node(b"/soc/serial")`
answer alike, and so do `find_compatible("ns16550a")` and `find_compatible(b"ns16550a")`.

A few behaviors a stranger may not expect:

- `from_bytes` walks the reservation block and the whole structure block once. It refuses a blob
  that is not whole: an unknown token, unbalanced nesting, no root or two, a property after its
  node's first child, or a name with no terminator. A lookup on an accepted tree fails only on the
  shape of a value it reads or a full output slice.
- A lookup on the tree walks the structure block from its first token and holds nothing between
  calls. A `Node` in hand remembers where its properties start, so `Node::property` walks from that
  node and not from the root; hold the `Node` from `find_node` or `find_compatible` to read several
  properties of one node. `Node::register_regions` and `Node::translate_to_root` need the cell
  counts and `ranges` above the node: a node two or three levels deep that was found through its
  parent (by `find_node`, `children`, `nodes` or `find_compatible`) knows where its parent begins
  and skips the walk from the root, and a deeper node still walks. The benchmark below measures the
  forms.
- Output goes into a caller's `&mut [Region]` or `&mut [BusRegion]` (or, for `node_properties`, a
  slice of values) and
  the count comes back, because the crate has no allocator. A slice too short is
  `ErrorKind::BufferTooSmall` for all six, never a silent truncation.
- An `Error` carries the kind of fault, `Error::kind`, and the byte offset into the blob where the
  walk stopped, `Error::offset`: the header field, the reservation entry, the token, the value or
  the `reg` pair. Match on the kind; `ErrorKind` and its variants with fields are
  `#[non_exhaustive]`, so a match needs a wildcard arm and `..` in each pattern with fields.
- A node's `#address-cells` and `#size-cells` apply to its children only. The specification
  (section 2.3.5) says they are not inherited and "shall be explicitly defined", so where a parent
  declares none, readers disagree. `DeviceTreeBlob::from_bytes_with_options` takes a `ReadOptions`
  whose `missing_cell_counts` setting, a `MissingCellCounts`, says which way to read. `from_bytes`
  reads `Strict`.

  | Reader | A silent node's children take | Where no node on the path declares |
  |---|---|---|
  | `SpecificationDefaults`: the specification, libfdt's `fdt_address_cells`, the `fdt` crate | 2 and 1 | 2 and 1 |
  | FreeBSD | 2 and 1 for `reg` (`fdt_addrsize_cells`); the nearest declaring ancestor's address count for the parent width of `ranges` (`fdt_parent_addr_cells`, `simplebus_fill_ranges`) | 2 and 1 for `reg`; 2 for the parent width in `fdt_parent_addr_cells`, a failure in `simplebus_fill_ranges` |
  | `Inherited`: Linux's `of_n_addr_cells` | the nearest declaring ancestor's | 1 and 1; 2 and 1 on Scalable Processor Architecture (SPARC) |
  | OpenBSD | the nearest declaring ancestor's | 1 and 1 in `fdt_get_cells`; `EINVAL` in `OF_translate` |
  | NetBSD | 2 and 0, never inherited (`fdtbus_get_addr_cells`, `fdtbus_get_size_cells`) | 2 and 0 |
  | `Strict`, the default | 2 and 1, when the nearest declaring ancestor agrees | 1 for a size count, which the specification and Linux agree on; an address count is refused |

  Under `Strict` a lookup that would need a disputed or undeclared address count fails with
  `ErrorKind::AmbiguousCellCounts` at the silent node, and a lookup elsewhere in the tree still
  answers. A tree whose root declares 2 and 1 reads the same in every mode wherever only the
  root declares. The memory nodes take the root's counts. A root that declares none gives them
  2 and 1 under `SpecificationDefaults` and 1 and 1 under `Inherited`, and `Strict` refuses it.
  A root that declares only an `#address-cells` of 2 reads the same in every mode.
- Cell counts of 0 make every (address, size) pair zero bytes long, so a `reg` under them yields
  no regions and no error.
- `Node::interrupts` prefers `interrupts-extended`, and finds a plain `interrupts`' parent from
  `interrupt-parent` or the nearest ancestor with `#interrupt-cells`. It refuses a named parent
  without `#interrupt-cells` and an empty `interrupts` when no parent is usable. A handle that
  names no node is `ErrorKind::NotFound`.
- Two region types keep two address spaces apart. A `Region` is in the root's address space, the
  processor's physical one: the memory lookups, `initial_ramdisk` and `Node::translate_to_root`
  make one. A register lookup makes a `BusRegion`, whose start is a `BusAddress` on the bus the
  node sits on, which is a physical address only when no bus above it translates.
  `BusAddress::untranslated` takes the number out for a caller who knows the bus does not
  translate.
- `Node::translate_to_root` follows every `ranges` from the node's parent up to the root. An empty
  `ranges` maps one to one; otherwise the first window that holds the whole region maps it, as
  OpenBSD's `fdt_translate_reg` (`sys/dev/ofw/fdt.c`) checks. A bus with no `ranges` is a
  translation barrier, as the specification and Linux's `of_translate_address` read it, and the
  crate refuses the region with `ErrorKind::Untranslatable`, as it refuses the root, which sits on
  no bus. OpenBSD and FreeBSD's `ofw_reg_to_paddr`
  pass such a bus through unchanged; this crate refuses, since a later release can relax the rule
  but not tighten it. A `ranges` whose child addresses are wider than 2 cells, as a PCI host
  bridge's are, is `ErrorKind::BadValue`.
- `Node::pci_host_bridge_ranges` reads a PCI host bridge's `ranges` as the PCI bus binding to the
  Institute of Electrical and Electronics Engineers (IEEE) standard 1275 lays it out. The cell
  counts come from the tree: the bridge's own `#address-cells`, which must be 3, and
  `#size-cells`, and its parent's `#address-cells`. It hands out each window as a `PciRange`, read through accessors, or the
  refusal of its entry, and stops after a refusal. The window's first cell is a
  `PciBusAddressHighCell`, whose `space` is a `PciAddressSpace` and whose `bits` keep every bit.
  `PciRange::parent_bus_address_of` translates a PCI address inside the window, in a constant
  expression. The node must say `device_type = "pci"`, so a `simple-bus` with a `ranges` is refused
  rather than read as a bridge.
- A window's parent bus address is a `BusAddress` on the bus the bridge sits on;
  `Node::translate_to_root` on the bridge takes it to the processor's physical address.
- OpenBSD's `dwpcie` driver (`sys/dev/fdt/dwpcie.c` 1.66) refuses a `ranges` that is empty or
  not a whole number of entries, and so does this crate. An empty `ranges;` means an identity
  mapping, which has no meaning for a PCI child address of three cells, and OpenBSD's `pciecam`
  driver also fails to attach on it. This crate also refuses a bridge whose own
  `#address-cells` is not 3, a first cell with a reserved bit set, a value wider than 64 bits and a
  window that wraps. Linux's `of_pci_range_parser_one` (`drivers/of/address.c`) instead merges
  adjacent windows of one kind and leaves out a partial entry at the end; this crate does neither.
- `cpus` yields every child of `/cpus` that says `device_type = "cpu"`, which the Devicetree
  Specification requires of a CPU node, and not the `cpu-map` node beside them. The name does not
  select one: it leaves out a `cpu@0` with no type, as FreeBSD and OpenBSD do, and yields a
  `PowerPC,970@0` with the type. It yields a core marked `status = "disabled"` too, so a caller
  sees every core the firmware describes and picks the ones to start.
- A CPU node's `reg` is its hardware ID, as many 32-bit cells as `/cpus` gives an address. The
  tree's `MissingCellCounts` mode decides that count where `/cpus` declares none, as it decides
  every other. A CPU node's `timebase-frequency` or `clock-frequency` wins over `/cpus`'s, and
  `/cpus`'s applies where the node declares none.
- `initial_ramdisk` returns `Ok(None)` when either property is missing, or when the end is not
  above the start; only a property of the wrong length is an error. `boot_arguments` returns the
  value up to its first zero byte.
- A `status` value counts as `okay` only with its terminating zero byte, so `memory_regions`
  leaves out a memory node whose `status` is `okay` without one.
- A lookup by name takes the whole name or the name before its unit address: `"serial"` names
  `serial@10000000` and never `serial-bus`. It stops at the first match.
  `find_compatible` is the strict form.
- `find_node` takes a path from the root and resolves no alias, so `find_node("serial0")` is
  `None`. `find_device_path` reads a device path as section 3.3 defines one: a path that does not
  start with `/` begins with an alias name from `/aliases`. On a tree that aliases `serial0` to
  `/soc/serial@10000000`, `find_device_path("serial0")` is that node, and `"serial0/port"`
  continues below it. `alias_path` hands out the path itself. Both refuse an alias value that is
  not one path from the root, ending in a zero byte, with `ErrorKind::BadValue` at the value. An
  alias the tree does not declare is `Ok(None)`.
- `from_bytes` accepts a buffer longer than the blob and trims it to `totalsize`. `from_pointer`
  reads eight bytes through the pointer before it validates anything, then trusts the header's
  length up to `MAXIMUM_TOTAL_SIZE_BYTES`, 2 MiB. `from_pointer_with_options` takes that cap from
  `ReadOptions::maximum_total_size_bytes`, so a known larger tree needs no copy.
- A tree nested deeper than `MAXIMUM_DEPTH` (64) is refused with `ErrorKind::TooDeep`, and a
  `reg` under more than `MAXIMUM_CELLS` (4) cells is `ErrorKind::BadValue`.

## What it does not do

The crate reads a blob and never writes one: writing, editing, overlays and an owned tree are out
of scope. `dtoolkit` edits a blob in place, growing it into the buffer's spare room, without an
allocator, and offers an owned tree and overlays behind its `write` and `overlay` features.
`vm-fdt` writes a new blob with an allocator. A caller with no allocator can add or resize a
property, such as `/chosen`'s `linux,initrd-start`, with `dtoolkit`'s `FdtMut::from_slice` over a
buffer with spare room. That does not add a node. The caller can then read the result back with
this crate.

## What the proofs cover

Kani harnesses in `src/verification.rs` prove the leaf readers and the token step:

- A read at any offset returns a value or `Truncated`, never a panic, and an in-bounds read equals
  the big-endian decode.
- The alignment helper rounds up to a multiple of four, and the cursor skip never wraps, on a 64-bit
  or a 32-bit `usize`.
- One token step is total and advances, so a walk ends.
- A cell value wider than 64 bits is `BadValue`, and the region decoder never writes past its
  output.
- The header checks give a tree or an error for any buffer of up to 64 bytes, and the tree lies
  inside the buffer. An error from them names one of the header's 4-byte fields. A tree they
  return has its blocks after the header, aligned, in the specification's order and apart. The walk that
  `from_bytes` adds after them is a loop over the token step; the model checker runs out of memory
  on that walk whole, so the fuzz target runs it instead.
- An error from the token walk names the offset of the token it refused, never an `FDT_NOP` the
  step skipped before it.
- Each field of a PCI address's first cell reads its own bits, and together the fields rebuild
  the cell.
- A PCI host bridge's `ranges` is accepted exactly when both cell counts lie in 1 to 4 and the
  value is a whole, nonempty number of entries, for any value of up to 48 bytes.
- An interrupt specifier is accepted exactly when the value holds its cells, read big-endian.
- An `interrupt-map` entry's child and parent halves each consume exactly the cells their counts
  declare, or refuse `BadValue` at the entry, and no entry runs past its value.

Each harness has a falsification patch in `falsifications/` that breaks the code under proof and
turns the harness red. The walkers are not proved. The tests in `tests/interrupt_map.rs` and
`tests/hostile.rs` pin the behavior of each lookup on hand-built blobs, and a fuzz target covers
the walkers.

## Building and testing

```sh
cargo test
rustup target add x86_64-unknown-none aarch64-unknown-none-softfloat riscv64imac-unknown-none-elf thumbv7em-none-eabi
cargo build --lib --target x86_64-unknown-none
cargo build --lib --target aarch64-unknown-none-softfloat
cargo build --lib --target riscv64imac-unknown-none-elf
cargo build --lib --target thumbv7em-none-eabi
```

### Running the proofs

Install Kani first: run `cargo install --locked kani-verifier --version 0.68.0`, then `cargo kani
setup`. Setup downloads a model checker and the Rust toolchain Kani pins, so it needs
network access. Then run every harness:

```sh
cargo kani
```

Measured one at a time on an x86_64 Linux machine with Kani 0.68.0, the fifteen harnesses take
about 17 minutes of wall time together. They peak at 8.2 GiB of resident memory; give the run 12 GiB.
Two harnesses take most of that: `a_token_refusal_names_its_token` about 400 seconds and
`a_token_step_is_total_and_moves_forward` about 370. `decode_regions_stays_inside_its_output`
takes about 90 seconds, `interrupt_map_entries_stay_inside_their_value` about 60, and each of the
other twelve takes under 15.

A passing run prints two warnings that mean nothing: `use of an unstable feature` for
`register_tool`, and `Found the following unsupported constructs`. It also prints about 4,000
lines that begin `aborting path on assume(false)`, one for each path the harnesses rule out on
purpose, and a harness that finishes still ends with `VERIFICATION:- SUCCESSFUL`. Kani describes some of the checks it
lists as `unreachable code`; those are check results, and each says `SUCCESS`. The answer
is the last line, `Complete - 15 successfully verified harnesses, 0 failures, 15 total.`
To run one harness, give its full path:

```sh
cargo kani --harness verification::be32_is_total --exact
```

### Running one falsification patch

Apply the patch, confirm the proof fails, then undo it with the same patch reversed:

```sh
patch -p1 --no-backup-if-mismatch < falsifications/verification.be32_is_total.patch
cargo kani --harness verification::be32_is_total --exact
patch -R -p1 --no-backup-if-mismatch < falsifications/verification.be32_is_total.patch
```

`patch` may print `Hunk #1 succeeded at 166 (offset 20 lines)`: the patch applied, a few lines from
where it was cut. The failing run prints `VERIFICATION:- FAILED` and `cargo kani` exits 1.

## Lookup cost

`benchmarks/` times `from_bytes`, `find_node`, `node_property`, `Node::property`,
`pointer_handle_property`, `node_register_regions`, `Node::register_regions` and
`Node::translate_to_root` on the three fixtures and on one large tree built in memory. Run it from the repository root:

```sh
cargo run --release --manifest-path benchmarks/Cargo.toml
```

The large tree is a root, 64 buses and 128 devices under each bus: 8,257 nodes. The target is each
fixture's serial port. The `pointer_handle_property` column reads `compatible` of the first node
that declares a handle and a `compatible`, which is not the serial port, so compare it with the
other columns only on the large tree. The benchmark times the large tree at both the first device and the last, so a lookup that
stops at the node shows its cost beside one that walks the whole tree. The numbers are nanoseconds
per call, the fastest of seven samples, and the fastest of four runs of the whole benchmark. They come from an x86_64 Linux virtual machine with 80 virtual processors, on Intel Xeon
Platinum 8160 hosts at 2.10 gigahertz (GHz). The build was rustc
1.100.1 in release mode, with fat link-time optimization and one code-generation unit.

| Fixture | `from_bytes` | `find_node` | `node_property` | `Node::property` | `pointer_handle_property` | `node_register_regions` | `Node::register_regions` | `Node::translate_to_root` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| qemu-riscv64-virt | 3,405 | 1,210 | 1,630 | 48 | 1,042 | 1,541 | 238 | 95 |
| qemu-aarch64-virt | 6,167 | 2,930 | 3,413 | 46 | 6,393 | 3,677 | 268 | 8 |
| jh7110-starfive-visionfive-2-v1.3b | 33,974 | 4,065 | 4,753 | 11 | 418 | 4,700 | 226 | 103 |
| large, first device | 696,787 | 124 | 136 | 12 | 421 | 276 | 234 | 99 |
| large, last device | 696,787 | 446,786 | 535,709 | 13 | 710,039 | 568,460 | 254 | 116 |

`find_node` and `node_property` stop when they reach the node, so the first device on the large
tree costs 124 and 136 nanoseconds and the last costs 447 and 536 microseconds. `Node::property`
holds the `Node` that `find_node` returned and starts at that node's first property, so it stays
near 10 nanoseconds wherever the node sits: hold the `Node` when reading several properties of one
node. The register forms read the cell counts and `ranges` above the node, which once meant a walk
from the root to the node. A node two or three levels deep that was found through its parent now
knows where that parent begins and skips the walk, and a deeper node still walks (#87).
`Node::register_regions` on the JH7110 serial port fell from 4,038 to 226 nanoseconds, and on the
large tree's last device from 450,065 to 254, where it had cost nearly as much as `find_node`.
`node_register_regions` takes a node name and searches for it, so it keeps its cost.

These are the fastest of four runs on a loaded host. Absolute times move with the host, the toolchain and the build, so
compare rows within one run rather than across machines.

## Using it

Add it with `cargo add device_tree_blob`, or name it in `Cargo.toml`:

```toml
[dependencies]
device_tree_blob = "0.1"
```

`CHANGELOG.md` says what each release changed, and a release that breaks the interface says how
to move.

## Fuzzing

The repository holds one fuzz target, `fuzz/fuzz_targets/device_tree_blob_walk.rs`, which feeds
arbitrary bytes through `from_bytes` and every lookup. `.github/workflows/fuzz.yml` runs it for five
minutes every Tuesday at 06:45 UTC and on dispatch, and a crash, hang, out-of-memory or leak turns
the run red. Its crash inputs are public. The crate's `unsafe` items, `from_pointer` and
`from_pointer_with_options`, are `unsafe fn`s that only `unsafe` code can call, and the target
holds no `unsafe`. So every path the target runs is safe code, and a crash is a panic or a hang.
To run it by hand you need a nightly toolchain and cargo-fuzz; `fuzz/README.md` gives the commands.

## BUGS

- `from_pointer` and `from_pointer_with_options` read eight bytes through a raw pointer before they
  validate anything. They are the crate's `unsafe` functions, and the caller must hand each a
  pointer to a blob.
- Continuous integration builds the crate for a 32-bit target, `thumbv7em-none-eabi`, but runs no
  tests there. Kani proves the cursor arithmetic for a 32-bit `usize`, and the tests pass on
  `i686-unknown-linux-musl` when run by hand.
- A node deeper than three levels still walks from the root for its ancestry, so
  `Node::register_regions`, `Node::translate_to_root` and `Node::interrupt_parent` cost more the
  farther it sits in the tree. Fixing that needs either a caller buffer, as `fdt-rs` uses, or more
  than four bytes per `Node`. Issue #87 tracks it.
- The walkers are not proved.
- `DeviceTreeBlob::node_register_regions`, `memory_regions` and `reserved_memory_regions` keep a
  stack frame of about 2,500 bytes in a `no_std` build, because they track each open node's cell
  counts in arrays of one slot per depth. These three fit a 4 KiB stack with little to spare. Every
  other lookup stays under 1 KiB, and `stack-check/frames` checks it. Run it from the repository
  root; its header lists the nightly toolchain with `llvm-tools` and the two bare-metal targets
  that it needs.
- `initial_ramdisk` does not refuse an end below the start or a start with no end; it answers
  `Ok(None)`.
- `Node::translate_to_root` does not read a PCI bus's `ranges`, whose child addresses carry a
  first cell of flags, and does not read `dma-ranges`.
- `Node::find_interrupt_map_entry` answers the first entry whose masked child cells match, and
  it does not check the parent's `status`, which Linux's `of_irq_parse_raw` does. It reads one
  nexus; a map that chains through another nexus needs the lookup again at `interrupt_parent()`.
- `Node::interrupt_map` refuses a map that does not decode whole. It cannot tell a map written
  with the wrong entry width when the misread entries happen to end on the value's last cell and
  every handle they read names a node. The known case is an `interrupt-controller` whose
  `interrupt-map` leaves out its parent's unit address, as the Layerscape external interrupt
  controllers do against a version 3 generic interrupt controller that declares
  `#address-cells = <2>`. Linux does not
  read those maps generically: `of_irq_parse_raw` stops at the compatibles listed in
  `of_irq_imap_abusers`, and their own driver reads the map with fixed widths.

## Minimum Rust version

Rust 1.88. To check it, install the toolchain and run the tests with `+1.88`:

```sh
rustup toolchain install 1.88 --profile minimal
cargo +1.88 test
```

## License

Licensed under either of MIT (LICENSE-MIT) or Apache-2.0 (LICENSE-APACHE), at your option.
