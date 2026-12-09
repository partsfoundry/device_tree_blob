//! A PCI host bridge's `ranges`, read from QEMU's two `virt` machines, a JH7110 board, and trees
//! built by hand to hold what no firmware should write.
//!
//! The JH7110 fixture is the `VisionFive` 2 v1.3b tree from the Linux kernel source; its notice file
//! beside it says how it was built and carries its license.

use device_tree_blob::{
    BusAddress, DeviceTreeBlob, Error, ErrorKind, MissingCellCounts, Node, PciAddressSpace,
    PciBusAddressHighCell, PciRange, ReadOptions,
};

const QEMU_RISCV64_VIRT: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");
const QEMU_AARCH64_VIRT: &[u8] = include_bytes!("fixtures/qemu-aarch64-virt.dtb");
const VISIONFIVE_2: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// Every entry of `node`'s `ranges`, decoded, or the first refusal.
fn ranges(node: Node<'_>) -> Result<Vec<PciRange>, Error> {
    node.pci_host_bridge_ranges()?
        .expect("the node has `ranges`")
        .collect()
}

/// One window: its first cell, PCI address, parent bus address and size.
type Window = (u32, u64, u64, u64);

fn window(range: &PciRange) -> Window {
    (
        range.pci_bus_address_high_cell().bits(),
        range.pci_bus_address(),
        range.parent_bus_address().untranslated(),
        range.size_bytes(),
    )
}

fn windows(tree: &DeviceTreeBlob<'_>, path: &[u8]) -> Vec<Window> {
    let bridge = tree.find_node(path).expect("the host bridge");
    ranges(bridge).unwrap().iter().map(window).collect()
}

#[test]
fn qemu_riscv64_virt_maps_input_output_and_both_memory_windows() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    assert_eq!(
        windows(&tree, b"/soc/pci"),
        [
            (0x0100_0000, 0, 0x0300_0000, 0x1_0000),
            (0x0200_0000, 0x4000_0000, 0x4000_0000, 0x4000_0000),
            (0x0300_0000, 0x4_0000_0000, 0x4_0000_0000, 0x4_0000_0000),
        ]
    );
}

#[test]
fn qemu_aarch64_virt_maps_input_output_and_both_memory_windows() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_AARCH64_VIRT).unwrap();
    assert_eq!(
        windows(&tree, b"/pcie"),
        [
            (0x0100_0000, 0, 0x3eff_0000, 0x1_0000),
            (0x0200_0000, 0x1000_0000, 0x1000_0000, 0x2eff_0000),
            (0x0300_0000, 0x80_0000_0000, 0x80_0000_0000, 0x80_0000_0000),
        ]
    );
    let bridge = tree.find_node(b"/pcie").unwrap();
    let spaces: Vec<_> = ranges(bridge)
        .unwrap()
        .iter()
        .map(|range| range.pci_bus_address_high_cell().space())
        .collect();
    assert_eq!(
        spaces,
        [
            PciAddressSpace::Io,
            PciAddressSpace::Memory32Bit,
            PciAddressSpace::Memory64Bit
        ]
    );
}

#[test]
fn the_jh7110_maps_a_32_bit_window_and_a_prefetchable_64_bit_window() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    assert_eq!(
        windows(&tree, b"/soc/pcie@940000000"),
        [
            (0x8200_0000, 0x3000_0000, 0x3000_0000, 0x0800_0000),
            (0xc300_0000, 0x9_0000_0000, 0x9_0000_0000, 0x4000_0000),
        ]
    );
    assert_eq!(
        windows(&tree, b"/soc/pcie@9c0000000"),
        [
            (0x8200_0000, 0x3800_0000, 0x3800_0000, 0x0800_0000),
            (0xc300_0000, 0x9_8000_0000, 0x9_8000_0000, 0x4000_0000),
        ]
    );
    let bridge = tree.find_node(b"/soc/pcie@940000000").unwrap();
    let [memory, prefetchable] = ranges(bridge).unwrap()[..] else {
        panic!("two windows");
    };
    let memory = memory.pci_bus_address_high_cell();
    assert_eq!(memory.space(), PciAddressSpace::Memory32Bit);
    assert!(!memory.is_prefetchable());
    assert!(!memory.is_relocatable());
    assert!(!memory.is_aliased_or_below_limit());
    let prefetchable = prefetchable.pci_bus_address_high_cell();
    assert_eq!(prefetchable.space(), PciAddressSpace::Memory64Bit);
    assert!(prefetchable.is_prefetchable());
    assert!(!prefetchable.is_relocatable());
}

#[test]
fn a_node_with_no_ranges_answers_none_and_an_empty_ranges_is_refused() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let chosen = tree.find_node(b"/chosen").unwrap();
    assert!(chosen.pci_host_bridge_ranges().unwrap().is_none());
}

#[test]
fn a_node_that_is_not_a_pci_bridge_is_refused_even_with_ranges() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    // `/soc` is a `simple-bus` with `ranges;`, and has no `device_type = "pci"`.
    let soc = tree.find_node(b"/soc").unwrap();
    assert!(soc.property(b"ranges").is_some());
    let error = soc.pci_host_bridge_ranges().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);
    assert_eq!(error.offset(), value_offset(QEMU_RISCV64_VIRT, soc));
    // The same bridge with another `device_type`, or none, is refused too.
    let entry = [0x0200_0000, 0, 0x4000_0000, 0x5000_0000, 0, 0x1000];
    for device_type in [Some(&b"pcie\0"[..]), Some(&b"pci"[..]), None] {
        let mut blob = Blob::default();
        blob.begin_node(b"").cells(b"#address-cells", &[2]);
        blob.begin_node(b"pci");
        if let Some(device_type) = device_type {
            blob.property(b"device_type", device_type);
        }
        blob.cells(b"#address-cells", &[3])
            .cells(b"#size-cells", &[2])
            .cells(b"ranges", &entry)
            .end_node();
        let blob = blob.end_node().finish();
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let bridge = tree.find_node(b"/pci").unwrap();
        let error = bridge.pci_host_bridge_ranges().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BadValue);
        assert_eq!(error.offset(), value_offset(&blob, bridge));
    }
}

#[test]
fn an_empty_ranges_is_refused_on_a_pci_bridge() {
    let blob = bridge_tree(2, Some(1), &[3], &[2], &[]);
    assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)));
}

#[test]
fn the_walk_reports_the_entries_it_has_left() {
    let two = [ONE_CELL_ENTRY, ONE_CELL_ENTRY].concat();
    let blob = bridge_tree(2, Some(1), &[3], &[2], &two);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let mut ranges = tree
        .find_node(b"/bus/pci")
        .unwrap()
        .pci_host_bridge_ranges()
        .unwrap()
        .unwrap();
    assert_eq!(ranges.size_hint(), (1, Some(2)));
    assert!(ranges.next().is_some());
    assert_eq!(ranges.size_hint(), (1, Some(1)));
    assert!(ranges.next().is_some());
    assert_eq!(ranges.size_hint(), (0, Some(0)));
    assert!(ranges.next().is_none());
    // A refusal ends the walk, and the hint says so.
    let mut bad = ONE_CELL_ENTRY;
    bad[0] |= 1 << 27;
    let blob = bridge_tree(2, Some(1), &[3], &[2], &[bad, ONE_CELL_ENTRY].concat());
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let mut ranges = tree
        .find_node(b"/bus/pci")
        .unwrap()
        .pci_host_bridge_ranges()
        .unwrap()
        .unwrap();
    assert!(ranges.next().unwrap().is_err());
    assert_eq!(ranges.size_hint(), (0, Some(0)));
}

/// Where the value of `node`'s `ranges` starts in `blob`.
fn value_offset(blob: &[u8], node: Node<'_>) -> usize {
    node.property(b"ranges").unwrap().as_ptr() as usize - blob.as_ptr() as usize
}

/// Enough of a device tree to hold a bus and a bridge, built from parts: the header, an empty
/// reservation block, the structure block and the strings block.
#[derive(Default)]
struct Blob {
    strings: Vec<u8>,
    structure: Vec<u8>,
}

impl Blob {
    fn token(&mut self, token: u32) -> &mut Self {
        self.structure.extend_from_slice(&token.to_be_bytes());
        self
    }

    fn pad(&mut self) {
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
    }

    fn begin_node(&mut self, name: &[u8]) -> &mut Self {
        self.token(1);
        self.structure.extend_from_slice(name);
        self.structure.push(0);
        self.pad();
        self
    }

    fn end_node(&mut self) -> &mut Self {
        self.token(2)
    }

    fn property(&mut self, name: &[u8], value: &[u8]) -> &mut Self {
        let name_at = self.strings.len() as u32;
        self.strings.extend_from_slice(name);
        self.strings.push(0);
        self.token(3).token(value.len() as u32).token(name_at);
        self.structure.extend_from_slice(value);
        self.pad();
        self
    }

    fn cells(&mut self, name: &[u8], cells: &[u32]) -> &mut Self {
        let value: Vec<u8> = cells.iter().flat_map(|cell| cell.to_be_bytes()).collect();
        self.property(name, &value)
    }

    fn finish(&mut self) -> Vec<u8> {
        self.token(9);
        let structure_at = 40 + 16;
        let strings_at = structure_at + self.structure.len();
        let total = strings_at + self.strings.len();
        let header = [
            0xd00d_feed,
            total as u32,
            structure_at as u32,
            strings_at as u32,
            40,
            17,
            16,
            0,
            self.strings.len() as u32,
            self.structure.len() as u32,
        ];
        let mut blob: Vec<u8> = header.iter().flat_map(|word| word.to_be_bytes()).collect();
        blob.extend_from_slice(&[0; 16]);
        blob.extend_from_slice(&self.structure);
        blob.extend_from_slice(&self.strings);
        blob
    }
}

/// A root whose `#address-cells` is `root_cells`, then a bus `/bus` declaring `bus_cells` (none
/// when `None`), then a bridge `/bus/pci` with `#address-cells` `bridge_cells`, `#size-cells`
/// `size_cells` and `ranges` `ranges`.
fn bridge_tree(
    root_cells: u32,
    bus_cells: Option<u32>,
    bridge_cells: &[u32],
    size_cells: &[u32],
    ranges: &[u32],
) -> Vec<u8> {
    let mut blob = Blob::default();
    blob.begin_node(b"").cells(b"#address-cells", &[root_cells]);
    blob.begin_node(b"bus");
    if let Some(cells) = bus_cells {
        blob.cells(b"#address-cells", &[cells]);
    }
    blob.begin_node(b"pci")
        .property(b"device_type", b"pci\0")
        .cells(b"#address-cells", bridge_cells)
        .cells(b"#size-cells", size_cells)
        .cells(b"ranges", ranges)
        .end_node();
    blob.end_node().end_node().finish()
}

/// The bridge's `ranges` decoded, or the first refusal's kind and offset counted from the value.
fn decode(blob: &[u8]) -> Result<Vec<Window>, (ErrorKind, usize)> {
    let tree = DeviceTreeBlob::from_bytes(blob).unwrap();
    let bridge = tree.find_node(b"/bus/pci").unwrap();
    let at = value_offset(blob, bridge);
    match ranges(bridge) {
        Ok(ranges) => Ok(ranges.iter().map(window).collect()),
        Err(error) => Err((error.kind(), error.offset() - at)),
    }
}

/// One entry under one parent address cell and two size cells.
const ONE_CELL_ENTRY: [u32; 6] = [0x0200_0000, 0, 0x4000_0000, 0x5000_0000, 0, 0x1000];

#[test]
fn the_parent_bus_address_takes_the_cells_its_bus_declares() {
    let one = bridge_tree(2, Some(1), &[3], &[2], &ONE_CELL_ENTRY);
    assert_eq!(
        decode(&one),
        Ok(vec![(0x0200_0000, 0x4000_0000, 0x5000_0000, 0x1000)])
    );
    // A silent bus under a root of 2 takes the default 2, which the root agrees with: an entry
    // is seven cells.
    let mut seven = ONE_CELL_ENTRY.to_vec();
    seven.insert(3, 0);
    let defaulted = bridge_tree(2, None, &[3], &[2], &seven);
    assert_eq!(
        decode(&defaulted),
        Ok(vec![(0x0200_0000, 0x4000_0000, 0x5000_0000, 0x1000)])
    );
    // Under a root of 1 the default and the root disagree, and the bridge's parent count is
    // refused at the silent bus's begin token.
    let ambiguous = bridge_tree(1, None, &[3], &[2], &ONE_CELL_ENTRY);
    let tree = DeviceTreeBlob::from_bytes(&ambiguous).unwrap();
    let refusal = ranges(tree.find_node(b"/bus/pci").unwrap()).unwrap_err();
    let bus_at = ambiguous.windows(4).position(|w| w == b"bus\0").unwrap() - 4;
    assert_eq!(
        (refusal.kind(), refusal.offset()),
        (ErrorKind::AmbiguousCellCounts, bus_at)
    );
    // Inheritance reads the root's 1, the specification the default 2, under which six cells
    // are not a whole seven-cell entry.
    let tree = DeviceTreeBlob::from_bytes_with_options(
        &ambiguous,
        ReadOptions::default().missing_cell_counts(MissingCellCounts::Inherited),
    )
    .unwrap();
    let windows = ranges(tree.find_node(b"/bus/pci").unwrap()).unwrap();
    assert_eq!(
        windows.iter().map(window).collect::<Vec<_>>(),
        vec![(0x0200_0000, 0x4000_0000, 0x5000_0000, 0x1000)]
    );
    let tree = DeviceTreeBlob::from_bytes_with_options(
        &ambiguous,
        ReadOptions::default().missing_cell_counts(MissingCellCounts::SpecificationDefaults),
    )
    .unwrap();
    let refusal = ranges(tree.find_node(b"/bus/pci").unwrap()).unwrap_err();
    assert_eq!(refusal.kind(), ErrorKind::BadValue);
    // The agreeing tree reads the same in every mode.
    for mode in [
        MissingCellCounts::Inherited,
        MissingCellCounts::SpecificationDefaults,
    ] {
        let tree = DeviceTreeBlob::from_bytes_with_options(
            &defaulted,
            ReadOptions::default().missing_cell_counts(mode),
        )
        .unwrap();
        let windows = ranges(tree.find_node(b"/bus/pci").unwrap()).unwrap();
        assert_eq!(
            windows.iter().map(window).collect::<Vec<_>>(),
            vec![(0x0200_0000, 0x4000_0000, 0x5000_0000, 0x1000)],
            "{mode:?}"
        );
    }
    // Under two parent cells an entry is seven cells long, so six cells are refused whole.
    let two = bridge_tree(1, Some(2), &[3], &[2], &ONE_CELL_ENTRY);
    assert_eq!(decode(&two), Err((ErrorKind::BadValue, 0)));
}

#[test]
fn one_size_cell_reads_a_32_bit_size() {
    let blob = bridge_tree(
        2,
        Some(2),
        &[3],
        &[1],
        &[0x0100_0000, 0, 0, 0, 0x3000, 0x100],
    );
    assert_eq!(decode(&blob), Ok(vec![(0x0100_0000, 0, 0x3000, 0x100)]));
}

/// The root sits on no bus, so no count describes a parent bus address for it, and a root that
/// calls itself a bridge is refused, whatever it declares.
#[test]
fn a_root_bridge_has_no_parent_bus_address_cells() {
    let mut blob = Blob::default();
    blob.begin_node(b"")
        .cells(b"#address-cells", &[3])
        .cells(b"#size-cells", &[2])
        .property(b"device_type", b"pci\0")
        .cells(b"ranges", &ONE_CELL_ENTRY);
    let blob = blob.end_node().finish();
    for mode in [
        MissingCellCounts::Strict,
        MissingCellCounts::Inherited,
        MissingCellCounts::SpecificationDefaults,
    ] {
        let options = ReadOptions::default().missing_cell_counts(mode);
        let tree = DeviceTreeBlob::from_bytes_with_options(&blob, options).unwrap();
        let refusal = ranges(tree.root()).unwrap_err();
        assert_eq!(refusal.kind(), ErrorKind::Untranslatable, "{mode:?}");
    }
}

#[test]
fn a_bridge_without_three_bus_address_cells_of_its_own_is_refused() {
    for bridge_cells in [&[2][..], &[4], &[], &[0, 3]] {
        let blob = bridge_tree(2, Some(1), bridge_cells, &[2], &ONE_CELL_ENTRY);
        assert_eq!(
            decode(&blob),
            Err((ErrorKind::BadValue, 0)),
            "{bridge_cells:?}"
        );
    }
}

#[test]
fn a_size_count_outside_one_to_four_or_not_one_cell_is_refused() {
    for size_cells in [&[0][..], &[5], &[], &[0, 2]] {
        let blob = bridge_tree(2, Some(1), &[3], size_cells, &ONE_CELL_ENTRY);
        assert_eq!(
            decode(&blob),
            Err((ErrorKind::BadValue, 0)),
            "{size_cells:?}"
        );
    }
    // A value whose length the refused count would divide is refused for the count alone.
    for (size_cells, cells) in [(0, 4), (5, 9)] {
        let blob = bridge_tree(2, Some(1), &[3], &[size_cells], &vec![0; cells]);
        assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)), "{size_cells}");
    }
    let four = [0x0200_0000, 0, 0, 0x10, 0, 0, 0, 0x20];
    let blob = bridge_tree(2, Some(1), &[3], &[4], &four);
    assert_eq!(decode(&blob), Ok(vec![(0x0200_0000, 0, 0x10, 0x20)]));
}

#[test]
fn a_parent_bus_address_count_outside_one_to_four_is_refused() {
    for bus_cells in [0, 5] {
        let blob = bridge_tree(2, Some(bus_cells), &[3], &[2], &ONE_CELL_ENTRY);
        assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)), "{bus_cells}");
    }
    for (bus_cells, cells) in [(0, 5), (5, 10)] {
        let blob = bridge_tree(2, Some(bus_cells), &[3], &[2], &vec![0; cells]);
        assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)), "{bus_cells}");
    }
    let four = [0x0200_0000, 0, 0, 0, 0, 0, 0x30, 0, 0x40];
    let blob = bridge_tree(2, Some(4), &[3], &[2], &four);
    assert_eq!(decode(&blob), Ok(vec![(0x0200_0000, 0, 0x30, 0x40)]));
}

#[test]
fn a_value_that_is_not_a_whole_number_of_entries_is_refused() {
    for cells in [
        &ONE_CELL_ENTRY[..5],
        &[],
        &[ONE_CELL_ENTRY, [0; 6]].concat()[..7],
    ] {
        let blob = bridge_tree(2, Some(1), &[3], &[2], cells);
        assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)), "{cells:?}");
    }
    // A byte short of a whole cell is refused too.
    let mut blob = Blob::default();
    blob.begin_node(b"")
        .begin_node(b"bus")
        .cells(b"#address-cells", &[1]);
    let mut value: Vec<u8> = ONE_CELL_ENTRY
        .iter()
        .flat_map(|c| c.to_be_bytes())
        .collect();
    value.pop();
    blob.begin_node(b"pci")
        .cells(b"#address-cells", &[3])
        .cells(b"#size-cells", &[2])
        .property(b"ranges", &value)
        .end_node();
    let blob = blob.end_node().end_node().finish();
    assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)));
}

#[test]
fn a_reserved_bit_refuses_its_entry_at_its_offset_and_ends_the_walk() {
    let mut cells = [ONE_CELL_ENTRY; 3].concat();
    cells[6] |= 1 << 26;
    let blob = bridge_tree(2, Some(1), &[3], &[2], &cells);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let bridge = tree.find_node(b"/bus/pci").unwrap();
    let at = value_offset(&blob, bridge);
    let mut walk = bridge.pci_host_bridge_ranges().unwrap().unwrap();
    assert!(walk.next().unwrap().is_ok());
    let error = walk.next().unwrap().unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (ErrorKind::BadValue, at + 24)
    );
    assert!(walk.next().is_none());
    assert!(walk.next().is_none());
    for bit in [27, 28] {
        let mut cells = ONE_CELL_ENTRY;
        cells[0] |= 1 << bit;
        let blob = bridge_tree(2, Some(1), &[3], &[2], &cells);
        assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)), "bit {bit}");
    }
}

#[test]
fn every_attribute_bit_and_number_field_passes_through() {
    let mut cells = ONE_CELL_ENTRY;
    cells[0] = 0xe3ff_ffff;
    let blob = bridge_tree(2, Some(1), &[3], &[2], &cells);
    assert_eq!(
        decode(&blob),
        Ok(vec![(0xe3ff_ffff, 0x4000_0000, 0x5000_0000, 0x1000)])
    );
}

#[test]
fn a_value_wider_than_64_bits_is_refused_at_its_entry() {
    let wide_parent = [0x0200_0000, 0, 0, 1, 0, 0, 0, 0x10];
    let blob = bridge_tree(2, Some(3), &[3], &[2], &wide_parent);
    assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)));
    let wide_size = [0x0200_0000, 0, 0, 0x10, 1, 0, 0];
    let blob = bridge_tree(2, Some(1), &[3], &[3], &wide_size);
    assert_eq!(decode(&blob), Err((ErrorKind::BadValue, 0)));
}

#[test]
fn a_window_that_wraps_on_either_side_is_refused() {
    let top = 0xffff_ffff;
    let pci_wraps = [0x0300_0000, top, 0xffff_f000, 0, 0, 0, 0x1000];
    let blob = bridge_tree(2, Some(2), &[3], &[2], &pci_wraps);
    assert_eq!(decode(&blob), Err((ErrorKind::RegionOverflow, 0)));
    let parent_wraps = [0x0300_0000, 0, 0, top, 0xffff_f000, 0, 0x1000];
    let blob = bridge_tree(2, Some(2), &[3], &[2], &parent_wraps);
    assert_eq!(decode(&blob), Err((ErrorKind::RegionOverflow, 0)));
    // A window that ends one byte below the top is whole.
    let fits = [0x0300_0000, top, 0xffff_f000, top, 0xffff_f000, 0, 0xfff];
    let blob = bridge_tree(2, Some(2), &[3], &[2], &fits);
    assert!(decode(&blob).is_ok());
}

#[test]
fn a_window_translates_the_bus_addresses_inside_it_and_no_others() {
    let blob = bridge_tree(2, Some(1), &[3], &[2], &ONE_CELL_ENTRY);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let [window] = ranges(tree.find_node(b"/bus/pci").unwrap()).unwrap()[..] else {
        panic!("one window");
    };
    assert_eq!(
        window.parent_bus_address_of(0x4000_0000),
        Some(BusAddress::new(0x5000_0000))
    );
    assert_eq!(
        window.parent_bus_address_of(0x4000_0fff),
        Some(BusAddress::new(0x5000_0fff))
    );
    assert_eq!(window.parent_bus_address_of(0x4000_1000), None);
    assert_eq!(window.parent_bus_address_of(0x3fff_ffff), None);
    let empty = [ONE_CELL_ENTRY[0], 0, 0x4000_0000, 0x5000_0000, 0, 0];
    let blob = bridge_tree(2, Some(1), &[3], &[2], &empty);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let [window] = ranges(tree.find_node(b"/bus/pci").unwrap()).unwrap()[..] else {
        panic!("one window, empty but kept");
    };
    assert_eq!(window.size_bytes(), 0);
    assert_eq!(window.parent_bus_address_of(0x4000_0000), None);
}

#[test]
fn the_first_cell_decodes_each_field() {
    let cell = PciBusAddressHighCell::from_bits(0x00ab_cdef);
    assert_eq!(cell.bus_number(), 0xab);
    assert_eq!(cell.device_number(), 0b11001);
    assert_eq!(cell.function_number(), 0b101);
    assert_eq!(cell.register_number(), 0xef);
    assert_eq!(cell.space(), PciAddressSpace::Configuration);
    assert!(cell.is_relocatable() && !cell.is_prefetchable() && !cell.is_aliased_or_below_limit());
    let all = PciBusAddressHighCell::from_bits(u32::MAX);
    assert_eq!(
        (
            all.bus_number(),
            all.device_number(),
            all.function_number(),
            all.register_number()
        ),
        (0xff, 31, 7, 0xff)
    );
    assert!(!all.is_relocatable() && all.is_prefetchable() && all.is_aliased_or_below_limit());
}

#[test]
fn the_first_cell_prints_its_bits_in_hexadecimal_and_its_space() {
    let cell = PciBusAddressHighCell::from_bits(0xc300_0000);
    assert_eq!(
        format!("{cell:?}"),
        "PciBusAddressHighCell { bits: 0xc3000000, space: Memory64Bit, prefetchable: true, \
         relocatable: false, aliased: false, bus_number: 0, device_number: 0, \
         function_number: 0, register_number: 0 }"
    );
}
