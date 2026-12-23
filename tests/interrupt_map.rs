//! A nexus node's `interrupt-map`, read from QEMU's two `virt` machines, the JH7110 board, and
//! trees built by hand to hold what no firmware should write.
//!
//! The JH7110 fixture is the `VisionFive` 2 v1.3b tree from the Linux kernel source; its notice file
//! beside it says how it was built and carries its license.

use device_tree_blob::{DeviceTreeBlob, Error, ErrorKind, InterruptMapEntry, Node};

const QEMU_RISCV64_VIRT: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");
const QEMU_AARCH64_VIRT: &[u8] = include_bytes!("fixtures/qemu-aarch64-virt.dtb");
const VISIONFIVE_2: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// One entry, flattened for comparison: child address, child specifier, parent's name, parent unit
/// address and parent specifier.
type FlatEntry = (Vec<u32>, Vec<u32>, Vec<u8>, Vec<u32>, Vec<u32>);

fn flatten(entry: InterruptMapEntry<'_>) -> FlatEntry {
    (
        entry.child_unit_address().to_vec(),
        entry.child_specifier().to_vec(),
        entry.interrupt_parent().name().to_vec(),
        entry.parent_unit_address().to_vec(),
        entry.parent_specifier().to_vec(),
    )
}

/// Every entry of `node`'s map, or the first refusal.
fn entries(node: Node<'_>) -> Result<Vec<FlatEntry>, Error> {
    Ok(node
        .interrupt_map()?
        .expect("the node has `interrupt-map`")
        .map(flatten)
        .collect())
}

/// Where the value of `node`'s property `name` starts in `blob`.
fn value_offset(blob: &[u8], node: Node<'_>, name: &[u8]) -> usize {
    node.property(name).unwrap().as_ptr() as usize - blob.as_ptr() as usize
}

#[test]
#[cfg_attr(
    miri,
    ignore = "decodes every entry of the fixture's map and walks the fixture's nodes for each"
)]
fn qemu_riscv64_virt_maps_each_device_and_pin_to_the_plic() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let bridge = tree.find_node(b"/soc/pci").expect("QEMU's PCI bridge");
    let found = entries(bridge).unwrap();
    assert_eq!(found.len(), 16);
    // QEMU's four devices, each pin rotated as the PCI swizzle rotates it.
    let expected = [
        (0x0000, 1, 32),
        (0x0000, 2, 33),
        (0x0000, 3, 34),
        (0x0000, 4, 35),
        (0x0800, 1, 33),
        (0x0800, 2, 34),
        (0x0800, 3, 35),
        (0x0800, 4, 32),
        (0x1000, 1, 34),
        (0x1000, 2, 35),
        (0x1000, 3, 32),
        (0x1000, 4, 33),
        (0x1800, 1, 35),
        (0x1800, 2, 32),
        (0x1800, 3, 33),
        (0x1800, 4, 34),
    ];
    for (index, (device, pin, input)) in expected.iter().enumerate() {
        assert_eq!(
            found[index],
            (
                vec![*device, 0, 0],
                vec![*pin],
                b"plic@c000000".to_vec(),
                vec![],
                vec![*input],
            ),
            "entry {index}"
        );
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "decodes every entry of the fixture's map and walks the fixture's nodes for each"
)]
fn qemu_aarch64_virt_maps_each_pin_to_the_gic_three_cell_specifier() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_AARCH64_VIRT).unwrap();
    let bridge = tree.find_node(b"/pcie").expect("QEMU's PCI bridge");
    let found = entries(bridge).unwrap();
    assert_eq!(found.len(), 16);
    let expected = [
        (0x0000, 1, 3),
        (0x0000, 2, 4),
        (0x0000, 3, 5),
        (0x0000, 4, 6),
        (0x0800, 1, 4),
        (0x0800, 2, 5),
        (0x0800, 3, 6),
        (0x0800, 4, 3),
        (0x1000, 1, 5),
        (0x1000, 2, 6),
        (0x1000, 3, 3),
        (0x1000, 4, 4),
        (0x1800, 1, 6),
        (0x1800, 2, 3),
        (0x1800, 3, 4),
        (0x1800, 4, 5),
    ];
    for (index, (device, pin, spi)) in expected.iter().enumerate() {
        assert_eq!(
            found[index],
            (
                vec![*device, 0, 0],
                vec![*pin],
                b"intc@8000000".to_vec(),
                vec![0, 0],
                vec![0, *spi, 4],
            ),
            "entry {index}"
        );
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "the JH7110 fixture's 181-node tree is walked for every entry; the native run and the hand-built tests cover it"
)]
fn the_jh7110_map_routes_every_pin_and_its_mask_ignores_the_unit() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    let bridge = tree
        .find_node(b"/soc/pcie@940000000")
        .expect("the JH7110's PCIe bridge");
    let found = entries(bridge).unwrap();
    assert_eq!(
        found,
        [
            (
                vec![0, 0, 0],
                vec![1],
                b"interrupt-controller".to_vec(),
                vec![],
                vec![1]
            ),
            (
                vec![0, 0, 0],
                vec![2],
                b"interrupt-controller".to_vec(),
                vec![],
                vec![2]
            ),
            (
                vec![0, 0, 0],
                vec![3],
                b"interrupt-controller".to_vec(),
                vec![],
                vec![3]
            ),
            (
                vec![0, 0, 0],
                vec![4],
                b"interrupt-controller".to_vec(),
                vec![],
                vec![4]
            ),
        ]
    );
    // The mask is <0 0 0 7>: every address cell is ignored, so any device and function reaches the
    // pin's entry.
    let entry = bridge
        .find_interrupt_map_entry(&[0xdead_beef, 0x1234, 0x5678], &[3])
        .unwrap()
        .expect("pin 3");
    assert_eq!(entry.parent_specifier(), [3]);
    assert!(
        bridge
            .find_interrupt_map_entry(&[0, 0, 0], &[5])
            .unwrap()
            .is_none()
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "each lookup decodes every entry of the fixture's map and walks the fixture's nodes for each"
)]
fn the_riscv64_lookup_applies_the_device_and_pin_mask() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let bridge = tree.find_node(b"/soc/pci").unwrap();

    for (device, pin, input) in [
        (0x0000, 1, 32),
        (0x0800, 2, 34),
        (0x1000, 3, 32),
        (0x1800, 4, 34),
    ] {
        let entry = bridge
            .find_interrupt_map_entry(&[device, 0, 0], &[pin])
            .unwrap()
            .expect("a mapped pin");
        assert_eq!(entry.parent_specifier(), [input], "{device:#x} pin {pin}");
    }
    // The mask keeps only bits 11 and 12 of the first cell; everything else may be anything.
    let entry = bridge
        .find_interrupt_map_entry(&[0xffff_ffff, 0xaaaa, 0xbbbb], &[1])
        .unwrap()
        .expect("device 0x1800's pin 1");
    assert_eq!(entry.parent_specifier(), [35]);
    // A pin outside 1 to 4, and pin 0, match no entry.
    assert!(
        bridge
            .find_interrupt_map_entry(&[0, 0, 0], &[5])
            .unwrap()
            .is_none()
    );
    assert!(
        bridge
            .find_interrupt_map_entry(&[0, 0, 0], &[0])
            .unwrap()
            .is_none()
    );
    // A pair of the wrong width is refused at the map's value.
    let error = bridge.find_interrupt_map_entry(&[0, 0], &[1]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);
    assert_eq!(
        error.offset(),
        value_offset(QEMU_RISCV64_VIRT, bridge, b"interrupt-map")
    );
    let error = bridge
        .find_interrupt_map_entry(&[0, 0, 0], &[1, 2])
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);
}

#[test]
fn an_absent_mask_compares_every_child_cell_and_a_zero_mask_compares_none() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: false,
    }];
    // Two entries of (address, specifier, phandle, parent specifier).
    let map = [1, 1, 5, 10, 2, 1, 5, 11];
    let without = build(&Tree {
        unit_cells: Some(1),
        interrupt_cells: Some(1),
        map: &map,
        mask: None,
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&without).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    assert_eq!(
        nexus
            .find_interrupt_map_entry(&[1], &[1])
            .unwrap()
            .unwrap()
            .parent_specifier(),
        [10]
    );
    assert_eq!(
        nexus
            .find_interrupt_map_entry(&[2], &[1])
            .unwrap()
            .unwrap()
            .parent_specifier(),
        [11]
    );
    assert!(
        nexus
            .find_interrupt_map_entry(&[3], &[1])
            .unwrap()
            .is_none()
    );
    // A mask of zeroes makes the first entry match whatever the pair holds.
    let zero = [0, 0];
    let masked = build(&Tree {
        unit_cells: Some(1),
        interrupt_cells: Some(1),
        map: &map,
        mask: Some(&zero),
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&masked).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    assert_eq!(
        nexus
            .find_interrupt_map_entry(&[3], &[1])
            .unwrap()
            .unwrap()
            .parent_specifier(),
        [10]
    );
    // The address is compared and the specifier is not.
    let unit_only = [0xffff_ffff, 0];
    let masked = build(&Tree {
        unit_cells: Some(1),
        interrupt_cells: Some(1),
        map: &map,
        mask: Some(&unit_only),
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&masked).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    assert_eq!(
        nexus
            .find_interrupt_map_entry(&[2], &[9])
            .unwrap()
            .unwrap()
            .parent_specifier(),
        [11]
    );
}

#[test]
fn each_entry_reads_its_own_parents_counts() {
    let parents = [
        Parent {
            name: b"first",
            handle: 5,
            unit_cells: Some(0),
            interrupt_cells: Some(1),
            legacy: false,
        },
        Parent {
            name: b"second",
            handle: 6,
            unit_cells: Some(1),
            interrupt_cells: Some(2),
            legacy: false,
        },
    ];
    // A one-cell child specifier (the nexus declares `#address-cells = <0>`), then for the first
    // parent a handle and one specifier cell, and for the second a handle, one address cell and
    // two specifier cells.
    let map = [1, 5, 10, 2, 6, 0x40, 0, 11];
    let blob = build(&Tree {
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        map: &map,
        mask: None,
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let found = entries(nexus).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(
        found[0],
        (vec![], vec![1], b"first".to_vec(), vec![], vec![10])
    );
    assert_eq!(
        found[1],
        (vec![], vec![2], b"second".to_vec(), vec![0x40], vec![0, 11])
    );
    assert_eq!(
        nexus
            .find_interrupt_map_entry(&[], &[2])
            .unwrap()
            .unwrap()
            .parent_specifier(),
        [0, 11]
    );
}

#[test]
fn a_parent_that_declares_no_unit_cells_takes_zero() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: None,
        interrupt_cells: Some(1),
        legacy: false,
    }];
    let map = [7, 1, 5, 9];
    let blob = build(&Tree {
        unit_cells: Some(1),
        interrupt_cells: Some(1),
        map: &map,
        mask: None,
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let entry = nexus.interrupt_map().unwrap().unwrap().next().unwrap();
    assert!(entry.parent_unit_address().is_empty());
    assert_eq!(entry.parent_specifier(), [9]);
}

#[test]
fn a_parent_that_names_no_node_refuses_the_whole_map() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: false,
    }];
    // The first entry is whole; the second names handle 99, which no node carries.
    let map = [1, 1, 5, 10, 2, 1, 99, 11];
    let blob = build(&Tree {
        unit_cells: Some(1),
        interrupt_cells: Some(1),
        map: &map,
        mask: None,
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let at = value_offset(&blob, nexus, b"interrupt-map");
    // The map is refused at the second entry, though the first is whole.
    let error = nexus.interrupt_map().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.offset(), at + 16);
    // The lookup refuses the same entry, and answers not even the first.
    for child_unit in [1, 2] {
        let error = nexus
            .find_interrupt_map_entry(&[child_unit], &[1])
            .unwrap_err();
        assert_eq!(
            (error.kind(), error.offset()),
            (ErrorKind::NotFound, at + 16)
        );
    }
}

/// **A map whose entries leave out the parent's unit address is refused whole, and no pin of it
/// answers.** This is the shape of the Layerscape external interrupt controllers
/// (`fsl,ls2080a-extirq` and its kin): `#address-cells = <0>`, `#interrupt-cells = <2>`, mask
/// `<0xf 0>`, and entries written `<pin 0 &gic GIC_SPI n IRQ_TYPE_LEVEL_HIGH>` against a version
/// 3 generic interrupt controller that declares `#address-cells = <2>`. Read by the format, the first entry takes two cells of the
/// second, the second reads a handle of 1, and the third reads a handle of 3, which names no node.
/// A lookup that answered before reading the third would give pins 0 and 1 wrong specifiers.
#[test]
fn a_map_that_omits_the_parents_unit_cells_answers_no_pin() {
    const GIC: u32 = 1;
    let parents = [Parent {
        name: b"interrupt-controller@6000000",
        handle: GIC,
        unit_cells: Some(2),
        interrupt_cells: Some(3),
        legacy: false,
    }];
    let map: Vec<u32> = (0..12).flat_map(|pin| [pin, 0, GIC, 0, pin, 4]).collect();
    let blob = build(&Tree {
        unit_cells: Some(0),
        interrupt_cells: Some(2),
        map: &map,
        mask: Some(&[0xf, 0]),
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    // Two misread entries of eight cells each, then the third names handle 3.
    let at = value_offset(&blob, nexus, b"interrupt-map") + 2 * 8 * 4;
    let error = nexus.interrupt_map().unwrap_err();
    assert_eq!((error.kind(), error.offset()), (ErrorKind::NotFound, at));
    for pin in 0..12 {
        let error = nexus.find_interrupt_map_entry(&[], &[pin, 0]).unwrap_err();
        assert_eq!(
            (error.kind(), error.offset()),
            (ErrorKind::NotFound, at),
            "pin {pin}"
        );
    }
}

#[test]
fn the_invalid_handles_name_no_node() {
    // Handle 0 and 0xffff_ffff are invalid, as libfdt treats them; a node that declares one is
    // not a parent.
    for handle in [0, u32::MAX] {
        let parents = [Parent {
            name: b"intc",
            handle,
            unit_cells: Some(0),
            interrupt_cells: Some(1),
            legacy: false,
        }];
        let map = [1, 1, handle, 10];
        let blob = build(&Tree {
            unit_cells: Some(1),
            interrupt_cells: Some(1),
            map: &map,
            mask: None,
            parents: &parents,
        });
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let nexus = tree.find_node(b"/nexus").unwrap();
        let at = value_offset(&blob, nexus, b"interrupt-map");
        let error = nexus.interrupt_map().unwrap_err();
        assert_eq!((error.kind(), error.offset()), (ErrorKind::NotFound, at));
    }
}

#[test]
fn the_legacy_linux_phandle_names_the_parent() {
    let parents = [Parent {
        name: b"intc",
        handle: 7,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: true,
    }];
    let map = [1, 1, 7, 12];
    let blob = build(&Tree {
        unit_cells: Some(1),
        interrupt_cells: Some(1),
        map: &map,
        mask: None,
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let entry = nexus.interrupt_map().unwrap().unwrap().next().unwrap();
    assert_eq!(entry.interrupt_parent().name(), b"intc");
    assert_eq!(entry.parent_specifier(), [12]);
}

#[test]
fn a_nexus_without_both_counts_or_out_of_range_is_refused() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: false,
    }];
    let map = [1, 1, 5, 10];
    for (unit_cells, interrupt_cells) in [
        (None, Some(1)),
        (Some(1), None),
        (Some(5), Some(1)),
        (Some(1), Some(0)),
        (Some(1), Some(5)),
    ] {
        let blob = build(&Tree {
            unit_cells,
            interrupt_cells,
            map: &map,
            mask: None,
            parents: &parents,
        });
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let nexus = tree.find_node(b"/nexus").unwrap();
        let error = nexus.interrupt_map().unwrap_err();
        assert_eq!(
            (error.kind(), error.offset()),
            (
                ErrorKind::BadValue,
                value_offset(&blob, nexus, b"interrupt-map")
            ),
            "{unit_cells:?}/{interrupt_cells:?}"
        );
    }
}

#[test]
fn a_parents_counts_that_are_missing_malformed_or_out_of_range_are_refused() {
    let map = [1, 1, 5, 10];
    // The parent must declare `#interrupt-cells`.
    for interrupt_cells in [None, Some(0), Some(5)] {
        let parents = [Parent {
            name: b"intc",
            handle: 5,
            unit_cells: Some(0),
            interrupt_cells,
            legacy: false,
        }];
        let blob = build(&Tree {
            unit_cells: Some(1),
            interrupt_cells: Some(1),
            map: &map,
            mask: None,
            parents: &parents,
        });
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let nexus = tree.find_node(b"/nexus").unwrap();
        let at = value_offset(&blob, nexus, b"interrupt-map");
        let error = nexus.interrupt_map().unwrap_err();
        assert_eq!((error.kind(), error.offset()), (ErrorKind::BadValue, at));
    }
    // A count that is two cells is not one, and an address count above the maximum is refused.
    for (unit_cells, interrupt_cells) in [
        (&[0u32, 0][..], &[1u32][..]),
        (&[0u32][..], &[1u32, 1]),
        (&[5u32][..], &[1u32][..]),
    ] {
        let mut blob = Blob::default();
        blob.begin_node(b"").cells(b"#address-cells", &[2]);
        blob.begin_node(b"nexus")
            .cells(b"#address-cells", &[1])
            .cells(b"#interrupt-cells", &[1])
            .cells(b"interrupt-map", &map)
            .end_node();
        blob.begin_node(b"intc");
        blob.property(b"#address-cells", &raw_cells(unit_cells));
        blob.property(b"#interrupt-cells", &raw_cells(interrupt_cells));
        blob.cells(b"phandle", &[5]).end_node();
        let blob = blob.end_node().finish();
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let nexus = tree.find_node(b"/nexus").unwrap();
        let at = value_offset(&blob, nexus, b"interrupt-map");
        let error = nexus.interrupt_map().unwrap_err();
        assert_eq!((error.kind(), error.offset()), (ErrorKind::BadValue, at));
    }
}

#[test]
fn the_map_value_must_be_a_whole_number_of_cells() {
    let mut blob = Blob::default();
    blob.begin_node(b"")
        .cells(b"#address-cells", &[2])
        .begin_node(b"nexus")
        .cells(b"#address-cells", &[1])
        .cells(b"#interrupt-cells", &[1])
        .property(b"interrupt-map", &[0, 0, 0])
        .end_node()
        .end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let error = nexus.interrupt_map().unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (
            ErrorKind::BadValue,
            value_offset(&blob, nexus, b"interrupt-map")
        )
    );
}

#[test]
fn a_value_that_ends_inside_an_entry_is_refused_at_that_entry() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: false,
    }];
    // The first entry is whole; the second has no parent specifier.
    let map = [1, 1, 5, 10, 2, 1, 5];
    let blob = build(&Tree {
        unit_cells: Some(1),
        interrupt_cells: Some(1),
        map: &map,
        mask: None,
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let at = value_offset(&blob, nexus, b"interrupt-map");
    let error = nexus.interrupt_map().unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (ErrorKind::BadValue, at + 16)
    );
    let error = nexus.find_interrupt_map_entry(&[1], &[1]).unwrap_err();
    assert_eq!(
        (error.kind(), error.offset()),
        (ErrorKind::BadValue, at + 16)
    );
}

#[test]
fn a_node_without_a_map_answers_none() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let chosen = tree.find_node(b"/chosen").unwrap();
    assert!(chosen.interrupt_map().unwrap().is_none());
    assert!(chosen.find_interrupt_map_entry(&[], &[]).unwrap().is_none());
}

#[test]
fn an_empty_map_has_no_entries_and_matches_nothing() {
    let mut blob = Blob::default();
    blob.begin_node(b"")
        .cells(b"#address-cells", &[2])
        .begin_node(b"nexus")
        .cells(b"#address-cells", &[1])
        .cells(b"#interrupt-cells", &[1])
        .property(b"interrupt-map", &[])
        .end_node()
        .end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let mut map = nexus.interrupt_map().unwrap().unwrap();
    assert!(map.next().is_none());
    assert!(
        nexus
            .find_interrupt_map_entry(&[0], &[0])
            .unwrap()
            .is_none()
    );
}

#[test]
fn the_full_eight_child_cells_are_compared() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: false,
    }];
    // Four address cells and four specifier cells, the most the counts allow.
    let map = [1, 2, 3, 4, 5, 6, 7, 8, 5, 10];
    let mask = [u32::MAX; 8];
    let blob = build(&Tree {
        unit_cells: Some(4),
        interrupt_cells: Some(4),
        map: &map,
        mask: Some(&mask),
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    assert!(
        nexus
            .find_interrupt_map_entry(&[1, 2, 3, 4], &[5, 6, 7, 8])
            .unwrap()
            .is_some()
    );
    // The fourth specifier cell is compared: 9 is not 8.
    assert!(
        nexus
            .find_interrupt_map_entry(&[1, 2, 3, 4], &[5, 6, 7, 9])
            .unwrap()
            .is_none()
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "decodes every entry of the fixture's map and walks the fixture's nodes for each"
)]
fn an_entry_prints_its_cells_and_parent_name() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let bridge = tree.find_node(b"/soc/pci").unwrap();
    let entry = bridge.interrupt_map().unwrap().unwrap().next().unwrap();
    let printed = format!("{entry:?}");
    assert!(printed.starts_with("InterruptMapEntry {"), "{printed}");
    assert!(
        printed.contains("child_unit_address: [0, 0, 0]"),
        "{printed}"
    );
    assert!(printed.contains("child_specifier: [1]"), "{printed}");
    assert!(printed.contains("interrupt_parent: "), "{printed}");
    assert!(printed.contains("plic@c000000"), "{printed}");
    assert!(printed.contains("parent_unit_address: []"), "{printed}");
    assert!(printed.contains("parent_specifier: [32]"), "{printed}");
}

#[test]
fn the_mask_must_match_the_child_width() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: false,
    }];
    let map = [1, 1, 5, 10];
    for mask in [&[0xffff_ffff][..], &[0xffff_ffff, 0, 0]] {
        let blob = build(&Tree {
            unit_cells: Some(1),
            interrupt_cells: Some(1),
            map: &map,
            mask: Some(mask),
            parents: &parents,
        });
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let nexus = tree.find_node(b"/nexus").unwrap();
        let error = nexus.find_interrupt_map_entry(&[1], &[1]).unwrap_err();
        assert_eq!(
            (error.kind(), error.offset()),
            (
                ErrorKind::BadValue,
                value_offset(&blob, nexus, b"interrupt-map-mask")
            ),
            "{mask:?}"
        );
    }
}

#[test]
fn the_walk_knows_its_length() {
    let parents = [Parent {
        name: b"intc",
        handle: 5,
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        legacy: false,
    }];
    // Two whole three-cell entries.
    let map = [1, 5, 10, 2, 5, 11];
    let blob = build(&Tree {
        unit_cells: Some(0),
        interrupt_cells: Some(1),
        map: &map,
        mask: None,
        parents: &parents,
    });
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let nexus = tree.find_node(b"/nexus").unwrap();
    let mut walk = nexus.interrupt_map().unwrap().unwrap();
    assert_eq!(walk.size_hint(), (2, Some(2)));
    assert!(walk.next().is_some());
    assert_eq!(walk.size_hint(), (1, Some(1)));
    assert!(walk.next().is_some());
    assert_eq!(walk.size_hint(), (0, Some(0)));
    assert!(walk.next().is_none());
    assert!(walk.next().is_none());
    assert_eq!(walk.size_hint(), (0, Some(0)));
}

/// One interrupt controller under the root.
struct Parent<'a> {
    name: &'a [u8],
    handle: u32,
    unit_cells: Option<u32>,
    interrupt_cells: Option<u32>,
    /// Write `linux,phandle` in place of `phandle`.
    legacy: bool,
}

/// The shape of a hand-built tree: a nexus under the root, and its parents beside it.
struct Tree<'a> {
    unit_cells: Option<u32>,
    interrupt_cells: Option<u32>,
    map: &'a [u32],
    mask: Option<&'a [u32]>,
    parents: &'a [Parent<'a>],
}

fn build(tree: &Tree<'_>) -> Vec<u8> {
    let mut blob = Blob::default();
    blob.begin_node(b"").cells(b"#address-cells", &[2]);
    blob.begin_node(b"nexus");
    if let Some(cells) = tree.unit_cells {
        blob.cells(b"#address-cells", &[cells]);
    }
    if let Some(cells) = tree.interrupt_cells {
        blob.cells(b"#interrupt-cells", &[cells]);
    }
    blob.cells(b"interrupt-map", tree.map);
    if let Some(mask) = tree.mask {
        blob.cells(b"interrupt-map-mask", mask);
    }
    blob.end_node();
    for parent in tree.parents {
        blob.begin_node(parent.name);
        if let Some(cells) = parent.unit_cells {
            blob.cells(b"#address-cells", &[cells]);
        }
        if let Some(cells) = parent.interrupt_cells {
            blob.cells(b"#interrupt-cells", &[cells]);
        }
        blob.property(
            if parent.legacy {
                b"linux,phandle"
            } else {
                b"phandle"
            },
            &parent.handle.to_be_bytes(),
        );
        blob.property(b"interrupt-controller", &[]);
        blob.end_node();
    }
    blob.end_node().finish()
}

/// A property value of big-endian cells.
fn raw_cells(cells: &[u32]) -> Vec<u8> {
    cells.iter().flat_map(|cell| cell.to_be_bytes()).collect()
}

/// Enough of a device tree to hold the nexus and its parents, built from parts: the header, an
/// empty reservation block, the structure block and the strings block.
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
