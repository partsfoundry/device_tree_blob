//! Addresses on a node's bus, and their translation through `ranges` to the root's address space.
//!
//! A `reg` value gives an address in the address space of the bus the node sits on, which the
//! Devicetree Specification (release 0.4, section 2.3.8) calls a child-bus-address when a `ranges`
//! maps it. Only the root's address space is the processor's physical one. [`BusAddress`] keeps
//! the two apart, so a bus address never passes for a physical one without a translation or a
//! deliberate [`BusAddress::untranslated`].

use crate::{
    DEPTH_SLOTS, DeviceTreeBlob, Error, ErrorKind, MAXIMUM_CELLS, Node, Region, Token, cells,
    declare_cells, decode_regions,
};

/// An address on the bus a node sits on, as its `reg` gives it, before any `ranges` is applied.
///
/// Below a bus that translates addresses it is not a physical address, and it has no conversion to
/// a `u64` that reads as one: [`Node::translate_to_root`] turns a [`BusRegion`] into a [`Region`]
/// of the root's address space, and [`untranslated`](Self::untranslated) hands the raw value to a caller who knows
/// the bus maps one to one.
///
/// # Examples
///
/// ```
/// use device_tree_blob::BusAddress;
///
/// let uart = BusAddress::new(0x1000_0000);
/// assert_eq!(uart.untranslated(), 0x1000_0000);
/// ```
#[doc(alias = "child-bus-address")]
#[doc(alias = "bus_addr_t")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BusAddress(u64);

/// Formats the address as hexadecimal, so `{:#x}` prints `0x10000000`.
impl core::fmt::LowerHex for BusAddress {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::LowerHex::fmt(&self.0, formatter)
    }
}

/// Formats the address as upper-case hexadecimal, so `{:#X}` prints `0x1000000A`.
impl core::fmt::UpperHex for BusAddress {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::UpperHex::fmt(&self.0, formatter)
    }
}

impl BusAddress {
    /// The bus address `bus_address`. Nothing is checked.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::BusAddress;
    ///
    /// assert_eq!(BusAddress::new(0x3f8).untranslated(), 0x3f8);
    /// ```
    #[must_use]
    pub const fn new(bus_address: u64) -> Self {
        BusAddress(bus_address)
    }

    /// The raw value, untranslated: the escape hatch for a caller who knows every bus above the
    /// node maps its addresses one to one.
    ///
    /// It is not named `get`, as a plain wrapper's accessor would be, because the name warns that
    /// the value is not yet an address in the root's space: [`Node::translate_to_root`] makes it one.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::BusAddress;
    ///
    /// assert_eq!(BusAddress::new(0x1000).untranslated(), 0x1000);
    /// ```
    pub const fn untranslated(self) -> u64 {
        self.0
    }
}

/// A span of a node's `reg`: a [`BusAddress`] and a length in bytes, on the bus the node sits on.
///
/// [`DeviceTreeBlob::node_register_regions`] and [`Node::register_regions`] hand these out, and
/// [`Node::translate_to_root`] turns one into a [`Region`] of the root's address space. Ordered by `start`, then by `size_bytes`.
///
/// The fields are private and read through [`start`](Self::start) and
/// [`size_bytes`](Self::size_bytes). Build one with [`BusRegion::new`] or [`BusRegion::default`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BusRegion {
    start: BusAddress,
    size_bytes: u64,
}

impl BusRegion {
    /// A region of `size_bytes` bytes from `start`. Nothing is checked: a region whose end wraps is
    /// representable, and [`end`](Self::end) saturates for it.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{BusAddress, BusRegion};
    ///
    /// let uart = BusRegion::new(BusAddress::new(0x1000_0000), 0x100);
    /// assert_eq!(uart.end(), BusAddress::new(0x1000_0100));
    /// let mut out = [BusRegion::default(); 8];
    /// out[0] = uart;
    /// ```
    #[must_use]
    pub const fn new(start: BusAddress, size_bytes: u64) -> Self {
        BusRegion { start, size_bytes }
    }

    /// The bus address of the first byte.
    pub const fn start(&self) -> BusAddress {
        self.start
    }

    /// Length in bytes.
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// One past the last byte, **saturating**, as [`Region::end`] is.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{BusAddress, BusRegion};
    ///
    /// assert_eq!(BusRegion::new(BusAddress::new(0x1000), 0x100).end(), BusAddress::new(0x1100));
    /// assert_eq!(BusRegion::new(BusAddress::new(u64::MAX), 2).end(), BusAddress::new(u64::MAX));
    /// ```
    pub const fn end(&self) -> BusAddress {
        BusAddress(self.start.0.saturating_add(self.size_bytes))
    }
}

/// What a walk to a node learned about the nodes above it, one slot per depth.
struct Lineage<'a> {
    /// The `#address-cells` each open node declares for its children, or the default 2.
    bus_address_cells: [u32; DEPTH_SLOTS],
    /// (`bus_size_cells`, the Devicetree Specification's `#size-cells`) The count each open node
    /// declares for its children's sizes, or the default 1.
    #[doc(alias = "size cell count")]
    bus_size_cells: [u32; DEPTH_SLOTS],
    /// Each open node's `ranges` value, when it has one.
    ranges: [Option<&'a [u8]>; DEPTH_SLOTS],
    /// Where each open node's begin token starts.
    begin_at: [usize; DEPTH_SLOTS],
}

impl<'a> DeviceTreeBlob<'a> {
    /// Walk to `node` and record what its ancestors declare. The node must lie below the root.
    fn lineage(&self, node: &Node<'_>) -> Result<Lineage<'a>, Error> {
        let mut lineage = Lineage {
            bus_address_cells: [2; DEPTH_SLOTS],
            bus_size_cells: [1; DEPTH_SLOTS],
            ranges: [None; DEPTH_SLOTS],
            begin_at: [0; DEPTH_SLOTS],
        };
        let mut tokens = self.tokens();
        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { .. } => {
                    // Where a node's contents start names it: no two nodes share one.
                    if tokens.at == node.contents_at {
                        return Ok(lineage);
                    }
                    // Cell counts are not inherited: a node that declares none gives its children
                    // the defaults (section 2.3.5).
                    lineage.bus_address_cells[depth] = 2;
                    lineage.bus_size_cells[depth] = 1;
                    lineage.ranges[depth] = None;
                    lineage.begin_at[depth] = tokens.token_at;
                }
                Token::Property { name, value } => {
                    declare_cells(
                        name,
                        value,
                        &mut lineage.bus_address_cells[depth],
                        &mut lineage.bus_size_cells[depth],
                    );
                    if name.is(b"ranges") {
                        lineage.ranges[depth] = Some(value);
                    }
                }
                Token::EndNode => {}
            }
        }
        // `node` came from this tree, so the walk meets it; only the root, which callers rule out,
        // is never met.
        Err(Error::new(ErrorKind::BadStructure, node.contents_at))
    }

    /// Map `start..end`, a span of the children of the node at `depth`, through that node's
    /// non-empty `ranges` value to its parent's address space.
    fn map_through(
        &self,
        lineage: &Lineage<'_>,
        depth: usize,
        value: &[u8],
        start: u64,
        end: u64,
    ) -> Result<u64, Error> {
        let value_at = self.offset_of(value);
        let refused = Error::new(ErrorKind::BadValue, value_at);
        let child_cells = lineage.bus_address_cells[depth];
        let parent_cells = lineage.bus_address_cells[depth - 1];
        let size_cells = lineage.bus_size_cells[depth];
        // An address above two cells carries more than an offset (a PCI bus's first cell holds
        // flags), and `cells` would read three cells with a zero top one as a plain address.
        if child_cells > 2 || parent_cells > 2 {
            return Err(Error::new(ErrorKind::Untranslatable, value_at));
        }
        if size_cells > MAXIMUM_CELLS {
            return Err(refused);
        }
        // At most 4 + 4 + 4 cells, so neither the sum nor the product can overflow.
        let child_size_bytes = child_cells as usize * 4;
        let parent_size_bytes = parent_cells as usize * 4;
        let entry_size_bytes = (child_cells + parent_cells + size_cells) as usize * 4;
        if entry_size_bytes == 0 || !value.len().is_multiple_of(entry_size_bytes) {
            return Err(refused);
        }
        for (index, entry) in value.chunks_exact(entry_size_bytes).enumerate() {
            // The value lies inside the blob, so no entry's offset wraps.
            let entry_at = value_at + index * entry_size_bytes;
            let at_entry = |kind| Error::new(kind, entry_at);
            let (child, rest) = entry.split_at(child_size_bytes);
            let (parent, length) = rest.split_at(parent_size_bytes);
            let child = cells(child).map_err(at_entry)?;
            let parent = cells(parent).map_err(at_entry)?;
            let length = cells(length).map_err(at_entry)?;
            let (Some(child_end), Some(_)) =
                (child.checked_add(length), parent.checked_add(length))
            else {
                return Err(at_entry(ErrorKind::RegionOverflow));
            };
            // The whole span must lie inside one window, as OpenBSD's `fdt_translate_reg` asks, and
            // start inside it: a zero-size span at the window's one-past-end is not in it.
            if child <= start && start < child_end && end <= child_end {
                // `start - child` is below `length`, and `parent + length` fits.
                return Ok(parent + (start - child));
            }
        }
        Err(Error::new(ErrorKind::Untranslatable, value_at))
    }
}

impl Node<'_> {
    /// The node's own `reg`, decoded with its parent's `#address-cells` and `#size-cells` (2 and 1
    /// when the parent declares none; neither is inherited), written into `out` as regions of the bus
    /// the node sits on. Returns how many it wrote: zero for the root, or a node with no `reg`.
    ///
    /// A zero-length pair is skipped, as every lookup of the crate skips one.
    ///
    /// # Errors
    ///
    /// As [`DeviceTreeBlob::node_register_regions`]: [`ErrorKind::BufferTooSmall`],
    /// [`ErrorKind::RegionOverflow`] and [`ErrorKind::BadValue`].
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let serial = tree.find_node(b"/soc/serial").expect("QEMU's UART");
    /// let mut uart = [BusRegion::default(); 1];
    /// let found = serial.register_regions(&mut uart)?;
    /// assert_eq!(&uart[..found], [BusRegion::new(BusAddress::new(0x1000_0000), 0x100)]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "reg")]
    #[doc(alias = "of_get_address")]
    #[doc(alias = "fdt_get_reg")]
    pub fn register_regions(&self, out: &mut [BusRegion]) -> Result<usize, Error> {
        if self.depth < 2 {
            return Ok(0);
        }
        let Some(value) = self.property(b"reg") else {
            return Ok(0);
        };
        let lineage = self.tree.lineage(self)?;
        let parent = self.depth - 1;
        decode_regions(
            value,
            self.tree.offset_of(value),
            lineage.bus_address_cells[parent],
            lineage.bus_size_cells[parent],
            out,
        )
    }

    /// `region`, a span on the bus this node sits on (from its `reg`, say), translated through
    /// every `ranges` above it to the root's address space, the processor's physical one.
    ///
    /// Each ancestor below the root maps its children's addresses to its parent's: an empty
    /// `ranges` one to one, a `ranges` with entries through the first window that holds the whole
    /// region, as OpenBSD's `fdt_translate_reg` does (a zero-size region at a window's one-past-end
    /// is not held). An ancestor with no `ranges` is a barrier, as the specification and Linux's
    /// `of_translate_address` read it. A child of the root gets its region back unchanged; the root
    /// sits on no bus and is refused. A Peripheral Component Interconnect (PCI) bridge's
    /// `ranges`, whose child addresses carry a cell of flags, is refused: read it with
    /// [`Node::pci_host_bridge_ranges`].
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::Untranslatable`] at the root's contents for the root, at an ancestor's begin
    ///   token when it has no `ranges`, or at its `ranges` value when no window holds the region
    ///   or its child or parent addresses are wider than 2 cells.
    /// - [`ErrorKind::BadValue`] at a `ranges` value whose size cell count is above
    ///   [`MAXIMUM_CELLS`], or that is not a whole number of entries, or at an entry holding a
    ///   value wider than 64 bits.
    /// - [`ErrorKind::RegionOverflow`] at an entry whose window ends past 64 bits on either side,
    ///   or at this node when `region` does, even at exactly 2^64 (a span reaching the last byte).
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine maps its `/soc` bus one to one with an empty `ranges`:
    ///
    /// ```
    /// use device_tree_blob::{BusRegion, DeviceTreeBlob, Region};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let serial = tree.find_compatible(b"ns16550a").expect("QEMU's UART");
    /// let mut uart = [BusRegion::default(); 1];
    /// serial.register_regions(&mut uart)?;
    /// assert_eq!(serial.translate_to_root(uart[0])?, Region::new(0x1000_0000, 0x100));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "of_translate_address")]
    #[doc(alias = "of_address_to_resource")]
    #[doc(alias = "fdt_translate_reg")]
    #[doc(alias = "ofw_reg_to_paddr")]
    pub fn translate_to_root(&self, region: BusRegion) -> Result<Region, Error> {
        // The root sits on no bus, so nothing it could name is a bus address.
        if self.depth < 2 {
            return Err(Error::new(ErrorKind::Untranslatable, self.contents_at));
        }
        let start = region.start.untranslated();
        let size_bytes = region.size_bytes;
        let end = start
            .checked_add(size_bytes)
            .ok_or(Error::new(ErrorKind::RegionOverflow, self.contents_at))?;
        if self.depth == 2 {
            return Ok(Region::new(start, size_bytes));
        }
        let lineage = self.tree.lineage(self)?;
        let mut start = start;
        let mut end = end;
        // The node's parent maps the node's bus; the root's children are already in its space.
        for depth in (2..self.depth).rev() {
            let value = lineage.ranges[depth].ok_or(Error::new(
                ErrorKind::Untranslatable,
                lineage.begin_at[depth],
            ))?;
            if value.is_empty() {
                continue;
            }
            let mapped = self.tree.map_through(&lineage, depth, value, start, end)?;
            // The window holds the whole span and its parent side fits in 64 bits.
            end = mapped + (end - start);
            start = mapped;
        }
        Ok(Region::new(start, size_bytes))
    }
}

/// A region type [`decode_regions`](crate::decode_regions) writes: [`Region`] for a node of the root's address space,
/// [`BusRegion`] for a node's `reg` on its own bus.
pub(crate) trait FromPair {
    fn from_pair(start: u64, size_bytes: u64) -> Self;
}

impl FromPair for Region {
    fn from_pair(start: u64, size_bytes: u64) -> Self {
        Region::new(start, size_bytes)
    }
}

impl FromPair for BusRegion {
    fn from_pair(start: u64, size_bytes: u64) -> Self {
        BusRegion::new(BusAddress::new(start), size_bytes)
    }
}
