//! The `/aliases` node: the name firmware gives a device, the path it stands for, and finding the
//! node a device path that starts with the name names.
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

/// **Every alias of the board's tree reads back as the path it names, and `find_device_path` finds
/// that node by the alias alone, while `find_node` keeps to absolute paths.**
#[test]
fn every_alias_of_the_visionfive_names_its_node() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    // Under Miri each resolved alias walks the whole fixture, so a run reads the first two; a
    // native run reads all nine.
    let aliases = if cfg!(miri) {
        &ALIASES[..2]
    } else {
        &ALIASES[..]
    };
    for &(alias, path) in aliases {
        assert_eq!(
            tree.alias_path(alias).unwrap(),
            Some(path.as_bytes()),
            "alias_path({alias:?})"
        );
        let by_alias = tree
            .find_device_path(alias)
            .unwrap()
            .expect("the alias names a node");
        let by_path = tree.find_node(path).expect("the path names a node");
        // `Debug` prints a node's name, depth and where its contents start, so two handles print
        // alike exactly when they name one node.
        assert_eq!(
            format!("{by_alias:?}"),
            format!("{by_path:?}"),
            "find_device_path({alias:?}) is not {path}"
        );
        // `find_node` resolves no alias, as 0.1.0 documents.
        assert!(tree.find_node(alias).is_none(), "find_node({alias:?})");
    }
    assert_eq!(tree.alias_path("no-such-alias").unwrap(), None);
    assert!(tree.find_device_path("no-such-alias").unwrap().is_none());
}

/// **The board's `/chosen` names its console by alias, so the console is found by cutting the
/// options off at the colon and reading the rest as a device path, as section 3.6 reads the
/// value.**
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
    let serial = tree
        .find_device_path(alias)
        .unwrap()
        .expect("the alias names the console");
    assert_eq!(serial.name(), b"serial@10000000");
    // The options are no part of the path, so the value as written names no alias.
    assert!(tree.find_device_path(console).unwrap().is_none());
}

/// **A path that starts at the root reads as `find_node` reads it, aliases or not.**
#[test]
fn an_absolute_path_is_read_as_find_node_reads_it() {
    let blob = tree_with_aliases(&[(b"console", b"/soc/serial@1000\0"), (b"bad", b"soc\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    for path in ["/", "/soc", "/soc/serial@1000", "/soc/serial/port"] {
        let found = tree.find_device_path(path).unwrap().expect(path);
        assert_eq!(
            format!("{found:?}"),
            format!("{:?}", tree.find_node(path).unwrap()),
            "{path}"
        );
    }
    for path in ["/console", "/soc/", "//soc", "/no-such-node"] {
        assert!(tree.find_device_path(path).unwrap().is_none(), "{path}");
    }
}

/// **An alias names a node, not a leaf, so the rest of a path continues below it.**
#[test]
fn the_rest_of_a_path_continues_below_the_aliased_node() {
    let blob = tree_with_aliases(&[(b"console", b"/soc/serial@1000\0"), (b"bus", b"/soc\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let found = |path: &str| tree.find_device_path(path).unwrap().map(|node| node.name());
    assert_eq!(found("console"), Some(&b"serial@1000"[..]));
    assert_eq!(found("console/port"), Some(&b"port"[..]));
    assert_eq!(found("bus/serial@1000/port"), Some(&b"port"[..]));
    // A component names a child as the lookups by name do, unit address or not.
    assert_eq!(found("bus/serial"), Some(&b"serial@1000"[..]));
    // An empty component names nothing, as it does in a path that starts at the root.
    assert_eq!(found("console/"), None);
    assert_eq!(found("bus//serial@1000"), None);
    assert_eq!(found("console/no-such-child"), None);
    // `find_node` keeps to paths from the root.
    assert!(tree.find_node("console/port").is_none());
}

/// **A path that starts with neither `/` nor an alias the tree declares names no node, and is no
/// error: an unknown alias is absent, not malformed.**
#[test]
fn a_relative_path_without_an_alias_names_no_node() {
    let blob = tree_with_aliases(&[(b"console", b"/soc/serial@1000\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    for path in [
        "soc",
        "soc/serial@1000",
        "serial@1000",
        "no-such-alias/port",
        "",
    ] {
        assert!(tree.find_device_path(path).unwrap().is_none(), "{path:?}");
        assert!(tree.find_node(path).is_none(), "{path:?}");
    }
    // An alias name is the whole first component, never a prefix of it.
    assert!(tree.find_device_path("cons").unwrap().is_none());
    assert!(tree.find_device_path("console0").unwrap().is_none());
}

/// **A device path ends the alias name at its first `/`, so an alias whose name holds one is listed
/// and `alias_path` reads it, but no device path reaches it.**
#[test]
fn no_device_path_reaches_an_alias_whose_name_holds_a_slash() {
    let blob = tree_with_aliases(&[
        (b"/console", b"/soc/serial@1000\0"),
        (b"bus", b"/soc\0"),
        (b"bus/serial", b"/\0"),
        (b"other/serial", b"/soc\0"),
        (b"bad/serial", b"soc\0"),
    ]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert_eq!(tree.aliases().count(), 5);

    // A leading `/` makes the name a path from the root, where no node called `console` is.
    assert_eq!(
        tree.alias_path("/console").unwrap(),
        Some(&b"/soc/serial@1000"[..])
    );
    assert!(tree.find_device_path("/console").unwrap().is_none());

    // The alias `bus` and the node below it, not the alias `bus/serial`, which names the root.
    assert_eq!(tree.alias_path("bus/serial").unwrap(), Some(&b"/"[..]));
    assert_eq!(
        tree.find_device_path("bus/serial").unwrap().unwrap().name(),
        b"serial@1000"
    );

    // The tree declares no alias `other` or `bad`, so a refused value goes unread.
    assert_eq!(tree.alias_path("other/serial").unwrap(), Some(&b"/soc"[..]));
    assert!(tree.find_device_path("other/serial").unwrap().is_none());
    assert_eq!(
        tree.alias_path("bad/serial").unwrap_err().kind(),
        ErrorKind::BadValue
    );
    assert!(tree.find_device_path("bad/serial").unwrap().is_none());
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
    assert!(tree.find_device_path("console").unwrap().is_none());
    assert!(tree.find_device_path("/soc/aliases").unwrap().is_some());
}

/// **A value that is not one path from the root, ending in a zero byte, is refused at the value,
/// never handed out as a path and never taken for a missing alias, by both calls that read it.**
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
        // The device-path lookup reports the same refusal, alone or with a path below the alias.
        for path in ["bad", "bad/port"] {
            let by_path = tree
                .find_device_path(path)
                .expect_err(&format!("{why}: {path}"));
            assert_eq!(by_path, error, "{why}: {path}");
        }
        assert!(tree.find_node("bad").is_none(), "{why}");
    }
}

/// **An alias may name the root, and a path that starts with one continues from the root.**
#[test]
fn an_alias_may_name_the_root() {
    let blob = tree_with_aliases(&[(b"top", b"/\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(tree.alias_path("top").unwrap(), Some(&b"/"[..]));
    assert_eq!(tree.find_device_path("top").unwrap().unwrap().name(), b"");
    assert_eq!(
        tree.find_device_path("top/soc").unwrap().unwrap().name(),
        b"soc"
    );
}

/// **An alias whose path names no node is absent, not malformed: the value is a path, and a stale
/// one is the firmware's to fix.**
#[test]
fn an_alias_naming_no_node_finds_none() {
    let blob = tree_with_aliases(&[(b"stale", b"/soc/serial@2000\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(
        tree.alias_path("stale").unwrap(),
        Some(&b"/soc/serial@2000"[..])
    );
    assert!(tree.find_device_path("stale").unwrap().is_none());
    assert!(tree.find_device_path("stale/port").unwrap().is_none());
}

/// **A property named with an empty string is no alias: section 3.3 gives an alias name one
/// character or more, so neither the name nor the empty path reaches it.**
#[test]
fn an_empty_name_names_no_alias() {
    let blob = tree_with_aliases(&[(b"", b"/soc/serial@1000\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(tree.alias_path("").unwrap(), None);
    assert!(tree.find_device_path("").unwrap().is_none());
    assert!(tree.find_device_path("/port").unwrap().is_none());
}

/// **The board's tree lists its nine aliases, in the order the blob holds them, each with the path
/// `alias_path` reads for it.**
#[test]
fn the_visionfive_lists_its_nine_aliases() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    let listed: Vec<_> = tree
        .aliases()
        .map(|alias| (alias.name(), alias.path()))
        .collect();
    let held: Vec<_> = tree
        .find_node("/aliases")
        .unwrap()
        .properties()
        .map(|property| {
            (
                property.name(),
                tree.alias_path(property.name()).map(|path| path.unwrap()),
            )
        })
        .collect();
    assert_eq!(listed, held);
    assert_eq!(listed.len(), 9);
    let mut as_set: Vec<(&str, &str)> = listed
        .iter()
        .map(|(name, path)| {
            (
                std::str::from_utf8(name).unwrap(),
                std::str::from_utf8(path.as_ref().unwrap()).unwrap(),
            )
        })
        .collect();
    as_set.sort_unstable();
    let mut expected = ALIASES;
    expected.sort_unstable();
    assert_eq!(as_set, expected);
}

/// **A tree with no `/aliases` node lists no alias, and keeps listing none once it has ended.**
#[test]
fn a_tree_without_aliases_lists_none() {
    let mut builder = Blob::new();
    builder.begin_node(b"");
    builder.end_node();
    let blob = builder.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let mut aliases = tree.aliases();
    assert!(aliases.next().is_none());
    assert!(aliases.next().is_none());
}

/// **An `/aliases` node with no property lists no alias.**
#[test]
fn an_empty_aliases_node_lists_none() {
    let blob = tree_with_aliases(&[]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert_eq!(tree.aliases().count(), 0);
}

/// **Aliases come out in the order the blob holds them, not sorted by name.**
#[test]
fn several_aliases_come_out_in_blob_order() {
    let blob = tree_with_aliases(&[
        (b"zeta", b"/soc\0"),
        (b"alpha", b"/soc/serial@1000\0"),
        (b"mid", b"/\0"),
    ]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let listed: Vec<_> = tree
        .aliases()
        .map(|alias| (alias.name(), alias.path().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            (&b"zeta"[..], &b"/soc"[..]),
            (&b"alpha"[..], &b"/soc/serial@1000"[..]),
            (&b"mid"[..], &b"/"[..]),
        ]
    );
}

/// **A malformed value is reported by `path` at that alias, with the error `alias_path` gives, and
/// the aliases after it are still listed.**
#[test]
fn a_malformed_value_does_not_end_the_list() {
    let blob = tree_with_aliases(&[(b"a", b"/x\0"), (b"b", b"x\0"), (b"c", b"/y\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let listed: Vec<_> = tree.aliases().collect();
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[0].path().unwrap(), b"/x");
    let error = listed[1].path().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);
    assert_eq!(tree.alias_path("b").unwrap_err(), error);
    assert_eq!(listed[2].path().unwrap(), b"/y");
}

/// **A property with an empty name is no alias and is skipped.**
#[test]
fn an_empty_name_is_skipped() {
    let blob = tree_with_aliases(&[(b"", b"/soc\0"), (b"a", b"/soc\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let names: Vec<_> = tree.aliases().map(|alias| alias.name()).collect();
    assert_eq!(names, [b"a"]);
}

/// **Two properties with one name are both listed, each with its own path.**
#[test]
fn a_repeated_name_comes_out_twice() {
    let blob = tree_with_aliases(&[(b"a", b"/soc\0"), (b"a", b"/soc/serial@1000\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let listed: Vec<_> = tree
        .aliases()
        .map(|alias| (alias.name(), alias.path().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            (&b"a"[..], &b"/soc"[..]),
            (&b"a"[..], &b"/soc/serial@1000"[..])
        ]
    );
}

/// **A `phandle` in `/aliases` is listed, and its cell is read as a path value like any other: a small phandle is refused, and one whose bytes spell a path reads as that path.**
#[test]
fn a_phandle_in_aliases_is_listed_and_read_as_a_value() {
    let blob = tree_with_aliases(&[(b"phandle", &[0, 0, 0, 1]), (b"a", b"/soc\0")]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let listed: Vec<_> = tree.aliases().collect();
    let names: Vec<_> = listed.iter().map(|alias| alias.name()).collect();
    assert_eq!(names, [&b"phandle"[..], &b"a"[..]]);
    let error = listed[0].path().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);
    assert_eq!(error, tree.alias_path("phandle").unwrap_err());
    assert_eq!(listed[1].path().unwrap(), b"/soc");

    let blob = tree_with_aliases(&[(b"phandle", &[0x2F, 0x61, 0x62, 0x00])]);
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let listed: Vec<_> = tree.aliases().collect();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].path().unwrap(), b"/ab");
    assert_eq!(tree.alias_path("phandle").unwrap(), Some(&b"/ab"[..]));
}

/// **`Debug` prints an alias's name and its value as text.**
#[test]
fn debug_prints_the_name_and_value() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE_2).unwrap();
    let serial = tree
        .aliases()
        .find(|alias| alias.name() == b"serial0")
        .unwrap();

    let text = format!("{serial:?}");
    assert!(text.contains("serial0"), "{text}");
    assert!(text.contains("/soc/serial@10000000"), "{text}");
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
