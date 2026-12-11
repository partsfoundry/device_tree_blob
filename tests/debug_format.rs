//! The `Debug` output of a bus address and of a region, in hexadecimal.

use device_tree_blob::{BusAddress, BusRegion, Region};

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
