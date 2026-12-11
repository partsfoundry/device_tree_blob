//! Every lookup that takes a name, a path or a compatible string answers a `&str` as it answers
//! the same bytes.
//!
//! The fixtures are trees from QEMU's riscv64 and aarch64 `virt` machines and a real JH7110 board.
//! Each test walks a fixture, builds every node's path and reads every node's property names out
//! of the blob, then asks each lookup for a `&str` and for its bytes. The forms agree because
//! each lookup takes `impl AsRef<[u8]>` and compares the same bytes; these tests pin that, so a
//! later change to one form alone turns up here.

use device_tree_blob::{BusRegion, DeviceTreeBlob, Node, Region};
use std::collections::BTreeSet;

const FIXTURES: [&[u8]; 3] = [
    include_bytes!("fixtures/qemu-riscv64-virt.dtb"),
    include_bytes!("fixtures/qemu-aarch64-virt.dtb"),
    include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"),
];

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
    collect(tree.root(), String::from("/"), &mut out);
    out
}

fn collect(node: Node<'_>, path: String, out: &mut Vec<NodeText>) {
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
    for child in node.children() {
        let child_name = std::str::from_utf8(child.name()).expect("ASCII node names");
        let child_path = if path == "/" {
            format!("/{child_name}")
        } else {
            format!("{path}/{child_name}")
        };
        collect(child, child_path, out);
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
        for node in nodes_as_text(&tree) {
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

        for entry in compatible_entries(&tree) {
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

        for node in nodes_as_text(&tree) {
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
                tree.node_register_regions(node.name.as_str(), &mut by_str),
                tree.node_register_regions(node.name.as_bytes(), &mut by_bytes),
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
        for node in nodes_as_text(&tree) {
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

/// The four equivalence tests above read the same three blobs; this pins that each fixture parses
/// as a whole tree with regions to read, so a broken include cannot make them vacuous.
#[test]
fn the_fixtures_are_real_trees() {
    for blob in FIXTURES {
        let tree = DeviceTreeBlob::from_bytes(blob).unwrap();
        assert!(tree.nodes().count() > 10);
        let mut ram = [Region::default(); 8];
        assert!(tree.memory_regions(&mut ram).is_ok());
    }
}
