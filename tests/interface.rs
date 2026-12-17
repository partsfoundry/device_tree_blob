//! The crate's common traits and its `Debug` output, read on the fixtures.

use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob, Error, ErrorKind, Region};
use std::collections::HashSet;

mod common;
use common::fill;

const RISCV: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");

/// **The tree is `Copy`, so two consumers each hold one and read the same answers.**
#[test]
fn a_tree_copies_and_both_copies_answer_alike() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let copy = tree;
    let mut tree_regions = [Region::default(); 4];
    let mut copy_regions = [Region::default(); 4];
    assert_eq!(
        fill(tree.memory_regions(), &mut tree_regions),
        fill(copy.memory_regions(), &mut copy_regions)
    );
    assert_eq!(tree_regions, copy_regions);
}

/// **`Debug` prints the sizes and the block offsets, never the blob's bytes.**
///
/// The derived form printed every byte of the blob and the structure block again, which for a
/// blob of a mebibyte is a mebibyte of log line.
#[test]
fn debug_prints_the_layout_not_the_bytes() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let printed = format!("{tree:?}");
    assert!(printed.starts_with("DeviceTreeBlob {"), "{printed}");
    assert!(
        printed.contains(&format!("total_size_bytes: {}", RISCV.len())),
        "{printed}"
    );
    for field in [
        "structure_offset: ",
        "structure_size: ",
        "strings_offset: ",
        "strings_size: ",
        "reservations_offset: ",
    ] {
        assert!(printed.contains(field), "{printed} lacks {field}");
    }
    assert!(printed.len() < 200, "{printed}");
}

/// **A node prints its name, depth and offset, never the blob behind it.**
#[test]
fn a_node_prints_its_name_and_place_not_the_bytes() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let serial = tree.find_node(b"/soc/serial").unwrap();
    let printed = format!("{serial:?}");
    assert!(printed.starts_with("Node {"), "{printed}");
    assert!(printed.contains("name: serial@10000000"), "{printed}");
    assert!(printed.contains("depth: 3"), "{printed}");
    assert!(printed.contains("contents_offset: "), "{printed}");
    assert!(printed.len() < 100, "{printed}");
}

/// **A region sorts by address and keeps in a set, and an error keeps in a set.**
#[test]
fn regions_sort_by_start_then_size_and_hash() {
    let mut map = [
        Region::new(0x9000_0000, 0x1000),
        Region::new(0x8000_0000, 0x2000),
        Region::new(0x8000_0000, 0x1000),
    ];
    map.sort();
    assert_eq!(
        map,
        [
            Region::new(0x8000_0000, 0x1000),
            Region::new(0x8000_0000, 0x2000),
            Region::new(0x9000_0000, 0x1000),
        ]
    );
    let set: HashSet<Region> = map.iter().copied().chain(map.iter().copied()).collect();
    assert_eq!(set.len(), 3);
    assert_eq!(Region::default(), Region::new(0, 0));

    // An error is a plain value: copied, compared and hashed, as is its kind.
    let magic = DeviceTreeBlob::from_bytes(&[0; 8]).unwrap_err();
    let short = DeviceTreeBlob::from_bytes(&[0xd0, 0x0d, 0xfe, 0xed, 0, 0, 0, 64]).unwrap_err();
    let errors: HashSet<Error> = [magic, magic, short].into_iter().collect();
    assert_eq!(errors.len(), 2);
    let kinds: HashSet<ErrorKind> = errors.iter().map(|error| error.kind()).collect();
    assert_eq!(kinds.len(), 2);
    assert!(kinds.contains(&ErrorKind::Truncated));
}

/// **A bus address prints in hexadecimal, as the tree and the datasheet write it.**
#[test]
fn a_bus_address_prints_in_hexadecimal() {
    let uart = BusAddress::new(0x1000_0000);
    assert_eq!(format!("{uart:?}"), "BusAddress(0x10000000)");
}

/// **A region prints its numbers in hexadecimal, and a bus region nests its bus address.**
#[test]
fn regions_print_their_numbers_in_hexadecimal() {
    let ram = Region::new(0x1000_0000, 0x1000);
    assert_eq!(
        format!("{ram:?}"),
        "Region { start: 0x10000000, size_bytes: 0x1000 }"
    );
    let uart = BusRegion::new(BusAddress::new(0x900_0000), 0x1000);
    assert_eq!(
        format!("{uart:?}"),
        "BusRegion { start: BusAddress(0x9000000), size_bytes: 0x1000 }"
    );
}

/// **A pretty-printed region still prints one field per line, each in hexadecimal.**
#[test]
fn a_pretty_printed_region_keeps_one_field_per_line() {
    let ram = Region::new(0x8000_0000, 0x800_0000);
    assert_eq!(
        format!("{ram:#?}"),
        "Region {\n    start: 0x80000000,\n    size_bytes: 0x8000000,\n}"
    );
}

/// **A `ranges` window prints its PCI address and size in hexadecimal beside its parent bus address.**
#[test]
fn a_pci_range_prints_no_decimal() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let bridge = tree.find_node(b"/soc/pci").unwrap();
    let ranges: Vec<_> = bridge
        .pci_host_bridge_ranges()
        .unwrap()
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let printed = format!("{:?}", ranges[1]);
    assert!(printed.starts_with("PciRange {"), "{printed}");
    assert!(
        printed.contains("pci_address_high_cell: PciAddressHighCell {"),
        "{printed}"
    );
    assert!(
        printed.ends_with(
            "pci_bus_address: 0x40000000, parent_bus_address: BusAddress(0x40000000), size_bytes: 0x40000000 }"
        ),
        "{printed}"
    );
}

/// **An error prints its offset, and a bad magic or a bad token its value, in hexadecimal.**
///
/// `Display` already prints these in hexadecimal; `Debug` agrees, so a logged error reads the
/// same either way. Fields that are not addresses or raw words stay decimal.
#[test]
fn an_error_prints_its_offset_and_raw_words_in_hexadecimal() {
    let error = DeviceTreeBlob::from_bytes(&[0xde, 0xad, 0xbe, 0xef, 0, 0, 0, 0]).unwrap_err();
    assert_eq!(
        format!("{error:?}"),
        "Error { kind: BadMagic { found: 0xdeadbeef }, offset: 0x0 }"
    );
    assert_eq!(
        format!("{error:#?}"),
        "Error {\n    kind: BadMagic {\n        found: 0xdeadbeef,\n    },\n    offset: 0x0,\n}"
    );

    let mut blob = RISCV.to_vec();
    blob[24..28].copy_from_slice(&18u32.to_be_bytes());
    let error = DeviceTreeBlob::from_bytes(&blob).unwrap_err();
    assert_eq!(
        format!("{error:?}"),
        "Error { kind: UnsupportedVersion { version: 17, last_compatible_version: 18 }, offset: 0x18 }"
    );

    let word = |at: usize| u32::from_be_bytes(RISCV[at..at + 4].try_into().unwrap()) as usize;
    let end_offset = word(8) + word(36) - 4;
    let mut blob = RISCV.to_vec();
    blob[end_offset..end_offset + 4].copy_from_slice(&0x2a_u32.to_be_bytes());
    let error = DeviceTreeBlob::from_bytes(&blob).unwrap_err();
    assert_eq!(error.offset(), end_offset);
    assert_eq!(
        format!("{error:?}"),
        format!("Error {{ kind: BadToken {{ token: 0x2a }}, offset: {end_offset:#x} }}")
    );
}
