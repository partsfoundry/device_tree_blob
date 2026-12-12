//! How a node that declares no `#address-cells` or `#size-cells` is read under each
//! [`MissingCellCounts`] mode, on trees built by hand: the strict default refuses where the
//! specification's defaults and inheritance disagree, and every mode reads a tree where they agree.

use device_tree_blob::{
    BusAddress, BusRegion, DeviceTreeBlob, Error, ErrorKind, MissingCellCounts, Node, ReadOptions,
    Region,
};

mod common;
use common::fill;

/// A flattened tree assembled token by token: the header, an empty reservation block, the
/// structure block and the strings block.
#[derive(Default)]
struct Blob {
    strings: Vec<u8>,
    structure: Vec<u8>,
}

impl Blob {
    fn word(&mut self, word: u32) -> &mut Self {
        self.structure.extend_from_slice(&word.to_be_bytes());
        self
    }

    fn pad(&mut self) {
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
    }

    fn begin(&mut self, name: &str) -> &mut Self {
        self.word(1);
        self.structure.extend_from_slice(name.as_bytes());
        self.structure.push(0);
        self.pad();
        self
    }

    fn end(&mut self) -> &mut Self {
        self.word(2)
    }

    /// A property whose value is the given cells, big-endian.
    fn cells(&mut self, name: &str, cells: &[u32]) -> &mut Self {
        let name_at = self.strings.len() as u32;
        self.strings.extend_from_slice(name.as_bytes());
        self.strings.push(0);
        self.word(3).word(4 * cells.len() as u32).word(name_at);
        for cell in cells {
            self.word(*cell);
        }
        self
    }

    fn finish(&mut self) -> Vec<u8> {
        self.word(9);
        let structure_at = 40 + 16;
        let strings_at = structure_at + self.structure.len();
        let total = strings_at + self.strings.len();
        let mut blob = Vec::with_capacity(total);
        for word in [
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
        ] {
            blob.extend_from_slice(&word.to_be_bytes());
        }
        blob.extend_from_slice(&[0; 16]);
        blob.extend_from_slice(&self.structure);
        blob.extend_from_slice(&self.strings);
        blob
    }
}

/// `node.translate_to_root(region)`, with a refusal as its kind and offset.
fn translated(node: &Node<'_>, region: BusRegion) -> Result<Region, (ErrorKind, usize)> {
    node.translate_to_root(region)
        .map_err(|error| (error.kind(), error.offset()))
}

/// Where the begin token of the node named `name` lies in `blob`.
fn begin_token_of(blob: &[u8], name: &str) -> usize {
    let mut needle = name.as_bytes().to_vec();
    needle.push(0);
    blob.windows(needle.len())
        .position(|window| window == needle)
        .expect("the node's name")
        - 4
}

/// A property whose value is the given bytes, for a `compatible` list.
fn with_bytes(b: &mut Blob, name: &str, value: &[u8]) {
    let name_at = b.strings.len() as u32;
    b.strings.extend_from_slice(name.as_bytes());
    b.strings.push(0);
    b.word(3).word(value.len() as u32).word(name_at);
    b.structure.extend_from_slice(value);
    b.pad();
}

/// A bus that declares no cell counts gives its children the specification's defaults, 2 and 1,
/// when its nearest declaring ancestor, here the root, says the same. Its `ranges` is then five
/// cells an entry (two child, two parent, one size) and its device's six-cell `reg` two pairs,
/// whichever way the tree reads silent nodes.
#[test]
fn a_silent_bus_reads_the_defaults_its_ancestor_agrees_with() {
    for mode in MODES {
        agreeing_silent_bus(mode);
    }
}

const MODES: [MissingCellCounts; 3] = [
    MissingCellCounts::Strict,
    MissingCellCounts::Inherited,
    MissingCellCounts::SpecificationDefaults,
];

fn agreeing_silent_bus(mode: MissingCellCounts) {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[2])
        .cells("#size-cells", &[1]);
    b.begin("bus@0")
        .cells("ranges", &[0, 0x1000, 0, 0x9000_0000, 0x1000]);
    b.begin("device@1100")
        .cells("reg", &[0, 0x1100, 0x100, 0, 0x1800, 0x80]);
    b.end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes_with_options(
        &blob,
        ReadOptions::default().missing_cell_counts(mode),
    )
    .unwrap();
    let device = tree.find_node(b"/bus/device").unwrap();
    let mut out = [BusRegion::default(); 3];
    assert_eq!(fill(device.register_regions(), &mut out), Ok(2));
    assert_eq!(
        out[..2],
        [
            BusRegion::new(BusAddress::new(0x1100), 0x100),
            BusRegion::new(BusAddress::new(0x1800), 0x80),
        ]
    );
    assert_eq!(fill(tree.node_register_regions(b"device"), &mut out), Ok(2));
    assert_eq!(
        device.translate_to_root(out[0]),
        Ok(Region::new(0x9000_0100, 0x100))
    );
    assert_eq!(
        device.translate_to_root(out[1]),
        Ok(Region::new(0x9000_0800, 0x80))
    );
}

/// A root declaring `root`, a silent bus under it whose device has the six-cell `reg` `reg`, and
/// a device directly under the root whose `reg` is `0x10` bytes at `0x2000` in the root's cells.
fn silent_bus(root: [u32; 2], reg: &[u32]) -> Vec<u8> {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[root[0]])
        .cells("#size-cells", &[root[1]]);
    // Not empty, so translation reads it, and with which counts matters.
    b.begin("bus@0")
        .cells("ranges", &[0, 0x1000, 0, 0x1000, 0x1000]);
    b.begin("device@1100").cells("reg", reg);
    b.end().end();
    let mut uart = vec![0; root[0] as usize - 1];
    uart.push(0x2000);
    uart.extend(vec![0; root[1] as usize - 1]);
    uart.push(0x10);
    b.begin("uart@2000").cells("reg", &uart);
    b.end().end();
    b.finish()
}

/// A silent bus whose nearest declaring ancestor disagrees with a default, in either count, is
/// refused at the bus's begin token by every walk that reads its children: the defaults and
/// inheritance would read the `reg` differently. A lookup that never reads the bus's counts, of
/// a device directly under the root, still answers.
#[test]
fn a_silent_bus_under_other_counts_is_refused_and_its_siblings_still_read() {
    // Under the root's one and one, three pairs; under the defaults, two.
    let root_one_one = silent_bus([1, 1], &[0, 0x1100, 0x100, 0, 0x1800, 0x80]);
    // Under the root's two and two, not a whole number of pairs; under the defaults, two.
    let root_two_two = silent_bus([2, 2], &[0, 0x1100, 0x100, 0, 0x1800, 0x80]);
    let read = |blob: &[u8], mode| {
        let tree = DeviceTreeBlob::from_bytes_with_options(
            blob,
            ReadOptions::default().missing_cell_counts(mode),
        )
        .unwrap();
        let mut out = [BusRegion::default(); 3];
        let device = tree.find_node(b"/bus/device").unwrap();
        fill(device.register_regions(), &mut out)
            .map(|count| out[..count].to_vec())
            .map_err(|error| error.kind())
    };
    let defaults = vec![
        BusRegion::new(BusAddress::new(0x1100), 0x100),
        BusRegion::new(BusAddress::new(0x1800), 0x80),
    ];
    assert_eq!(
        read(&root_one_one, MissingCellCounts::Inherited),
        // The middle pair, 0x100 and 0, is empty and skipped.
        Ok(vec![
            BusRegion::new(BusAddress::new(0), 0x1100),
            BusRegion::new(BusAddress::new(0x1800), 0x80),
        ])
    );
    assert_eq!(
        read(&root_two_two, MissingCellCounts::Inherited),
        Err(ErrorKind::BadValue)
    );
    for blob in [&root_one_one, &root_two_two] {
        assert_eq!(
            read(blob, MissingCellCounts::SpecificationDefaults),
            Ok(defaults.clone())
        );
    }

    for blob in [root_one_one, root_two_two] {
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let ambiguous = Err((
            ErrorKind::AmbiguousCellCounts,
            begin_token_of(&blob, "bus@0"),
        ));
        let device = tree.find_node(b"/bus/device").unwrap();
        let mut out = [BusRegion::default(); 3];
        let refusal = |result: Result<usize, Error>| result.map_err(|e| (e.kind(), e.offset()));
        assert_eq!(
            refusal(fill(device.register_regions(), &mut out)),
            ambiguous
        );
        assert_eq!(
            refusal(fill(tree.node_register_regions(b"device"), &mut out)),
            ambiguous
        );
        assert_eq!(
            translated(&device, BusRegion::new(BusAddress::new(0x1100), 0x100)),
            ambiguous.map(|_: usize| Region::default())
        );

        let uart = tree.find_node(b"/uart").unwrap();
        assert_eq!(fill(uart.register_regions(), &mut out), Ok(1));
        assert_eq!(out[0], BusRegion::new(BusAddress::new(0x2000), 0x10));
        assert_eq!(fill(tree.node_register_regions(b"uart"), &mut out), Ok(1));
        assert_eq!(translated(&uart, out[0]), Ok(Region::new(0x2000, 0x10)));
    }
}

/// An ancestor's `ranges` is read with the counts that ancestor's parent gives it, so a silent bus
/// two levels up stops translation even when the device's own `reg` reads: the bridge between
/// declares its counts, and the silent bus disagrees with the root about its own.
#[test]
fn a_silent_bus_above_a_declaring_bridge_stops_translation() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    b.begin("bus@0").cells("ranges", &[]);
    b.begin("bridge@0")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1])
        .cells("ranges", &[0x1000, 0x1000, 0x1000]);
    b.begin("device@1100").cells("reg", &[0x1100, 0x100]);
    b.end().end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = tree.find_node(b"/bus/bridge/device").unwrap();
    let mut out = [BusRegion::default(); 1];
    assert_eq!(fill(device.register_regions(), &mut out), Ok(1));
    let region = out[0];
    assert_eq!(region, BusRegion::new(BusAddress::new(0x1100), 0x100));
    assert_eq!(
        translated(&device, region),
        Err((
            ErrorKind::AmbiguousCellCounts,
            begin_token_of(&blob, "bus@0")
        ))
    );
}

/// A path on which no node declares an address count is refused: the specification reads two,
/// Linux one. The root's own children are read with the root's counts, so a root that declares
/// no address count refuses them at its begin token. A size count no node declares is read as 1,
/// where the specification and Linux agree, so a root that declares only its address count
/// refuses nothing.
#[test]
fn a_root_that_declares_no_counts_refuses_its_children() {
    for root in [&[][..], &[("#address-cells", 2)], &[("#size-cells", 1)]] {
        let mut b = Blob::default();
        b.begin("");
        for (name, count) in root {
            b.cells(name, &[*count]);
        }
        b.begin("device@1100")
            .cells("reg", &[1, 0x1100, 0x100, 1, 0x1800, 0x80]);
        b.end().end();
        let blob = b.finish();
        // The specification reads two pairs whatever the root says; inheritance reads the root's
        // count where it declares one and Linux's one and one where it does not.
        for (mode, pairs) in [
            (MissingCellCounts::SpecificationDefaults, 2),
            (
                MissingCellCounts::Inherited,
                if root.len() == 1 && root[0].0 == "#address-cells" {
                    2
                } else {
                    3
                },
            ),
        ] {
            let tree = DeviceTreeBlob::from_bytes_with_options(
                &blob,
                ReadOptions::default().missing_cell_counts(mode),
            )
            .unwrap();
            let device = tree.find_node(b"/device").unwrap();
            let mut out = [BusRegion::default(); 3];
            assert_eq!(
                fill(device.register_regions(), &mut out),
                Ok(pairs),
                "{root:?} {mode:?}"
            );
        }
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        // Where the root declares the address count, the size count that no node declares is the
        // 1 the specification and Linux agree on, so only the address count can be refused.
        if root == [("#address-cells", 2)] {
            let device = tree.find_node(b"/device").unwrap();
            let mut out = [BusRegion::default(); 3];
            assert_eq!(fill(device.register_regions(), &mut out), Ok(2), "{root:?}");
            continue;
        }
        // The structure block starts where the header says, with the root's begin token.
        let root_at = u32::from_be_bytes(blob[8..12].try_into().unwrap()) as usize;
        let ambiguous = (ErrorKind::AmbiguousCellCounts, root_at);
        let device = tree.find_node(b"/device").unwrap();
        let mut out = [BusRegion::default(); 3];
        let refusal = |result: Result<usize, Error>| result.map_err(|e| (e.kind(), e.offset()));
        assert_eq!(
            refusal(fill(device.register_regions(), &mut out)),
            Err(ambiguous),
            "{root:?}"
        );
        assert_eq!(
            refusal(fill(tree.node_register_regions(b"device"), &mut out)),
            Err(ambiguous),
            "{root:?}"
        );
    }
}

/// A tree read under each mode: the regions `read` finds, or the kind of its refusal.
fn under<T>(
    blob: &[u8],
    mode: MissingCellCounts,
    read: impl FnOnce(&DeviceTreeBlob<'_>) -> Result<Vec<T>, Error>,
) -> Result<Vec<T>, ErrorKind> {
    let tree = DeviceTreeBlob::from_bytes_with_options(
        blob,
        ReadOptions::default().missing_cell_counts(mode),
    )
    .unwrap();
    read(&tree).map_err(|error| error.kind())
}

/// The regions `node_register_regions` finds for `name`.
fn named(name: &'static [u8]) -> impl Fn(&DeviceTreeBlob<'_>) -> Result<Vec<BusRegion>, Error> {
    move |tree| {
        let mut out = [BusRegion::default(); 4];
        let found = fill(tree.node_register_regions(name), &mut out)?;
        Ok(out[..found].to_vec())
    }
}

/// A silent bus under a root that declares 1 and 1 is read as each mode says, and a node's own
/// declaration applies to its children, not to its own `reg`: the device declares 2 and 2 for
/// children it does not have. Six cells read as two pairs under the specification's 2/1 and three
/// under the root's 1/1; under the device's own 2/2 they are not a whole number of pairs.
#[test]
fn a_silent_bus_is_read_as_each_mode_says_and_a_reg_uses_its_parents() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[1])
        .cells("#size-cells", &[1]);
    b.begin("bus");
    b.begin("dev@10")
        .cells("#address-cells", &[2])
        .cells("#size-cells", &[2])
        .cells("reg", &[0x1, 0x1000_0000, 0x100, 0x2, 0x2000_0000, 0x200]);
    b.end().end().end();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let refused = named(b"dev")(&tree).unwrap_err();
    assert_eq!(
        (refused.kind(), refused.offset()),
        (ErrorKind::AmbiguousCellCounts, begin_token_of(&blob, "bus"))
    );
    assert_eq!(
        under(
            &blob,
            MissingCellCounts::SpecificationDefaults,
            named(b"dev")
        ),
        Ok(vec![
            BusRegion::new(BusAddress::new(0x1_1000_0000), 0x100),
            BusRegion::new(BusAddress::new(0x2_2000_0000), 0x200),
        ])
    );
    assert_eq!(
        under(&blob, MissingCellCounts::Inherited, named(b"dev")),
        Ok(vec![
            BusRegion::new(BusAddress::new(0x1), 0x1000_0000),
            BusRegion::new(BusAddress::new(0x100), 0x2),
            BusRegion::new(BusAddress::new(0x2000_0000), 0x200),
        ])
    );
}

/// The compatible walker reads a silent bus as each mode says, here for a disagreement on sizes
/// alone: the root declares 2 and 2. Twelve cells are four pairs under the specification's 2/1,
/// two of them empty and skipped, and three under the root's 2/2.
#[test]
fn compatible_reads_a_silent_bus_as_each_mode_says() {
    let mut b = Blob::default();
    b.begin("")
        .cells("#address-cells", &[2])
        .cells("#size-cells", &[2]);
    b.begin("bus");
    b.begin("dev@2000").cells(
        "reg",
        &[
            0, 0x2000, 0, 0x1000, 0, 0x3000, 0, 0x1000, 0, 0x4000, 0, 0x1000,
        ],
    );
    with_bytes(&mut b, "compatible", b"example,testdev\0");
    b.end().end().end();
    let blob = b.finish();
    let compatible = |tree: &DeviceTreeBlob<'_>| {
        let mut out = [BusRegion::default(); 4];
        let found = tree
            .find_compatible(b"example,testdev")
            .map_or(Ok(0), |node| fill(node.register_regions(), &mut out))?;
        Ok(out[..found].to_vec())
    };

    assert_eq!(
        under(&blob, MissingCellCounts::Strict, compatible),
        Err(ErrorKind::AmbiguousCellCounts)
    );
    assert_eq!(
        under(&blob, MissingCellCounts::Inherited, compatible),
        Ok(vec![
            BusRegion::new(BusAddress::new(0x2000), 0x1000),
            BusRegion::new(BusAddress::new(0x3000), 0x1000),
            BusRegion::new(BusAddress::new(0x4000), 0x1000),
        ])
    );
    assert_eq!(
        under(&blob, MissingCellCounts::SpecificationDefaults, compatible),
        Ok(vec![
            BusRegion::new(BusAddress::new(0x1000_0000_0000), 0x3000),
            BusRegion::new(BusAddress::new(0x4000_0000_0000), 0x1000),
        ])
    );
}

/// A silent `/reserved-memory` gives its children the specification's 2 and 1 or the root's
/// counts, and the two agree only when the root declares 2 and 1. Under a 1/1 root each mode reads
/// its own way: strict refuses at `/reserved-memory`, inheritance reads the root's one and one,
/// and two cells are not a whole specification pair. Under a 2/1 root every mode reads the same.
#[test]
fn reserved_memory_reads_a_silent_node_as_each_mode_says() {
    let tree = |root: u32, reg: &[u32]| {
        let mut b = Blob::default();
        b.begin("")
            .cells("#address-cells", &[root])
            .cells("#size-cells", &[1]);
        b.begin("reserved-memory");
        b.begin("fw@80000000").cells("reg", reg);
        b.end().end().end();
        b.finish()
    };
    let reserved = |tree: &DeviceTreeBlob<'_>| {
        let mut out = [Region::default(); 4];
        let found = fill(tree.reserved_memory_regions(), &mut out)?;
        Ok(out[..found].to_vec())
    };
    let firmware = vec![Region::new(0x8000_0000, 0x4_0000)];

    let disagreeing = tree(1, &[0x8000_0000, 0x4_0000]);
    let refused = fill(
        DeviceTreeBlob::from_bytes(&disagreeing)
            .unwrap()
            .reserved_memory_regions(),
        &mut [Region::default(); 4],
    )
    .unwrap_err();
    assert_eq!(
        (refused.kind(), refused.offset()),
        (
            ErrorKind::AmbiguousCellCounts,
            begin_token_of(&disagreeing, "reserved-memory")
        )
    );
    assert_eq!(
        under(&disagreeing, MissingCellCounts::Inherited, reserved),
        Ok(firmware.clone())
    );
    assert_eq!(
        under(
            &disagreeing,
            MissingCellCounts::SpecificationDefaults,
            reserved
        ),
        Err(ErrorKind::BadValue)
    );

    let agreeing = tree(2, &[0, 0x8000_0000, 0x4_0000]);
    for mode in MODES {
        assert_eq!(
            under(&agreeing, mode, reserved),
            Ok(firmware.clone()),
            "{mode:?}"
        );
    }
}

/// The memory nodes take the root's counts. A root that declares none is refused by strict at its
/// own begin token, read as 1 and 1 by inheritance, as Linux does, and as 2 and 1 by the
/// specification; a root that declares its counts reads the same in every mode. Six cells are
/// three pairs under 1 and 1, one of them empty and skipped, and two triples under 2 and 1.
#[test]
fn memory_reads_a_silent_root_as_each_mode_says() {
    let tree = |declared: Option<(u32, u32)>| {
        let mut b = Blob::default();
        b.begin("");
        if let Some((bus_address_cells, size_cells)) = declared {
            b.cells("#address-cells", &[bus_address_cells])
                .cells("#size-cells", &[size_cells]);
        }
        b.begin("memory@80000000")
            .cells("reg", &[0, 0x8000_0000, 0x1000_0000, 0, 0x9000_0000, 0x100]);
        b.end().end();
        b.finish()
    };
    let memory = |tree: &DeviceTreeBlob<'_>| {
        let mut out = [Region::default(); 4];
        let found = fill(tree.memory_regions(), &mut out)?;
        Ok(out[..found].to_vec())
    };

    let silent = tree(None);
    let refused = fill(
        DeviceTreeBlob::from_bytes(&silent)
            .unwrap()
            .memory_regions(),
        &mut [Region::default(); 4],
    )
    .unwrap_err();
    assert_eq!(
        (refused.kind(), refused.offset()),
        (ErrorKind::AmbiguousCellCounts, structure_at(&silent))
    );
    assert_eq!(
        under(&silent, MissingCellCounts::Inherited, memory),
        Ok(vec![
            Region::new(0, 0x8000_0000),
            Region::new(0x9000_0000, 0x100),
        ])
    );
    let specification = vec![
        Region::new(0x8000_0000, 0x1000_0000),
        Region::new(0x9000_0000, 0x100),
    ];
    assert_eq!(
        under(&silent, MissingCellCounts::SpecificationDefaults, memory),
        Ok(specification.clone())
    );

    for declared in [(2, 1), (1, 1)] {
        let blob = tree(Some(declared));
        let expected = under(
            &silent,
            if declared == (2, 1) {
                MissingCellCounts::SpecificationDefaults
            } else {
                MissingCellCounts::Inherited
            },
            memory,
        );
        for mode in MODES {
            assert_eq!(
                under(&blob, mode, memory),
                expected,
                "{declared:?} {mode:?}"
            );
        }
    }
}

/// Where the structure block starts: the root's begin token, from the header's second offset.
fn structure_at(blob: &[u8]) -> usize {
    u32::from_be_bytes(blob[8..12].try_into().unwrap()) as usize
}

/// Where no node on the path declares a size count, the specification and Linux both give 1, so
/// the strict mode reads it, as every mode does, beside an address count that the nearest
/// declaring ancestor makes agree. An address count no node declares is still refused.
#[test]
fn a_size_count_no_node_declares_is_one_in_every_mode() {
    let mut b = Blob::default();
    b.begin("").cells("#address-cells", &[2]);
    b.begin("bus@0")
        .cells("ranges", &[0, 0x1000, 0, 0x9000_0000, 0x1000]);
    b.begin("device@1100")
        .cells("reg", &[0, 0x1100, 0x100, 0, 0x1800, 0x80]);
    b.end().end().end();
    let blob = b.finish();
    for mode in MODES {
        let tree = DeviceTreeBlob::from_bytes_with_options(
            &blob,
            ReadOptions::default().missing_cell_counts(mode),
        )
        .unwrap();
        let device = tree.find_node(b"/bus/device").unwrap();
        let mut out = [BusRegion::default(); 3];
        assert_eq!(fill(device.register_regions(), &mut out), Ok(2), "{mode:?}");
        assert_eq!(
            device.translate_to_root(out[0]),
            Ok(Region::new(0x9000_0100, 0x100)),
            "{mode:?}"
        );
    }

    // The same tree with no address count declared: the specification's 2 and Linux's 1 differ.
    let mut b = Blob::default();
    b.begin("");
    b.begin("device@1100").cells("reg", &[0, 0x1100, 0x100]);
    b.end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let device = tree.find_node(b"/device").unwrap();
    let mut out = [BusRegion::default(); 1];
    assert_eq!(
        fill(device.register_regions(), &mut out).map_err(|e| e.kind()),
        Err(ErrorKind::AmbiguousCellCounts)
    );
}
