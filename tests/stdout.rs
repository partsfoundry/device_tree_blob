//! The console that `/chosen`'s `stdout-path` names, read whole by `DeviceTreeBlob::stdout`.
//!
//! Section 3.6 of the Devicetree Specification makes the value a device path, optionally followed
//! by `:` and options, ending in a zero byte. The QEMU fixtures name the console by a path from the
//! root, the JH7110 board's by alias with options. The blobs built by hand below hold the values a
//! firmware could write and `dtc` would refuse.

use device_tree_blob::{DeviceTreeBlob, ErrorKind};

const QEMU_RISCV64_VIRT: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");
const QEMU_AARCH64_VIRT: &[u8] = include_bytes!("fixtures/qemu-aarch64-virt.dtb");
const VISIONFIVE_2: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// **QEMU's riscv64 `virt` machine names its console by a path from the root, with no options.**
#[test]
fn the_riscv64_virt_console_is_a_path_without_options() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64_VIRT).unwrap();
    let console = tree.stdout().unwrap().expect("QEMU names a console");
    assert_eq!(console.node().name(), b"serial@10000000");
    assert_eq!(console.options(), None);
}

/// **QEMU's aarch64 `virt` machine names its console the same way.**
#[test]
fn the_aarch64_virt_console_is_a_path_without_options() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_AARCH64_VIRT).unwrap();
    let console = tree.stdout().unwrap().expect("QEMU names a console");
    assert_eq!(console.node().name(), b"pl011@9000000");
    assert_eq!(console.options(), None);
}

/// **The JH7110 board names its console `"serial0:115200n8"`: the alias resolves, and the options
/// come back without the colon or the zero byte.**
#[test]
fn the_visionfive_console_is_an_alias_with_options() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    let console = tree.stdout().unwrap().expect("the board names a console");
    let by_path = tree.find_node("/soc/serial@10000000").unwrap();
    assert_eq!(console.node().name(), by_path.name());
    assert_eq!(console.options(), Some(&b"115200n8"[..]));
}

/// **Each form of device path the value may hold finds its node: a path from the root, an alias,
/// and an alias followed by nodes below it.**
#[test]
fn every_form_of_device_path_finds_its_node() {
    for (value, expected) in [
        (&b"/soc/serial@1000\0"[..], &b"serial@1000"[..]),
        (b"/soc/serial\0", b"serial@1000"),
        (b"console\0", b"serial@1000"),
        (b"console/port\0", b"port"),
        (b"console/port:9600\0", b"port"),
    ] {
        let blob = tree_with_console(b"stdout-path", value);
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let console = tree.stdout().unwrap().expect("the tree names a console");
        assert_eq!(console.node().name(), expected, "{value:?}");
    }
}

/// **The options are `None` with no `:`, an empty slice after a bare `:`, and everything after the
/// first `:` otherwise, later colons included.**
#[test]
fn the_options_tell_no_colon_from_an_empty_one() {
    for (value, expected) in [
        (&b"console\0"[..], None),
        (b"console:\0", Some(&b""[..])),
        (b"console:115200n8\0", Some(&b"115200n8"[..])),
        (b"/soc/serial@1000:a:b\0", Some(&b"a:b"[..])),
    ] {
        let blob = tree_with_console(b"stdout-path", value);
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let console = tree.stdout().unwrap().expect("the tree names a console");
        assert_eq!(console.options(), expected, "{value:?}");
    }
}

/// **With no `stdout-path`, the older `linux,stdout-path` names the console; when both are there,
/// `stdout-path` wins.**
#[test]
fn the_older_property_is_read_only_without_the_standard_one() {
    let blob = tree_with_console(b"linux,stdout-path", b"console:38400\0");
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let console = tree
        .stdout()
        .unwrap()
        .expect("the older name still names a console");
    assert_eq!(console.node().name(), b"serial@1000");
    assert_eq!(console.options(), Some(&b"38400"[..]));

    let mut blob = Blob::new();
    blob.begin_node(b"");
    blob.begin_node(b"chosen")
        .prop(b"linux,stdout-path", b"/soc\0")
        .prop(b"stdout-path", b"/soc/serial@1000\0")
        .end_node();
    blob.begin_node(b"soc").begin_node(b"serial@1000");
    blob.end_node().end_node().end_node();
    let blob = blob.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let console = tree.stdout().unwrap().expect("the tree names a console");
    assert_eq!(console.node().name(), b"serial@1000");
}

/// **A tree with no `/chosen`, or a `/chosen` with neither property, names no console: `Ok(None)`,
/// not an error.**
#[test]
fn no_property_is_no_console() {
    let mut blob = Blob::new();
    blob.begin_node(b"").end_node();
    let blob = blob.finish();
    assert!(
        DeviceTreeBlob::from_bytes(&blob)
            .unwrap()
            .stdout()
            .unwrap()
            .is_none()
    );

    let blob = tree_with_console(b"bootargs", b"console=ttyS0\0");
    assert!(
        DeviceTreeBlob::from_bytes(&blob)
            .unwrap()
            .stdout()
            .unwrap()
            .is_none()
    );
}

/// **A well-formed value that names no node is `NotFound`, at the `stdout-path` value: a path that
/// leads nowhere, an alias the tree does not declare, and an alias whose path leads nowhere.**
#[test]
fn a_dangling_reference_is_not_found_at_the_value() {
    for value in [
        &b"/soc/uart@2000\0"[..],
        b"/soc/serial@1000/missing:115200\0",
        b"serial9\0",
        b"nowhere:115200\0",
        b"console/missing\0",
    ] {
        let blob = tree_with_console(b"stdout-path", value);
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let error = tree.stdout().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound, "{value:?}");
        assert_eq!(
            &blob[error.offset()..error.offset() + value.len()],
            value,
            "{value:?} is reported at the value"
        );
    }
}

/// **A malformed value is `BadValue` at the value: no terminating zero byte, a zero byte before its
/// end, or an empty device path before the `:`.**
#[test]
fn a_malformed_value_is_bad_value_at_the_value() {
    for value in [
        &b"/soc/serial@1000"[..],
        b"console:115200",
        b"",
        b"console\0extra\0",
        b"\0",
        b":115200\0",
    ] {
        let blob = tree_with_console(b"stdout-path", value);
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let error = tree.stdout().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BadValue, "{value:?}");
        assert_eq!(
            &blob[error.offset()..error.offset() + value.len()],
            value,
            "{value:?} is reported at the value"
        );
    }
}

/// **An alias whose own value is malformed is `BadValue` at that alias value, as
/// `find_device_path` reports it, not `NotFound`.**
#[test]
fn a_malformed_alias_is_bad_value_at_the_alias() {
    let blob = tree_with_console(b"stdout-path", b"broken:115200\0");
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let error = tree.stdout().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);
    let alias_value = b"soc/serial@1000\0";
    assert_eq!(
        &blob[error.offset()..error.offset() + alias_value.len()],
        alias_value
    );
}

/// A device tree assembled from parts: a 40-byte header, an empty reservation block, the structure
/// block, then the strings block.
struct Blob {
    strings: Vec<u8>,
    structure: Vec<u8>,
}

impl Blob {
    fn new() -> Blob {
        Blob {
            strings: Vec::new(),
            structure: Vec::new(),
        }
    }

    /// Intern a property name and return its offset in the strings block.
    fn string(&mut self, name: &[u8]) -> u32 {
        let at = self.strings.len() as u32;
        self.strings.extend_from_slice(name);
        self.strings.push(0);
        at
    }

    fn token(&mut self, token: u32) -> &mut Self {
        self.structure.extend_from_slice(&token.to_be_bytes());
        self
    }

    /// `FDT_BEGIN_NODE` plus the node's name, zero byte-terminated and padded to four bytes.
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

    /// `FDT_PROP`: a length, a name offset, then the value padded to four bytes.
    fn prop(&mut self, name: &[u8], value: &[u8]) -> &mut Self {
        let name_offset = self.string(name);
        self.token(3);
        self.structure
            .extend_from_slice(&(value.len() as u32).to_be_bytes());
        self.structure.extend_from_slice(&name_offset.to_be_bytes());
        self.structure.extend_from_slice(value);
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
        self
    }

    fn finish(&mut self) -> Vec<u8> {
        self.token(9); // FDT_END

        const HEADER: usize = 40;
        let off_rsvmap = HEADER;
        let off_struct = off_rsvmap + 16; // the all-zero entry terminates the list
        let off_strings = off_struct + self.structure.len();
        let total = off_strings + self.strings.len();

        let mut blob = Vec::with_capacity(total);
        for word in [
            0xd00d_feed,
            total as u32,
            off_struct as u32,
            off_strings as u32,
            off_rsvmap as u32,
            17, // version
            16, // last_compatible_version
            0,  // boot_cpuid_phys
            self.strings.len() as u32,
            self.structure.len() as u32,
        ] {
            blob.extend_from_slice(&word.to_be_bytes());
        }
        blob.extend_from_slice(&[0u8; 16]);
        blob.extend_from_slice(&self.structure);
        blob.extend_from_slice(&self.strings);
        blob
    }
}

/// A tree whose `/chosen` holds `property = value`, beside an `/aliases` node that declares
/// `console` (naming `/soc/serial@1000`) and `broken` (a relative path, which no alias may hold),
/// above a `/soc/serial@1000` node with a `port` child of its own.
fn tree_with_console(property: &[u8], value: &[u8]) -> Vec<u8> {
    let mut blob = Blob::new();
    blob.begin_node(b"");
    blob.begin_node(b"aliases")
        .prop(b"console", b"/soc/serial@1000\0")
        .prop(b"broken", b"soc/serial@1000\0")
        .end_node();
    blob.begin_node(b"chosen").prop(property, value).end_node();
    blob.begin_node(b"soc").begin_node(b"serial@1000");
    blob.begin_node(b"port").end_node();
    blob.end_node().end_node().end_node();
    blob.finish()
}
