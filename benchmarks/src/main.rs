//! Times the lookups on the repository's fixtures, on a generated large tree and on a generated
//! deep tree.
//!
//! The crate is unpublished, like `fuzz/`, and holds no dependency beyond the crate it measures.
//! Run it from the repository root:
//!
//! ```sh
//! cargo run --release --manifest-path benchmarks/Cargo.toml
//! ```
//!
//! It prints one line per operation, `fixture,operation,nanoseconds_per_call`, with the fastest of
//! seven samples of a loop. The `large` rows are built in memory: a root, 64 buses and 128 devices
//! under each bus, with a property set a device tree usually carries. The `deep` rows are built in
//! memory too: the same buses and devices, with a chain of three `bridge` nodes between each bus
//! and its devices, so a device is six levels deep. One more row times the JH7110 node
//! `/soc/usb@10100000/usb@0`, four levels deep.

use device_tree_blob::{BusRegion, DeviceTreeBlob, Node};
use std::hint::black_box;
use std::time::Instant;

/// One blob to time, named as the README names it.
struct Fixture {
    name: &'static str,
    bytes: &'static [u8],
}

const FIXTURES: [Fixture; 3] = [
    Fixture {
        name: "qemu-riscv64-virt",
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/fixtures/qemu-riscv64-virt.dtb"
        )),
    },
    Fixture {
        name: "qemu-aarch64-virt",
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/fixtures/qemu-aarch64-virt.dtb"
        )),
    },
    Fixture {
        name: "jh7110-starfive-visionfive-2-v1.3b",
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
        )),
    },
];

/// The node each fixture is timed on, and what a pointer-handle lookup reads.
struct Target {
    /// The node's path, as `find_node` takes it.
    path: String,
    /// The node's whole name, unit address included.
    node_name: Vec<u8>,
    /// A pointer handle some node declares, and `compatible`, which that node also holds.
    handle: u32,
    handle_name: Vec<u8>,
}

const SMALL_SAMPLES: u32 = 7;
const SMALL_ITERATIONS: u32 = 20_000;
const LARGE_SAMPLES: u32 = 7;
const LARGE_ITERATIONS: u32 = 500;

fn main() {
    println!("fixture,operation,nanoseconds_per_call");

    for fixture in FIXTURES {
        let tree = DeviceTreeBlob::from_bytes(fixture.bytes).expect("the fixture is a whole tree");
        let target = target(&tree);
        time_fixture(fixture.name, fixture.bytes, tree, &target);
    }

    time_large_tree();
    time_deep_tree();
    time_jh7110_depth_four();
}

/// Times every operation on one fixture.
fn time_fixture(name: &str, bytes: &[u8], tree: DeviceTreeBlob<'_>, target: &Target) {
    let blob = black_box(bytes);
    report(
        name,
        "from_bytes",
        measure(SMALL_SAMPLES, SMALL_ITERATIONS, || {
            DeviceTreeBlob::from_bytes(blob)
        }),
    );
    let node = tree.find_node(&target.path).expect("the target path");
    time_lookups(
        name,
        tree,
        &target.path,
        &target.node_name,
        node,
        target.handle,
        &target.handle_name,
        SMALL_SAMPLES,
        SMALL_ITERATIONS,
    );
}

/// Times the lookups that need a node in hand and the two register forms.
#[allow(clippy::too_many_arguments)]
fn time_lookups(
    name: &str,
    tree: DeviceTreeBlob<'_>,
    path: &str,
    node_name: &[u8],
    node: Node<'_>,
    handle: u32,
    handle_name: &[u8],
    samples: u32,
    iterations: u32,
) {
    let path = black_box(path);
    let node_name = black_box(node_name);
    let handle = black_box(handle);
    let handle_name = black_box(handle_name);

    report(
        name,
        "find_node",
        measure(samples, iterations, || tree.find_node(path)),
    );
    report(
        name,
        "node_property",
        measure(samples, iterations, || {
            tree.node_property(node_name, "compatible")
        }),
    );
    report(
        name,
        "node.property",
        measure(samples, iterations, || node.property("compatible")),
    );
    report(
        name,
        "pointer_handle_property",
        measure(samples, iterations, || {
            tree.pointer_handle_property(handle, handle_name)
        }),
    );
    report(
        name,
        "node_register_regions",
        measure(samples, iterations, || {
            let mut out = [BusRegion::default(); 4];
            tree.node_register_regions(node_name, &mut out)
        }),
    );
    report(
        name,
        "node.register_regions",
        measure(samples, iterations, || {
            let mut out = [BusRegion::default(); 4];
            node.register_regions(&mut out)
        }),
    );

    // The first region the node's `reg` gives, found once so only the translation is timed.
    let mut found = [BusRegion::default(); 4];
    let count = node
        .register_regions(&mut found)
        .expect("the target has a reg");
    let region = black_box(*found[..count].first().expect("the target has a region"));
    report(
        name,
        "node.translate_to_root",
        measure(samples, iterations, || node.translate_to_root(region)),
    );
}

/// The first node whose `compatible` names a serial port, with its path, and the first node that
/// declares a pointer handle and a `compatible`. A fixture whose serial port this list misses falls back to the first
/// node below the root with both a `compatible` and a `reg`.
fn target<'a>(tree: &DeviceTreeBlob<'a>) -> Target {
    let mut found = None;
    for compatible in UART_COMPATIBLES {
        walk_for_compatible(tree.root(), String::from("/"), compatible, &mut found);
        if found.is_some() {
            break;
        }
    }
    if found.is_none() {
        walk_for_target(tree.root(), String::from("/"), &mut found);
    }
    let (node, path) = found.expect("a fixture has a device with a compatible and a reg");

    let mut handle = 0;
    let mut handle_name = Vec::new();
    for candidate in tree.nodes() {
        if candidate.property("compatible").is_none() {
            continue;
        }
        let Some(property) = candidate
            .property("phandle")
            .or_else(|| candidate.property("linux,phandle"))
        else {
            continue;
        };
        let Ok(cell) = <[u8; 4]>::try_from(property) else {
            continue;
        };
        handle = u32::from_be_bytes(cell);
        handle_name = b"compatible".to_vec();
        break;
    }

    Target {
        path,
        node_name: node.name().to_vec(),
        handle,
        handle_name,
    }
}

/// The serial-port `compatible` entries the fixtures use, in the order the benchmark tries them.
const UART_COMPATIBLES: [&str; 4] = [
    "ns16550a",
    "arm,pl011",
    "starfive,jh7110-uart",
    "snps,dw-apb-uart",
];

fn walk_for_compatible<'a>(
    node: Node<'a>,
    path: String,
    compatible: &str,
    found: &mut Option<(Node<'a>, String)>,
) {
    if found.is_none()
        && node
            .property("compatible")
            .is_some_and(|value| lists_entry(value, compatible.as_bytes()))
    {
        *found = Some((node, path.clone()));
    }
    for child in node.children() {
        let child_path = child_path(&path, child);
        walk_for_compatible(child, child_path, compatible, found);
    }
}

fn walk_for_target<'a>(node: Node<'a>, path: String, found: &mut Option<(Node<'a>, String)>) {
    if found.is_none()
        && path != "/"
        && node.property("compatible").is_some()
        && node.property("reg").is_some()
    {
        *found = Some((node, path.clone()));
    }
    for child in node.children() {
        let child_path = child_path(&path, child);
        walk_for_target(child, child_path, found);
    }
}

fn child_path(path: &str, child: Node<'_>) -> String {
    let name = std::str::from_utf8(child.name()).expect("ASCII node names");
    if path == "/" {
        format!("/{name}")
    } else {
        format!("{path}/{name}")
    }
}

/// Whether a `compatible` value lists `entry` as one of its zero-byte-separated entries.
fn lists_entry(value: &[u8], entry: &[u8]) -> bool {
    value.split(|&byte| byte == 0).any(|listed| listed == entry)
}

/// Times the generated large tree at its first and last device, so the cost of a lookup that stops
/// at the target is visible beside one that walks the whole tree.
fn time_large_tree() {
    let blob = black_box(large_tree());
    let bytes = black_box(blob.as_slice());
    let tree = DeviceTreeBlob::from_bytes(bytes).expect("the generated tree is whole");

    report(
        "large",
        "from_bytes",
        measure(LARGE_SAMPLES, LARGE_ITERATIONS, || {
            DeviceTreeBlob::from_bytes(bytes)
        }),
    );

    let first_node = tree.find_node(FIRST_PATH).expect("the first device");
    time_lookups(
        "large-first-device",
        tree,
        FIRST_PATH,
        b"device@0",
        first_node,
        FIRST_HANDLE,
        b"compatible",
        LARGE_SAMPLES,
        LARGE_ITERATIONS,
    );

    let last_path = last_path();
    let last_node_name = last_node_name();
    let last_node = tree.find_node(&last_path).expect("the last device");
    time_lookups(
        "large-last-device",
        tree,
        &last_path,
        last_node_name.as_bytes(),
        last_node,
        LAST_HANDLE,
        b"compatible",
        LARGE_SAMPLES,
        LARGE_ITERATIONS,
    );
}

/// Times the generated deep tree at its first and last device, six levels deep, with no
/// `from_bytes` row: the tree is the large tree's size.
fn time_deep_tree() {
    let blob = black_box(deep_tree());
    let bytes = black_box(blob.as_slice());
    let tree = DeviceTreeBlob::from_bytes(bytes).expect("the generated tree is whole");

    let first_node = tree.find_node(DEEP_FIRST_PATH).expect("the first device");
    time_lookups(
        "deep-first-device",
        tree,
        DEEP_FIRST_PATH,
        b"device@0",
        first_node,
        FIRST_HANDLE,
        b"compatible",
        LARGE_SAMPLES,
        LARGE_ITERATIONS,
    );

    let last_path = deep_last_path();
    let last_node_name = last_node_name();
    let last_node = tree.find_node(&last_path).expect("the last device");
    time_lookups(
        "deep-last-device",
        tree,
        &last_path,
        last_node_name.as_bytes(),
        last_node,
        LAST_HANDLE,
        b"compatible",
        LARGE_SAMPLES,
        LARGE_ITERATIONS,
    );
}

/// Times the JH7110 node `/soc/usb@10100000/usb@0`, four levels deep, which a node handed out by
/// `find_node` reaches only through its ancestors.
fn time_jh7110_depth_four() {
    let fixture = &FIXTURES[2];
    let tree = DeviceTreeBlob::from_bytes(fixture.bytes).expect("the fixture is a whole tree");
    let target = target(&tree);
    let path = "/soc/usb@10100000/usb@0";
    let node = tree.find_node(path).expect("the depth-four node");
    time_lookups(
        "jh7110-starfive-visionfive-2-v1.3b-usb",
        tree,
        path,
        b"usb@0",
        node,
        target.handle,
        &target.handle_name,
        SMALL_SAMPLES,
        SMALL_ITERATIONS,
    );
}

/// The fastest of `samples` loops of `iterations` calls, in nanoseconds per call. The fastest
/// sample is the one the host interrupted least, so it reports the code's cost rather than the
/// load on a shared machine.
fn measure<T>(samples: u32, iterations: u32, mut operation: impl FnMut() -> T) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..samples {
        for _ in 0..100 {
            black_box(operation());
        }
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(operation());
        }
        let per_call = start.elapsed().as_secs_f64() * 1e9 / f64::from(iterations);
        best = best.min(per_call);
    }
    best
}

fn report(fixture: &str, operation: &str, nanoseconds: f64) {
    println!("{fixture},{operation},{nanoseconds:.1}");
}

const BUSES: u32 = 64;
const DEVICES_PER_BUS: u32 = 128;
const LAST_BUS: u32 = BUSES - 1;
const LAST_DEVICE: u32 = DEVICES_PER_BUS - 1;
const LAST_DEVICE_NUMBER: u32 = LAST_BUS * DEVICES_PER_BUS + LAST_DEVICE;
const LAST_HANDLE: u32 = LAST_DEVICE_NUMBER + 1;
const FIRST_PATH: &str = "/bus@0/device@0";
const FIRST_HANDLE: u32 = 1;
const BRIDGES: u32 = 3;
const DEEP_FIRST_PATH: &str = "/bus@0/bridge/bridge/bridge/device@0";

fn deep_last_path() -> String {
    format!("/bus@{LAST_BUS:x}/bridge/bridge/bridge/device@{LAST_DEVICE_NUMBER:x}")
}

fn last_path() -> String {
    format!("/bus@{LAST_BUS:x}/device@{LAST_DEVICE_NUMBER:x}")
}

fn last_node_name() -> String {
    format!("device@{LAST_DEVICE_NUMBER:x}")
}

/// A whole flattened device tree of 8,257 nodes, built here so no large binary lives in the
/// repository: a root with 64 buses, and 128 devices under each bus.
fn large_tree() -> Vec<u8> {
    let mut builder = TreeBuilder::default();

    builder.begin_node("");
    builder.property("#address-cells", &cells(&[2]));
    builder.property("#size-cells", &cells(&[1]));
    builder.property("compatible", b"large,root\0");
    builder.property("model", b"device_tree_blob benchmark\0");

    for bus in 0..BUSES {
        builder.begin_node(&format!("bus@{bus:x}"));
        builder.property("#address-cells", &cells(&[2]));
        builder.property("#size-cells", &cells(&[1]));
        builder.property("compatible", b"simple-bus\0");
        builder.property("ranges", &[]);
        builder.property("reg", &cells(&[0, bus, 0x10_0000]));
        for in_bus in 0..DEVICES_PER_BUS {
            let number = bus * DEVICES_PER_BUS + in_bus;
            device(&mut builder, number);
        }
        builder.end_node();
    }

    builder.end_node();
    builder.finish()
}

/// One device node, with the property set a device tree usually carries.
fn device(builder: &mut TreeBuilder, number: u32) {
    builder.begin_node(&format!("device@{number:x}"));
    builder.property("compatible", b"large,device\0");
    builder.property("reg", &cells(&[0, number, 0x100]));
    builder.property("phandle", &cells(&[number + 1]));
    builder.property("status", b"okay\0");
    builder.end_node();
}

/// A whole flattened device tree of 8,449 nodes, built here as the large tree is: a root with 64
/// buses, under each bus a chain of three `bridge` nodes, and 128 devices under the innermost
/// bridge, so a device is six levels deep.
fn deep_tree() -> Vec<u8> {
    let mut builder = TreeBuilder::default();

    builder.begin_node("");
    builder.property("#address-cells", &cells(&[2]));
    builder.property("#size-cells", &cells(&[1]));
    builder.property("compatible", b"large,root\0");
    builder.property("model", b"device_tree_blob benchmark\0");

    for bus in 0..BUSES {
        builder.begin_node(&format!("bus@{bus:x}"));
        builder.property("#address-cells", &cells(&[2]));
        builder.property("#size-cells", &cells(&[1]));
        builder.property("compatible", b"simple-bus\0");
        builder.property("ranges", &[]);
        builder.property("reg", &cells(&[0, bus, 0x10_0000]));
        for _ in 0..BRIDGES {
            builder.begin_node("bridge");
            builder.property("#address-cells", &cells(&[2]));
            builder.property("#size-cells", &cells(&[1]));
            builder.property("compatible", b"simple-bus\0");
            builder.property("ranges", &[]);
        }
        for in_bus in 0..DEVICES_PER_BUS {
            device(&mut builder, bus * DEVICES_PER_BUS + in_bus);
        }
        for _ in 0..BRIDGES {
            builder.end_node();
        }
        builder.end_node();
    }

    builder.end_node();
    builder.finish()
}

fn cells(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_END: u32 = 9;
const HEADER_BYTES: usize = 40;
const RESERVATION_BYTES: usize = 16;

/// Builds the structure and strings blocks, then lays the header and the blocks out in the order
/// the Devicetree Specification gives them.
#[derive(Default)]
struct TreeBuilder {
    structure: Vec<u8>,
    strings: Vec<u8>,
    names: Vec<(&'static str, u32)>,
    next_name: u32,
}

impl TreeBuilder {
    fn begin_node(&mut self, name: &str) {
        self.word(FDT_BEGIN_NODE);
        self.structure.extend_from_slice(name.as_bytes());
        self.structure.push(0);
        self.pad();
    }

    fn end_node(&mut self) {
        self.word(FDT_END_NODE);
    }

    fn property(&mut self, name: &'static str, value: &[u8]) {
        self.word(FDT_PROP);
        self.word(value.len() as u32);
        let offset = self.name_offset(name);
        self.word(offset);
        self.structure.extend_from_slice(value);
        self.pad();
    }

    fn finish(mut self) -> Vec<u8> {
        self.word(FDT_END);

        let structure_offset = HEADER_BYTES + RESERVATION_BYTES;
        let strings_offset = structure_offset + self.structure.len();
        let total = strings_offset + self.strings.len();
        let mut blob = Vec::with_capacity(total);

        for value in [
            0xd00d_feed,
            total as u32,
            structure_offset as u32,
            strings_offset as u32,
            HEADER_BYTES as u32,
            17,
            16,
            0,
            self.strings.len() as u32,
            self.structure.len() as u32,
        ] {
            blob.extend_from_slice(&value.to_be_bytes());
        }
        blob.resize(structure_offset, 0);
        blob.extend_from_slice(&self.structure);
        blob.extend_from_slice(&self.strings);
        blob
    }

    fn word(&mut self, value: u32) {
        self.structure.extend_from_slice(&value.to_be_bytes());
    }

    fn pad(&mut self) {
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
    }

    fn name_offset(&mut self, name: &'static str) -> u32 {
        if let Some((_, offset)) = self.names.iter().find(|(known, _)| *known == name) {
            return *offset;
        }
        let offset = self.next_name;
        self.names.push((name, offset));
        self.strings.extend_from_slice(name.as_bytes());
        self.strings.push(0);
        self.next_name += name.len() as u32 + 1;
        offset
    }
}
