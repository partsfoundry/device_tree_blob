# Changelog

Dates are UTC. One line per release, what changed and why, so a reader of the diff has the
sentence beside it.

## Unreleased

- **Breaking:** `PciBusAddressHighCell` becomes `PciAddressHighCell` because the cell holds the
  address space and three attribute bits as well as the bus, device, function and register
  numbers. `PciRange::pci_bus_address_high_cell` becomes `pci_address_high_cell` because it
  follows the type it returns. A caller renames the type and the method, and `PciRange`'s `Debug`
  output names the field `pci_address_high_cell`.

## 0.2.0 - 2026-12-13

- **Breaking:** the five region lookups return iterators instead of filling a caller's slice.
  `memory_reservations`, `memory_regions`, `reserved_memory_regions`, `node_register_regions` and
  `Node::register_regions` keep their names and take no output slice. Each hands out a `Region`,
  or a `BusRegion` for a register lookup, or the `Error` that refused the value it came from, and
  that refusal is the last item. A caller needs no array sized to a guess, and a caller that wants
  one region reads one region. fdt's `FdtNode::reg` and `Fdt::memory_reservations` and dtoolkit's
  `Fdt::memory_reservations` answer the same way. `ErrorKind::BufferTooSmall` now comes only from
  `node_properties`. `node_register_regions` borrows its name for as long as the iterator lives, so
  it takes `&(impl AsRef<[u8]> + ?Sized)`: a `&str`, a `&[u8]` or a byte literal passes as before,
  and a caller passes an owned `String` or `Vec<u8>` by reference. To migrate:
  - `tree.memory_reservations(&mut out)?` becomes `for region in tree.memory_reservations() { let
    region = region?; ... }`, or `tree.memory_reservations().collect::<Result<Vec<_>, _>>()?` with
    an allocator.
  - `tree.memory_regions(&mut out)?` becomes `for region in tree.memory_regions() { let region =
    region?; ... }`.
  - `tree.reserved_memory_regions(&mut out)?` becomes `for region in
    tree.reserved_memory_regions() { let region = region?; ... }`.
  - `tree.node_register_regions(name, &mut out)?` becomes `for region in
    tree.node_register_regions(name) { let region = region?; ... }`.
  - `node.register_regions(&mut out)?` becomes `for region in node.register_regions() { let
    region = region?; ... }`.
  `tests/iterators.rs` holds the lookup by name to the node's own `reg` on every fixture, and pins
  each refusal by kind and offset on hand-built trees.
- The Kani proof of the `reg` pair decoder follows the whole walk of a value of up to 16 bytes, and
  checks more. Each item is a whole pair inside the value, past the one before. A region it hands
  out is nonempty and does not wrap, and nothing follows a refusal. The 0.1.0 proof took 24 bytes
  but stopped after two regions; the whole walk over 24 bytes runs the model checker out of memory.
- `Node::register_regions`, `Node::translate_to_root`, `Node::interrupt_parent` and the
  Peripheral Component Interconnect (PCI) functions that read a node's parent skip the walk from
  the root for a node up to eight levels deep, where 0.1.1 skipped it only two or three levels
  deep. A node qualifies when it was found through its ancestors, as `find_node`, `children`,
  `nodes` and `find_compatible` find it. On the JH7110 node `usb@0`, four levels deep,
  `register_regions` drops from 5,757 to 344 nanoseconds. A `Node` is 16 bytes larger. Deeper
  nodes still walk.

## 0.1.1 - 2026-12-13

- `DeviceTreeBlob::aliases` lists every alias in `/aliases`, in blob order, each an `Alias` with
  `name()` and `path()`. `path()` reads the value as `alias_path` does, so a malformed value is
  `ErrorKind::BadValue` at that alias and the aliases after it are still listed. A tree with no
  `/aliases` lists none.
- `Node::register_regions`, `Node::translate_to_root`, `Node::interrupt_parent` and the
  Peripheral Component Interconnect (PCI) functions that read a node's parent no longer walk the
  tree from the root for a node two or three levels deep, however it was found. On the JH7110 serial
  port `register_regions` drops from 4,038 to 226 nanoseconds. Deeper nodes still walk (#87).

- `DeviceTreeBlob::stdout` returns the console that `/chosen`'s `stdout-path` names, as a
  `Stdout` with `node()` and `options()`. The part before the first `:` is a device path, read by
  `find_device_path`, and `options()` is the bytes after the `:`, or `None` when the value has no
  `:`. When `/chosen` has no `stdout-path`, it reads the older `linux,stdout-path`, as FreeBSD
  does. A value with no terminating zero byte, an empty device path or a zero byte before its end is
  `ErrorKind::BadValue`. A well-formed value that names no node is `ErrorKind::NotFound`, at the
  value. `tests/stdout.rs` covers the QEMU fixtures, the VisionFive 2 fixture and hand-built values.
- `Node::interrupts` yields a node's `interrupts` or `interrupts-extended` one specifier at a
  time, each an `Interrupt` with the interrupt parent node it belongs to
  (`Interrupt::interrupt_parent`) and the cells that parent's `#interrupt-cells` gives it
  (`Interrupt::specifier`). `interrupts-extended` wins when both are present and pairs each
  entry's handle with its own parent's width, as the specification's section 2.4.1 says.
- A plain `interrupts` belongs to the node's own `interrupt-parent`. Without one, the
  devicetree parent is the interrupt parent when it has `#interrupt-cells`, and otherwise the
  search goes on up from it, as section 2.4.1 says. The call refuses an `interrupt-parent` that
  names a node without `#interrupt-cells`, where Linux and FreeBSD search on from it.
- A value that is not a whole number of specifiers, a missing or out-of-range
  `#interrupt-cells`, and an `interrupt-parent` that is not one cell are `ErrorKind::BadValue` at
  the value that refuses.
  `tests/interrupts.rs` pins the QEMU platform-level interrupt controller (PLIC) and generic
  interrupt controller (GIC) trees and the VisionFive 2 tree, and the harness
  `interrupt_specifiers_stay_inside_their_value` proves the split.
- New: `Node::interrupt_map` iterates a nexus node's `interrupt-map`, each entry's child unit
  address, child specifier, interrupt parent, parent unit address and parent specifier. Each
  entry's width comes from the nexus's own two counts and its parent's two.
  `Node::find_interrupt_map_entry` applies `interrupt-map-mask` (all ones when absent) to a
  child unit address and specifier and answers the first entry that matches. A truncated entry and a count outside its range are `ErrorKind::BadValue`, and a parent
  phandle that names no node is `ErrorKind::NotFound`.
  Both calls decode the whole map before they answer and refuse one that does not decode whole,
  because a misread entry width shows only in the entries after it.
  `tests/interrupt_map.rs` pins both QEMU Peripheral Component Interconnect (PCI) host bridges,
  the JH7110's map, and the malformed entries, and
  `interrupt_map_entries_stay_inside_their_value` proves the entry arithmetic.
- New: `ErrorKind::NotFound` means a well-formed reference names no node, reported at the offset of
  the value that refers. An `interrupt-parent`, an `interrupts-extended` entry or an `interrupt-map`
  entry whose handle is the `phandle` of no node is `NotFound`, where a malformed one stays
  `BadValue`.
- `DeviceTreeBlob::cpus` walks `/cpus` and yields each CPU node, the child that says
  `device_type = "cpu"` as the specification requires. `Cpu::hardware_ids` reads its
  `reg` as one or more hardware identifiers (IDs) under `/cpus`'s `#address-cells`.
  `Cpu::status` and `Cpu::enable_method` read how the firmware marks and starts a core.
  `Cpu::timebase_frequency_hertz` and `Cpu::clock_frequency_hertz` read the node's own value, or
  `/cpus`'s where the node declares none.
  `tests/cpus.rs` pins the four-core QEMU aarch64 fixture, the QEMU riscv64 fixture and the
  `VisionFive` 2 board fixture, the disabled core among them, and hand-built trees for the frequency
  fallback and the cell-count modes.
- `alias_path` reads the path an alias in `/aliases` names. `find_device_path` finds the node a
  device path names: a path from the root, or an alias optionally followed by `/` and nodes below
  it, as section 3.3 of the Devicetree Specification tells a client program to read one. An alias
  value that is not one path from the root, ending in a zero byte, is `ErrorKind::BadValue` at the
  value, from both. `find_node` still takes paths from the root and resolves no alias.
- `DeviceTreeBlob::find_pointer_handle` returns the node whose `phandle`, or legacy
  `linux,phandle`, is the handle, as libfdt's `fdt_node_offset_by_phandle` does. The legacy
  `linux,phandle` counts only when the node has no `phandle` of exactly one cell, as libfdt's
  `fdt_get_phandle` reads it, so a node with `phandle = <1>` and `linux,phandle = <2>` is found by
  1 and not by 2. A driver that
  follows `clocks = <&crg 15>` reads the provider node itself, then as many of its properties as
  it needs. `pointer_handle_property` is now that lookup then `Node::property`. Handle 0 and
  0xffff_ffff name no node, as libfdt's `fdt_node_offset_by_phandle` treats them. `tests/pointer_handle.rs`
  covers the fixture's handles, an absent one, both legacy and invalid ones, and the two calls
  agreeing.
- `pointer_handle_property` answers differently from 0.1.0 in three cases, each a fix toward
  libfdt. A root that carries a handle is now found, where 0.1.0 skipped it. Handles 0 and
  0xffff_ffff now find nothing, where 0.1.0 matched a node that declared them. When two nodes carry
  the same handle, the outer one, first in pre-order, now wins, where 0.1.0 returned the inner one.
- Every lookup that takes a node name, a path or a `compatible` entry takes `impl AsRef<[u8]>`,
  so a `&str` reads as well as a `&[u8]`. That covers `find_node`, `find_compatible`,
  `compatible_nodes`, `node_property`, `node_property_inherited`, `node_property_compatible`,
  `parent_property_compatible`, `node_properties`, `node_register_regions`,
  `pointer_handle_property` and `Node::property`. Calls that pass bytes, a byte literal or a
  `&[u8]` compile unchanged. A call that relied on deref coercion from a type with no
  `AsRef<[u8]>` impl, or that names one of these functions as a function pointer, needs
  `.as_ref()` or `&x[..]`.
  `tests/by_str.rs` checks both forms against each other over all three fixtures, for every node,
  property name and `compatible` entry they hold.
- The README and the doc examples pass a `&str` where one reads better.
- A benchmark crate under `benchmarks/`, outside the published package and with no dependency
  beyond this crate, times `from_bytes`, `find_node`, `node_property`, `Node::property`,
  `pointer_handle_property` and both register lookups on the three fixtures and on a generated
  8,257-node tree. The README states the numbers and the machine class, and the docs say that a
  `Node` in hand starts at its own properties instead of searching from the root.
- The README and the crate documentation state the scope: writing, editing, overlays and an owned
  tree are out of scope, and `dtoolkit` and `vm-fdt` cover them.
- New: `DeviceTreeBlob::from_pointer_with_options` reads a blob behind a pointer with a caller's
  `ReadOptions`, whose `maximum_total_size_bytes` is the largest `totalsize` to believe. The cap
  used to be the constant 2 MiB, and that constant is now the default. A tree with many overlays
  applied, larger than that, reads without a copy into a slice, and a caller wanting a tighter
  bound sets one. A cap above `isize::MAX` reads as `isize::MAX`, so a corrupt `totalsize` on a
  32-bit target never reaches `from_raw_parts`. The options also carry the missing-cell-counts mode
  into the tree read.
- `BusAddress`, `BusRegion`, `Region` and `PciRange` print their addresses and lengths in
  hexadecimal under `Debug`, as the tree and the datasheet write them, so a logged region reads
  against either without a conversion. `{:#?}` still prints one field per line.
  `tests/interface.rs` pins the output.
- `Error` prints its byte `offset`, and `ErrorKind::BadMagic` and `BadToken` print `found` and
  `token`, in hexadecimal under `Debug`, as `Display` already does, so a logged error reads the
  same either way. `tests/interface.rs` pins the output.
- `Property` reads its value as a typed value: `to_u32`, `to_u64`, `to_str`, `to_str_list` and
  `to_cells`, each refusing a value of the wrong shape at its own offset. `tests/typed_values.rs`
  reads every reader from the fixtures and pins each refusal.
- `Node` reads its own property by name as a typed value: `property_u32`, `property_u64`,
  `property_str`, `property_str_list` and `property_cells`. Each answers `Ok(None)` for an absent
  property and refuses a malformed value as the `Property` reader of the same type does.
  `Node::property` and the `node_property` lookups still return the raw bytes.
  `tests/typed_reads_by_name.rs` reads each one absent, well formed and malformed.

## 0.1.0

- First version. A flattened device tree parser for the format of chapter 5 of the Devicetree
  Specification (release 0.4), version 17, that needs no allocator and has no dependencies. It reads
  the blob as untrusted input. `from_bytes` checks the header as strictly as libfdt's
  `fdt_check_header`, walks the reservation block and the whole structure block once, and refuses a
  blob that is not one tree. A lookup afterwards fails only on the shape of the value it reads or a
  full output slice. Every failure is an `Error`, a kind and a byte offset, never a panic.
- `root`, `nodes`, `find_node`, `find_compatible` and `compatible_nodes` hand out a `Node`, which
  walks its children and properties and reads one property.
- `memory_regions`, `reserved_memory_regions` and `initial_ramdisk` answer a `Region`, an address
  range in the root's address space. A node's own `reg` is a `BusRegion`, an address on the bus the
  node sits on, and `Node::translate_to_root` follows every `ranges` above it to a `Region`.
- `Node::pci_host_bridge_ranges` decodes a Peripheral Component Interconnect (PCI) host bridge's
  `ranges` into `PciRange` windows.
- `MissingCellCounts` says how to read a node that declares no `#address-cells` or `#size-cells`,
  chosen through `ReadOptions` and `DeviceTreeBlob::from_bytes_with_options`. `from_bytes` reads
  `MissingCellCounts::Strict`, which refuses with `ErrorKind::AmbiguousCellCounts` where the
  specification and the readers that inherit counts disagree.
- Kani harnesses prove the cursor arithmetic, each with a patch that makes it fail, and a fuzz
  target feeds arbitrary bytes through `from_bytes` and every lookup.

## BUGS

- The template's lag check guards the CI pin, not this file; a change that matters to a user of
  the crate belongs in a release line here.
