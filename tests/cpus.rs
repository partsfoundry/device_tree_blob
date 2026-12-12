//! The `/cpus` node, read on the QEMU and `JH7110` fixtures and on hand-built trees.
//!
//! The fixtures pin what real firmware writes: QEMU's aarch64 `virt` with four cores, QEMU's
//! riscv64 `virt` with one hart, and a `VisionFive` 2 whose first core is disabled. The hand-built
//! trees pin the reads no fixture exercises: a CPU node overriding `/cpus`'s frequency, a silent
//! `/cpus` whose cell count the mode decides, and a malformed value.

use device_tree_blob::{DeviceTreeBlob, ErrorKind, MissingCellCounts, ReadOptions};

const QEMU_AARCH64_SMP4: &[u8] = include_bytes!("fixtures/qemu-aarch64-virt-smp4.dtb");
const QEMU_RISCV64: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");
const VISIONFIVE2: &[u8] = include_bytes!("fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb");

/// **Every core QEMU's four-core aarch64 machine describes, and the map node is not one.**
///
/// `/cpus` holds `cpu-map` beside the CPUs; a filter that took every child would yield it as a
/// fifth core and read no `reg` from it. The four here all name `psci` and declare no `status`,
/// which the specification reads as `okay`.
#[test]
fn aarch64_virt_yields_every_core_and_leaves_the_map_out() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_AARCH64_SMP4).unwrap();
    let mut cpus = tree.cpus();

    for (id, name) in [&b"cpu@0"[..], b"cpu@1", b"cpu@2", b"cpu@3"]
        .into_iter()
        .enumerate()
    {
        let cpu = cpus.next().expect("a core");
        assert_eq!(cpu.name(), name);

        let mut ids = cpu.hardware_ids().unwrap();
        assert_eq!(ids.size_hint(), (1, Some(1)));
        assert_eq!(ids.next(), Some(id as u64));
        assert_eq!(ids.next(), None, "one ID, and the iterator ends");

        let mut methods = cpu.enable_method().unwrap().expect("every core names psci");
        assert_eq!(methods.next(), Some("psci"));
        assert_eq!(methods.next(), None);
        assert_eq!(cpu.status().unwrap(), None, "an absent status is okay");
        assert_eq!(cpu.timebase_frequency_hertz().unwrap(), None);
        assert_eq!(cpu.clock_frequency_hertz().unwrap(), None);
    }
    assert!(cpus.next().is_none(), "cpu-map is not a core");
}

/// **The riscv64 hart, its property and its timebase live where the specification puts them.**
///
/// The hart has no `timebase-frequency` of its own, so the read falls back to `/cpus`, as it does
/// on every RISC-V machine. The value is four bytes here and eight on a machine that writes one.
#[test]
fn riscv64_virt_yields_its_hart_and_the_cpus_timebase() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64).unwrap();
    let mut cpus = tree.cpus();
    let cpu = cpus.next().expect("QEMU writes /cpus");

    assert!(cpus.next().is_none(), "one hart");
    assert_eq!(cpu.name(), b"cpu@0");
    assert_eq!(cpu.node().name(), b"cpu@0");
    assert_eq!(cpu.node().property(b"device_type"), Some(&b"cpu\0"[..]));
    assert_eq!(cpu.node().property(b"no-such-property"), None);
    let mut ids = cpu.hardware_ids().unwrap();
    assert_eq!(ids.next(), Some(0));
    assert_eq!(ids.next(), None);
    assert_eq!(cpu.status().unwrap(), Some("okay"));
    assert!(cpu.enable_method().unwrap().is_none());
    assert_eq!(cpu.timebase_frequency_hertz().unwrap(), Some(10_000_000));
    assert_eq!(cpu.clock_frequency_hertz().unwrap(), None);
}

/// **A CPU handle prints its name and place, never the blob behind it.**
#[test]
fn a_cpu_prints_its_name_and_place() {
    let tree = DeviceTreeBlob::from_bytes(QEMU_RISCV64).unwrap();
    let cpu = tree.cpus().next().unwrap();
    let printed = format!("{cpu:?}");

    assert!(printed.starts_with("Cpu {"), "{printed}");
    assert!(printed.contains("name: cpu@0"), "{printed}");
    assert!(printed.contains("depth: 3"), "{printed}");
    assert!(printed.len() < 100, "{printed}");
}

/// **A disabled core is still a CPU node, and says so.**
///
/// The `VisionFive` 2's first hart is a small `sifive,s7` the board leaves disabled, and the
/// boot code must see it as a node and leave it alone rather than pretend it is not there. Its
/// four `sifive,u74-mc` harts declare no status, and `/cpus` carries the timebase for all five.
#[test]
fn visionfive2_yields_every_hart_including_the_disabled_one() {
    let tree = DeviceTreeBlob::from_bytes(VISIONFIVE2).unwrap();
    let mut cpus = tree.cpus();
    let statuses = [Some("disabled"), None, None, None, None];

    for (id, status) in statuses.into_iter().enumerate() {
        let cpu = cpus.next().expect("a hart");
        let mut ids = cpu.hardware_ids().unwrap();
        assert_eq!(ids.next(), Some(id as u64));
        assert_eq!(ids.next(), None);
        assert_eq!(cpu.status().unwrap(), status);
        assert_eq!(
            cpu.timebase_frequency_hertz().unwrap(),
            Some(4_000_000),
            "the heart of the tree carries it, not the hart"
        );
        assert_eq!(cpu.clock_frequency_hertz().unwrap(), None);
        assert!(cpu.enable_method().unwrap().is_none());
    }
    assert!(cpus.next().is_none(), "five harts");
}

/// **A CPU node's own frequency wins over `/cpus`'s, and `/cpus`'s applies where the node has none.**
#[test]
fn a_cpu_nodes_frequency_wins_over_the_cpus_nodes() {
    let reg0 = cell(0);
    let reg1 = cell(1);
    let blob = tree_with(
        None,
        &[
            (b"#address-cells", &cell(1)),
            (b"#size-cells", &cell(0)),
            (b"timebase-frequency", &cell(10_000_000)),
            (b"clock-frequency", &cell(20_000_000)),
        ],
        &[
            (
                b"cpu@0",
                &[
                    (b"device_type", b"cpu\0"),
                    (b"reg", &reg0),
                    (b"timebase-frequency", &cell(1_000_000)),
                    (b"clock-frequency", &cell(2_000_000)),
                ],
            ),
            (
                b"cpu@1",
                &[
                    (b"device_type", b"cpu\0"),
                    (b"reg", &reg1),
                    (b"enable-method", b"psci\0spin-table\0"),
                ],
            ),
        ],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let mut cpus = tree.cpus();

    let first = cpus.next().expect("cpu@0");
    assert_eq!(first.timebase_frequency_hertz().unwrap(), Some(1_000_000));
    assert_eq!(first.clock_frequency_hertz().unwrap(), Some(2_000_000));
    let second = cpus.next().expect("cpu@1");
    assert_eq!(second.timebase_frequency_hertz().unwrap(), Some(10_000_000));
    assert_eq!(second.clock_frequency_hertz().unwrap(), Some(20_000_000));

    let mut methods = second.enable_method().unwrap().expect("two methods");
    assert_eq!(methods.size_hint(), (0, Some(16)));
    assert_eq!(methods.next(), Some("psci"));
    assert_eq!(methods.size_hint(), (0, Some(11)));
    assert_eq!(methods.next(), Some("spin-table"));
    assert_eq!(methods.next(), None);
    assert!(cpus.next().is_none());
}

/// **A silent `/cpus` is read by the tree's cell-count mode, so a two-cell ID is not read as two.**
///
/// The root says `#address-cells = 1` and `/cpus` says nothing. Strict refuses the disputed
/// count, as it does for any other `reg`. The specification's default reads the two cells as one
/// 64-bit ID, and Linux's inheritance reads the root's one-cell count, so the same bytes are two
/// one-cell IDs. Reading the count one way when the machine means the other starts the wrong core.
#[test]
fn a_silent_cpus_node_reads_its_id_by_the_mode() {
    let two_cells = [0u8, 0, 0, 1, 0, 0, 0, 2];
    let blob = tree_with(
        Some(1),
        &[],
        &[(
            b"cpu@0",
            &[(b"device_type", b"cpu\0"), (b"reg", &two_cells)],
        )],
    );

    let strict = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let strict_cpu = strict.cpus().next().expect("cpu@0");
    let error = strict_cpu.hardware_ids().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AmbiguousCellCounts);
    let name_at = blob
        .windows(b"cpus\0".len())
        .position(|window| window == b"cpus\0")
        .expect("the node's name");
    assert_eq!(
        error.offset(),
        name_at - 4,
        "the refusal names /cpus's begin token"
    );

    let options =
        ReadOptions::default().missing_cell_counts(MissingCellCounts::SpecificationDefaults);
    let specification = DeviceTreeBlob::from_bytes_with_options(&blob, options).unwrap();
    let mut ids = specification.cpus().next().unwrap().hardware_ids().unwrap();
    assert_eq!(ids.size_hint(), (1, Some(1)));
    assert_eq!(ids.next(), Some(0x0000_0001_0000_0002));
    assert_eq!(ids.next(), None);

    let options = ReadOptions::default().missing_cell_counts(MissingCellCounts::Inherited);
    let inherited = DeviceTreeBlob::from_bytes_with_options(&blob, options).unwrap();
    let mut ids = inherited.cpus().next().unwrap().hardware_ids().unwrap();
    assert_eq!(ids.size_hint(), (2, Some(2)));
    assert_eq!(ids.next(), Some(1));
    assert_eq!(ids.size_hint(), (1, Some(1)));
    assert_eq!(ids.next(), Some(2));
    assert_eq!(ids.size_hint(), (0, Some(0)));
    assert_eq!(ids.next(), None);

    // The root declaring 2 is what Strict reads, and the two cells are one ID there too.
    let root_two = tree_with(
        Some(2),
        &[],
        &[(
            b"cpu@0",
            &[(b"device_type", b"cpu\0"), (b"reg", &two_cells)],
        )],
    );
    let strict_two = DeviceTreeBlob::from_bytes(&root_two).unwrap();
    assert_eq!(
        strict_two
            .cpus()
            .next()
            .unwrap()
            .hardware_ids()
            .unwrap()
            .next(),
        Some(0x0000_0001_0000_0002)
    );

    // With no declaration anywhere, Linux inherits 1 and one cell is one ID.
    let one_cell = cell(7);
    let silent_root = tree_with(
        None,
        &[],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0"), (b"reg", &one_cell)])],
    );
    let options = ReadOptions::default().missing_cell_counts(MissingCellCounts::Inherited);
    let inherited = DeviceTreeBlob::from_bytes_with_options(&silent_root, options).unwrap();
    assert_eq!(
        inherited
            .cpus()
            .next()
            .unwrap()
            .hardware_ids()
            .unwrap()
            .next(),
        Some(7)
    );
}

/// **A four-cell width reads one ID, and a width above the maximum is refused before it reads.**
#[test]
fn a_cpu_id_reads_at_the_four_cell_limit_and_not_above_it() {
    let four = [0u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    let four_cells = tree_with(
        None,
        &[(b"#address-cells", &cell(4))],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0"), (b"reg", &four)])],
    );
    let tree = DeviceTreeBlob::from_bytes(&four_cells).unwrap();
    assert_eq!(
        tree.cpus().next().unwrap().hardware_ids().unwrap().next(),
        Some(1)
    );

    // Five cells is above the maximum, even though the value is a whole number of them.
    let many = [0u8; 20];
    let above = tree_with(
        None,
        &[(b"#address-cells", &cell(5))],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0"), (b"reg", &many)])],
    );
    let tree = DeviceTreeBlob::from_bytes(&above).unwrap();
    assert!(matches!(
        tree.cpus()
            .next()
            .unwrap()
            .hardware_ids()
            .map_err(|error| error.kind()),
        Err(ErrorKind::BadValue)
    ));
}

/// **A `reg` that holds no ID is refused, as a missing one is: a CPU with no ID cannot start.**
///
/// A zero `#address-cells` gives every ID no width, so even a four-byte `reg` holds none; an
/// empty `reg` under one cell holds none either. Both are `BadValue` at the value.
#[test]
fn a_reg_that_holds_no_id_is_refused() {
    let five = cell(5);
    let zero_wide = tree_with(
        None,
        &[(b"#address-cells", &cell(0))],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0"), (b"reg", &five)])],
    );
    let empty = [0u8; 0];
    let empty_reg = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0"), (b"reg", &empty)])],
    );

    for blob in [zero_wide, empty_reg] {
        let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
        let error = tree.cpus().next().unwrap().hardware_ids().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BadValue);
        let reg = tree
            .find_node("/cpus/cpu@0")
            .unwrap()
            .property("reg")
            .unwrap();
        assert_eq!(
            error.offset(),
            reg.as_ptr() as usize - blob.as_ptr() as usize,
            "the refusal names the value"
        );
    }
}

/// **The type selects a CPU node, not the name.**
///
/// The specification requires `device_type = "cpu"` and only recommends the name `cpu`. A
/// PowerPC tree names its cores after the processor, so `PowerPC,970@0` with the type is a core;
/// `cpu@1` with no type is not, and neither is a `cpu-map` or an `idle-states` beside them.
#[test]
fn the_device_type_selects_a_cpu_node_and_the_name_does_not() {
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(1)), (b"#size-cells", &cell(0))],
        &[
            (
                b"PowerPC,970@0",
                &[(b"device_type", b"cpu\0"), (b"reg", &cell(0))],
            ),
            (b"cpu@1", &[(b"reg", &cell(1))]),
            (
                b"cpu@2",
                &[(b"device_type", b"memory\0"), (b"reg", &cell(2))],
            ),
            (b"cpu-map", &[]),
            (b"idle-states", &[]),
        ],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let names: Vec<&[u8]> = tree.cpus().map(|cpu| cpu.name()).collect();
    assert_eq!(names, [&b"PowerPC,970@0"[..]]);
}

/// **A tree with no `/cpus` yields no CPU nodes, rather than failing.**
///
/// A machine with no `/cpus` is not the one this parser is read on, but a lookup that asked for
/// CPUs there must answer "none", not panic as `fdt`'s `cpus` does.
#[test]
fn a_tree_without_cpus_yields_none() {
    let mut b = Blob::new();
    b.begin_node(b"");
    b.end_node();
    let blob = b.finish();

    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert_eq!(tree.cpus().count(), 0);
}

/// **A CPU node with no `reg`, or a `reg` of the wrong width, is refused rather than guessed at.**
#[test]
fn a_cpu_node_with_a_bad_reg_is_refused() {
    let no_reg = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0")])],
    );
    let tree = DeviceTreeBlob::from_bytes(&no_reg).unwrap();
    assert!(matches!(
        tree.cpus()
            .next()
            .unwrap()
            .hardware_ids()
            .map_err(|error| error.kind()),
        Err(ErrorKind::BadValue)
    ));

    // One and a half cells: not a whole number of one-cell IDs.
    let half = [0u8, 0, 0, 1, 0, 0];
    let ragged = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0"), (b"reg", &half)])],
    );
    let tree = DeviceTreeBlob::from_bytes(&ragged).unwrap();
    assert!(matches!(
        tree.cpus()
            .next()
            .unwrap()
            .hardware_ids()
            .map_err(|error| error.kind()),
        Err(ErrorKind::BadValue)
    ));

    // Three cells with a nonzero top cell: an ID wider than 64 bits.
    let wide = [0u8, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3];
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(3))],
        &[(b"cpu@0", &[(b"device_type", b"cpu\0"), (b"reg", &wide)])],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    assert!(matches!(
        tree.cpus()
            .next()
            .unwrap()
            .hardware_ids()
            .map_err(|error| error.kind()),
        Err(ErrorKind::BadValue)
    ));
}

/// **A frequency, status or enable-method of the wrong shape is `BadValue`, at its own value.**
#[test]
fn a_malformed_cpu_property_is_refused() {
    let short = [0u8, 1];
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(
            b"cpu@0",
            &[
                (b"device_type", b"cpu\0"),
                (b"reg", &cell(0)),
                (b"timebase-frequency", &short),
            ],
        )],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let cpu = tree.cpus().next().unwrap();
    let error = cpu.timebase_frequency_hertz().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);

    // A status with no terminating zero byte is not a string.
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(
            b"cpu@0",
            &[
                (b"device_type", b"cpu\0"),
                (b"reg", &cell(0)),
                (b"status", b"okay"),
            ],
        )],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let error = tree.cpus().next().unwrap().status().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);

    // A status that is not UTF-8 is not a string either.
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(
            b"cpu@0",
            &[
                (b"device_type", b"cpu\0"),
                (b"reg", &cell(0)),
                (b"status", b"\xff\0"),
            ],
        )],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let error = tree.cpus().next().unwrap().status().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);

    // An enable-method that does not end in a zero byte is not a string list.
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(
            b"cpu@0",
            &[
                (b"device_type", b"cpu\0"),
                (b"reg", &cell(0)),
                (b"enable-method", b"psci"),
            ],
        )],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let error = tree.cpus().next().unwrap().enable_method().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);

    // One entry that ends the list correctly, but one before it that is not UTF-8.
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(
            b"cpu@0",
            &[
                (b"device_type", b"cpu\0"),
                (b"reg", &cell(0)),
                (b"enable-method", b"psci\0\xff\0"),
            ],
        )],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let error = tree.cpus().next().unwrap().enable_method().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);

    // An empty entry is not a method.
    let blob = tree_with(
        None,
        &[(b"#address-cells", &cell(1))],
        &[(
            b"cpu@0",
            &[
                (b"device_type", b"cpu\0"),
                (b"reg", &cell(0)),
                (b"enable-method", b"psci\0\0"),
            ],
        )],
    );
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();
    let error = tree.cpus().next().unwrap().enable_method().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadValue);
}

/// The properties of one node, each a name and a raw value.
type Properties<'a> = [(&'a [u8], &'a [u8])];

/// The `/cpus` children, each a node name and its properties.
type Cpus<'a> = [(&'a [u8], &'a Properties<'a>)];

/// One big-endian `u32` cell.
fn cell(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

/// A tree whose root holds `/cpus`, with the properties and CPU nodes given.
fn tree_with(
    root_cells: Option<u32>,
    cpus_properties: &Properties<'_>,
    cpus: &Cpus<'_>,
) -> Vec<u8> {
    let mut b = Blob::new();
    b.begin_node(b"");
    if let Some(cells) = root_cells {
        b.prop(b"#address-cells", &cell(cells));
        b.prop(b"#size-cells", &cell(0));
    }
    b.begin_node(b"cpus");
    for (name, value) in cpus_properties {
        b.prop(name, value);
    }
    for (name, properties) in cpus {
        b.begin_node(name);
        for (name, value) in *properties {
            b.prop(name, value);
        }
        b.end_node();
    }
    b.end_node();
    b.end_node();
    b.finish()
}

/// The smallest tree the parser accepts, built from parts so a test can write what `dtc` would not.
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

    fn string(&mut self, s: &[u8]) -> u32 {
        let at = self.strings.len() as u32;
        self.strings.extend_from_slice(s);
        self.strings.push(0);
        at
    }

    fn token(&mut self, token: u32) -> &mut Self {
        self.structure.extend_from_slice(&token.to_be_bytes());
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
        let name_at = self.string(name);
        self.token(3);
        self.structure
            .extend_from_slice(&(value.len() as u32).to_be_bytes());
        self.structure.extend_from_slice(&name_at.to_be_bytes());
        self.structure.extend_from_slice(value);
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
        self
    }

    fn finish(&mut self) -> Vec<u8> {
        self.token(9);

        const HEADER: usize = 40;
        let off_rsvmap = HEADER;
        let off_struct = off_rsvmap + 16;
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
            16, // last compatible version
            0,  // boot CPU physical ID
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
