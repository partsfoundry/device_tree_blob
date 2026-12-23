//! Every lookup that takes a name, a path or a compatible string answers a `&str` as it answers
//! the same bytes.
//!
//! The fixtures are trees from QEMU's riscv64 and aarch64 `virt` machines and a real JH7110 board.
//! Each test walks a fixture, builds every node's path and reads every node's property names out
//! of the blob, then asks each lookup for a `&str` and for its bytes. The forms agree because
//! each lookup takes `impl AsRef<[u8]>` and compares the same bytes; these tests pin that, so a
//! later change to one form alone turns up here.

use device_tree_blob::{BusRegion, CompatibleNodes, DeviceTreeBlob, Error, Node, Region};
use std::collections::BTreeSet;

mod common;
use common::fill;

const RISCV: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");
const AARCH64: &[u8] = include_bytes!("fixtures/qemu-aarch64-virt.dtb");
const JH7110: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// The fixtures the equivalence tests walk. Under Miri walking every node and property of every
/// fixture costs minutes, so a run keeps the smallest fixture; a native run walks all three.
const FIXTURES: &[&[u8]] = if cfg!(miri) {
    &[RISCV]
} else {
    &[RISCV, AARCH64, JH7110]
};

/// The property names each name lookup is asked for: a few common ones, so some nodes have one and
/// some do not, and a name no fixture declares, so a lookup is also asked a question that misses.
const NAMES: [&str; 5] = [
    "compatible",
    "reg",
    "status",
    "#address-cells",
    "no-such-property",
];

/// A node as text: its path, its name (the last path component), and the names of its own
/// properties.
struct NodeText {
    path: String,
    name: String,
    properties: Vec<String>,
}

/// Every node of the tree, the root first, in the order `nodes` and `children` reach them.
fn nodes_as_text(tree: &DeviceTreeBlob<'_>) -> Vec<NodeText> {
    let mut out = Vec::new();
    collect(
        tree.root(),
        String::from("/"),
        &mut out,
        tree.nodes().count(),
    );
    out
}

/// Walks the children below `node`, and panics as soon as `out` holds more than `limit` nodes,
/// the number the tree holds: a `children()` that ran past its parent's end would otherwise
/// never finish.
fn collect(node: Node<'_>, path: String, out: &mut Vec<NodeText>, limit: usize) {
    let properties: Vec<String> = node.properties().map(property_name).collect();
    let name = if path == "/" {
        String::new()
    } else {
        path.rsplit('/').next().expect("a component").to_string()
    };
    out.push(NodeText {
        path: path.clone(),
        name,
        properties,
    });
    assert!(
        out.len() <= limit,
        "children() yielded more nodes than the tree holds"
    );
    for child in node.children() {
        let child_name = std::str::from_utf8(child.name()).expect("ASCII node names");
        let child_path = if path == "/" {
            format!("/{child_name}")
        } else {
            format!("{path}/{child_name}")
        };
        collect(child, child_path, out, limit);
    }
}

fn property_name(property: device_tree_blob::Property<'_>) -> String {
    String::from_utf8(property.name().to_vec()).expect("ASCII property names")
}

/// Every `compatible` entry of the tree, as text, deduplicated.
fn compatible_entries(tree: &DeviceTreeBlob<'_>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    for node in tree.nodes() {
        let Some(value) = node.property("compatible") else {
            continue;
        };
        for entry in value.split(|&b| b == 0).filter(|entry| !entry.is_empty()) {
            seen.insert(String::from_utf8(entry.to_vec()).expect("ASCII compatible strings"));
        }
    }
    seen.into_iter().collect()
}

/// **`find_node` and `Node::property` answer a `&str` as its bytes do, on every node of every
/// fixture.** A path names a node, and a property name reads one; both take `impl AsRef<[u8]>`,
/// and a `String` moves in as either.
#[test]
fn nodes_and_properties_answer_a_str_as_their_bytes() {
    for blob in FIXTURES {
        let tree = DeviceTreeBlob::from_bytes(blob).unwrap();
        let nodes = nodes_as_text(&tree);
        // Under Miri each lookup walks the tree's nodes, so a run checks the first two nodes; a
        // native run checks every node.
        let checked = if cfg!(miri) { 2 } else { nodes.len() };
        for node in &nodes[..checked] {
            let by_bytes = tree
                .find_node(node.path.as_bytes())
                .map(|found| found.name().to_vec());
            assert_eq!(
                tree.find_node(node.path.as_str())
                    .map(|found| found.name().to_vec()),
                by_bytes,
                "find_node({:?})",
                node.path
            );
            assert_eq!(
                tree.find_node(node.path.clone())
                    .map(|found| found.name().to_vec()),
                by_bytes,
                "find_node({:?}) given a String",
                node.path
            );

            let found = tree
                .find_node(node.path.as_str())
                .expect("the walk found the path");
            for name in node.properties.iter().map(String::as_str).chain(NAMES) {
                assert_eq!(
                    found.property(name),
                    found.property(name.as_bytes()),
                    "Node::property({name:?}) on {:?}",
                    node.path
                );
            }
        }
    }
}

/// **`find_compatible`, `compatible_nodes`, `node_property_compatible` and
/// `parent_property_compatible` answer a `&str` as its bytes do, on every `compatible` entry of
/// every fixture, for a name the matched node has and for one it does not.**
#[test]
fn compatible_lookups_answer_a_str_as_their_bytes() {
    for blob in FIXTURES {
        let tree = DeviceTreeBlob::from_bytes(blob).unwrap();
        let entries = compatible_entries(&tree);
        // Under Miri each lookup walks the tree, so a run checks the first two compatible
        // entries; a native run checks every entry.
        let checked = if cfg!(miri) { 2 } else { entries.len() };
        for entry in &entries[..checked] {
            let by_bytes = tree
                .find_compatible(entry.as_bytes())
                .map(|node| node.name().to_vec());
            assert_eq!(
                tree.find_compatible(entry.as_str())
                    .map(|node| node.name().to_vec()),
                by_bytes,
                "find_compatible({entry:?})"
            );

            let byte_matches: Vec<&[u8]> = tree
                .compatible_nodes(entry.as_bytes())
                .map(|node| node.name())
                .collect();
            let str_matches: Vec<&[u8]> = tree
                .compatible_nodes(entry.as_str())
                .map(|node| node.name())
                .collect();
            assert_eq!(str_matches, byte_matches, "compatible_nodes({entry:?})");

            for name in NAMES {
                assert_eq!(
                    tree.node_property_compatible(entry.as_str(), name),
                    tree.node_property_compatible(entry.as_bytes(), name.as_bytes()),
                    "node_property_compatible({entry:?}, {name:?})"
                );
                assert_eq!(
                    tree.parent_property_compatible(entry.as_str(), name),
                    tree.parent_property_compatible(entry.as_bytes(), name.as_bytes()),
                    "parent_property_compatible({entry:?}, {name:?})"
                );
            }
        }
    }
}

/// **`node_property`, `node_property_inherited`, `node_properties` and
/// `node_register_regions` answer a `&str` as its bytes do, for every node name of every fixture,
/// for a name the node has and for one it does not.**
#[test]
fn name_lookups_answer_a_str_as_their_bytes() {
    for blob in FIXTURES {
        let tree = DeviceTreeBlob::from_bytes(blob).unwrap();
        let nodes = nodes_as_text(&tree);
        // Under Miri each lookup walks the tree's nodes, so a run checks the first two nodes; a
        // native run checks every node.
        let checked = if cfg!(miri) { 2 } else { nodes.len() };
        for node in &nodes[..checked] {
            for name in NAMES {
                assert_eq!(
                    tree.node_property(node.name.as_str(), name),
                    tree.node_property(node.name.as_bytes(), name.as_bytes()),
                    "node_property({:?}, {name:?})",
                    node.name
                );
                assert_eq!(
                    tree.node_property_inherited(node.name.as_str(), name),
                    tree.node_property_inherited(node.name.as_bytes(), name.as_bytes()),
                    "node_property_inherited({:?}, {name:?})",
                    node.name
                );

                let mut by_str = [None; 8];
                let mut by_bytes = [None; 8];
                assert_eq!(
                    tree.node_properties(node.name.as_str(), name, &mut by_str),
                    tree.node_properties(node.name.as_bytes(), name.as_bytes(), &mut by_bytes),
                    "node_properties({:?}, {name:?})",
                    node.name
                );
                assert_eq!(
                    by_str, by_bytes,
                    "node_properties({:?}, {name:?}) values",
                    node.name
                );
            }

            let mut by_str = [BusRegion::default(); 8];
            let mut by_bytes = [BusRegion::default(); 8];
            assert_eq!(
                fill(tree.node_register_regions(node.name.as_str()), &mut by_str),
                fill(
                    tree.node_register_regions(node.name.as_bytes()),
                    &mut by_bytes
                ),
                "node_register_regions({:?})",
                node.name
            );
            assert_eq!(
                by_str, by_bytes,
                "node_register_regions({:?}) values",
                node.name
            );
        }
    }
}

/// **`pointer_handle_property` answers a `&str` as its bytes do, for every pointer handle the
/// tree declares and every name a caller asks for, and for a handle no node carries.**
#[test]
fn pointer_handle_lookups_answer_a_str_as_their_bytes() {
    for blob in FIXTURES {
        let tree = DeviceTreeBlob::from_bytes(blob).unwrap();
        let mut handles = BTreeSet::from([0, u32::MAX]);
        let nodes = nodes_as_text(&tree);
        // Under Miri each lookup walks the tree's nodes, so a run reads handles from the first
        // two nodes; a native run reads every node.
        let checked = if cfg!(miri) { 2 } else { nodes.len() };
        for node in &nodes[..checked] {
            let found = tree.find_node(node.path.as_str()).unwrap();
            for name in ["phandle", "linux,phandle"] {
                if let Some(value) = found.property(name)
                    && let Ok(cell) = <[u8; 4]>::try_from(value)
                {
                    handles.insert(u32::from_be_bytes(cell));
                }
            }
        }

        for handle in &handles {
            for name in NAMES {
                assert_eq!(
                    tree.pointer_handle_property(*handle, name),
                    tree.pointer_handle_property(*handle, name.as_bytes()),
                    "pointer_handle_property({handle}, {name:?})"
                );
            }
        }
    }
}

/// Assert that a lookup answered `expected` for each argument form tried.
fn answers<T: PartialEq + core::fmt::Debug>(label: &str, expected: T, tried: [T; 4]) {
    for answer in tried {
        assert_eq!(answer, expected, "{label}");
    }
}

// The owned forms are the point of these tests: `impl AsRef<[u8]>` accepts them, and clippy
// would otherwise ask for the borrow the lookup can already take.
#[allow(clippy::unnecessary_to_owned)]
#[test]
fn every_form_of_a_path_answers_alike() {
    let tree = DeviceTreeBlob::from_bytes(FIXTURES[0]).unwrap();
    let path = "/soc/serial@10000000";
    let property = "compatible";

    answers(
        "find_node",
        tree.find_node(path).map(|node| node.name()),
        [
            tree.find_node(path.as_bytes()).map(|node| node.name()),
            tree.find_node(b"/soc/serial@10000000")
                .map(|node| node.name()),
            tree.find_node(String::from(path)).map(|node| node.name()),
            tree.find_node(path.as_bytes().to_vec())
                .map(|node| node.name()),
        ],
    );

    let serial = tree.find_node(path).unwrap();
    answers(
        "Node::property",
        serial.property(property),
        [
            serial.property(property.as_bytes()),
            serial.property(b"compatible"),
            serial.property(String::from(property)),
            serial.property(property.as_bytes().to_vec()),
        ],
    );
}

#[allow(clippy::unnecessary_to_owned)]
#[test]
fn every_form_of_an_alias_answers_alike() {
    let tree = DeviceTreeBlob::from_bytes(FIXTURES[0]).unwrap();
    let alias = "serial0";

    answers(
        "alias_path",
        tree.alias_path(alias).unwrap(),
        [
            tree.alias_path(alias.as_bytes()).unwrap(),
            tree.alias_path(b"serial0").unwrap(),
            tree.alias_path(String::from(alias)).unwrap(),
            tree.alias_path(alias.as_bytes().to_vec()).unwrap(),
        ],
    );
    fn name<'a>(found: Result<Option<Node<'a>>, Error>) -> Option<&'a [u8]> {
        found.unwrap().map(|node| node.name())
    }
    answers(
        "find_device_path",
        name(tree.find_device_path(alias)),
        [
            name(tree.find_device_path(alias.as_bytes())),
            name(tree.find_device_path(b"serial0")),
            name(tree.find_device_path(String::from(alias))),
            name(tree.find_device_path(alias.as_bytes().to_vec())),
        ],
    );
}

#[allow(clippy::unnecessary_to_owned)]
#[test]
fn every_form_of_a_compatible_answers_alike() {
    let tree = DeviceTreeBlob::from_bytes(FIXTURES[0]).unwrap();
    let compatible = "ns16550a";

    answers(
        "find_compatible",
        tree.find_compatible(compatible).map(|node| node.name()),
        [
            tree.find_compatible(compatible.as_bytes())
                .map(|node| node.name()),
            tree.find_compatible(b"ns16550a").map(|node| node.name()),
            tree.find_compatible(String::from(compatible))
                .map(|node| node.name()),
            tree.find_compatible(compatible.as_bytes().to_vec())
                .map(|node| node.name()),
        ],
    );

    let names: Vec<&[u8]> = tree
        .compatible_nodes(compatible)
        .map(|node| node.name())
        .collect();
    answers(
        "compatible_nodes",
        names.clone(),
        [
            tree.compatible_nodes(compatible.as_bytes())
                .map(|node| node.name())
                .collect(),
            tree.compatible_nodes(b"ns16550a")
                .map(|node| node.name())
                .collect(),
            tree.compatible_nodes(&String::from(compatible))
                .map(|node| node.name())
                .collect(),
            tree.compatible_nodes(&compatible.as_bytes().to_vec())
                .map(|node| node.name())
                .collect(),
        ],
    );

    // The iterator borrows the entry, and a clone of it walks on by itself.
    let matches: CompatibleNodes<'_, '_> = tree.compatible_nodes(compatible);
    assert_eq!(
        matches.clone().map(|node| node.name()).collect::<Vec<_>>(),
        names
    );
}

#[allow(clippy::unnecessary_to_owned)]
#[test]
fn every_form_of_a_property_lookup_answers_alike() {
    let tree = DeviceTreeBlob::from_bytes(FIXTURES[0]).unwrap();
    let node = "serial";
    let property = "compatible";

    answers(
        "node_property",
        tree.node_property(node, property).unwrap(),
        [
            tree.node_property(node.as_bytes(), property.as_bytes())
                .unwrap(),
            tree.node_property(b"serial", b"compatible").unwrap(),
            tree.node_property(String::from(node), String::from(property))
                .unwrap(),
            tree.node_property(node.as_bytes().to_vec(), property.as_bytes().to_vec())
                .unwrap(),
        ],
    );

    answers(
        "node_property_inherited",
        tree.node_property_inherited("cpu", "timebase-frequency")
            .unwrap(),
        [
            tree.node_property_inherited(b"cpu", b"timebase-frequency".as_slice())
                .unwrap(),
            tree.node_property_inherited(b"cpu", b"timebase-frequency")
                .unwrap(),
            tree.node_property_inherited(String::from("cpu"), String::from("timebase-frequency"))
                .unwrap(),
            tree.node_property_inherited(b"cpu".to_vec(), b"timebase-frequency".to_vec())
                .unwrap(),
        ],
    );

    answers(
        "node_property_compatible",
        tree.node_property_compatible("riscv,plic0", "riscv,ndev")
            .unwrap(),
        [
            tree.node_property_compatible("riscv,plic0".as_bytes(), "riscv,ndev".as_bytes())
                .unwrap(),
            tree.node_property_compatible(b"riscv,plic0", b"riscv,ndev")
                .unwrap(),
            tree.node_property_compatible(String::from("riscv,plic0"), String::from("riscv,ndev"))
                .unwrap(),
            tree.node_property_compatible(b"riscv,plic0".to_vec(), b"riscv,ndev".to_vec())
                .unwrap(),
        ],
    );

    answers(
        "parent_property_compatible",
        tree.parent_property_compatible("ns16550a", "#address-cells")
            .unwrap(),
        [
            tree.parent_property_compatible("ns16550a".as_bytes(), "#address-cells".as_bytes())
                .unwrap(),
            tree.parent_property_compatible(b"ns16550a", b"#address-cells")
                .unwrap(),
            tree.parent_property_compatible(
                String::from("ns16550a"),
                String::from("#address-cells"),
            )
            .unwrap(),
            tree.parent_property_compatible(b"ns16550a".to_vec(), b"#address-cells".to_vec())
                .unwrap(),
        ],
    );
}

#[allow(clippy::unnecessary_to_owned)]
#[test]
fn every_form_of_a_register_lookup_answers_alike() {
    let tree = DeviceTreeBlob::from_bytes(FIXTURES[0]).unwrap();

    let mut by_str = [None; 8];
    let mut by_slice = [None; 8];
    let mut by_literal = [None; 8];
    let mut by_string = [None; 8];
    let mut by_vec = [None; 8];
    let count = tree
        .node_properties("cpu", "riscv,isa-base", &mut by_str)
        .unwrap();
    assert_eq!(
        tree.node_properties("cpu".as_bytes(), "riscv,isa-base".as_bytes(), &mut by_slice),
        Ok(count)
    );
    assert_eq!(
        tree.node_properties(b"cpu", b"riscv,isa-base", &mut by_literal),
        Ok(count)
    );
    assert_eq!(
        tree.node_properties(
            String::from("cpu"),
            String::from("riscv,isa-base"),
            &mut by_string
        ),
        Ok(count)
    );
    assert_eq!(
        tree.node_properties(b"cpu".to_vec(), b"riscv,isa-base".to_vec(), &mut by_vec),
        Ok(count)
    );
    answers(
        "node_properties values",
        by_str,
        [by_slice, by_literal, by_string, by_vec],
    );

    let mut by_str = [BusRegion::default(); 8];
    let mut by_slice = [BusRegion::default(); 8];
    let mut by_literal = [BusRegion::default(); 8];
    let mut by_string = [BusRegion::default(); 8];
    let mut by_vec = [BusRegion::default(); 8];
    let count = fill(tree.node_register_regions("serial"), &mut by_str).unwrap();
    assert_eq!(
        fill(
            tree.node_register_regions("serial".as_bytes()),
            &mut by_slice
        ),
        Ok(count)
    );
    assert_eq!(
        fill(tree.node_register_regions(b"serial"), &mut by_literal),
        Ok(count)
    );
    assert_eq!(
        fill(
            tree.node_register_regions(&String::from("serial")),
            &mut by_string
        ),
        Ok(count)
    );
    assert_eq!(
        fill(
            tree.node_register_regions(&"serial".as_bytes().to_vec()),
            &mut by_vec
        ),
        Ok(count)
    );
    answers(
        "node_register_regions values",
        by_str,
        [by_slice, by_literal, by_string, by_vec],
    );
}

#[allow(clippy::unnecessary_to_owned)]
#[test]
fn every_form_of_a_pointer_handle_answers_alike() {
    let tree = DeviceTreeBlob::from_bytes(FIXTURES[0]).unwrap();
    let parent = tree
        .node_property("serial", "interrupt-parent")
        .unwrap()
        .unwrap();
    let handle = u32::from_be_bytes(parent.try_into().unwrap());

    answers(
        "pointer_handle_property",
        tree.pointer_handle_property(handle, "riscv,ndev").unwrap(),
        [
            tree.pointer_handle_property(handle, "riscv,ndev".as_bytes())
                .unwrap(),
            tree.pointer_handle_property(handle, b"riscv,ndev").unwrap(),
            tree.pointer_handle_property(handle, String::from("riscv,ndev"))
                .unwrap(),
            tree.pointer_handle_property(handle, "riscv,ndev".as_bytes().to_vec())
                .unwrap(),
        ],
    );
}

/// The four equivalence tests above read the same three blobs; this pins that each fixture parses
/// as a whole tree with regions to read, so a broken include cannot make them vacuous.
#[test]
fn the_fixtures_are_real_trees() {
    for blob in FIXTURES {
        let tree = DeviceTreeBlob::from_bytes(blob).unwrap();
        assert!(tree.nodes().count() > 10);
        let mut ram = [Region::default(); 8];
        assert!(fill(tree.memory_regions(), &mut ram).is_ok());
    }
}
