//! The iterator forms of the region lookups answer what the slice forms answer.
//!
//! Every fixture is read once through each pair of forms: the reservation block, the memory nodes,
//! `/reserved-memory`, and, for every node, its own `reg` and the lookup of a node by name. The
//! hand-built trees below put a fault where a fixture has none, so each refusal is pinned to its
//! kind and its offset, not just to agreement between two walks over the same code.

use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob, Error, ErrorKind, Region};

const FIXTURES: [&[u8]; 6] = [
    include_bytes!("fixtures/qemu-riscv64-virt.dtb"),
    include_bytes!("fixtures/qemu-aarch64-virt.dtb"),
    include_bytes!("fixtures/qemu-aarch64-virt-smc.dtb"),
    include_bytes!("fixtures/qemu-aarch64-virt-smp4.dtb"),
    include_bytes!("fixtures/qemu-aarch64-virt-initial-ramdisk.dtb"),
    include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"),
];

/// Every region an iterator yields, or the first refusal it yields.
fn iterated<T>(items: impl Iterator<Item = Result<T, Error>>) -> Result<Vec<T>, Error> {
    items.collect()
}

/// What a slice form fills, or the refusal it gives.
fn filled<T: Default + Clone>(
    mut write: impl FnMut(&mut [T]) -> Result<usize, Error>,
    capacity: usize,
) -> Result<Vec<T>, Error> {
    let mut out = vec![T::default(); capacity];
    let found = write(&mut out)?;
    out.truncate(found);
    Ok(out)
}

/// **The reservation block reads the same through both forms, on every fixture.**
#[test]
fn every_fixtures_reservations_agree() {
    for (index, fixture) in FIXTURES.iter().enumerate() {
        let tree = DeviceTreeBlob::from_bytes(fixture).expect("a fixture parses");
        let expected = iterated(tree.iter_memory_reservations()).expect("no reservation wraps");
        let actual = filled(|out| tree.memory_reservations(out), expected.len()).expect("it fits");
        assert_eq!(actual, expected, "fixture {index}");
    }
}

/// **The memory nodes read the same through both forms, on every fixture.**
#[test]
fn every_fixtures_memory_regions_agree() {
    for (index, fixture) in FIXTURES.iter().enumerate() {
        let tree = DeviceTreeBlob::from_bytes(fixture).expect("a fixture parses");
        let expected = iterated(tree.iter_memory_regions()).expect("no memory reg is malformed");
        assert!(!expected.is_empty(), "fixture {index} declares RAM");
        let actual = filled(|out| tree.memory_regions(out), expected.len()).expect("it fits");
        assert_eq!(actual, expected, "fixture {index}");
    }
}

/// **`/reserved-memory` reads the same through both forms, on every fixture.**
#[test]
fn every_fixtures_reserved_memory_agrees() {
    for (index, fixture) in FIXTURES.iter().enumerate() {
        let tree = DeviceTreeBlob::from_bytes(fixture).expect("a fixture parses");
        let expected =
            iterated(tree.iter_reserved_memory_regions()).expect("no region is malformed");
        let actual =
            filled(|out| tree.reserved_memory_regions(out), expected.len()).expect("it fits");
        assert_eq!(actual, expected, "fixture {index}");
    }
}

/// **Every node's own `reg` reads the same through both forms, on every fixture.**
#[test]
fn every_fixtures_nodes_agree_on_their_own_registers() {
    for (index, fixture) in FIXTURES.iter().enumerate() {
        let tree = DeviceTreeBlob::from_bytes(fixture).expect("a fixture parses");
        for node in tree.nodes() {
            let expected = iterated(node.iter_register_regions())
                .unwrap_or_else(|error| panic!("fixture {index}: {node:?}: {error}"));
            let actual = filled(|out| node.register_regions(out), expected.len())
                .unwrap_or_else(|error| panic!("fixture {index}: {node:?}: {error}"));
            assert_eq!(actual, expected, "fixture {index}: {node:?}");
        }
    }
}

/// **A register lookup by name reads the same through both forms, for every node name, on every
/// fixture.** A name that repeats asks both forms the same first-match question.
#[test]
fn every_fixtures_register_lookups_by_name_agree() {
    for (index, fixture) in FIXTURES.iter().enumerate() {
        let tree = DeviceTreeBlob::from_bytes(fixture).expect("a fixture parses");
        for node in tree.nodes() {
            let name = node.name();
            if name.is_empty() {
                continue;
            }
            let expected = iterated(tree.iter_node_register_regions(name))
                .unwrap_or_else(|error| panic!("fixture {index}: {node:?}: {error}"));
            let actual = filled(|out| tree.node_register_regions(name, out), expected.len())
                .unwrap_or_else(|error| panic!("fixture {index}: {node:?}: {error}"));
            assert_eq!(actual, expected, "fixture {index}: {node:?}");
        }
    }
}

/// Enough of a device tree to reach the memory reservation block and the structure block, built
/// from parts. The reservation block holds the entries the test gives, then its all-zero
/// terminator.
struct Blob {
    reservations: Vec<(u64, u64)>,
    strings: Vec<u8>,
    structure: Vec<u8>,
}

impl Blob {
    fn new() -> Blob {
        Blob {
            reservations: Vec::new(),
            strings: Vec::new(),
            structure: Vec::new(),
        }
    }

    fn reservation(&mut self, start: u64, size_bytes: u64) -> &mut Self {
        self.reservations.push((start, size_bytes));
        self
    }

    /// Intern a property name and return its offset in the strings block.
    fn string(&mut self, s: &[u8]) -> u32 {
        let at = self.strings.len() as u32;
        self.strings.extend_from_slice(s);
        self.strings.push(0);
        at
    }

    fn token(&mut self, t: u32) -> &mut Self {
        self.structure.extend_from_slice(&t.to_be_bytes());
        self
    }

    /// `FDT_BEGIN_NODE` plus the node's name, zero byte-terminated and padded to four bytes.
    fn begin_node(&mut self, name: &[u8]) -> &mut Self {
        self.token(1);
        self.structure.extend_from_slice(name);
        self.structure.push(0);
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
        self
    }

    fn end_node(&mut self) -> &mut Self {
        self.token(2)
    }

    /// `FDT_PROP`: a length, a name offset, then the value padded to four bytes.
    fn prop(&mut self, name: &[u8], value: &[u8]) -> &mut Self {
        let name_off = self.string(name);
        self.token(3);
        self.structure
            .extend_from_slice(&(value.len() as u32).to_be_bytes());
        self.structure.extend_from_slice(&name_off.to_be_bytes());
        self.structure.extend_from_slice(value);
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
        self
    }

    /// The header, the reservation block, the structure block ended by `FDT_END`, and the strings
    /// block.
    fn finish(&mut self) -> Vec<u8> {
        self.token(9); // FDT_END

        const HEADER_BYTES: usize = 40;
        let reservations_at = HEADER_BYTES;
        let reservations_len = (self.reservations.len() + 1) * 16;
        let structure_at = reservations_at + reservations_len;
        let strings_at = structure_at + self.structure.len();
        let total = strings_at + self.strings.len();

        let mut blob = Vec::with_capacity(total);
        for word in [
            0xd00d_feed,
            total as u32,
            structure_at as u32,
            strings_at as u32,
            reservations_at as u32,
            17, // version
            16, // last_compatible_version
            0,  // boot_cpuid_phys
            self.strings.len() as u32,
            self.structure.len() as u32,
        ] {
            blob.extend_from_slice(&word.to_be_bytes());
        }
        for (start, size_bytes) in &self.reservations {
            blob.extend_from_slice(&start.to_be_bytes());
            blob.extend_from_slice(&size_bytes.to_be_bytes());
        }
        // The all-zero entry that ends the list.
        blob.extend_from_slice(&[0u8; 16]);
        blob.extend_from_slice(&self.structure);
        blob.extend_from_slice(&self.strings);
        blob
    }
}

/// Two big-endian 64-bit cells, the `#address-cells = 2, #size-cells = 2` layout.
fn register_pair(start: u64, size: u64) -> Vec<u8> {
    let mut value = Vec::new();
    value.extend_from_slice(&start.to_be_bytes());
    value.extend_from_slice(&size.to_be_bytes());
    value
}

/// Where `needle` first lies in `haystack`.
fn offset_of(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("the value was written")
}

/// A root that declares the counts a memory node's `reg` is read with.
fn rooted(bus_address_cells: u32, bus_size_cells: u32) -> Blob {
    let mut blob = Blob::new();
    blob.begin_node(b"");
    blob.prop(b"#address-cells", &bus_address_cells.to_be_bytes());
    blob.prop(b"#size-cells", &bus_size_cells.to_be_bytes());
    blob
}

/// **The reservation block is read to its terminator, and the first region comes alone.**
#[test]
fn a_reservation_block_is_read_to_its_terminator() {
    let mut blob = rooted(2, 2);
    blob.reservation(0x8000_0000, 0x1000);
    blob.reservation(0x9000_0000, 0x2000);
    blob.end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let expected = [
        Region::new(0x8000_0000, 0x1000),
        Region::new(0x9000_0000, 0x2000),
    ];

    assert_eq!(
        iterated(tree.iter_memory_reservations()).unwrap(),
        expected.to_vec()
    );
    assert_eq!(
        filled(|out| tree.memory_reservations(out), 2).unwrap(),
        expected.to_vec()
    );
    assert_eq!(
        tree.iter_memory_reservations().next(),
        Some(Ok(expected[0])),
        "a caller that wants the first region needs no buffer"
    );

    // The short slice refuses where the second entry lies, as the walk reaches it.
    let error = tree
        .memory_reservations(&mut [Region::default(); 1])
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (ErrorKind::BufferTooSmall, 40 + 16)
    );
}

/// **A memory node's zero-size pair is skipped, as every lookup of the crate skips one.**
#[test]
fn a_zero_size_pair_is_skipped() {
    let pairs = [register_pair(0x1000, 0), register_pair(0x2000, 0x100)].concat();
    let mut blob = rooted(2, 2);
    blob.begin_node(b"memory@2000");
    blob.prop(b"reg", &pairs);
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(
        iterated(tree.iter_memory_regions()).unwrap(),
        [Region::new(0x2000, 0x100)]
    );
}

/// **A memory node's `reg` is read with the root's counts, and a status other than `okay` leaves
/// the node out.**
#[test]
fn a_memory_node_is_classified_by_name_type_and_status() {
    let mut blob = rooted(2, 2);
    // Named `memory`, typed memory, and enabled by omission.
    blob.begin_node(b"memory@0");
    blob.prop(b"reg", &register_pair(0x8000_0000, 0x1000));
    blob.end_node();
    // Named something else, typed memory, enabled.
    blob.begin_node(b"bank@1");
    blob.prop(b"device_type", b"memory\0");
    blob.prop(b"reg", &register_pair(0x8000_1000, 0x1000));
    blob.end_node();
    // A memory node the firmware disabled.
    blob.begin_node(b"memory@2");
    blob.prop(b"status", b"disabled\0");
    blob.prop(b"reg", &register_pair(0x8000_2000, 0x1000));
    blob.end_node();
    // A memory node whose status lacks its terminating zero byte is not `okay`.
    blob.begin_node(b"memory@3");
    blob.prop(b"status", b"okay");
    blob.prop(b"reg", &register_pair(0x8000_3000, 0x1000));
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(
        iterated(tree.iter_memory_regions()).unwrap(),
        [
            Region::new(0x8000_0000, 0x1000),
            Region::new(0x8000_1000, 0x1000),
        ]
    );
}

/// **A wrapping pair is refused at its own pair by the iterator and the slice form alike.**
#[test]
fn a_wrapping_pair_is_refused_at_its_pair() {
    let pairs = [
        register_pair(0x1000, 0x1000),
        register_pair(u64::MAX, u64::MAX),
    ]
    .concat();
    let mut blob = rooted(2, 2);
    blob.begin_node(b"memory@0");
    blob.prop(b"reg", &pairs);
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let second_at = offset_of(&blob, &pairs[16..]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let mut regions = tree.iter_memory_regions();
    assert_eq!(regions.next(), Some(Ok(Region::new(0x1000, 0x1000))));
    assert!(matches!(
        regions.next(),
        Some(Err(error))
            if error.kind() == ErrorKind::RegionOverflow && error.offset() == second_at
    ));
    assert_eq!(regions.next(), None, "a refusal ends the walk");

    let error = tree
        .memory_regions(&mut [Region::default(); 4])
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (ErrorKind::RegionOverflow, second_at)
    );
}

/// **A `reg` that is not a whole number of pairs is refused at its value.**
#[test]
fn a_reg_that_is_not_whole_pairs_is_refused_at_its_value() {
    let value = [0x5au8; 12];
    let mut blob = rooted(2, 2);
    blob.begin_node(b"memory@0");
    blob.prop(b"reg", &value);
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let value_at = offset_of(&blob, &value);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert!(matches!(
        tree.iter_memory_regions().next(),
        Some(Err(error)) if error.kind() == ErrorKind::BadValue && error.offset() == value_at
    ));
    let error = tree
        .memory_regions(&mut [Region::default(); 4])
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (ErrorKind::BadValue, value_at)
    );
}

/// **A count above the limit is refused at the value it was read for, not at the count.**
#[test]
fn a_count_above_the_limit_is_refused_at_the_value() {
    let values = [register_pair(0x1000, 0x1000)].concat();
    let mut blob = rooted(5, 2);
    blob.begin_node(b"memory@0");
    blob.prop(b"reg", &values);
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let value_at = offset_of(&blob, &values);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert!(matches!(
        tree.iter_memory_regions().next(),
        Some(Err(error)) if error.kind() == ErrorKind::BadValue && error.offset() == value_at
    ));
    let error = tree
        .memory_regions(&mut [Region::default(); 4])
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (ErrorKind::BadValue, value_at)
    );
}

/// **A silent root is refused in the strict read, and the refusal ends the iterator.**
#[test]
fn a_silent_root_is_refused_once() {
    let mut blob = Blob::new();
    blob.begin_node(b"");
    blob.begin_node(b"memory@0");
    blob.prop(b"reg", &register_pair(0x8000_0000, 0x1000));
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let mut regions = tree.iter_memory_regions();
    assert!(matches!(
        regions.next(),
        Some(Err(error)) if error.kind() == ErrorKind::AmbiguousCellCounts
    ));
    assert_eq!(regions.next(), None, "the refusal ended the walk");
    assert_eq!(
        tree.memory_regions(&mut [Region::default(); 4])
            .map_err(|error| error.kind()),
        Err(ErrorKind::AmbiguousCellCounts)
    );
}

/// **The first node a name matches answers, and one without a `reg` is not replaced by a later
/// match.**
#[test]
fn the_first_matching_node_answers_even_without_a_reg() {
    let mut blob = rooted(2, 2);
    blob.begin_node(b"device");
    blob.end_node();
    blob.begin_node(b"device@1");
    blob.prop(b"reg", &register_pair(0x1000, 0x100));
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(
        iterated(tree.iter_node_register_regions("device")),
        Ok(vec![])
    );
    assert_eq!(
        filled(|out| tree.node_register_regions("device", out), 1),
        Ok(vec![])
    );
    // The full name still reaches the second node, as the slice form does.
    assert_eq!(
        iterated(tree.iter_node_register_regions("device@1")).unwrap(),
        [BusRegion::new(BusAddress::new(0x1000), 0x100)]
    );
}

/// **The root and a node without a `reg` yield no register regions.**
#[test]
fn the_root_and_a_node_without_a_reg_yield_nothing() {
    let mut blob = rooted(2, 2);
    blob.begin_node(b"soc");
    blob.prop(b"ranges", &[]);
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    for node in [tree.root(), tree.find_node("/soc").expect("the soc")] {
        assert_eq!(iterated(node.iter_register_regions()), Ok(vec![]));
        assert_eq!(filled(|out| node.register_regions(out), 1), Ok(vec![]));
    }
}

/// **`/reserved-memory` is read one region at a time, and a node of that name deeper in the tree is
/// not the reservation list.**
#[test]
fn reserved_memory_is_read_from_the_root_only() {
    let mut blob = rooted(2, 1);
    blob.begin_node(b"soc");
    blob.prop(b"#address-cells", &2u32.to_be_bytes());
    blob.prop(b"#size-cells", &1u32.to_be_bytes());
    blob.begin_node(b"reserved-memory");
    blob.prop(b"#address-cells", &2u32.to_be_bytes());
    blob.prop(b"#size-cells", &1u32.to_be_bytes());
    blob.begin_node(b"deep@1000");
    blob.prop(b"reg", &[register_pair(0x1000, 0x100)].concat());
    blob.end_node();
    blob.end_node();
    blob.end_node();
    blob.begin_node(b"reserved-memory");
    blob.prop(b"#address-cells", &2u32.to_be_bytes());
    blob.prop(b"#size-cells", &1u32.to_be_bytes());
    blob.begin_node(b"kept@80000000");
    let mut pair = Vec::new();
    pair.extend_from_slice(&0x8000_0000u64.to_be_bytes());
    pair.extend_from_slice(&0x1000u32.to_be_bytes());
    blob.prop(b"reg", &pair);
    blob.end_node();
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(
        iterated(tree.iter_reserved_memory_regions()).unwrap(),
        [Region::new(0x8000_0000, 0x1000)],
        "only the root's own `/reserved-memory` is read"
    );
}

/// **A refused memory node ends the walk: a later memory node is not handed out after it.** A
/// caller that skips the `Err` (`flatten`, `filter_map(Result::ok)`) would otherwise take the
/// later bank as all the RAM there is.
#[test]
fn a_refused_memory_node_ends_the_walk() {
    let wrapping = register_pair(u64::MAX, u64::MAX);
    let mut blob = rooted(2, 2);
    blob.begin_node(b"memory@0");
    blob.prop(b"reg", &wrapping);
    blob.end_node();
    blob.begin_node(b"memory@1000");
    blob.prop(b"reg", &register_pair(0x1000, 0x1000));
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let wrapping_at = offset_of(&blob, &wrapping);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let items: Vec<_> = tree
        .iter_memory_regions()
        .map(|item| item.map_err(|error| (error.kind(), error.offset())))
        .collect();
    assert_eq!(
        items,
        [Err((ErrorKind::RegionOverflow, wrapping_at))],
        "the refusal is the last item"
    );
}

/// **A refused child of `/reserved-memory` ends the walk: a later child is not handed out after
/// it.**
#[test]
fn a_refused_reserved_memory_child_ends_the_walk() {
    let wrapping = register_pair(u64::MAX, u64::MAX);
    let mut blob = rooted(2, 2);
    blob.begin_node(b"reserved-memory");
    blob.prop(b"#address-cells", &2u32.to_be_bytes());
    blob.prop(b"#size-cells", &2u32.to_be_bytes());
    blob.begin_node(b"broken@0");
    blob.prop(b"reg", &wrapping);
    blob.end_node();
    blob.begin_node(b"kept@1000");
    blob.prop(b"reg", &register_pair(0x1000, 0x1000));
    blob.end_node();
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let wrapping_at = offset_of(&blob, &wrapping);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let items: Vec<_> = tree
        .iter_reserved_memory_regions()
        .map(|item| item.map_err(|error| (error.kind(), error.offset())))
        .collect();
    assert_eq!(
        items,
        [Err((ErrorKind::RegionOverflow, wrapping_at))],
        "the refusal is the last item"
    );
}

/// **A refused `reg` ends a lookup by name, even when the node repeats the property.** The
/// structure block does not forbid a second `reg` in one node; a walk that went on would hand out
/// the second value's regions after refusing the first.
#[test]
fn a_refused_reg_ends_a_lookup_by_name() {
    let wrapping = register_pair(u64::MAX, u64::MAX);
    let mut blob = rooted(2, 2);
    blob.begin_node(b"device@0");
    blob.prop(b"reg", &wrapping);
    blob.prop(b"reg", &register_pair(0x1000, 0x1000));
    blob.end_node();
    blob.end_node();
    let blob = blob.finish();
    let wrapping_at = offset_of(&blob, &wrapping);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let items: Vec<_> = tree
        .iter_node_register_regions("device")
        .map(|item| item.map_err(|error| (error.kind(), error.offset())))
        .collect();
    assert_eq!(
        items,
        [Err((ErrorKind::RegionOverflow, wrapping_at))],
        "the refusal is the last item"
    );
}
