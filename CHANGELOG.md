# Changelog

Dates are UTC. One line per release, what changed and why, so a reader of the diff has the
sentence beside it.

## Unreleased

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
  each refusal by kind and offset on hand-built trees. The iterator type names
  (`MemoryReservations`, `MemoryRegions`, `ReservedMemoryRegions`, `NodeRegisterRegions`,
  `RegisterRegions`) are provisional until the names round.
- A refused `reg` ends `memory_regions`, `reserved_memory_regions` and `node_register_regions`.
  Before, each went on to a later memory node, `/reserved-memory` child or second `reg` of the
  node, so a caller that skipped the `Err` read a partial answer as the whole one.
- The Kani proof of the `reg` pair decoder follows the whole walk of a value of up to 16 bytes, and
  checks more. Each item is a whole pair inside the value, past the one before. A region it hands
  out is nonempty and does not wrap, and nothing follows a refusal. The 0.1.0 proof took 24 bytes
  but stopped after two regions; the whole walk over 24 bytes runs the model checker out of memory.
- `BusAddress`, `BusRegion`, `Region` and `PciRange` print their addresses and lengths in
  hexadecimal under `Debug`, as the tree and the datasheet write them, so a logged region reads
  against either without a conversion. `{:#?}` still prints one field per line.
  `tests/interface.rs` pins the output.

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
