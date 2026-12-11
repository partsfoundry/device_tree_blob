//! The `/aliases` node: the name firmware gives a device, the path it stands for, and finding the
//! node by the name.
//!
//! Section 3.3 of the Devicetree Specification makes every property of `/aliases` an alias, and
//! says a client program reading a device path must detect one there and use it. The JH7110
//! board's fixture declares nine aliases and names its console by one, `stdout-path =
//! "serial0:115200n8"`, so the console is only reachable once the alias is read. The blobs built by
//! hand below hold the values a firmware could write and `dtc` would refuse.

use device_tree_blob::{DeviceTreeBlob, ErrorKind};

const VISIONFIVE_2: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// Every alias the JH7110 board's tree declares, as its name and the path it names.
const ALIASES: [(&str, &str); 9] = [
    ("ethernet0", "/soc/ethernet@16030000"),
    ("ethernet1", "/soc/ethernet@16040000"),
    ("i2c0", "/soc/i2c@10030000"),
    ("i2c2", "/soc/i2c@10050000"),
    ("i2c5", "/soc/i2c@12050000"),
    ("i2c6", "/soc/i2c@12060000"),
    ("mmc0", "/soc/mmc@16010000"),
    ("mmc1", "/soc/mmc@16020000"),
    ("serial0", "/soc/serial@10000000"),
];

/// **Every alias of the board's tree reads back as the path it names, and `find_node` finds that
/// node by the alias alone.**
#[test]
fn every_alias_of_the_visionfive_names_its_node() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    for (alias, path) in ALIASES {
        assert_eq!(
            tree.alias_path(alias).unwrap(),
            Some(path.as_bytes()),
            "alias_path({alias:?})"
        );
        let by_alias = tree.find_node(alias).expect("the alias names a node");
        let by_path = tree.find_node(path).expect("the path names a node");
        // `Debug` prints a node's name, depth and where its contents start, so two handles print
        // alike exactly when they name one node.
        assert_eq!(
            format!("{by_alias:?}"),
            format!("{by_path:?}"),
            "find_node({alias:?}) is not {path}"
        );
    }
    assert_eq!(tree.alias_path("no-such-alias").unwrap(), None);
    assert!(tree.find_node("no-such-alias").is_none());
}

/// **The board's `/chosen` names its console by alias, so the console is found by cutting the
/// options off at the colon and resolving the name, as section 3.5 reads the value.**
#[test]
fn the_chosen_console_is_found_through_its_alias() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    let console = tree
        .node_property("chosen", "stdout-path")
        .unwrap()
        .expect("the board writes stdout-path");
    let colon = console
        .iter()
        .position(|&b| b == b':')
        .expect("the board names the console by alias and its baud rate");
    let (alias, options) = (&console[..colon], &console[colon + 1..]);
    assert_eq!(options, b"115200n8\0");

    assert_eq!(
        tree.alias_path(alias).unwrap(),
        Some(&b"/soc/serial@10000000"[..])
    );
    let serial = tree.find_node(alias).expect("the alias names the console");
    assert_eq!(serial.name(), b"serial@10000000");
    // The options are no part of the path, so the value as written names no node.
    assert!(tree.find_node(console).is_none());
}

/// **An alias names a node, not a leaf, so the rest of a path continues below it.**
#[test]
fn the_rest_of_a_path_continues_below_the_aliased_node() {
    let blob = tree_with_aliases(&[(b"console", b"/soc/serial@1000\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(tree.find_node("console").unwrap().name(), b"serial@1000");
    assert_eq!(tree.find_node("console/port").unwrap().name(), b"port");
    // An empty component names nothing, as it does in a path that starts at the root.
    assert!(tree.find_node("console/").is_none());
    assert!(tree.find_node("console/no-such-child").is_none());
}

/// **A tree with no `/aliases` node has no alias paths and no nodes by alias, wherever it keeps a
/// node called `aliases`.**
#[test]
fn without_an_aliases_node_no_alias_resolves() {
    let mut builder = Blob::new();
    builder.begin_node(b"");
    builder.begin_node(b"soc");
    builder.begin_node(b"aliases");
    builder.prop(b"console", b"/soc/serial@1000\0");
    builder.end_node();
    builder.end_node();
    builder.end_node();
    let blob = builder.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert_eq!(tree.alias_path("console").unwrap(), None);
    assert!(tree.find_node("console").is_none());
}

/// **A value that is not one path from the root, ending in a zero byte, is refused at the value,
/// never handed out as a path and never taken for a missing alias.**
#[test]
fn a_value_that_is_not_an_absolute_path_is_refused() {
    let cases: [(&[u8], &str); 7] = [
        (b"", "empty"),
        (b"\0", "one terminator and no path"),
        (b"serial0", "no terminator"),
        (b"soc/serial@1000\0", "relative"),
        (b"/soc\0/serial@1000\0", "two strings"),
        (b"\0/soc\0", "a leading empty string"),
        (b"\0\0\0\x01", "an integer, not a string"),
    ];
    for (value, why) in cases {
        let blob = tree_with_aliases(&[(b"bad", value)]);
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let error = tree
            .alias_path("bad")
            .expect_err(&format!("{why} is no path"));
        assert_eq!(error.kind(), ErrorKind::BadValue, "{why}");
        // The refusal names the value and not the property or the node.
        assert_eq!(
            &blob[error.offset()..error.offset() + value.len()],
            value,
            "{why}"
        );
        // `find_node` has no error to report, so an unusable alias names no node.
        assert!(tree.find_node("bad").is_none(), "{why}");
    }
}

/// **An alias may name the root, and a path that starts with one continues from the root.**
#[test]
fn an_alias_may_name_the_root() {
    let blob = tree_with_aliases(&[(b"top", b"/\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(tree.alias_path("top").unwrap(), Some(&b"/"[..]));
    assert_eq!(tree.find_node("top").unwrap().name(), b"");
    assert_eq!(tree.find_node("top/soc").unwrap().name(), b"soc");
}

/// **A property named with an empty string is no alias: section 3.3 gives an alias name one
/// character or more, so neither the name nor the empty path reaches it.**
#[test]
fn an_empty_name_names_no_alias() {
    let blob = tree_with_aliases(&[(b"", b"/soc/serial@1000\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(tree.alias_path("").unwrap(), None);
    assert!(tree.find_node("").is_none());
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

/// A tree whose root's `/aliases` node holds `aliases`, above a `/soc/serial@1000` node with a
/// `port` child of its own.
fn tree_with_aliases(aliases: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut blob = Blob::new();
    blob.begin_node(b"");
    blob.begin_node(b"aliases");
    for (name, value) in aliases {
        blob.prop(name, value);
    }
    blob.end_node();
    blob.begin_node(b"soc");
    blob.begin_node(b"serial@1000");
    blob.begin_node(b"port");
    blob.end_node();
    blob.end_node();
    blob.end_node();
    blob.end_node();
    blob.finish()
}
