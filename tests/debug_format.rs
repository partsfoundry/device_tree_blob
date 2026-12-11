//! Tests for the custom Debug implementations of [`BusAddress`], [`Region`], and [`BusRegion`].
//!
//! These tests ensure that the Debug output for these structs displays numeric values
//! in hexadecimal format as required by issue #35.

use device_tree_blob::{BusAddress, BusRegion, Region};

/// Test that the Debug implementations format numeric values in hexadecimal.
#[test]
fn test_debug_formats() {
    // Test BusAddress debug format
    let bus_address = BusAddress::new(0x1000_0000);
    let debug_output = format!("{:?}", bus_address);
    assert_eq!(debug_output, "BusAddress(0x10000000)");

    // Test Region debug format
    let region = Region::new(0x1000_0000, 0x1000);
    let debug_output = format!("{:?}", region);
    assert_eq!(
        debug_output,
        "Region { start: 0x10000000, size_bytes: 0x1000 }"
    );

    // Test BusRegion debug format
    let bus_region = BusRegion::new(BusAddress::new(0x9000000), 0x1000);
    let debug_output = format!("{:?}", bus_region);
    assert_eq!(
        debug_output,
        "BusRegion { start: BusAddress(0x9000000), size_bytes: 0x1000 }"
    );
}
