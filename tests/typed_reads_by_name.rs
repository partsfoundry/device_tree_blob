//! Typed reads by name on a node: `Node::property_u32`, `property_u64`, `property_str`,
//! `property_str_list` and `property_cells`. Each reads a well-formed value, answers `Ok(None)`
//! for a property the node does not have, and refuses a malformed value with `BadValue` at the
//! value's own offset.

use device_tree_blob::{DeviceTreeBlob, Error, ErrorKind, Node};

const RISCV: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");
const JH7110: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// A blob whose root has one child `dev` carrying the property `name` with `value`, assembled by
/// hand so the value can be one `dtc` would not write: a 40-byte header, the reservation block's
/// all-zero terminator, the structure block and the strings block.
fn tree_with(name: &[u8], value: &[u8]) -> Vec<u8> {
    fn word(structure: &mut Vec<u8>, word: u32) {
        structure.extend_from_slice(&word.to_be_bytes());
    }
    fn pad(structure: &mut Vec<u8>) {
        while !structure.len().is_multiple_of(4) {
            structure.push(0);
        }
    }
    let mut strings = Vec::new();
    let mut structure = Vec::new();
    word(&mut structure, 1); // FDT_BEGIN_NODE, the root
    word(&mut structure, 0); // its empty name, padded
    word(&mut structure, 1); // FDT_BEGIN_NODE
    structure.extend_from_slice(b"dev\0");
    word(&mut structure, 3); // FDT_PROP
    word(&mut structure, value.len() as u32);
    word(&mut structure, strings.len() as u32);
    strings.extend_from_slice(name);
    strings.push(0);
    structure.extend_from_slice(value);
    pad(&mut structure);
    word(&mut structure, 2); // FDT_END_NODE, dev
    word(&mut structure, 2); // FDT_END_NODE, the root
    word(&mut structure, 9); // FDT_END
    let off_structure = 56;
    let off_strings = off_structure + structure.len();
    let total = off_strings + strings.len();
    let mut blob = Vec::with_capacity(total);
    for header_word in [
        0xd00d_feed,
        total as u32,
        off_structure as u32,
        off_strings as u32,
        40,
        17,
        16,
        0,
        strings.len() as u32,
        structure.len() as u32,
    ] {
        blob.extend_from_slice(&header_word.to_be_bytes());
    }
    blob.extend_from_slice(&[0; 16]);
    blob.extend_from_slice(&structure);
    blob.extend_from_slice(&strings);
    blob
}

/// The child `dev` of a blob from [`tree_with`].
fn dev<'a>(tree: &DeviceTreeBlob<'a>) -> Node<'a> {
    tree.find_node("/dev").expect("the child")
}

/// Asserts `result` is `BadValue` at the offset where `dev`'s property `name` starts in `blob`.
fn refused_at_value<T: core::fmt::Debug>(
    result: Result<Option<T>, Error>,
    blob: &[u8],
    dev: Node<'_>,
    name: &str,
) {
    let value = dev.property(name).expect("the property is there");
    let error = result.expect_err("a malformed value is refused");
    assert_eq!(error.kind(), ErrorKind::BadValue);
    assert_eq!(
        error.offset(),
        value.as_ptr() as usize - blob.as_ptr() as usize
    );
}

#[test]
fn property_u32_reads_a_cell() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let serial = tree.find_compatible("ns16550a").expect("QEMU's UART");
    assert_eq!(serial.property_u32("clock-frequency"), Ok(Some(3_686_400)));
}

#[test]
fn property_u32_answers_none_for_an_absent_property() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let serial = tree.find_compatible("ns16550a").expect("QEMU's UART");
    assert_eq!(serial.property_u32("reg-shift"), Ok(None));
}

#[test]
fn property_u32_refuses_a_value_that_is_not_four_bytes() {
    let blob = tree_with(b"reg-shift", &[0, 0, 2]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let dev = dev(&tree);
    refused_at_value(dev.property_u32("reg-shift"), &blob, dev, "reg-shift");
}

#[test]
fn property_u64_reads_an_integer() {
    let tree = DeviceTreeBlob::from_bytes(JH7110).unwrap();
    let point = tree
        .find_node("/opp-table-0/opp-1500000000")
        .expect("the board's fastest operating point");
    assert_eq!(point.property_u64("opp-hz"), Ok(Some(1_500_000_000)));
}

#[test]
fn property_u64_answers_none_for_an_absent_property() {
    let tree = DeviceTreeBlob::from_bytes(JH7110).unwrap();
    let point = tree
        .find_node("/opp-table-0/opp-1500000000")
        .expect("the board's fastest operating point");
    assert_eq!(point.property_u64("opp-peak-kBps"), Ok(None));
}

#[test]
fn property_u64_refuses_a_value_that_is_not_eight_bytes() {
    let blob = tree_with(b"opp-hz", &[0, 0, 0, 1]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let dev = dev(&tree);
    refused_at_value(dev.property_u64("opp-hz"), &blob, dev, "opp-hz");
}

#[test]
fn property_str_reads_a_string() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    assert_eq!(
        tree.root().property_str("model"),
        Ok(Some("riscv-virtio,qemu"))
    );
}

#[test]
fn property_str_answers_none_for_an_absent_property() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    assert_eq!(tree.root().property_str("serial-number"), Ok(None));
}

#[test]
fn property_str_refuses_a_value_without_its_terminator() {
    let blob = tree_with(b"model", b"unterminated");
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let dev = dev(&tree);
    refused_at_value(dev.property_str("model"), &blob, dev, "model");
}

#[test]
fn property_str_refuses_a_list_of_two_strings() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let plic = tree
        .find_node("/soc/plic")
        .expect("QEMU's interrupt controller");
    refused_at_value(plic.property_str("compatible"), RISCV, plic, "compatible");
}

#[test]
fn property_str_list_reads_every_entry() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let plic = tree
        .find_node("/soc/plic")
        .expect("QEMU's interrupt controller");
    let entries = plic
        .property_str_list("compatible")
        .expect("a well-formed list")
        .expect("the plic says what it is");
    let names: Vec<&str> = entries.collect();
    assert_eq!(names, ["sifive,plic-1.0.0", "riscv,plic0"]);
}

#[test]
fn property_str_list_answers_none_for_an_absent_property() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let plic = tree
        .find_node("/soc/plic")
        .expect("QEMU's interrupt controller");
    assert!(plic.property_str_list("clock-names").unwrap().is_none());
}

#[test]
fn property_str_list_refuses_an_entry_that_is_not_utf8() {
    let blob = tree_with(b"compatible", b"vendor,part\0\xff\0");
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let dev = dev(&tree);
    refused_at_value(
        dev.property_str_list("compatible"),
        &blob,
        dev,
        "compatible",
    );
}

#[test]
fn property_cells_reads_every_cell() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let pci = tree.find_node("/soc/pci").expect("QEMU's PCI host bridge");
    let cells = pci
        .property_cells("bus-range")
        .expect("whole cells")
        .expect("the bridge names its buses");
    let buses: Vec<u32> = cells.collect();
    assert_eq!(buses, [0, 0xff]);
}

#[test]
fn property_cells_answers_none_for_an_absent_property() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let pci = tree.find_node("/soc/pci").expect("QEMU's PCI host bridge");
    assert!(pci.property_cells("interrupts").unwrap().is_none());
}

#[test]
fn property_cells_refuses_a_value_that_is_not_whole_cells() {
    let blob = tree_with(b"reg", &[0, 0, 0, 1, 0, 0]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let dev = dev(&tree);
    refused_at_value(dev.property_cells("reg"), &blob, dev, "reg");
}

#[test]
fn reads_by_name_find_only_the_nodes_own_property() {
    // `#address-cells` is on the root and on /soc; a child of /soc that lacks it reads `None`,
    // not its parent's value.
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    let serial = tree.find_compatible("ns16550a").expect("QEMU's UART");
    assert_eq!(serial.property_u32("#address-cells"), Ok(None));
}
