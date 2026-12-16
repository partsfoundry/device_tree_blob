//! The `/cpus` node and the CPU nodes under it.

use crate::cell_counts::{SPECIFICATION_DEFAULTS, children_count};
use crate::{Children, DeviceTreeBlob, Error, ErrorKind, MAXIMUM_CELLS, Node, Token, integer};

impl<'a> DeviceTreeBlob<'a> {
    /// Every CPU node, in the order the blob holds them: each child of `/cpus` that says
    /// `device_type = "cpu"`. A tree with no `/cpus` yields none.
    ///
    /// The Devicetree Specification requires `device_type = "cpu"` on a CPU node and only
    /// recommends the name `cpu`, so the type is what selects one, as FreeBSD and OpenBSD select
    /// it. A child named `cpu@0` that declares no type is not yielded; a child named
    /// `PowerPC,970@0` that declares it is. The `cpu-map` and `idle-states` nodes beside the CPUs
    /// declare no type, so they stay out.
    ///
    /// A node marked `status = "disabled"` is yielded too, so a caller that starts cores can see
    /// every one the firmware describes and pick the ones it wants. [`Cpu::status`] reads the mark.
    /// Starting a secondary processor needs its hardware ID, which [`Cpu::hardware_ids`] reads
    /// from the node's `reg`, and the method [`Cpu::enable_method`] names.
    ///
    /// # Examples
    ///
    /// QEMU's aarch64 `virt` machine with four cores, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-aarch64-virt-smp4.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let mut ids = [0u64; 4];
    /// for (slot, cpu) in ids.iter_mut().zip(tree.cpus()) {
    ///     *slot = cpu.hardware_ids()?.next().expect("one hardware id");
    /// }
    /// assert_eq!(ids, [0, 1, 2, 3]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn cpus(&self) -> Cpus<'a> {
        let cpus = self.find_node(b"/cpus");
        Cpus {
            cpus,
            children: cpus.map(|node| node.children()),
        }
    }
}

/// Every CPU node of a tree; [`DeviceTreeBlob::cpus`] hands this out.
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Cpus<'a> {
    /// The `/cpus` node, whose properties a CPU node inherits its frequencies from.
    cpus: Option<Node<'a>>,
    /// The children of `/cpus`, filtered to the CPU nodes as they are handed out.
    children: Option<Children<'a>>,
}

impl<'a> Iterator for Cpus<'a> {
    type Item = Cpu<'a>;

    fn next(&mut self) -> Option<Cpu<'a>> {
        let cpus = self.cpus?;
        loop {
            let node = self.children.as_mut()?.next()?;
            if node.property(b"device_type") == Some(b"cpu\0") {
                return Some(Cpu { node, cpus });
            }
        }
    }
}

impl core::iter::FusedIterator for Cpus<'_> {}

/// One CPU node: a handle to its place in the blob and the `/cpus` node above it.
///
/// [`DeviceTreeBlob::cpus`] hands these out. The handle reads nothing until asked, and every walk
/// from it finds only what [`DeviceTreeBlob::from_bytes`] accepted, so none of its methods fails
/// on the shape of the tree; a method fails only on the shape of a value it reads.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy)]
pub struct Cpu<'a> {
    node: Node<'a>,
    /// The `/cpus` node, whose `timebase-frequency` and `clock-frequency` apply where the CPU
    /// node declares neither.
    cpus: Node<'a>,
}

impl core::fmt::Debug for Cpu<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Cpu")
            .field("name", &format_args!("{}", self.node.name().escape_ascii()))
            .field("depth", &self.node.depth)
            .finish()
    }
}

impl<'a> Cpu<'a> {
    /// The node's name, unit address included: `b"cpu@0"`.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// assert_eq!(tree.cpus().next().map(|cpu| cpu.name()), Some(&b"cpu@0"[..]));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn name(&self) -> &'a [u8] {
        self.node.name()
    }

    /// The CPU node as a plain [`Node`], for anything this handle does not read. A property by
    /// name is [`Node::property`] on it, such as `cpu.node().property("riscv,isa")`.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn node(&self) -> Node<'a> {
        self.node
    }

    /// The hardware ID of each CPU the node describes, from its `reg`: a hart ID on RISC-V and the
    /// processor affinity value on Arm.
    ///
    /// The number of 32-bit cells a node's `reg` uses is its parent's `#address-cells`, which the
    /// specification requires `/cpus` to declare; a silent `/cpus` is read by the tree's
    /// [`MissingCellCounts`](crate::MissingCellCounts) mode, as every other count is. A count of
    /// zero or above [`MAXIMUM_CELLS`], an empty `reg`, a `reg` that is not a whole number of IDs,
    /// or an ID wider than 64 bits is [`ErrorKind::BadValue`] at the value. A CPU node with no
    /// `reg` is refused the same way, where its contents start. So `Ok` always holds at least one
    /// ID: a CPU with none cannot be started.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine has one hart, whose ID is 0:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let cpu = tree.cpus().next().expect("QEMU writes /cpus");
    /// assert_eq!(cpu.hardware_ids()?.collect::<Vec<u64>>(), [0]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn hardware_ids(&self) -> Result<HardwareIds<'a>, Error> {
        let value = self
            .node
            .property(b"reg")
            .ok_or_else(|| Error::new(ErrorKind::BadValue, self.node.contents_at))?;
        let value_at = self.node.tree.offset_of(value);
        let cells = self.id_cells()?;
        check_id_width(value, value_at, cells)?;
        Ok(HardwareIds { rest: value, cells })
    }

    /// The CPU's `status`: `Some("okay")`, `Some("disabled")` or another value the specification
    /// defines, without its terminating zero byte. `Ok(None)` when the node declares none, which
    /// the specification reads as `okay`.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let cpu = tree.cpus().next().expect("QEMU writes /cpus");
    /// assert_eq!(cpu.status()?, Some("okay"));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn status(&self) -> Result<Option<&'a str>, Error> {
        self.string_property(b"status")
    }

    /// The CPU node's `enable-method`, a list of the methods that start it, without their
    /// terminating zero bytes. `Ok(None)` when the node declares none.
    ///
    /// `enable-method` is a `<stringlist>`, so a node may name more than one method; the iterator
    /// hands them out in the order the blob holds them.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-aarch64-virt-smp4.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let cpu = tree.cpus().next().expect("QEMU writes /cpus");
    /// assert_eq!(cpu.enable_method()?.and_then(|mut methods| methods.next()), Some("psci"));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn enable_method(&self) -> Result<Option<EnableMethods<'a>>, Error> {
        self.string_list_property(b"enable-method")
    }

    /// The CPU node's `timebase-frequency` in hertz, or `/cpus`'s when the node declares none;
    /// `Ok(None)` when neither does. RISC-V systems carry it here, and it is what turns a cycle
    /// counter into seconds.
    ///
    /// The value is four or eight bytes, whichever the property is; another length is
    /// [`ErrorKind::BadValue`] at the value.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "timebase-frequency")]
    pub fn timebase_frequency_hertz(&self) -> Result<Option<u64>, Error> {
        self.integer_property(b"timebase-frequency")
    }

    /// The CPU node's `clock-frequency` in hertz, or `/cpus`'s when the node declares none;
    /// `Ok(None)` when neither does. Arm systems carry it here.
    ///
    /// The value is four or eight bytes, whichever the property is; another length is
    /// [`ErrorKind::BadValue`] at the value.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "clock-frequency")]
    pub fn clock_frequency_hertz(&self) -> Result<Option<u64>, Error> {
        self.integer_property(b"clock-frequency")
    }

    /// `name`'s value on this node, read as one zero-terminated string.
    fn string_property(&self, name: &[u8]) -> Result<Option<&'a str>, Error> {
        let Some(value) = self.node.property(name) else {
            return Ok(None);
        };
        let value_at = self.node.tree.offset_of(value);
        let text = value
            .strip_suffix(b"\0")
            .ok_or_else(|| Error::new(ErrorKind::BadValue, value_at))?;
        core::str::from_utf8(text)
            .map(Some)
            .map_err(|_| Error::new(ErrorKind::BadValue, value_at))
    }

    /// `name`'s value on this node, read as a zero-terminated list of zero-terminated strings.
    fn string_list_property(&self, name: &[u8]) -> Result<Option<EnableMethods<'a>>, Error> {
        let Some(value) = self.node.property(name) else {
            return Ok(None);
        };
        let value_at = self.node.tree.offset_of(value);
        if value.last() != Some(&0) {
            return Err(Error::new(ErrorKind::BadValue, value_at));
        }
        // Every method ends at a zero byte; the final zero byte ends the list, so the body before
        // it splits into the methods and nothing else.
        let body = &value[..value.len() - 1];
        for method in body.split(|&byte| byte == 0) {
            if method.is_empty() || core::str::from_utf8(method).is_err() {
                return Err(Error::new(ErrorKind::BadValue, value_at));
            }
        }
        Ok(Some(EnableMethods { rest: value }))
    }

    /// `name`'s value on this node, or on `/cpus` when the node declares none, read as a 32- or
    /// 64-bit integer.
    fn integer_property(&self, name: &[u8]) -> Result<Option<u64>, Error> {
        let Some(value) = self
            .node
            .property(name)
            .or_else(|| self.cpus.property(name))
        else {
            return Ok(None);
        };
        integer(value, self.node.tree.offset_of(value)).map(Some)
    }

    /// Where `/cpus` begins in the blob, for a refusal that names the node, as
    /// [`ErrorKind::AmbiguousCellCounts`] does. A tree that accepted `/cpus` holds its begin
    /// token, so the walk finds it; the contents start is the backstop.
    fn cpus_begin_at(&self) -> usize {
        let mut tokens = self.node.tree.tokens();
        while let Ok(Some((_, token))) = tokens.step() {
            if matches!(token, Token::BeginNode { .. }) && tokens.at == self.cpus.contents_at {
                return tokens.token_at;
            }
        }
        self.cpus.contents_at
    }

    /// The `#address-cells` this node's parent gives its `reg`, and so the width of one hardware
    /// ID.
    ///
    /// `/cpus` is a child of the root, so where it declares none the root's declaration is the
    /// nearest one. The tree's [`MissingCellCounts`](crate::MissingCellCounts) mode then decides
    /// through the same rule every other `reg` is read by, so a change to a mode reaches both.
    fn id_cells(&self) -> Result<u32, Error> {
        let declared = declared_id_cells(self.cpus);
        let nearest = declared.or_else(|| declared_id_cells(self.node.tree.root()));
        children_count(
            declared.is_some(),
            nearest,
            SPECIFICATION_DEFAULTS.0,
            self.node.tree.missing_cell_counts,
        )
        .ok_or_else(|| Error::new(ErrorKind::AmbiguousCellCounts, self.cpus_begin_at()))
    }
}

/// One hardware ID of a CPU node; [`Cpu::hardware_ids`] hands these out.
///
/// An ID is read from as many 32-bit cells as the node's parent gives a `reg` address, and the
/// cells are joined big-endian into one value. The iterator was checked before it was built, so
/// it yields no error: a value it could not read is [`ErrorKind::BadValue`] from
/// [`Cpu::hardware_ids`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct HardwareIds<'a> {
    rest: &'a [u8],
    cells: u32,
}

impl<'a> Iterator for HardwareIds<'a> {
    type Item = u64;

    fn next(&mut self) -> Option<u64> {
        let width = self.cells as usize * 4;
        if self.rest.len() < width {
            return None;
        }
        let (id, rest) = self.rest.split_at(width);
        self.rest = rest;
        Some(join_cells(id))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.rest.len() / (self.cells as usize * 4);
        (n, Some(n))
    }
}

impl core::iter::FusedIterator for HardwareIds<'_> {}

/// One method of a CPU node's `enable-method`, without its terminating zero byte;
/// [`Cpu::enable_method`] hands these out.
///
/// The value was checked as a whole before the iterator was built, so it yields no error: a
/// value that is not a string list is [`ErrorKind::BadValue`] from [`Cpu::enable_method`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct EnableMethods<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for EnableMethods<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        if self.rest.is_empty() {
            return None;
        }
        let end = self.rest.iter().position(|&byte| byte == 0)?;
        let method = &self.rest[..end];
        self.rest = &self.rest[end + 1..];
        core::str::from_utf8(method).ok()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        // Each method is at least one byte plus its zero byte, so there are at most `rest.len()`.
        (0, Some(self.rest.len()))
    }
}

impl core::iter::FusedIterator for EnableMethods<'_> {}

/// The `#address-cells` a node declares, if it declares one in the four bytes the specification
/// gives it.
fn declared_id_cells(node: Node<'_>) -> Option<u32> {
    let value = node.property(b"#address-cells")?;
    <[u8; 4]>::try_from(value).ok().map(u32::from_be_bytes)
}

/// Whether `value` is one or more hardware IDs of `cells` 32-bit cells each, `cells` is neither
/// zero nor above [`MAXIMUM_CELLS`], and each ID fits 64 bits; [`ErrorKind::BadValue`] at
/// `value_at` when not.
fn check_id_width(value: &[u8], value_at: usize, cells: u32) -> Result<(), Error> {
    if cells == 0 || cells > MAXIMUM_CELLS || value.is_empty() {
        return Err(Error::new(ErrorKind::BadValue, value_at));
    }
    let width = cells as usize * 4;
    if !value.len().is_multiple_of(width) {
        return Err(Error::new(ErrorKind::BadValue, value_at));
    }
    for id in value.chunks_exact(width) {
        crate::cells(id).map_err(|_| Error::new(ErrorKind::BadValue, value_at))?;
    }
    Ok(())
}

/// Big-endian cells joined into one value, for an ID [`check_id_width`] accepted: a nonzero cell
/// above the low two was refused there.
fn join_cells(cells: &[u8]) -> u64 {
    let mut value = 0u64;
    for cell in cells.as_chunks::<4>().0 {
        value = (value << 32) + u64::from(u32::from_be_bytes(*cell));
    }
    value
}
