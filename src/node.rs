//! The node handle and the walks over nodes, children and properties.

use core::num::NonZeroU32;

use crate::{DeviceTreeBlob, Error, ErrorKind, Token, Tokens, lists_entry};

/// How many ancestors below the root a `Node` remembers the begin of: a node up to
/// `LINKED_ANCESTORS + 2` levels deep skips the walk from the root.
pub(crate) const LINKED_ANCESTORS: usize = 6;

/// Where the begin tokens of a node's ancestors below the root start, in the units of
/// [`Tokens::token_at`]: slot `i` is the ancestor at depth `i + 2`. A slot is `None` when it is not
/// an ancestor of the node or the way the node was found did not pass through that ancestor.
pub(crate) type AncestorLinks = [Option<NonZeroU32>; LINKED_ANCESTORS];

/// The links a node at `depth` carries: those of its ancestors, and no deeper slot.
fn ancestors_only(mut links: AncestorLinks, depth: usize) -> AncestorLinks {
    for slot in links.iter_mut().skip(depth.saturating_sub(2)) {
        *slot = None;
    }
    links
}

/// One node of the tree: a handle to where it lies in the blob, which reads nothing until asked.
///
/// [`DeviceTreeBlob::root`], [`DeviceTreeBlob::nodes`], [`DeviceTreeBlob::find_node`],
/// [`DeviceTreeBlob::find_compatible`], [`DeviceTreeBlob::find_pointer_handle`] and
/// [`Node::children`] hand one out. It is `Copy` and borrows the blob, as the tree does, and every
/// walk from it finds only what [`DeviceTreeBlob::from_bytes`] accepted, so no walk from it meets a
/// malformed token. A method that returns a `Result` fails only on the shape of a value it reads or
/// on a full output slice.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy)]
pub struct Node<'a> {
    pub(crate) tree: DeviceTreeBlob<'a>,
    pub(crate) name: &'a [u8],
    /// Where the node's properties start, just after its name.
    pub(crate) contents_at: usize,
    /// The node's own depth: 1 for the root.
    pub(crate) depth: usize,
    /// Where the begin tokens of its ancestors below the root start, in the units of
    /// [`Tokens::token_at`]: slot `i` is the ancestor at depth `i + 2`. A slot is `None` when it is
    /// not an ancestor of the node or the way the node was found did not pass through that
    /// ancestor; every slot is `None` for the root.
    pub(crate) ancestors_begin_at: AncestorLinks,
}

impl<'a> DeviceTreeBlob<'a> {
    /// The node whose pointer handle (`phandle`, the Devicetree Specification's numeric name for a
    /// node, which other nodes use to refer to it) is `pointer_handle`; `None` when no node
    /// carries it.
    ///
    /// A driver that follows `clocks = <&crg 15>` wants the provider node, not one property of it.
    /// This returns the node in hand, so the caller reads every property and child from it in
    /// place. [`pointer_handle_property`](Self::pointer_handle_property) is this lookup followed by
    /// [`Node::property`](Node::property), for a caller that wants one property.
    ///
    /// The first node in the order of [`nodes`](Self::nodes) that carries the handle is the
    /// answer, the root included. A node's handle is its `phandle`; the legacy `linux,phandle`, which
    /// old dtc wrote, counts only when the node has no `phandle` of exactly one cell, as libfdt's
    /// `fdt_get_phandle` reads it. Handle 0 and `0xffff_ffff` name no node, as libfdt's
    /// `fdt_node_offset_by_phandle` treats them as invalid. The Devicetree Specification does not
    /// state that rule.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let plic = tree.find_pointer_handle(3).expect("the PLIC's handle");
    /// assert_eq!(plic.name(), b"plic@c000000");
    /// assert_eq!(plic.property("riscv,ndev"), Some(&0x5f_u32.to_be_bytes()[..]));
    /// assert!(tree.find_pointer_handle(0).is_none());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "phandle")]
    #[doc(alias = "fdt_node_offset_by_phandle")]
    #[doc(alias = "of_find_node_by_phandle")]
    pub fn find_pointer_handle(&self, pointer_handle: u32) -> Option<Node<'a>> {
        if pointer_handle == 0 || pointer_handle == u32::MAX {
            return None;
        }
        self.nodes()
            .find(|node| node.carries_pointer_handle(pointer_handle))
    }

    /// The first node, in the order of [`nodes`](Self::nodes), whose `compatible` property lists
    /// the entry `compatible`; `None` when no node does.
    ///
    /// A match on any zero-byte-separated entry counts, and the empty piece after the final zero
    /// byte is not an entry. Pass the entry without a trailing zero byte: `"ns16550a"`, not
    /// `"ns16550a\0"`. The root is searched too, as libfdt's
    /// `fdt_node_offset_by_compatible` and Linux's `of_find_compatible_node` search it. The node it
    /// returns reads its own registers with [`Node::register_regions`] and translates them with
    /// [`Node::translate_to_root`].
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
    /// let serial = tree.find_compatible("ns16550a").expect("QEMU's UART");
    /// assert_eq!(serial.name(), b"serial@10000000");
    /// assert!(tree.find_compatible("ns16550").is_none());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "fdt_node_offset_by_compatible")]
    #[doc(alias = "of_find_compatible_node")]
    #[doc(alias = "fdt_find_compatible")]
    pub fn find_compatible(&self, compatible: impl AsRef<[u8]>) -> Option<Node<'a>> {
        let compatible = compatible.as_ref();
        self.compatible_nodes(compatible).next()
    }

    /// Every node, in the order of [`nodes`](Self::nodes), whose `compatible` property lists the
    /// entry `compatible`, matched as [`find_compatible`](Self::find_compatible) matches one, root
    /// included. Pass the entry without a trailing zero byte: `"ns16550a"`, not `"ns16550a\0"`.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine has eight `virtio,mmio` transports:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// assert_eq!(tree.compatible_nodes("virtio,mmio").count(), 8);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "for_each_compatible_node")]
    pub fn compatible_nodes<'c>(
        &self,
        compatible: &'c (impl AsRef<[u8]> + ?Sized),
    ) -> CompatibleNodes<'a, 'c> {
        CompatibleNodes {
            nodes: self.nodes(),
            compatible: compatible.as_ref(),
        }
    }
}

impl core::fmt::Debug for Node<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Node")
            .field("name", &format_args!("{}", self.name.escape_ascii()))
            .field("depth", &self.depth)
            .field("contents_offset", &self.contents_at)
            .finish()
    }
}

impl<'a> Node<'a> {
    /// The node's name, unit address included: `b"serial@10000000"`, or `b""` for the root.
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
    /// let serial = tree.find_node("/soc/serial").expect("QEMU's UART");
    /// assert_eq!(serial.name(), b"serial@10000000");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn name(&self) -> &'a [u8] {
        self.name
    }

    /// The raw value of the node's own property `name`; `None` when the node has none. Nothing is
    /// inherited from a parent.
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
    /// let chosen = tree.find_node("/chosen").expect("QEMU writes /chosen");
    /// assert!(chosen.property("stdout-path").is_some());
    /// assert_eq!(chosen.property("no-such-property"), None);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn property(&self, name: impl AsRef<[u8]>) -> Option<&'a [u8]> {
        self.property_bytes(name.as_ref())
    }

    /// The body of [`property`](Self::property), with `name` as bytes.
    pub(crate) fn property_bytes(&self, name: &[u8]) -> Option<&'a [u8]> {
        self.find_property(name).map(|property| property.value)
    }

    /// The node's own property `name`, with where its value lies, so a typed read can refuse at
    /// that offset; `None` when the node has none.
    fn find_property(&self, name: &[u8]) -> Option<Property<'a>> {
        let mut tokens = self.walk();
        while let Ok(Some((
            depth,
            Token::Property {
                name: found,
                value,
                value_at,
            },
        ))) = tokens.step()
        {
            if depth == self.depth && found.is(name) {
                return Some(Property {
                    // `is` matched `name` byte for byte, so the blob's own copy is its first
                    // `name.len()` bytes, and no scan for the terminator is needed.
                    name: &found.rest[..name.len()],
                    value,
                    value_at,
                });
            }
        }
        None
    }

    /// The node's own property `name` read as one `<u32>` cell; `Ok(None)` when the node has no
    /// such property.
    ///
    /// A value that is not exactly four bytes is [`ErrorKind::BadValue`] at the value's offset, as
    /// [`Property::to_u32`] refuses it. A binding's default for an absent property is the
    /// caller's: `.unwrap_or(0)` below. OpenBSD's `OF_getpropint` and Linux's
    /// `of_property_read_u32` take the name the same way; [`Property::to_u32`] reads a property
    /// already in hand, as when walking [`properties`](Self::properties).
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
    /// let node = tree.find_compatible("ns16550a").expect("QEMU's UART");
    /// // The 16550 binding's default register shift is 0, and QEMU leaves the property out.
    /// let reg_shift = node.property_u32("reg-shift")?.unwrap_or(0);
    /// assert_eq!(reg_shift, 0);
    /// assert_eq!(node.property_u32("clock-frequency")?, Some(3_686_400));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "OF_getpropint")]
    #[doc(alias = "of_property_read_u32")]
    pub fn property_u32(&self, name: impl AsRef<[u8]>) -> Result<Option<u32>, Error> {
        self.find_property(name.as_ref())
            .map(|property| property.to_u32())
            .transpose()
    }

    /// The node's own property `name` read as one `<u64>` integer; `Ok(None)` when the node has
    /// no such property.
    ///
    /// A value that is not exactly eight bytes is [`ErrorKind::BadValue`] at the value's offset,
    /// as [`Property::to_u64`] refuses it. A pair of `<u32>` cells such as `bus-range` is not a
    /// `<u64>`: read it with [`property_cells`](Self::property_cells).
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let point = tree
    ///     .find_node("/opp-table-0/opp-1500000000")
    ///     .expect("the board's fastest operating point");
    /// assert_eq!(point.property_u64("opp-hz")?, Some(1_500_000_000));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "of_property_read_u64")]
    pub fn property_u64(&self, name: impl AsRef<[u8]>) -> Result<Option<u64>, Error> {
        self.find_property(name.as_ref())
            .map(|property| property.to_u64())
            .transpose()
    }

    /// The node's own property `name` read as one `<string>`, without its null (NUL) byte;
    /// `Ok(None)` when the node has no such property.
    ///
    /// A value that is not one UTF-8 string followed by its only NUL byte is
    /// [`ErrorKind::BadValue`] at the value's offset, as [`Property::to_str`] refuses it. A list
    /// of two or more strings is refused: read it with
    /// [`property_str_list`](Self::property_str_list).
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
    /// let root = tree.root();
    /// assert_eq!(root.property_str("model")?, Some("riscv-virtio,qemu"));
    /// assert_eq!(root.property_str("serial-number")?, None);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "of_property_read_string")]
    pub fn property_str(&self, name: impl AsRef<[u8]>) -> Result<Option<&'a str>, Error> {
        self.find_property(name.as_ref())
            .map(|property| property.to_str())
            .transpose()
    }

    /// The node's own property `name` read as a `<stringlist>`, each entry without its NUL byte;
    /// `Ok(None)` when the node has no such property.
    ///
    /// A value that does not end with a NUL byte, or holds an entry that is not UTF-8, is
    /// [`ErrorKind::BadValue`] at the value's offset, as [`Property::to_str_list`] refuses it.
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
    /// let plic = tree.find_node("/soc/plic").expect("QEMU's interrupt controller");
    /// let entries = plic.property_str_list("compatible")?.expect("the plic says what it is");
    /// let names: Vec<&str> = entries.collect();
    /// assert_eq!(names, ["sifive,plic-1.0.0", "riscv,plic0"]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "of_property_read_string_array")]
    pub fn property_str_list(
        &self,
        name: impl AsRef<[u8]>,
    ) -> Result<Option<StringList<'a>>, Error> {
        self.find_property(name.as_ref())
            .map(|property| property.to_str_list())
            .transpose()
    }

    /// The node's own property `name` read as 32-bit big-endian cells; `Ok(None)` when the node
    /// has no such property.
    ///
    /// A value that is not a whole number of cells is [`ErrorKind::BadValue`] at the value's
    /// offset, as [`Property::to_cells`] refuses it.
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
    /// let pci = tree.find_node("/soc/pci").expect("QEMU's PCI host bridge");
    /// let cells = pci.property_cells("bus-range")?.expect("the bridge names its buses");
    /// let buses: Vec<u32> = cells.collect();
    /// assert_eq!(buses, [0, 0xff]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "of_property_read_u32_array")]
    pub fn property_cells(&self, name: impl AsRef<[u8]>) -> Result<Option<Cells<'a>>, Error> {
        self.find_property(name.as_ref())
            .map(|property| property.to_cells())
            .transpose()
    }

    /// The node's own properties, in the order the blob holds them.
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
    /// let root = tree.root();
    /// assert!(root.properties().any(|property| property.name() == b"#address-cells"));
    /// for property in root.properties() {
    ///     assert!(!property.name().is_empty());
    /// }
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn properties(&self) -> Properties<'a> {
        Properties {
            tokens: Some(self.walk()),
            depth: self.depth,
        }
    }

    /// The node's children, in the order the blob holds them; their own children are not visited.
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
    /// let cpus = tree.find_node("/cpus").expect("QEMU writes /cpus");
    /// let harts = cpus
    ///     .children()
    ///     .filter(|child| child.property("device_type") == Some(b"cpu\0"))
    ///     .count();
    /// assert!(harts >= 1);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn children(&self) -> Children<'a> {
        // The root's children need no link: the root's begin is known from the tree.
        let mut ancestors_begin_at = self.ancestors_begin_at;
        if let Some(slot) = self
            .depth
            .checked_sub(2)
            .and_then(|index| ancestors_begin_at.get_mut(index))
        {
            *slot = self.begin_at().and_then(NonZeroU32::new);
        }
        Children {
            tokens: Some(self.walk()),
            depth: self.depth,
            ancestors_begin_at,
        }
    }

    /// Where the node's own begin token starts, in the units of [`Tokens::token_at`]. The name
    /// starts right after the four-byte begin token, so on a tree `from_bytes` accepted the
    /// subtraction never underflows; a surprise gives `None`, which makes a lookup walk instead.
    pub(crate) fn begin_at(&self) -> Option<u32> {
        let name_at = self.tree.offset_of(self.name);
        u32::try_from(name_at.checked_sub(4)?).ok()
    }

    /// A walk over the node's contents, from its first property.
    fn walk(&self) -> Tokens<'a> {
        Tokens {
            tree: self.tree,
            at: self.contents_at,
            token_at: self.contents_at,
            depth: self.depth,
        }
    }

    /// The node's own one-cell property `name`; `None` when it has none or the value is not one
    /// cell long.
    pub(crate) fn own_cells(&self, name: &[u8]) -> Option<u32> {
        let cell = <[u8; 4]>::try_from(self.property_bytes(name)?).ok()?;
        Some(u32::from_be_bytes(cell))
    }

    /// Whether the node's pointer handle is `pointer_handle`. The handle is the `phandle` cell;
    /// the legacy `linux,phandle` is read only when `phandle` is absent or not exactly one cell,
    /// as libfdt's `fdt_get_phandle` and OpenBSD's `fdt_find_phandle` do.
    fn carries_pointer_handle(&self, pointer_handle: u32) -> bool {
        let one_cell = |name: &[u8]| {
            self.property(name)
                .and_then(|value| <[u8; 4]>::try_from(value).ok())
                .map(u32::from_be_bytes)
        };
        one_cell(b"phandle")
            .or_else(|| one_cell(b"linux,phandle"))
            .is_some_and(|handle| handle == pointer_handle)
    }
}

/// One property of a node: its name and its raw value, as the blob holds them.
///
/// [`Node::properties`] hands these out. The `to_*` readers decode the value as the type its
/// binding gives it, and [`Node::property_u32`] and its siblings do the same for a property named
/// up front. The readers are `to_` rather than `as_` because each one validates the value and
/// returns a `Result`: the Rust API guidelines keep `as_` for free conversions, and
/// [`CStr::to_str`](core::ffi::CStr::to_str) is the standard library's validating reader.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Property<'a> {
    pub(crate) name: &'a [u8],
    pub(crate) value: &'a [u8],
    /// Where the value starts in the blob, so a typed read can refuse at its own offset.
    pub(crate) value_at: usize,
}

impl<'a> Property<'a> {
    /// The property's name, from the strings block: `b"compatible"`.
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
    /// let serial = tree.find_node("/soc/serial").expect("QEMU's UART");
    /// let compatible = serial
    ///     .properties()
    ///     .find(|property| property.name() == b"compatible")
    ///     .expect("the UART says what it is");
    /// assert_eq!(compatible.value(), b"ns16550a\0");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn name(&self) -> &'a [u8] {
        self.name
    }

    /// The property's raw value, which may be empty: a property with no value is a flag.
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
    /// let serial = tree.find_node("/soc/serial").expect("QEMU's UART");
    /// let compatible = serial
    ///     .properties()
    ///     .find(|property| property.name() == b"compatible")
    ///     .expect("the UART says what it is");
    /// assert_eq!(compatible.value(), b"ns16550a\0");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn value(&self) -> &'a [u8] {
        self.value
    }

    /// The value as one 32-bit big-endian cell.
    ///
    /// A `<u32>` property is exactly four bytes; anything else is [`ErrorKind::BadValue`] at the
    /// value's offset.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Error};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let soc = tree.find_node(b"/soc").expect("QEMU's soc");
    /// let cells = soc
    ///     .properties()
    ///     .find(|property| property.name() == b"#address-cells")
    ///     .expect("the soc declares its address cells");
    /// assert_eq!(cells.to_u32()?, 2);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn to_u32(&self) -> Result<u32, Error> {
        if self.value.len() != 4 {
            return Err(Error::new(ErrorKind::BadValue, self.value_at));
        }
        Ok(u32::from_be_bytes(self.value.try_into().unwrap()))
    }

    /// The value as one 64-bit big-endian integer.
    ///
    /// A `<u64>` property is exactly eight bytes; anything else is [`ErrorKind::BadValue`] at the
    /// value's offset.
    ///
    /// # Examples
    ///
    /// An operating point's `opp-hz` is a `<u64>` frequency in hertz:
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Error};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let point = tree
    ///     .find_node(b"/opp-table-0/opp-1500000000")
    ///     .expect("the board's fastest operating point");
    /// let hertz = point
    ///     .properties()
    ///     .find(|property| property.name() == b"opp-hz")
    ///     .expect("the point names its frequency");
    /// assert_eq!(hertz.to_u64()?, 1_500_000_000);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn to_u64(&self) -> Result<u64, Error> {
        if self.value.len() != 8 {
            return Err(Error::new(ErrorKind::BadValue, self.value_at));
        }
        Ok(u64::from_be_bytes(self.value.try_into().unwrap()))
    }

    /// The value as one string terminated by a null (NUL) byte, without that byte.
    ///
    /// A `<string>` property is one string followed by its NUL byte; anything else is
    /// [`ErrorKind::BadValue`] at the value's offset. That includes a value holding a NUL byte
    /// before its last, such as a `compatible` list of two entries: read one with
    /// [`to_str_list`](Self::to_str_list).
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Error};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let root = tree.root();
    /// let model = root
    ///     .properties()
    ///     .find(|property| property.name() == b"model")
    ///     .expect("the root names the machine");
    /// assert_eq!(model.to_str()?, "riscv-virtio,qemu");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn to_str(&self) -> Result<&'a str, Error> {
        let Some(&0) = self.value.last() else {
            return Err(Error::new(ErrorKind::BadValue, self.value_at));
        };
        let text = &self.value[..self.value.len() - 1];
        // A NUL before the last byte ends the string early: the value is a list, not one string.
        if text.contains(&0) {
            return Err(Error::new(ErrorKind::BadValue, self.value_at));
        }
        core::str::from_utf8(text).map_err(|_| Error::new(ErrorKind::BadValue, self.value_at))
    }

    /// The value as a NUL-terminated list of NUL-terminated strings, each without its NUL byte.
    ///
    /// A `<stringlist>` property ends with a NUL byte and every entry is one; anything else is
    /// [`ErrorKind::BadValue`] at the value's offset.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Error};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let root = tree.root();
    /// let compatible = root
    ///     .properties()
    ///     .find(|property| property.name() == b"compatible")
    ///     .expect("the root says what it is");
    /// let names: Vec<&str> = compatible.to_str_list()?.collect();
    /// assert_eq!(names, ["riscv-virtio"]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn to_str_list(&self) -> Result<StringList<'a>, Error> {
        if self.value.last() != Some(&0) {
            return Err(Error::new(ErrorKind::BadValue, self.value_at));
        }
        // A NUL byte is never part of a longer UTF-8 sequence, so the entries between the NUL
        // bytes are each UTF-8 exactly when the whole value is: one check covers them all, and
        // the walk splits the checked text without checking it again. An empty entry is the empty
        // string, which is valid.
        match core::str::from_utf8(self.value) {
            Ok(rest) => Ok(StringList { rest }),
            Err(_) => Err(Error::new(ErrorKind::BadValue, self.value_at)),
        }
    }

    /// The value as a list of 32-bit big-endian cells.
    ///
    /// A `<prop-encoded-array>` is a whole number of cells; anything else is
    /// [`ErrorKind::BadValue`] at the value's offset. The iterator yields exactly
    /// `value.len() / 4` cells.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Error};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let soc = tree.find_node(b"/soc").expect("QEMU's soc");
    /// let cells = soc
    ///     .properties()
    ///     .find(|property| property.name() == b"#address-cells")
    ///     .expect("the soc declares its address cells");
    /// let counted: Vec<u32> = cells.to_cells()?.collect();
    /// assert_eq!(counted, [2]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn to_cells(&self) -> Result<Cells<'a>, Error> {
        if !self.value.len().is_multiple_of(4) {
            return Err(Error::new(ErrorKind::BadValue, self.value_at));
        }
        Ok(Cells { rest: self.value })
    }
}

/// An iterator over the 32-bit big-endian cells of a property value.
///
/// [`Property::to_cells`] hands these out.
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Cells<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Cells<'a> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if self.rest.len() < 4 {
            return None;
        }
        let (cell, rest) = self.rest.split_at(4);
        self.rest = rest;
        Some(u32::from_be_bytes(cell.try_into().unwrap()))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.rest.len() / 4;
        (n, Some(n))
    }
}

impl core::iter::FusedIterator for Cells<'_> {}

/// A NUL-terminated list of NUL-terminated strings: each entry is a `&str` without its NUL byte.
///
/// [`Property::to_str_list`] hands these out.
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct StringList<'a> {
    /// The entries not yet handed out, each followed by its NUL byte.
    rest: &'a str,
}

impl<'a> Iterator for StringList<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let end = self.rest.bytes().position(|b| b == 0)?;
        // A NUL is one byte of its own, so both sides of it are character boundaries.
        let entry = &self.rest[..end];
        self.rest = &self.rest[end + 1..];
        Some(entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        // Each entry is at least its NUL byte, so there are at most `rest.len()` entries.
        (0, Some(self.rest.len()))
    }
}

impl core::iter::FusedIterator for StringList<'_> {}

/// Every node of a tree, in the order the blob holds them; [`DeviceTreeBlob::nodes`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Nodes<'a> {
    /// `None` once the walk has ended.
    pub(crate) tokens: Option<Tokens<'a>>,
    /// Where the begin token of the node last met at each depth below the root starts, slot `i` for
    /// depth `i + 2`: the ancestors of the next node, at every depth above it.
    pub(crate) open_begin_at: AncestorLinks,
}

impl<'a> Iterator for Nodes<'a> {
    type Item = Node<'a>;

    fn next(&mut self) -> Option<Node<'a>> {
        let tokens = self.tokens.as_mut()?;
        loop {
            match tokens.step() {
                Ok(Some((depth, Token::BeginNode { name }))) => {
                    let ancestors_begin_at = ancestors_only(self.open_begin_at, depth);
                    // The blob is under `MAXIMUM_TOTAL_SIZE_BYTES`, which fits 32 bits. A slot
                    // deeper than this node may hold a stale begin from an earlier subtree;
                    // `ancestors_only` keeps it from reaching any node, and it is overwritten
                    // before a node at that depth's children can read it.
                    if let Some(slot) = depth
                        .checked_sub(2)
                        .and_then(|index| self.open_begin_at.get_mut(index))
                    {
                        *slot = u32::try_from(tokens.token_at)
                            .ok()
                            .and_then(NonZeroU32::new);
                    }
                    return Some(Node {
                        tree: tokens.tree,
                        name,
                        contents_at: tokens.at,
                        depth,
                        ancestors_begin_at,
                    });
                }
                Ok(Some(_)) => {}
                // `from_bytes` walked the same tokens, so the walk meets no error; one would end
                // it.
                Ok(None) | Err(_) => {
                    self.tokens = None;
                    return None;
                }
            }
        }
    }
}

impl core::iter::FusedIterator for Nodes<'_> {}

/// The children of one node; [`Node::children`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Children<'a> {
    /// `None` once the node has closed.
    pub(crate) tokens: Option<Tokens<'a>>,
    /// The parent's depth.
    pub(crate) depth: usize,
    /// The links each child carries: the parent's and the parent's own begin.
    pub(crate) ancestors_begin_at: AncestorLinks,
}

impl<'a> Iterator for Children<'a> {
    type Item = Node<'a>;

    fn next(&mut self) -> Option<Node<'a>> {
        let tokens = self.tokens.as_mut()?;
        loop {
            match tokens.step() {
                Ok(Some((depth, Token::BeginNode { name }))) if depth == self.depth + 1 => {
                    return Some(Node {
                        tree: tokens.tree,
                        name,
                        contents_at: tokens.at,
                        depth,
                        ancestors_begin_at: self.ancestors_begin_at,
                    });
                }
                Ok(Some((depth, Token::EndNode))) if depth == self.depth => break,
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => break,
            }
        }
        self.tokens = None;
        None
    }
}

impl core::iter::FusedIterator for Children<'_> {}

/// The properties of one node; [`Node::properties`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Properties<'a> {
    /// `None` once the node's properties have ended.
    pub(crate) tokens: Option<Tokens<'a>>,
    /// The node's depth.
    pub(crate) depth: usize,
}

impl<'a> Iterator for Properties<'a> {
    type Item = Property<'a>;

    fn next(&mut self) -> Option<Property<'a>> {
        let tokens = self.tokens.as_mut()?;
        // A node's properties come before its first child, as `from_bytes` checked, so the first
        // token that is not a property of this node ends them.
        if let Ok(Some((
            depth,
            Token::Property {
                name,
                value,
                value_at,
            },
        ))) = tokens.step()
            && depth == self.depth
            && let Ok(name) = name.read()
        {
            return Some(Property {
                name,
                value,
                value_at,
            });
        }
        self.tokens = None;
        None
    }
}

impl core::iter::FusedIterator for Properties<'_> {}

/// The nodes whose `compatible` property lists one entry, in document order;
/// [`DeviceTreeBlob::compatible_nodes`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct CompatibleNodes<'a, 'c> {
    nodes: Nodes<'a>,
    /// The entry asked for, without a trailing zero byte.
    compatible: &'c [u8],
}

impl<'a> Iterator for CompatibleNodes<'a, '_> {
    type Item = Node<'a>;

    fn next(&mut self) -> Option<Node<'a>> {
        let compatible = self.compatible;
        self.nodes.find(|node| {
            node.property_bytes(b"compatible")
                .is_some_and(|value| lists_entry(value, compatible))
        })
    }
}

impl core::iter::FusedIterator for CompatibleNodes<'_, '_> {}
