//! A node's `reg` read as regions of the bus it sits on, and those regions translated through
//! every `ranges` above them to the root's address space, on trees built by hand.

use device_tree_blob::{
    BusAddress, BusRegion, CompatibleNodes, DeviceTreeBlob, ErrorKind, Node, Region,
};

/// A flattened tree assembled token by token: the header, an empty reservation block, the
/// structure block and the strings block.
#[derive(Default)]
struct Blob {
    strings: Vec<u8>,
    structure: Vec<u8>,
}

impl Blob {
    fn word(&mut self, word: u32) -> &mut Self {
        self.structure.extend_from_slice(&word.to_be_bytes());
        self
    }

    fn pad(&mut self) {
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
    }

    fn begin(&mut self, name: &str) -> &mut Self {
        self.word(1);
        self.structure.extend_from_slice(name.as_bytes());
        self.structure.push(0);
        self.pad();
        self
    }

    fn end(&mut self) -> &mut Self {
        self.word(2)
    }

    /// A property whose value is the given cells, big-endian.
    fn cells(&mut self, name: &str, cells: &[u32]) -> &mut Self {
        let name_at = self.strings.len() as u32;
        self.strings.extend_from_slice(name.as_bytes());
        self.strings.push(0);
        self.word(3).word(4 * cells.len() as u32).word(name_at);
        for cell in cells {
            self.word(*cell);
        }
        self
    }

    fn finish(&mut self) -> Vec<u8> {
        self.word(9);
        let structure_at = 40 + 16;
        let strings_at = structure_at + self.structure.len();
        let total = strings_at + self.strings.len();
        let mut blob = Vec::with_capacity(total);
        for word in [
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
        ] {
            blob.extend_from_slice(&word.to_be_bytes());
        }
        blob.extend_from_slice(&[0; 16]);
        blob.extend_from_slice(&self.structure);
        blob.extend_from_slice(&self.strings);
        blob
    }
}

/// A root with one-cell addresses and sizes, a bus under it with the given `ranges` (none when
/// `None`), a bridge under that with the given `ranges`, and a device under the bridge whose `reg`
/// is `0x100` bytes at `0x1100`.
fn two_buses(bus_ranges: Option<&[u32]>, bridge_ranges: Option<&[u32]>) -> Vec<u8> {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    b.begin("bus@0")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    if let Some(ranges) = bus_ranges {
        b.cells("ranges", ranges);
    }
    b.begin("bridge@0")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    if let Some(ranges) = bridge_ranges {
        b.cells("ranges", ranges);
    }
    b.begin("device@1100").cells("reg", &[0x1100, 0x100]);
    b.end().end().end().end();
    b.finish()
}

/// `node.translate_to_root(region)`, with a refusal as its kind and offset.
fn translated(node: &Node<'_>, region: BusRegion) -> Result<Region, (ErrorKind, usize)> {
    node.translate_to_root(region)
        .map_err(|error| (error.kind(), error.offset()))
}

/// Where `value` lies in `blob`, as an error offset counts it.
fn offset_in(blob: &[u8], value: &[u8]) -> usize {
    value.as_ptr() as usize - blob.as_ptr() as usize
}

/// Where the begin token of the node named `name` lies in `blob`.
fn begin_token_of(blob: &[u8], name: &str) -> usize {
    let mut needle = name.as_bytes().to_vec();
    needle.push(0);
    blob.windows(needle.len())
        .position(|window| window == needle)
        .expect("the node's name")
        - 4
}

fn device_of<'t>(tree: &DeviceTreeBlob<'t>) -> Node<'t> {
    tree.find_node(b"/bus/bridge/device").expect("the device")
}

/// The device's one register region, as the bus it sits on numbers it.
fn register_region(node: &Node<'_>) -> BusRegion {
    let mut out = [BusRegion::default(); 2];
    assert_eq!(node.register_regions(&mut out), Ok(1));
    out[0]
}

#[test]
fn a_reg_is_read_with_its_parents_cells_as_a_bus_region() {
    let blob = two_buses(Some(&[]), Some(&[]));
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = device_of(&tree);
    assert_eq!(
        register_region(&device),
        BusRegion::new(BusAddress::new(0x1100), 0x100)
    );
    let mut out = [BusRegion::default(); 1];
    assert_eq!(
        tree.root().register_regions(&mut out),
        Ok(0),
        "the root has no bus"
    );
    let bus = tree.find_node(b"/bus").unwrap();
    assert_eq!(bus.register_regions(&mut out), Ok(0), "no reg, no region");
    let mut none = [];
    assert_eq!(
        device
            .register_regions(&mut none)
            .map_err(|error| error.kind()),
        Err(ErrorKind::BufferTooSmall)
    );
}

#[test]
fn empty_ranges_map_one_to_one() {
    let blob = two_buses(Some(&[]), Some(&[]));
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = device_of(&tree);
    let region = register_region(&device);
    assert_eq!(
        device.translate_to_root(region),
        Ok(Region::new(0x1100, 0x100))
    );
}

#[test]
fn each_window_adds_its_offset_on_the_way_up() {
    // The bridge maps its 0x1000.. to the bus's 0x2_1000..; the bus maps 0x2_0000.. to 0x9000_0000.
    let blob = two_buses(
        Some(&[0x2_0000, 0x9000_0000, 0x1_0000]),
        Some(&[0, 0x5000, 0x100, 0x1000, 0x2_1000, 0x1000]),
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = device_of(&tree);
    let region = register_region(&device);
    assert_eq!(
        device.translate_to_root(region),
        Ok(Region::new(0x9000_1100, 0x100)),
        "the second window holds the region, so the first does not apply"
    );
}

#[test]
fn a_bus_with_no_ranges_is_a_barrier() {
    let blob = two_buses(None, Some(&[]));
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = device_of(&tree);
    let region = register_region(&device);
    assert_eq!(
        translated(&device, region),
        Err((ErrorKind::Untranslatable, begin_token_of(&blob, "bus@0")))
    );
    let blob = two_buses(Some(&[]), None);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert_eq!(
        device_of(&tree)
            .translate_to_root(region)
            .map_err(|error| error.offset()),
        Err(begin_token_of(&blob, "bridge@0")),
        "the nearest barrier is the one reported"
    );
}

#[test]
fn a_region_no_single_window_holds_is_untranslatable() {
    // The window ends at 0x1180, inside the device's 0x1100..0x1200.
    for bridge in [&[0x1000, 0x8000, 0x180][..], &[0x2000, 0x8000, 0x1000]] {
        let blob = two_buses(Some(&[]), Some(bridge));
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let device = device_of(&tree);
        let ranges = tree
            .find_node(b"/bus/bridge")
            .unwrap()
            .property(b"ranges")
            .unwrap();
        let region = register_region(&device);
        assert_eq!(
            translated(&device, region),
            Err((ErrorKind::Untranslatable, offset_in(&blob, ranges)))
        );
    }
}

#[test]
fn a_window_that_ends_at_two_to_the_64_is_refused_at_its_entry() {
    // The bus's window starts 4 KiB below the top of 64 bits on the root's side and is 4 KiB
    // long, so its parent side ends exactly at 2^64, one past what a `u64` holds.
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[2])
        .cells("#size-cells", &[2]);
    b.begin("bus@0")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    b.cells("ranges", &[0, 0xffff_ffff, 0xffff_f000, 0x1000]);
    b.begin("device@0").cells("reg", &[0, 0x10]);
    b.end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = tree.find_node(b"/bus/device").unwrap();
    let ranges = tree
        .find_node(b"/bus")
        .unwrap()
        .property(b"ranges")
        .unwrap();
    let region = register_region(&device);
    assert_eq!(
        translated(&device, region),
        Err((ErrorKind::RegionOverflow, offset_in(&blob, ranges)))
    );
}

#[test]
fn a_region_that_wraps_is_refused_at_the_node() {
    let blob = two_buses(Some(&[]), Some(&[]));
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = device_of(&tree);
    // Past 2^64, and exactly at it: a region that holds the last byte has no end to name.
    for region in [
        BusRegion::new(BusAddress::new(u64::MAX), 2),
        BusRegion::new(BusAddress::new(u64::MAX), 1),
    ] {
        assert_eq!(
            device
                .translate_to_root(region)
                .map_err(|error| error.kind()),
            Err(ErrorKind::RegionOverflow)
        );
    }
}

#[test]
fn a_child_of_the_root_is_already_in_the_roots_space_and_the_root_is_on_no_bus() {
    let blob = two_buses(None, None);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let bus = tree.find_node(b"/bus").unwrap();
    let region = BusRegion::new(BusAddress::new(0x1234), 0x10);
    assert_eq!(bus.translate_to_root(region), Ok(Region::new(0x1234, 0x10)));
    // The root's contents start after the 56-byte header and reservation block, its begin token
    // and its empty name padded to four bytes.
    assert_eq!(
        translated(&tree.root(), region),
        Err((ErrorKind::Untranslatable, 56 + 4 + 4))
    );
}

#[test]
fn a_zero_size_region_at_a_windows_end_is_not_in_that_window() {
    // The first window is 0x1000..0x1100; the second starts where it ends.
    let blob = two_buses(
        Some(&[]),
        Some(&[0x1000, 0x8000, 0x100, 0x1100, 0x2_0000, 0x100]),
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = device_of(&tree);
    let at = |address| BusRegion::new(BusAddress::new(address), 0);
    assert_eq!(
        device.translate_to_root(at(0x1000)),
        Ok(Region::new(0x8000, 0))
    );
    assert_eq!(
        device.translate_to_root(at(0x1100)),
        Ok(Region::new(0x2_0000, 0))
    );
    let ranges = tree
        .find_node(b"/bus/bridge")
        .unwrap()
        .property(b"ranges")
        .unwrap();
    assert_eq!(
        translated(&device, at(0x1200)),
        Err((ErrorKind::Untranslatable, offset_in(&blob, ranges))),
        "the second window's one-past-end holds nothing either"
    );
}

/// A bus that declares no cell counts gives its children the specification's defaults, 2 and 1,
/// not its parent's 1 and 1 (section 2.3.5). Its `ranges` is then four cells an entry (two child,
/// one parent, one size) and its device's six-cell `reg` two pairs; read with the root's counts,
/// both would be refused as not whole.
#[test]
fn a_bus_that_declares_no_cells_gives_its_children_the_defaults() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    b.begin("bus@0")
        .cells("ranges", &[0, 0x1000, 0x9000_0000, 0x1000]);
    b.begin("device@1100")
        .cells("reg", &[0, 0x1100, 0x100, 0, 0x1800, 0x80]);
    b.end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = tree.find_node(b"/bus/device").unwrap();
    let mut out = [BusRegion::default(); 3];
    assert_eq!(device.register_regions(&mut out), Ok(2));
    assert_eq!(
        out[..2],
        [
            BusRegion::new(BusAddress::new(0x1100), 0x100),
            BusRegion::new(BusAddress::new(0x1800), 0x80),
        ]
    );
    assert_eq!(tree.node_register_regions(b"device", &mut out), Ok(2));
    assert_eq!(
        device.translate_to_root(out[0]),
        Ok(Region::new(0x9000_0100, 0x100))
    );
    assert_eq!(
        device.translate_to_root(out[1]),
        Ok(Region::new(0x9000_0800, 0x80))
    );
}

#[test]
fn a_ranges_that_is_not_whole_entries_is_a_bad_value() {
    let blob = two_buses(Some(&[]), Some(&[0x1000, 0x8000]));
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = device_of(&tree);
    let ranges = tree
        .find_node(b"/bus/bridge")
        .unwrap()
        .property(b"ranges")
        .unwrap();
    let region = register_region(&device);
    assert_eq!(
        translated(&device, region),
        Err((ErrorKind::BadValue, offset_in(&blob, ranges)))
    );
}

#[test]
fn a_child_bus_address_above_two_cells_is_untranslatable() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[2])
        .cells("#size-cells", &[2]);
    b.begin("pci@0")
        .cells("#address-cells", &[3])
        .cells("#size-cells", &[2]);
    b.cells(
        "ranges",
        &[0x0200_0000, 0, 0x4000_0000, 0, 0x4000_0000, 0, 0x4000_0000],
    );
    b.begin("device@0")
        .cells("reg", &[0, 0, 0x4000_0000, 0, 0x10]);
    b.end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = tree.find_node(b"/pci/device").unwrap();
    let ranges = tree
        .find_node(b"/pci")
        .unwrap()
        .property(b"ranges")
        .unwrap();
    let region = register_region(&device);
    assert_eq!(region, BusRegion::new(BusAddress::new(0x4000_0000), 0x10));
    assert_eq!(
        translated(&device, region),
        Err((ErrorKind::Untranslatable, offset_in(&blob, ranges)))
    );
}

/// A PCI configuration-space window has a first cell of zero, so its three cells read as one
/// number would pass for a memory address. The count alone makes it untranslatable.
#[test]
fn a_pci_configuration_space_window_is_not_read_as_memory() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[2])
        .cells("#size-cells", &[2]);
    b.begin("pci@0")
        .cells("#address-cells", &[3])
        .cells("#size-cells", &[2]);
    b.cells("ranges", &[0, 0, 0, 0, 0x3000_0000, 0, 0x1000_0000]);
    b.begin("device@0").cells("reg", &[0, 0, 0x100, 0, 0x10]);
    b.end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = tree.find_node(b"/pci/device").unwrap();
    let ranges = tree
        .find_node(b"/pci")
        .unwrap()
        .property(b"ranges")
        .unwrap();
    let region = register_region(&device);
    assert_eq!(
        translated(&device, region),
        Err((ErrorKind::Untranslatable, offset_in(&blob, ranges)))
    );
}

#[test]
fn a_bus_region_end_saturates() {
    let region = BusRegion::new(BusAddress::new(u64::MAX - 1), 4);
    assert_eq!(region.end(), BusAddress::new(u64::MAX));
    assert_eq!(BusAddress::new(7).untranslated(), 7);
    assert!(BusAddress::new(1) < BusAddress::new(2));
}

/// A property whose value is the given bytes, for a `compatible` list.
fn with_bytes(b: &mut Blob, name: &str, value: &[u8]) {
    let name_at = b.strings.len() as u32;
    b.strings.extend_from_slice(name.as_bytes());
    b.strings.push(0);
    b.word(3).word(value.len() as u32).word(name_at);
    b.structure.extend_from_slice(value);
    b.pad();
}

/// `find_compatible` answers in the order of `nodes`, the root included, and `compatible_nodes`
/// yields every match in that order.
#[test]
fn a_node_is_found_by_any_entry_of_its_compatible_list() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1])
        .cells("reg", &[0, 0x1000]);
    with_bytes(&mut b, "compatible", b"example,machine\0");
    b.begin("bus@100").cells("reg", &[0x100, 0x10]);
    with_bytes(&mut b, "compatible", b"example,bus\0example,dev\0");
    b.cells("#address-cells", &[1]).cells("#size-cells", &[1]);
    b.begin("dev@200").cells("reg", &[0x200, 0x20]);
    with_bytes(&mut b, "compatible", b"example,dev\0");
    b.end().end();
    b.begin("other@300");
    with_bytes(&mut b, "compatible", b"example,dev-other\0");
    b.end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let name = |node: Option<Node<'_>>| node.map(|node| node.name().to_vec());

    assert_eq!(name(tree.find_compatible(b"example,machine")), Some(vec![]));
    assert_eq!(
        name(tree.find_compatible(b"example,dev")),
        Some(b"bus@100".to_vec()),
        "a parent comes before its child, and its second entry counts"
    );
    assert_eq!(
        tree.compatible_nodes(b"example,dev")
            .map(|node| node.name())
            .collect::<Vec<_>>(),
        [&b"bus@100"[..], b"dev@200"]
    );
    // A named iterator: a clone walks on by itself, and a finished walk stays finished.
    let mut matches: CompatibleNodes<'_, '_> = tree.compatible_nodes(b"example,machine");
    assert_eq!(
        matches.clone().next().map(|node| node.name()),
        Some(&b""[..])
    );
    assert!(format!("{matches:?}").starts_with("CompatibleNodes"));
    assert_eq!(matches.next().map(|node| node.name()), Some(&b""[..]));
    assert!(matches.next().is_none());
    assert!(matches.next().is_none());
    for absent in [&b"example"[..], b"", b"example,dev-"] {
        assert!(tree.find_compatible(absent).is_none(), "{absent:?}");
    }
    let mut out = [BusRegion::default(); 1];
    assert_eq!(
        tree.root().register_regions(&mut out),
        Ok(0),
        "the root's own reg has no bus to be read on"
    );
    let found = tree.find_compatible(b"example,dev").unwrap();
    assert_eq!(found.register_regions(&mut out), Ok(1));
    assert_eq!(out[0], BusRegion::new(BusAddress::new(0x100), 0x10));
    assert_eq!(
        tree.node_property_compatible(b"example,dev", b"reg"),
        Ok(Some(&[0, 0, 0x01, 0, 0, 0, 0, 0x10][..])),
        "the property reads answer in document order too, the parent"
    );
    assert_eq!(
        tree.parent_property_compatible(b"example,dev", b"compatible"),
        Ok(Some(&b"example,machine\0"[..])),
        "the parent of the first match in document order is the root"
    );
}

/// The span's end is carried up with its start: a window above that holds where the span starts
/// but not where it ends does not hold it, and one that ends exactly where the span ends does.
#[test]
fn the_whole_span_is_carried_through_each_window() {
    // The bridge maps 0x1000.. to 0x2_1000.., so the device's 0x1100..0x1200 is 0x2_1100..0x2_1200
    // on the bus, which the bus's window then holds in part or exactly.
    let bridge: &[u32] = &[0x1000, 0x2_1000, 0x1000];
    let short = two_buses(Some(&[0x2_0000, 0x9000_0000, 0x1180]), Some(bridge));
    let tree = DeviceTreeBlob::from_bytes(&short).unwrap();
    let device = device_of(&tree);
    let region = register_region(&device);
    let ranges = tree
        .find_node(b"/bus")
        .unwrap()
        .property(b"ranges")
        .unwrap();
    assert_eq!(
        translated(&device, region),
        Err((ErrorKind::Untranslatable, offset_in(&short, ranges)))
    );
    let exact = two_buses(Some(&[0x2_0000, 0x9000_0000, 0x1200]), Some(bridge));
    let tree = DeviceTreeBlob::from_bytes(&exact).unwrap();
    assert_eq!(
        device_of(&tree).translate_to_root(region),
        Ok(Region::new(0x9000_1100, 0x100))
    );
}

/// A refusal at a later entry names that entry, not the first.
#[test]
fn a_refusal_at_a_later_entry_names_that_entry() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[2])
        .cells("#size-cells", &[2]);
    b.begin("bus@0")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    // Child, two parent cells, size: the first window does not hold the device, and the second
    // ends past 64 bits on the root's side.
    b.cells(
        "ranges",
        &[0, 0, 0x8000, 0x10, 0x20, 0xffff_ffff, 0xffff_fff0, 0x100],
    );
    b.begin("device@20").cells("reg", &[0x20, 0x10]);
    b.end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = tree.find_node(b"/bus/device").unwrap();
    let ranges = tree
        .find_node(b"/bus")
        .unwrap()
        .property(b"ranges")
        .unwrap();
    let region = register_region(&device);
    assert_eq!(
        translated(&device, region),
        Err((ErrorKind::RegionOverflow, offset_in(&blob, ranges) + 16))
    );
}

/// A tree whose root declares `root_cells` address cells, and whose bus declares one child
/// address cell and `bus_size` size cells, with one window mapping the bus's 0.. to 0x8000..
fn wide_cells(root_cells: u32, bus_size: u32) -> Vec<u8> {
    let mut ranges = vec![0];
    ranges.extend(std::iter::repeat_n(0, root_cells as usize - 1));
    ranges.push(0x8000);
    ranges.extend(std::iter::repeat_n(0, bus_size as usize - 1));
    ranges.push(0x1000);
    let mut reg = vec![0x100];
    reg.extend(std::iter::repeat_n(0, bus_size as usize - 1));
    reg.push(0x10);
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[root_cells])
        .cells("#size-cells", &[1]);
    b.begin("bus@0")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[bus_size]);
    b.cells("ranges", &ranges);
    b.begin("device@100").cells("reg", &reg);
    b.end().end().end();
    b.finish()
}

/// Four size cells are the most a `ranges` may use; five are a bad value. A parent address above
/// two cells is untranslatable, as a child one is, even with its top cells zero.
#[test]
fn a_ranges_takes_up_to_two_parent_and_four_size_cells() {
    for (root_cells, bus_size) in [(2, 1), (1, 4), (2, 4), (3, 1), (4, 4), (5, 1), (1, 5)] {
        let blob = wide_cells(root_cells, bus_size);
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let device = tree.find_node(b"/bus/device").unwrap();
        let ranges = tree
            .find_node(b"/bus")
            .unwrap()
            .property(b"ranges")
            .unwrap();
        let region = BusRegion::new(BusAddress::new(0x100), 0x10);
        let answer = if root_cells > 2 {
            Err((ErrorKind::Untranslatable, offset_in(&blob, ranges)))
        } else if bus_size > 4 {
            Err((ErrorKind::BadValue, offset_in(&blob, ranges)))
        } else {
            Ok(Region::new(0x8100, 0x10))
        };
        assert_eq!(
            translated(&device, region),
            answer,
            "{root_cells}/{bus_size}"
        );
    }
}

/// A bus address prints as hexadecimal, as the number it holds does.
#[test]
fn a_bus_address_formats_as_hexadecimal() {
    let start = BusAddress::new(0x1000_00ab);
    assert_eq!(format!("{start:#x}"), "0x100000ab");
    assert_eq!(format!("{start:X}"), "100000AB");
    assert_eq!(format!("{start:#010x}"), "0x100000ab");
}
