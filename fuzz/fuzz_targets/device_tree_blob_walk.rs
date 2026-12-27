//! Fuzz the device-tree parser with arbitrary bytes, through every accessor a program that parses a
//! blob at boot may call.
//!
//! A device tree is often parsed before anything else exists, from bytes an emulator, a bootloader
//! or a board's firmware wrote; a panic there is a machine that cannot boot and cannot say why.
//! The crate's Kani harnesses prove the leaf readers (`be32`, `be64`) total but not
//! the walkers, whose depth counter, per-depth stacks and current-node slot are indexed by numbers
//! the blob controls. This target found an out-of-bounds index in `node_register_regions` within seconds of its
//! first run (`tests/hostile.rs` keeps its regression).

#![no_main]

use device_tree_blob::{
    DeviceTreeBlob, Error, ErrorKind, MAXIMUM_CELLS, MissingCellCounts, ReadOptions,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(dtb) = DeviceTreeBlob::from_bytes(data) else {
        return;
    };

    // Each region walk ends at its first refusal: nothing follows an `Err`.
    let _ = dtb.total_size_bytes();
    ends_at_its_refusal(dtb.memory_reservations());
    ends_at_its_refusal(dtb.memory_regions());
    ends_at_its_refusal(dtb.reserved_memory_regions());
    let _ = dtb.initial_ramdisk();

    // The lookups that take a caller-supplied node name, with real names (`intc`/`plic`,
    // `pl031`/`goldfish-rtc`, `virtio_mmio`). The one-letter `a` is the name a fuzzer reaches
    // cheapest, which takes the walk to the decode path.
    for node in [&b"a"[..], b"intc", b"plic", b"memory", b"virtio_mmio"] {
        ends_at_its_refusal(dtb.node_register_regions(node));
        let _ = dtb.node_property(node, b"reg");
        let _ = dtb.node_property(node, b"compatible");
        // The inherited variant keeps a per-depth value stack the blob's nesting indexes, which is
        // the same shape as the `node_register_regions` cell stacks this target already caught a real
        // out-of-bounds in. `interrupts` beside `interrupt-parent` because that pair is the
        // read a caller makes to find a device's interrupt line.
        let _ = dtb.node_property_inherited(node, b"interrupt-parent");
        let _ = dtb.node_property(node, b"interrupts");
    }
    // The phandle walks: whatever `interrupt-parent` bytes the blob offers, followed to the node
    // and to one property of it, plus a constant needle so the walk runs even when the property is
    // absent. The two ends of the range are the handles libfdt refuses.
    if let Ok(Some(parent)) = dtb.node_property_inherited(b"a", b"interrupt-parent")
        && parent.len() >= 4
    {
        let ph = u32::from_be_bytes([parent[0], parent[1], parent[2], parent[3]]);
        let _ = dtb.find_pointer_handle(ph);
        let _ = dtb.pointer_handle_property(ph, b"#interrupt-cells");
    }
    let _ = dtb.find_pointer_handle(1);
    let _ = dtb.pointer_handle_property(1, b"#interrupt-cells");
    let _ = dtb.find_pointer_handle(0);
    let _ = dtb.find_pointer_handle(u32::MAX);

    // Every node's interrupts, from `interrupts` or `interrupts-extended`. The walk ends after its
    // last specifier or first refusal, the hint holds before each item, each refusal is `BadValue`
    // or `NotFound` inside the blob, and every accepted specifier is as wide as its interrupt
    // parent declares.
    for node in dtb.nodes() {
        let Ok(Some(mut found)) = node.interrupts() else {
            continue;
        };
        let mut refused: Option<Error> = None;
        loop {
            let (lower, upper) = found.size_hint();
            assert!(lower <= 1 && upper.is_none_or(|upper| lower <= upper));
            let Some(interrupt) = found.next() else {
                assert_eq!(found.size_hint(), (0, Some(0)));
                break;
            };
            assert!(refused.is_none(), "the walk went on after a refusal");
            match interrupt {
                Ok(interrupt) => {
                    let declared = interrupt
                        .interrupt_parent()
                        .property(b"#interrupt-cells")
                        .and_then(|value| <[u8; 4]>::try_from(value).ok())
                        .map(u32::from_be_bytes);
                    assert_eq!(declared, Some(interrupt.specifier().len() as u32));
                }
                Err(error) => {
                    assert!(matches!(
                        error.kind(),
                        ErrorKind::BadValue | ErrorKind::NotFound
                    ));
                    assert!(error.offset() < data.len());
                    refused = Some(error);
                }
            }
        }
    }
    for compat in [
        &b""[..],
        b"arm,pl031",
        b"google,goldfish-rtc",
        b"riscv,plic0",
    ] {
        if let Some(node) = dtb.find_compatible(compat) {
            ends_at_its_refusal(node.register_regions());
        }
    }

    // The general traversal. `from_bytes` accepted the blob, so each walk is total and they agree:
    // every node `nodes` reaches is the root or some node's child, each property a node lists is
    // one `property` finds, and `find_node` finds the root's children by their own names.
    let mut through_children = 1usize;
    for node in dtb.nodes() {
        ends_at_its_refusal(node.register_regions());
        through_children += node.children().count();
        for property in node.properties() {
            assert!(node.property(property.name()).is_some());
        }
    }
    assert_eq!(dtb.nodes().count(), through_children);
    let root = dtb.root();
    for child in root.children().take(8) {
        let mut path = [0u8; 64];
        let name = child.name();
        if let Some(rest) = path.get_mut(1..=name.len()) {
            rest.copy_from_slice(name);
            path[0] = b'/';
            let found = dtb.find_node(&path[..=name.len()]);
            if !name.is_empty() && !name.contains(&b'/') {
                assert!(found.is_some());
            }
        }
    }

    // The `/aliases` node: every alias it declares read as a path, the path walked as a node
    // lookup, and the alias read as a device path alone and with a child below it. A value an alias
    // may not hold is a `BadValue` inside the blob, never a path, and the device-path lookup reports
    // the same refusal when the alias's name holds no `/`.
    let refused_inside_the_blob = |error: Error| {
        assert_eq!(error.kind(), ErrorKind::BadValue);
        assert!(error.offset() < data.len());
    };
    if let Some(aliases) = dtb.find_node(b"/aliases") {
        for property in aliases.properties() {
            let name = property.name();
            let found = dtb
                .find_device_path(name)
                .map(|node| node.map(|node| node.name()));
            // Only `alias_path` reads an alias whose name holds a `/`: a device path ends the alias
            // name at its first `/`, and one that starts with `/` is a path from the root.
            let name_holds_no_slash = !name.contains(&b'/');
            if name.starts_with(b"/") {
                assert_eq!(found, Ok(dtb.find_node(name).map(|node| node.name())));
            }
            if let Some(slash) = name.iter().position(|&byte| byte == b'/')
                && !name.starts_with(b"/")
            {
                // The device path reads the alias named by the part before the first `/`: when that
                // alias names no path or is refused, the device path finds nothing or the same
                // refusal.
                match dtb.alias_path(&name[..slash]) {
                    Ok(None) => assert_eq!(found, Ok(None)),
                    Err(error) => assert_eq!(found, Err(error)),
                    Ok(Some(_)) => {}
                }
            }
            if let Err(error) = found {
                refused_inside_the_blob(error);
            }
            match dtb.alias_path(name) {
                Ok(Some(path)) => {
                    assert!(path.starts_with(b"/"));
                    assert!(path.iter().all(|&byte| byte != 0));
                    // The path may name no node, if the firmware's alias is stale.
                    if name_holds_no_slash {
                        assert_eq!(found, Ok(dtb.find_node(path).map(|node| node.name())));
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    refused_inside_the_blob(error);
                    if name_holds_no_slash {
                        assert_eq!(found, Err(error));
                    }
                }
            }
            let mut below = name.to_vec();
            below.extend_from_slice(b"/a");
            if let Err(error) = dtb.find_device_path(&below) {
                refused_inside_the_blob(error);
            }
        }
    }

    // `aliases` lists the properties of `/aliases` that have a name, in blob order, and each
    // alias's path is the one `alias_path` reads for its name, unless an earlier property has the
    // same name, which `alias_path` reads first.
    let held: Vec<_> = dtb
        .find_node(b"/aliases")
        .map(|node| node.properties())
        .into_iter()
        .flatten()
        .filter(|property| !property.name().is_empty())
        .collect();
    let listed: Vec<_> = dtb.aliases().collect();
    assert_eq!(listed.len(), held.len());
    for (index, (alias, property)) in listed.iter().zip(&held).enumerate() {
        assert_eq!(alias.name(), property.name());
        if held[..index]
            .iter()
            .any(|earlier| earlier.name() == property.name())
        {
            continue;
        }
        match (alias.path(), dtb.alias_path(alias.name())) {
            (Ok(path), Ok(Some(read))) => assert_eq!(path, read),
            (Err(error), Err(read)) => {
                assert_eq!(error, read);
                refused_inside_the_blob(error);
            }
            (listed, read) => panic!("alias {:?}: {listed:?} against {read:?}", alias.name()),
        }
    }
    if let Err(error) = dtb.alias_path(b"a") {
        refused_inside_the_blob(error);
    }
    if let Err(error) = dtb.find_device_path(b"a/b") {
        refused_inside_the_blob(error);
    }

    // Every node's own `reg`, translated through every `ranges` above it, under each way of
    // reading a node that declares no cell counts. A refusal is one of the four kinds a
    // translation reports, inside the blob, and a region that translates still ends within 64
    // bits.
    for mode in [
        MissingCellCounts::Strict,
        MissingCellCounts::Inherited,
        MissingCellCounts::SpecificationDefaults,
    ] {
        let Ok(tree) = DeviceTreeBlob::from_bytes_with_options(
            data,
            ReadOptions::default().missing_cell_counts(mode),
        ) else {
            unreachable!("the mode is not read while the tree is checked");
        };
        ends_at_its_refusal(tree.memory_regions());
        ends_at_its_refusal(tree.reserved_memory_regions());
        ends_at_its_refusal(tree.node_register_regions(b"a"));
        translate_every_reg(&tree, data);
    }

    // Every node read as a PCI host bridge. An accepted walk ends after its last entry or its
    // first refusal, its size hint never promises more than one item per entry left, each refusal
    // is `BadValue` or `RegionOverflow` inside the blob, and each window translates its own first
    // and last address.
    for node in dtb.nodes() {
        let Ok(Some(mut ranges)) = node.pci_host_bridge_ranges() else {
            continue;
        };
        // Only a node that says `device_type = "pci"` is read as a host bridge.
        assert_eq!(node.property(b"device_type"), Some(&b"pci\0"[..]));
        let mut refused: Option<Error> = None;
        loop {
            // The hint holds before each item: the lower bound is at most 1 and at most the upper.
            let (lower, upper) = ranges.size_hint();
            assert!(lower <= 1 && upper.is_none_or(|upper| lower <= upper));
            let Some(range) = ranges.next() else {
                assert_eq!(ranges.size_hint(), (0, Some(0)));
                break;
            };
            assert!(refused.is_none(), "the walk went on after a refusal");
            match range {
                Ok(range) => {
                    let first = range.pci_bus_address();
                    if range.size_bytes() > 0 {
                        assert_eq!(
                            range.parent_bus_address_of(first),
                            Some(range.parent_bus_address())
                        );
                        let last = first + (range.size_bytes() - 1);
                        assert!(range.parent_bus_address_of(last).is_some());
                    }
                    assert_eq!(
                        range.parent_bus_address_of(first.wrapping_add(range.size_bytes())),
                        None
                    );
                }
                Err(error) => {
                    assert!(matches!(
                        error.kind(),
                        ErrorKind::BadValue | ErrorKind::RegionOverflow
                    ));
                    assert!(error.offset() < data.len());
                    refused = Some(error);
                }
            }
        }
    }

    // Every node read as an interrupt nexus. A refused map is `BadValue` or `NotFound` inside the
    // blob; an accepted one hands out exactly as many entries as its hint says, and a lookup of an
    // entry's own child pair runs the mask over the same entries and answers.
    for node in dtb.nodes() {
        let mut map = match node.interrupt_map() {
            Ok(Some(map)) => map,
            Ok(None) => continue,
            Err(error) => {
                assert!(matches!(
                    error.kind(),
                    ErrorKind::BadValue | ErrorKind::NotFound
                ));
                assert!(error.offset() < data.len());
                continue;
            }
        };
        let mut address = [0u32; MAXIMUM_CELLS as usize];
        let mut specifier = [0u32; MAXIMUM_CELLS as usize];
        loop {
            let (lower, upper) = map.size_hint();
            assert_eq!(Some(lower), upper);
            let Some(entry) = map.next() else {
                assert_eq!(lower, 0);
                break;
            };
            assert!(lower >= 1);
            let found = entry.child_unit_address();
            address[..found.len()].copy_from_slice(found);
            let found = entry.child_specifier();
            specifier[..found.len()].copy_from_slice(found);
            if let Ok(answer) = node.find_interrupt_map_entry(
                &address[..entry.child_unit_address().len()],
                &specifier[..entry.child_specifier().len()],
            ) {
                assert!(
                    answer.is_some(),
                    "an entry's own child pair matches an entry"
                );
            }
        }
    }

    // `Region::end()` is a `pub fn` on a `pub struct` whose fields came out of the blob, so it has
    // to hold on its own. Called on whatever the walkers actually produced rather than on invented
    // numbers, so a region the parser is willing to return is a region this is willing to add up.
    for region in dtb.memory_regions().flatten() {
        let _ = region.end();
    }
});

/// Walks `items` to its end and checks that nothing follows a refusal.
fn ends_at_its_refusal<T>(items: impl Iterator<Item = Result<T, Error>>) {
    let mut refused = false;
    for item in items {
        assert!(!refused, "the walk went on after a refusal");
        refused = item.is_err();
    }
}

/// Each node's own `reg` translated to the root, checked as the target's comment says.
fn translate_every_reg(tree: &DeviceTreeBlob<'_>, data: &[u8]) {
    for node in tree.nodes() {
        for region in node.register_regions().map_while(Result::ok) {
            match node.translate_to_root(region) {
                Ok(translated) => {
                    assert_eq!(translated.size_bytes(), region.size_bytes());
                    assert!(
                        translated
                            .start()
                            .checked_add(translated.size_bytes())
                            .is_some()
                    );
                }
                Err(error) => {
                    assert!(matches!(
                        error.kind(),
                        ErrorKind::Untranslatable
                            | ErrorKind::BadValue
                            | ErrorKind::RegionOverflow
                            | ErrorKind::AmbiguousCellCounts
                    ));
                    assert!(error.offset() < data.len());
                }
            }
        }
    }
}
