//! A node's `reg` read as regions of the bus it sits on, and those regions translated through
//! every `ranges` above them to the root's address space, on trees built by hand.

use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob, ErrorKind, Node, Region};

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
fn a_window_that_wraps_is_refused_at_its_entry() {
    // The bus's window starts 4 KiB below the top of 64 bits on the root's side and is 4 KiB
    // long, so its parent side ends past 64 bits.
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
    let region = BusRegion::new(BusAddress::new(u64::MAX), 2);
    assert_eq!(
        device
            .translate_to_root(region)
            .map_err(|error| error.kind()),
        Err(ErrorKind::RegionOverflow)
    );
}

#[test]
fn a_child_of_the_root_is_already_in_the_roots_space() {
    let blob = two_buses(None, None);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let bus = tree.find_node(b"/bus").unwrap();
    let region = BusRegion::new(BusAddress::new(0x1234), 0x10);
    assert_eq!(bus.translate_to_root(region), Ok(Region::new(0x1234, 0x10)));
    assert_eq!(
        tree.root().translate_to_root(region),
        Ok(Region::new(0x1234, 0x10))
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
fn a_pci_style_child_address_is_a_bad_value_at_its_entry() {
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
        Err((ErrorKind::BadValue, offset_in(&blob, ranges)))
    );
}

#[test]
fn a_bus_region_end_saturates() {
    let region = BusRegion::new(BusAddress::new(u64::MAX - 1), 4);
    assert_eq!(region.end(), BusAddress::new(u64::MAX));
    assert_eq!(BusAddress::new(7).get(), 7);
    assert!(BusAddress::new(1) < BusAddress::new(2));
}
