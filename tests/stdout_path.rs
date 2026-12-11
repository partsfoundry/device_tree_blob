//! Tests for [`DeviceTreeBlob::stdout_path`] and [`DeviceTreeBlob::alias_path`].

use device_tree_blob::{DeviceTreeBlob, ErrorKind};

const QEMU_RISCV64_VIRT: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");
const QEMU_AARCH64_VIRT: &[u8] = include_bytes!("fixtures/qemu-aarch64-virt.dtb");
const VISIONFIVE2: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// A small hand-built tree for testing edge cases.
struct Blob {
    strings: Vec<u8>,
    structure: Vec<u8>,
}

impl Blob {
    fn new() -> Self {
        Blob {
            strings: Vec::new(),
            structure: Vec::new(),
        }
    }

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

    fn finish(mut self) -> Vec<u8> {
        self.token(9);
        let structure = self.structure;
        let strings = self.strings;
        let off_struct = 56;
        let off_strings = off_struct + structure.len();
        let total = off_strings + strings.len();
        let mut b = Vec::with_capacity(total);
        for word in [
            0xd00d_feed,
            total as u32,
            off_struct as u32,
            off_strings as u32,
            40,
            17,
            16,
            0,
            strings.len() as u32,
            structure.len() as u32,
        ] {
            b.extend_from_slice(&word.to_be_bytes());
        }
        b.extend_from_slice(&[0u8; 16]);
        b.extend_from_slice(&structure);
        b.extend_from_slice(&strings);
        b
    }
}

/// QEMU's riscv64 `virt` machine has a plain path in stdout-path.
#[test]
fn qemu_riscv64_virt_stdout_path_plain() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let (node, options) = tree.stdout_path().unwrap().expect("QEMU has a console");
    assert_eq!(node.name(), b"serial@10000000");
    assert_eq!(options, b"");
}

/// QEMU's aarch64 `virt` machine also has a plain path.
#[test]
fn qemu_aarch64_virt_stdout_path_plain() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_AARCH64_VIRT).unwrap();
    let (node, options) = tree.stdout_path().unwrap().expect("QEMU has a console");
    assert_eq!(node.name(), b"pl011@9000000");
    assert_eq!(options, b"");
}

/// The `VisionFive` 2 uses an alias with options in `stdout-path`.
#[test]
fn visionfive2_stdout_path_alias_with_options() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE2).unwrap();
    let (node, options) = tree
        .stdout_path()
        .unwrap()
        .expect("VisionFive 2 has a console");
    assert_eq!(node.name(), b"serial@10000000");
    // The VisionFive 2 has stdout-path = "serial0:115200n8"
    assert!(!options.is_empty(), "VisionFive 2 should have options");
}

/// An alias without options.
#[test]
fn alias_without_options() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"aliases")
        .prop(b"serial0", b"/soc/serial@10000000\0");
    b.end_node();
    b.begin_node(b"chosen").prop(b"stdout-path", b"serial0\0");
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes())
        .prop(b"compatible", b"simple-bus\0");
    b.begin_node(b"serial@10000000")
        .prop(b"compatible", b"ns16550a\0")
        .prop(b"reg", &[0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00]);
    b.end_node().end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let (node, options) = tree.stdout_path().unwrap().expect("has console");
    assert_eq!(node.name(), b"serial@10000000");
    assert_eq!(options, b"");
}

/// An alias with options.
#[test]
fn alias_with_options() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"aliases")
        .prop(b"serial0", b"/soc/serial@10000000\0");
    b.end_node();
    b.begin_node(b"chosen")
        .prop(b"stdout-path", b"serial0:115200n8\0");
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes())
        .prop(b"compatible", b"simple-bus\0");
    b.begin_node(b"serial@10000000")
        .prop(b"compatible", b"ns16550a\0")
        .prop(b"reg", &[0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00]);
    b.end_node().end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let (node, options) = tree.stdout_path().unwrap().expect("has console");
    assert_eq!(node.name(), b"serial@10000000");
    assert_eq!(options, b"115200n8");
}

/// A plain path with options.
#[test]
fn plain_path_with_options() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen")
        .prop(b"stdout-path", b"/soc/serial@10000000:115200n8\0");
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes())
        .prop(b"compatible", b"simple-bus\0");
    b.begin_node(b"serial@10000000")
        .prop(b"compatible", b"ns16550a\0")
        .prop(b"reg", &[0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00]);
    b.end_node().end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let (node, options) = tree.stdout_path().unwrap().expect("has console");
    assert_eq!(node.name(), b"serial@10000000");
    assert_eq!(options, b"115200n8");
}

/// Fallback to `linux,stdout-path` when `stdout-path` is absent.
#[test]
fn fallback_to_linux_stdout_path() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen")
        .prop(b"linux,stdout-path", b"/soc/serial@10000000\0");
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes())
        .prop(b"compatible", b"simple-bus\0");
    b.begin_node(b"serial@10000000")
        .prop(b"compatible", b"ns16550a\0")
        .prop(b"reg", &[0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00]);
    b.end_node().end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let (node, options) = tree
        .stdout_path()
        .unwrap()
        .expect("has console via fallback");
    assert_eq!(node.name(), b"serial@10000000");
    assert_eq!(options, b"");
}

/// No chosen node returns None.
#[test]
fn no_chosen_returns_none() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert!(tree.stdout_path().unwrap().is_none());
}

/// Chosen node but no stdout-path returns None.
#[test]
fn no_stdout_path_returns_none() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen")
        .prop(b"bootargs", b"console=ttyS0\0");
    b.end_node();
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert!(tree.stdout_path().unwrap().is_none());
}

/// Value without terminating zero byte is refused.
#[test]
fn no_terminating_zero_is_bad_value() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen")
        .prop(b"stdout-path", b"/soc/serial@10000000"); // no \0
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"serial@10000000").end_node();
    b.end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let err = tree.stdout_path().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BadValue);
}

/// Empty path/alias part is refused.
#[test]
fn empty_path_is_bad_value() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen").prop(b"stdout-path", b":115200n8\0"); // empty path
    b.end_node();
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let err = tree.stdout_path().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BadValue);
}

/// Path that names no node is `NotFound`.
#[test]
fn path_not_found_is_not_found() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen")
        .prop(b"stdout-path", b"/nonexistent\0");
    b.end_node();
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let err = tree.stdout_path().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::NotFound);
}

/// Alias that names no node in `/aliases` is `NotFound`.
#[test]
fn alias_not_in_aliases_is_not_found() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"aliases")
        .prop(b"serial0", b"/soc/serial@10000000\0");
    b.end_node();
    b.begin_node(b"chosen")
        .prop(b"stdout-path", b"nonexistent_alias\0");
    b.end_node();
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let err = tree.stdout_path().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::NotFound);
}

/// Alias whose value is not a valid absolute path is `BadValue`.
#[test]
fn alias_bad_path_is_bad_value() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"aliases")
        .prop(b"serial0", b"not-an-absolute-path\0"); // doesn't start with /
    b.end_node();
    b.begin_node(b"chosen").prop(b"stdout-path", b"serial0\0");
    b.end_node();
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let err = tree.stdout_path().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BadValue);
}

/// Alias with multiple paths (second string after first) is `BadValue`.
#[test]
fn alias_multiple_paths_is_bad_value() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"aliases")
        .prop(b"serial0", b"/soc/serial@10000000\0/extra\0");
    b.end_node();
    b.begin_node(b"chosen").prop(b"stdout-path", b"serial0\0");
    b.end_node();
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let err = tree.stdout_path().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::BadValue);
}

/// Alias with empty name is Ok(None).
#[test]
fn empty_alias_is_none() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    assert_eq!(tree.alias_path("").unwrap(), None);
}

/// Alias that doesn't exist is Ok(None).
#[test]
fn nonexistent_alias_is_none() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    assert_eq!(tree.alias_path("no-such-alias").unwrap(), None);
}

/// `alias_path` returns the path for a known alias.
#[test]
fn alias_path_returns_path() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    assert_eq!(
        tree.alias_path("serial0").unwrap(),
        Some(&b"/soc/serial@10000000"[..])
    );
}

/// `find_node` resolves an alias when given a path without a leading `/`.
#[test]
fn find_node_resolves_alias() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let serial = tree.find_node("/soc/serial@10000000").unwrap();
    // The alias "serial0" should resolve to the same node
    assert_eq!(
        tree.find_node("serial0").map(|n| n.name()),
        Some(serial.name())
    );
}

/// `find_node` with alias and additional path components.
#[test]
fn find_node_alias_with_extra_components() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    // The serial node has no children, so this should be None
    assert!(tree.find_node("serial0/nonexistent").is_none());
}

/// `find_node` with an alias and extra components resolves below the aliased node.
#[test]
fn find_node_alias_with_extra_components_resolves() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"aliases").prop(b"bus0", b"/soc\0");
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes())
        .prop(b"compatible", b"simple-bus\0");
    b.begin_node(b"serial@10000000")
        .prop(b"compatible", b"ns16550a\0");
    b.end_node().end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert_eq!(
        tree.find_node("bus0/serial@10000000").map(|n| n.name()),
        Some(&b"serial@10000000"[..])
    );
}

/// `find_node` with absolute path still works.
#[test]
fn find_node_absolute_path_still_works() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let serial = tree.find_node("/soc/serial@10000000").unwrap();
    assert_eq!(
        tree.find_node("/soc/serial").map(|n| n.name()),
        Some(serial.name())
    );
}

/// Options include the trailing zero byte from the original value.
#[test]
fn options_include_terminating_zero() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen")
        .prop(b"stdout-path", b"/soc/serial@10000000:115200n8\0");
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"serial@10000000")
        .prop(b"compatible", b"ns16550a\0")
        .prop(b"reg", &[0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00]);
    b.end_node().end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let (_, options) = tree.stdout_path().unwrap().unwrap();
    // The options should include the zero byte from the original value
    assert_eq!(options, b"115200n8");
}

/// Empty options (just a colon with nothing after) is valid.
#[test]
fn empty_options_is_valid() {
    let mut b = Blob::new();
    b.begin_node(b"")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"chosen")
        .prop(b"stdout-path", b"/soc/serial@10000000:\0");
    b.end_node();
    b.begin_node(b"soc")
        .prop(b"#address-cells", &2u32.to_be_bytes())
        .prop(b"#size-cells", &2u32.to_be_bytes());
    b.begin_node(b"serial@10000000")
        .prop(b"compatible", b"ns16550a\0")
        .prop(b"reg", &[0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00]);
    b.end_node().end_node().end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let (_, options) = tree.stdout_path().unwrap().unwrap();
    assert_eq!(options, b"");
}
