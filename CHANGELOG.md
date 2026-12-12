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
- `BusAddress`, `BusRegion`, `Region` and `PciRange` print their addresses and lengths in
  hexadecimal under `Debug`, as the tree and the datasheet write them, so a logged region reads
  against either without a conversion. `{:#?}` still prints one field per line.
  `tests/interface.rs` pins the output.
- `Property` reads its value as a typed value: `to_u32`, `to_u64`, `to_str`, `to_str_list` and
  `to_cells`, each refusing a value of the wrong shape at its own offset. `tests/typed_values.rs`
  reads every reader from the fixtures and pins each refusal.
- `Node` reads its own property by name as a typed value: `property_u32`, `property_u64`,
  `property_str`, `property_str_list` and `property_cells`. Each answers `Ok(None)` for an absent
  property and refuses a malformed value as the `Property` reader of the same type does.
  `Node::property` and the `node_property` lookups still return the raw bytes.
  `tests/typed_reads_by_name.rs` reads each one absent, well formed and malformed.
- Names: the five `Property` readers (`to_u32`, `to_u64`, `to_str`, `to_str_list`, `to_cells`)
  are ratified; `to_` rather than `as_`, since each checks the value and returns a `Result`, as
  `CStr::to_str` does. Still provisional: `Node::property_u32`, `property_u64`, `property_str`,
  `property_str_list`, `property_cells`, and the iterator types `Cells` and `StringList`.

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
