//! Following a pointer handle to the node that carries it, on a fixture and on trees built by
//! hand.
//!
//! A `phandle` is how one node names another, so a driver holding `clocks = <&crg 15>` reads the
//! clock controller's node, not the number. The fixture pins the four handles QEMU's riscv64 `virt`
//! machine declares. The hand-built trees pin the legacy spelling and the two handles libfdt calls
//! invalid, which no fixture carries.

use device_tree_blob::DeviceTreeBlob;

const RISCV: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");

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

    fn begin(&mut self, name: &str) -> &mut Self {
        self.word(1);
        self.structure.extend_from_slice(name.as_bytes());
        self.structure.push(0);
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
        self
    }

    fn end(&mut self) -> &mut Self {
        self.word(2)
    }

    /// A property with the given raw value, padded to four bytes.
    fn prop(&mut self, name: &[u8], value: &[u8]) -> &mut Self {
        let name_at = self.strings.len() as u32;
        self.strings.extend_from_slice(name);
        self.strings.push(0);
        self.word(3).word(value.len() as u32).word(name_at);
        self.structure.extend_from_slice(value);
        while !self.structure.len().is_multiple_of(4) {
            self.structure.push(0);
        }
        self
    }

    /// A property whose value is one big-endian cell.
    fn cell(&mut self, name: &[u8], value: u32) -> &mut Self {
        self.prop(name, &value.to_be_bytes())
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

/// **A handle names the node that carries it, at the path the fixture's source gives it.** The
/// four handles are the ones `qemu-riscv64-virt.dts` declares.
#[test]
fn a_pointer_handle_names_the_node_that_carries_it() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    for (handle, path) in [
        (1, "/cpus/cpu@0"),
        (2, "/cpus/cpu@0/interrupt-controller"),
        (3, "/soc/plic@c000000"),
        (4, "/soc/test@100000"),
    ] {
        let node = tree
            .node_by_pointer_handle(handle)
            .unwrap_or_else(|| panic!("handle {handle}"));
        assert_eq!(node.name(), tree.find_node(path).unwrap().name(), "{path}");
        assert_eq!(node.property("phandle"), Some(&handle.to_be_bytes()[..]));
    }

    // Every node in the tree that carries a handle answers its own lookup.
    for node in tree.nodes() {
        let Some(value) = node.property("phandle") else {
            continue;
        };
        let handle = u32::from_be_bytes(value.try_into().expect("one cell"));
        let found = tree.node_by_pointer_handle(handle).expect("its own handle");
        assert_eq!(found.name(), node.name());
    }
}

/// **A handle no node carries names no node, and neither does 0 or `0xffff_ffff`.** libfdt's
/// `fdt_node_offset_by_phandle` treats both ends of the range as invalid.
#[test]
fn an_absent_or_invalid_pointer_handle_names_no_node() {
    let tree = DeviceTreeBlob::from_bytes(RISCV).unwrap();
    for handle in [0xdead_beef, 0, u32::MAX] {
        assert!(tree.node_by_pointer_handle(handle).is_none(), "{handle:#x}");
        assert_eq!(
            tree.pointer_handle_property(handle, "#interrupt-cells"),
            Ok(None),
            "{handle:#x}"
        );
    }
}

/// **The legacy `linux,phandle` names its node, and a node that declares 0 or `0xffff_ffff` is not
/// found by it.** Old dtc wrote the legacy property, and no fixture here carries either end of the
/// invalid range.
#[test]
fn a_legacy_handle_names_its_node_and_an_invalid_one_names_nothing() {
    let mut b = Blob::default();
    b.begin("")
        .begin("legacy")
        .cell(b"linux,phandle", 5)
        .cell(b"clock-frequency", 0x01c2_0000);
    b.end()
        .begin("zero")
        .cell(b"phandle", 0)
        .cell(b"clock-frequency", 0x1234);
    b.end()
        .begin("last")
        .cell(b"phandle", u32::MAX)
        .cell(b"clock-frequency", 0x5678);
    b.end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let legacy = tree.node_by_pointer_handle(5).expect("the legacy handle");
    assert_eq!(legacy.name(), b"legacy");
    assert_eq!(
        legacy.property("clock-frequency"),
        Some(&0x01c2_0000_u32.to_be_bytes()[..])
    );
    assert_eq!(
        tree.pointer_handle_property(5, "clock-frequency"),
        Ok(legacy.property("clock-frequency")),
        "the property read is the node lookup then one property"
    );

    assert!(tree.node_by_pointer_handle(0).is_none());
    assert!(tree.node_by_pointer_handle(u32::MAX).is_none());
    assert_eq!(tree.pointer_handle_property(0, "clock-frequency"), Ok(None));
    assert_eq!(
        tree.pointer_handle_property(u32::MAX, "clock-frequency"),
        Ok(None)
    );
}

/// **The legacy `linux,phandle` counts only when the node has no `phandle` of one cell.** A node
/// that carries both with different values is found by the `phandle`, as libfdt's
/// `fdt_get_phandle` and OpenBSD's `fdt_find_phandle` read it. A `phandle` that is not one cell
/// does not hide the legacy property.
#[test]
fn a_legacy_handle_is_read_only_when_the_phandle_is_missing() {
    let mut b = Blob::default();
    b.begin("")
        .begin("both")
        .cell(b"phandle", 1)
        .cell(b"linux,phandle", 2)
        .cell(b"x", 12);
    b.end()
        .begin("short")
        .prop(b"phandle", &[0, 0, 7])
        .cell(b"linux,phandle", 8)
        .cell(b"x", 13);
    b.end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    assert!(tree.node_by_pointer_handle(2).is_none());
    assert_eq!(
        tree.node_by_pointer_handle(1).expect("by phandle").name(),
        b"both"
    );
    assert_eq!(tree.pointer_handle_property(2, "x"), Ok(None));
    assert_eq!(
        tree.node_by_pointer_handle(8)
            .expect("phandle is not one cell")
            .name(),
        b"short"
    );
    assert!(tree.node_by_pointer_handle(7).is_none());
}

/// **A root that carries a handle is found, and the outer of two nodes with one handle wins.**
/// libfdt searches in pre-order from the root, so a parent comes before its child.
#[test]
fn the_root_is_found_and_the_first_in_pre_order_wins() {
    let mut b = Blob::default();
    b.begin("").cell(b"phandle", 7).cell(b"x", 70);
    b.begin("outer").cell(b"phandle", 9).cell(b"x", 90);
    b.begin("inner").cell(b"phandle", 9).cell(b"x", 91);
    b.end().end().end();
    let blob = b.finish();
    let tree = DeviceTreeBlob::from_bytes(&blob).unwrap();

    let root = tree.node_by_pointer_handle(7).expect("the root's handle");
    assert_eq!(root.name(), b"");
    assert_eq!(
        tree.pointer_handle_property(7, "x"),
        Ok(Some(&70_u32.to_be_bytes()[..]))
    );
    assert_eq!(
        tree.node_by_pointer_handle(9).expect("duplicate").name(),
        b"outer"
    );
    assert_eq!(
        tree.pointer_handle_property(9, "x"),
        Ok(Some(&90_u32.to_be_bytes()[..]))
    );
}
