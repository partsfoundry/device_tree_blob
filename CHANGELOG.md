# Changelog

Dates are UTC. One line per release, what changed and why, so a reader of the diff has the
sentence beside it.

## 0.1.0-pre.7

- `Node::translate_to_root`, `Node::register_regions` and `Node::pci_host_bridge_ranges` no longer
  keep per-depth arrays of what each ancestor declares. In a `no_std` build for aarch64 and riscv64
  their stack frames fall from 8,864, 6,112 and 2,416 bytes to 624, 560 and 544, so a kernel thread
  with a 4 KiB stack can call them. The answers and the refusals, with their offsets, stay the
  same, and no public item changes. `stack-check/frames` measures every frame and fails above
  1 KiB. `node_register_regions`, `memory_regions` and `reserved_memory_regions` stay near 2,500
  bytes, and the README's BUGS lists them.

## 0.1.0-pre.6

- Breaking: `ReadOptions::missing_cell_counts_mode`, the getter, is gone. `ReadOptions` has setters
  and no getters, as `std::fs::OpenOptions` does; compare two `ReadOptions` with `==`. A getter
  added later is named `get_missing_cell_counts`, as `std::process::Command`'s are.
- The names ratified 2026-12-09: `BusAddress`, `BusRegion`, `Node::register_regions`,
  `Node::translate_to_root`, `DeviceTreeBlob::find_compatible` and the `ReadOptions` setter
  `missing_cell_counts`.

## 0.1.0-pre.5

- Breaking: a register lookup hands out a `BusRegion` in place of a `Region`. A node's `reg` is an
  address on the bus the node sits on, and a `Region` let it pass silently as a processor physical
  address behind a bus that translates. A `BusRegion` holds its start as a `BusAddress`, which a
  caller translates or takes out with `BusAddress::untranslated`. To move:
  - `node_register_regions` writes into `&mut [BusRegion]`. Where no bus above the node
    translates, `region.start().untranslated()` is the old number. Otherwise find the node and
    call `Node::translate_to_root`.
  - `PciRange::parent_bus_address` and `PciRange::parent_bus_address_of` return a `BusAddress`.
    Translate it with `Node::translate_to_root` on the bridge, or take it out with `untranslated`.
- Breaking: the new `MissingCellCounts` mode says how to read a node that declares no
  `#address-cells` or `#size-cells`, chosen through the new `ReadOptions` and
  `DeviceTreeBlob::from_bytes_with_options`; `from_bytes` reads `MissingCellCounts::Strict`
  (ruled 2026-12-09). The specification (section 2.3.5, which says the properties "shall be
  explicitly defined"), libfdt and the `fdt` crate give a silent node's children 2 and 1. Linux
  and OpenBSD give them the nearest declaring ancestor's counts, and Linux 1 and 1 when none
  declares one. `Strict` reads 2 and 1 only where the nearest declaring ancestor agrees, and a
  size count of 1 where no node on the path declares one, which the specification and Linux agree
  on. Otherwise, or where no node on the path declares an address count, the root's children
  included, it refuses the lookup with the new `ErrorKind::AmbiguousCellCounts` at the silent
  node. `MissingCellCounts::Inherited` reads as Linux does, and
  `MissingCellCounts::SpecificationDefaults` as libfdt does. The crate used to inherit. Every
  register lookup, `Node::translate_to_root`, `Node::pci_host_bridge_ranges`, `memory_regions` and
  `reserved_memory_regions` follow the mode; `memory_regions` under a silent root no longer
  reads 2 and 1 in every mode, and `reserved_memory_regions` no longer starts from 2
  and 2. The documentation's table of readers lists the specification, FreeBSD, Linux, OpenBSD
  and NetBSD. `pci_host_bridge_ranges` refuses a root that calls itself a Peripheral Component
  Interconnect (PCI) bridge with `ErrorKind::Untranslatable` in every mode, because the root sits
  on no bus.
- The names of the missing-cell-counts mode, ratified 2026-12-09: `MissingCellCounts` with
  `Strict`, `Inherited` and `SpecificationDefaults`; `ReadOptions`; `DeviceTreeBlob::from_bytes_with_options`;
  and `ErrorKind::AmbiguousCellCounts`, which keeps its name.
- Breaking: `node_register_regions_compatible` is gone. Call
  `tree.find_compatible(entry).map_or(Ok(0), |node| node.register_regions(&mut out))`, then
  `Node::translate_to_root` on the same node for a physical address. One difference: the old
  function skipped a matching root, while `find_compatible` returns it, and the root's
  `register_regions` is zero regions.
- Breaking: `node_property_compatible` and `parent_property_compatible` answer the first match
  below the root in document order, as `find_compatible` and libfdt's
  `fdt_node_offset_by_compatible` do. They used to answer the first match to close, so a matching
  descendant came before its matching parent. They skip the root; `find_compatible` and
  `compatible_nodes` search it too.
- New: `BusAddress`, `BusRegion`, `Node::register_regions` (a node's own `reg`, read with its
  parent's cells) and `Node::translate_to_root`. Translation follows every `ranges` up to the root
  and refuses a bus with no `ranges`, or a region no single window holds, with the new
  `ErrorKind::Untranslatable`. It also refuses the root, which sits on no bus, and a `ranges`
  whose child or parent addresses are wider than 2 cells, such as a PCI bus's. A window or region that ends at exactly 2^64 is a `RegionOverflow`, and a zero-size
  region at a window's one-past-end address is not inside that window.
- New: `DeviceTreeBlob::find_compatible` and `DeviceTreeBlob::compatible_nodes` find a node by an
  entry of its `compatible` list, so a caller can read and translate that node's own registers.
  `compatible_nodes` returns a `CompatibleNodes` iterator, as `nodes` returns `Nodes`.
- `BusAddress` formats with `{:x}` and `{:X}`. `Region::new` is `#[must_use]` and `Region::end`
  is a `const fn`, as `BusRegion`'s are.
- The names of this release, ratified 2026-12-09: `BusAddress`, `BusAddress::untranslated`
  (not `get`, since the value is not yet a root-space address), `BusRegion`,
  `Node::register_regions`, `Node::translate_to_root`, `ErrorKind::Untranslatable`,
  `find_compatible`, `compatible_nodes` and `CompatibleNodes`, with
  `node_register_regions_compatible` removed.
- `Region` keeps its meaning, an address range in the root's address space: the memory lookups and
  `initial_ramdisk` still return it.

## 0.1.0-pre.4

- `from_bytes` checks the header as strictly as libfdt's `fdt_check_header` and dtoolkit 0.5.0
  do, and in places more strictly, before 0.1.0. A later release can relax a strict check without
  a break, but cannot tighten a loose one. It now refuses the following, none of which QEMU or
  `dtc` writes by default:
  - a block that starts inside the 40-byte header. The parser used to read a memory reservation
    block placed there as a reservation built from the header's own fields;
  - a `version` below 17, the version whose `size_dt_struct` and `size_dt_strings` the parser
    reads. The parser used to end the structure block of an older blob at the strings block;
  - a `version` below the blob's own `last_compatible_version`;
  - a memory reservation block off an 8-byte boundary or a structure block off a 4-byte one, as
    the specification places them;
  - blocks out of the specification's order (header, memory reservation, structure, strings) or
    overlapping, including a reservation list whose terminator does not end by the start of the
    structure block. The parser used to read a structure block placed after the strings block.
- `ErrorKind::BadLayout` names a misplaced block, at the header field that places it, or at the
  reservation entry that would cross into the structure block. Provisional name.
- `ErrorKind::UnsupportedVersion` gains the field `version`, the header's `version`, beside
  `last_compatible_version`; the error for a `version` fault points at byte 20. Its message
  names both. Provisional name.
- The continuous integration builds the crate for `thumbv7em-none-eabi`, a 32-bit target.
- A count of bytes puts a quantity word before `_bytes`. The crate-private `entry_bytes` field of
  `PciRanges` is now `entry_size_bytes`, and the `ranges` decoder's `start_bytes` and `pair_bytes`
  locals are `start_size_bytes` and `pair_size_bytes`. No public name or value changed.

## 0.1.0-pre.2

- Breaking, before 0.1.0: `Region` keeps its fields private and offers the `const fn` accessors `start` and
  `size_bytes`, as a type decoded from untrusted input should, so a later check or change of
  representation is not a break. It is no longer `#[non_exhaustive]`. Read `region.start()` and
  `region.size_bytes()` where code read the fields.
- Names ratified 2026-12-08. `PciBusAddressHighCell::is_aliased` becomes
  `is_aliased_or_below_limit`, because the `t` bit means aliased or below a limit by address space,
  and gains the search aliases `ALIASED` and `t`. `DeviceTreeBlob::total_size` becomes
  `total_size_bytes`, so the unit sits in the name, and the `Debug` field follows.
  `PciRange::parent_bus_address` keeps its name and gains the search alias `cpu_address`, as does
  `parent_bus_address_of`, which also gains `host`. Every other public name stands as ratified.
- `Node::pci_host_bridge_ranges` decodes a Peripheral Component Interconnect (PCI) host bridge's
  `ranges` into `PciRange` windows, without allocating and under the cell counts the tree
  declares, so a caller no longer parses it by hand or assumes the counts. A malformed entry is
  refused at its offset and ends the walk. The first cell is a `PciBusAddressHighCell`, whose
  `space` is a `PciAddressSpace`, and `PciRange::parent_bus_address_of` translates a PCI address
  inside a window. Provisional names:
  `pci_host_bridge_ranges`, `PciRanges`, `PciRange` and its accessors `pci_bus_address_high_cell`,
  `pci_bus_address`, `parent_bus_address` and `size_bytes`, `parent_bus_address_of`,
  `PciBusAddressHighCell` and its methods `from_bits`, `bits`, `space`, `is_prefetchable`,
  `is_relocatable`, `is_aliased_or_below_limit`, `bus_number`, `device_number`, `function_number` and
  `register_number`, and `PciAddressSpace` with `Configuration`, `Io`, `Memory32Bit` and
  `Memory64Bit`.
- `Node::pci_host_bridge_ranges` rejects a node whose `device_type` is not `"pci"`, with
  `ErrorKind::BadValue` at the `ranges` value, so it no longer reads a `simple-bus` with a `ranges`
  as a bridge. Its documentation says why it rejects an empty `ranges;`: a PCI child address is
  three cells, and an identity mapping has no meaning for it.
- `PciRanges::size_hint` reports at least one item while entries remain and at most one per
  entry. `PciRange::parent_bus_address_of` is a `const fn`. `PciBusAddressHighCell`'s `Debug` prints
  every decoded field. `PciRange::parent_bus_address_of`, `PciBusAddressHighCell::from_bits` and the
  iterators `PciRanges`, `Nodes`, `Children` and `Properties` are `#[must_use]`. The PCI items gain
  specification and BSD search aliases.
- `MAXIMUM_DEPTH` loses its `FDT_MAX_DEPTH` search alias, and the size and depth limits say they are
  this crate's own choices. No value changes.

## 0.1.0-pre.1

- First version.
- `from_bytes` accepts an empty strings block that starts at the blob's end, where a tree with no
  properties puts it and libfdt accepts it. A strings block offset past the end is still
  `Truncated` at byte 12.
- A lookup reads a property name from inside the strings block alone, as the specification and
  libfdt read one. The header must place the block (`size_dt_strings` bytes) inside the blob. A
  name offset at or past the block's end is `Truncated`. A name with no terminating zero byte
  inside the block is `BadValue`.
- `from_bytes` walks the reservation block and the whole structure block once and refuses a blob
  that is not one tree, so every lookup answers an accepted blob the same way. A lookup then fails
  only on the shape of a value it reads or a full output slice.
- A lookup by name takes the whole name or the name before its unit address. `b"serial"` no
  longer names `serial-bus`, and an empty name names no node. A caller that passed `b"x@"` passes
  `b"x"`.
- `node_properties` refuses a full output slice with `BufferTooSmall`, as the region lookups do.
- `Error` is a struct of a kind and a byte offset. `Error::kind` returns an `ErrorKind`, which holds
  the variants `Error` held, and `Error::offset` returns where in the blob the walk stopped. A
  caller that matched `Err(Error::Truncated)` matches `err.kind()` against
  `ErrorKind::Truncated`. `Error` displays its kind and its offset.
- `TooManyRegions` is now `BufferTooSmall`, the name of a full output slice for all six lookups
  that fill one, `node_properties` among them.
- The variants with a value name it: `BadMagic { found }`, `BadToken { token }`,
  `UnsupportedVersion { last_compatible_version }` and `TooLarge { total_size_bytes }`. Each is
  `#[non_exhaustive]`, so a pattern ends in `..`.
- `Error` and `ErrorKind` are `Clone`, `Copy`, `PartialEq`, `Eq` and `Hash`, and each message is
  lower case with no closing period. `BadStructure` reads "device tree structure is not one tree",
  since it covers a missing or second root and a misplaced property as well as unbalanced nodes.
- `root`, `nodes` and `find_node` hand out a `Node`, which walks its `children` and `properties`
  and reads one `property`, so a caller can visit the whole tree.
- `Region` gains `Region::new`, `Default`, `PartialOrd`, `Ord` and `Hash`,
  and `DeviceTreeBlob` is `Copy`, with a `Debug` that prints the layout and not the bytes.
- `from_pointer` states in full what its caller promises: the bytes are readable and nothing
  writes them for as long as the tree lives.
- Each walk reads a property name only when a lookup compares it, which takes about 30 percent off
  a lookup that finds nothing on the fixtures.
- Every public function has an example and says which errors it returns.
- The package ships the source, the tests and their fixtures, and the documents, without the
  repository's tooling.

## BUGS

- The template's lag check guards the CI pin, not this file; a change that matters to a user of
  the crate belongs in a release line here.
