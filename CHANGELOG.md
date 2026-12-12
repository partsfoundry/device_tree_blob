# Changelog

Dates are UTC. One line per release, what changed and why, so a reader of the diff has the
sentence beside it.

## Unreleased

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
  `#interrupt-cells`, and an `interrupt-parent` that is not one cell or names no node are
  `ErrorKind::BadValue` at the value that refuses.
  `tests/interrupts.rs` pins the QEMU platform-level interrupt controller (PLIC) and generic
  interrupt controller (GIC) trees and the VisionFive 2 tree, and the harness
  `interrupt_specifiers_stay_inside_their_value` proves the split.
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
