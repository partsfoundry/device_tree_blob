//! A Peripheral Component Interconnect (PCI) host bridge's `ranges` property, decoded.
//!
//! The format is the PCI bus binding to the Institute of Electrical and Electronics Engineers (IEEE)
//! standard 1275 (revision 2.1, section 2.2.1.1), which the
//! Devicetree Specification (release 0.4, section 2.3.8) carries over for `ranges`. Each entry is
//! a PCI address of three cells, an address on the bridge's parent bus, and a size. The first
//! cell of a PCI address, `phys.hi` in the binding, packs the address space and its attributes:
//!
//! ```text
//! bit  31 30 29 28..26 25..24 23..16 15..11 10..8 7..0
//!      n  p  t  000    ss     bus    device func  register
//! ```
//!
//! The decode reads the cell counts from the tree, as OpenBSD's `dwpcie` and `pciecam` drivers
//! (`sys/dev/fdt`) and FreeBSD's `ofw_pcib_fill_ranges` (`sys/dev/ofw/ofw_pcib.c`) do, and refuses
//! a value that is not a whole number of entries, as the OpenBSD drivers do.

use crate::ancestry::Ancestry;
use crate::{BusAddress, DeviceTreeBlob, Error, ErrorKind, MAXIMUM_CELLS, Node, cells};

// The fields of `phys.hi`, as the binding places them.
const NON_RELOCATABLE_BIT: u32 = 1 << 31;
const PREFETCHABLE_BIT: u32 = 1 << 30;
const ALIASED_BIT: u32 = 1 << 29;
/// Bits 28 to 26, which the binding writes as `000`.
const RESERVED_BITS: u32 = 0b111 << 26;
const SPACE_SHIFT: u32 = 24;
const BUS_NUMBER_SHIFT: u32 = 16;
const DEVICE_NUMBER_SHIFT: u32 = 11;
const FUNCTION_NUMBER_SHIFT: u32 = 8;

/// The `device_type` value of a PCI host bridge, with its terminating zero byte.
const PCI_DEVICE_TYPE: &[u8] = b"pci\0";

/// The cells of a PCI address, which a PCI host bridge's `#address-cells` must declare.
const PCI_BUS_ADDRESS_CELLS: u32 = 3;

/// The address space a PCI address names: the `ss` field of its first cell.
///
/// The binding gives the field two bits and a meaning to each of the four values, so the enum is
/// exhaustive and a match on it needs no wildcard arm.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PciAddressSpace {
    /// Configuration space, `ss` 0.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "SPACE_CONFIG")]
    Configuration,
    /// Input and output (I/O) space, `ss` 1.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "SPACE_IO")]
    Io,
    /// Memory space addressed with 32 bits, `ss` 2.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "MEM32")]
    Memory32Bit,
    /// Memory space addressed with 64 bits, `ss` 3.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "MEM64")]
    Memory64Bit,
}

/// The first cell of a PCI address, `phys.hi` in the binding: the address space, three attribute
/// bits, and the bus, device, function and register numbers. The type names that binding field
/// (`PciAddressHighCell`, the PCI bus binding to IEEE standard 1275).
///
/// Each accessor reads one field of the raw cell, and [`bits`](Self::bits) gives the cell back
/// whole, so a field this type does not name stays reachable. Any 32-bit value is one: building
/// one checks nothing, and the `ranges` decode refuses a cell whose bits 28 to 26 are not zero.
///
/// # Examples
///
/// ```
/// use device_tree_blob::{PciAddressHighCell, PciAddressSpace};
///
/// // A prefetchable 64-bit memory window, as a JH7110 PCIe bridge's `ranges` names one.
/// let cell = PciAddressHighCell::from_bits(0xc300_0000);
/// assert_eq!(cell.space(), PciAddressSpace::Memory64Bit);
/// assert!(cell.is_prefetchable());
/// assert!(!cell.is_relocatable());
/// assert_eq!(cell.bits(), 0xc300_0000);
/// ```
///
/// Name: ratified 2026-12-16 (UTC).
#[doc(alias = "phys.hi")]
#[doc(alias = "pci_hi")]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PciAddressHighCell(u32);

impl PciAddressHighCell {
    /// The cell whose raw value is `bits`.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert_eq!(PciAddressHighCell::from_bits(0x0100_0000).bits(), 0x0100_0000);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        PciAddressHighCell(bits)
    }

    /// The raw cell, every bit as the tree holds it.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert_eq!(PciAddressHighCell::from_bits(0x8200_0000).bits(), 0x8200_0000);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The address space, from bits 25 and 24.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{PciAddressHighCell, PciAddressSpace};
    ///
    /// assert_eq!(PciAddressHighCell::from_bits(0x0100_0000).space(), PciAddressSpace::Io);
    /// assert_eq!(PciAddressHighCell::from_bits(0x8200_0000).space(), PciAddressSpace::Memory32Bit);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "ss")]
    pub const fn space(self) -> PciAddressSpace {
        match (self.0 >> SPACE_SHIFT) & 0b11 {
            0 => PciAddressSpace::Configuration,
            1 => PciAddressSpace::Io,
            2 => PciAddressSpace::Memory32Bit,
            _ => PciAddressSpace::Memory64Bit,
        }
    }

    /// Whether the memory may be prefetched: the `p` bit, bit 30.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert!(PciAddressHighCell::from_bits(0x4300_0000).is_prefetchable());
    /// assert!(!PciAddressHighCell::from_bits(0x0300_0000).is_prefetchable());
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "p")]
    pub const fn is_prefetchable(self) -> bool {
        self.0 & PREFETCHABLE_BIT != 0
    }

    /// Whether the address is relocatable: the `n` bit, bit 31, is clear. The binding sets it for
    /// an address that is not relocatable.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert!(PciAddressHighCell::from_bits(0x0200_0000).is_relocatable());
    /// assert!(!PciAddressHighCell::from_bits(0x8200_0000).is_relocatable());
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "n")]
    #[doc(alias = "NONRELOCATABLE")]
    pub const fn is_relocatable(self) -> bool {
        self.0 & NON_RELOCATABLE_BIT == 0
    }

    /// Whether the `t` bit, bit 29, is set. The binding sets it for an address that is aliased,
    /// when the address is input and output space and not relocatable; that lies below 64 KiB, when
    /// it is input and output space and relocatable; or that lies below 1 MiB, when it is 32-bit
    /// memory space.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert!(PciAddressHighCell::from_bits(0xa100_0000).is_aliased_or_below_limit());
    /// assert!(!PciAddressHighCell::from_bits(0x8100_0000).is_aliased_or_below_limit());
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "ALIASED")]
    #[doc(alias = "t")]
    pub const fn is_aliased_or_below_limit(self) -> bool {
        self.0 & ALIASED_BIT != 0
    }

    /// The bus number, bits 23 to 16.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert_eq!(PciAddressHighCell::from_bits(0x0012_3456).bus_number(), 0x12);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub const fn bus_number(self) -> u8 {
        (self.0 >> BUS_NUMBER_SHIFT) as u8
    }

    /// The device number, bits 15 to 11: 0 to 31.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert_eq!(PciAddressHighCell::from_bits(0x0012_3456).device_number(), 6);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub const fn device_number(self) -> u8 {
        ((self.0 >> DEVICE_NUMBER_SHIFT) & 0b1_1111) as u8
    }

    /// The function number, bits 10 to 8: 0 to 7.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert_eq!(PciAddressHighCell::from_bits(0x0012_3456).function_number(), 4);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub const fn function_number(self) -> u8 {
        ((self.0 >> FUNCTION_NUMBER_SHIFT) & 0b111) as u8
    }

    /// The register number, bits 7 to 0: the offset in configuration space of the base address
    /// register an address belongs to.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::PciAddressHighCell;
    ///
    /// assert_eq!(PciAddressHighCell::from_bits(0x0012_3456).register_number(), 0x56);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub const fn register_number(self) -> u8 {
        self.0 as u8
    }
}

impl core::fmt::Debug for PciAddressHighCell {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("PciAddressHighCell")
            .field("bits", &format_args!("{:#010x}", self.0))
            .field("space", &self.space())
            .field("prefetchable", &self.is_prefetchable())
            .field("relocatable", &self.is_relocatable())
            .field("aliased", &self.is_aliased_or_below_limit())
            .field("bus_number", &self.bus_number())
            .field("device_number", &self.device_number())
            .field("function_number", &self.function_number())
            .field("register_number", &self.register_number())
            .finish()
    }
}

/// One entry of a PCI host bridge's `ranges`: a window of PCI addresses and where it lies on the
/// bridge's parent bus.
///
/// The parent bus address is a [`BusAddress`] on the bus the bridge sits on, the same address space
/// as the bridge's own `reg`. [`Node::translate_to_root`] on the bridge takes it to the root's
/// address space through every `ranges` above the bridge; where the bridge's parent is the root, as
/// on QEMU's `virt` machines and the JH7110, it comes back unchanged.
///
/// The fields are private and read through accessors, so a later check on a decoded value or a
/// change of representation breaks no caller. [`Node::pci_host_bridge_ranges`] builds them; there
/// is no public constructor.
///
/// Name: ratified 2026-12-16 (UTC).
#[doc(alias = "of_pci_range")]
#[doc(alias = "ofw_pci_range")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PciRange {
    /// The window's first cell, `phys.hi` in the binding (`pci_address_high_cell`, the PCI bus
    /// binding to IEEE standard 1275).
    #[doc(alias = "phys.hi")]
    #[doc(alias = "pci_hi")]
    pci_address_high_cell: PciAddressHighCell,
    pci_bus_address: u64,
    parent_bus_address: BusAddress,
    size_bytes: u64,
}

/// Prints the PCI address and the length in hexadecimal, beside the parent bus address, which
/// already prints that way.
impl core::fmt::Debug for PciRange {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("PciRange")
            .field("pci_address_high_cell", &self.pci_address_high_cell)
            .field(
                "pci_bus_address",
                &format_args!("{:#x}", self.pci_bus_address),
            )
            .field("parent_bus_address", &self.parent_bus_address)
            .field("size_bytes", &format_args!("{:#x}", self.size_bytes))
            .finish()
    }
}

impl PciRange {
    /// The window's first cell, `phys.hi` in the binding: its address space and attributes. The
    /// name follows the binding field (`pci_address_high_cell`, the PCI bus binding to IEEE
    /// standard 1275).
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "phys.hi")]
    #[doc(alias = "pci_hi")]
    pub const fn pci_address_high_cell(&self) -> PciAddressHighCell {
        self.pci_address_high_cell
    }

    /// The window's first PCI address, from the cells the binding calls `phys.mid` and `phys.lo`.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "child-bus-address")]
    #[doc(alias = "phys.mid")]
    #[doc(alias = "phys.lo")]
    #[doc(alias = "pci_base")]
    pub const fn pci_bus_address(&self) -> u64 {
        self.pci_bus_address
    }

    /// Where the window's first byte lies on the bridge's parent bus.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "parent-bus-address")]
    #[doc(alias = "phys_base")]
    #[doc(alias = "host")]
    #[doc(alias = "cpu_address")]
    pub const fn parent_bus_address(&self) -> BusAddress {
        self.parent_bus_address
    }

    /// The window's length in bytes.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "length")]
    #[doc(alias = "size")]
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// The parent bus address of `pci_bus_address`, when the window holds it; `None` when it lies
    /// outside the window.
    ///
    /// The window's address space is not compared: the caller picks the window for the space it
    /// means.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{BusAddress, DeviceTreeBlob, PciAddressSpace};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let bridge = tree.find_node("/soc/pci").expect("QEMU's PCI host bridge");
    /// let input_output = bridge
    ///     .pci_host_bridge_ranges()?
    ///     .expect("the bridge has `ranges`")
    ///     .find_map(|range| range.ok().filter(|range| {
    ///         range.pci_address_high_cell().space() == PciAddressSpace::Io
    ///     }))
    ///     .expect("QEMU maps an input and output window");
    /// assert_eq!(input_output.parent_bus_address_of(0x3f8), Some(BusAddress::new(0x0300_03f8)));
    /// assert_eq!(input_output.parent_bus_address_of(0x1_0000), None);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[must_use]
    #[doc(alias = "cpu_address")]
    #[doc(alias = "host")]
    pub const fn parent_bus_address_of(&self, pci_bus_address: u64) -> Option<BusAddress> {
        let offset = match pci_bus_address.checked_sub(self.pci_bus_address) {
            Some(offset) if offset < self.size_bytes => offset,
            _ => return None,
        };
        match self.parent_bus_address.untranslated().checked_add(offset) {
            Some(address) => Some(BusAddress::new(address)),
            None => None,
        }
    }
}

/// The entries of a PCI host bridge's `ranges`, in the order the tree holds them;
/// [`Node::pci_host_bridge_ranges`].
///
/// Each item is a [`PciRange`] or the refusal of its entry. The walk ends after a refusal, so a
/// malformed entry is never skipped and nothing after it is read.
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct PciRanges<'a> {
    /// The entries not yet decoded; empty once the walk has ended.
    rest: &'a [u8],
    /// Where `rest` starts in the blob.
    rest_at: usize,
    parent_bus_address_cells: u32,
    /// The length of one entry: at most 3 + 4 + 4 cells.
    entry_size_bytes: usize,
}

impl<'a> PciRanges<'a> {
    /// The entries of `value`, a `ranges` value at `value_at` in the blob, under the bridge's
    /// parent's `#address-cells` and the bridge's own `#size-cells`.
    ///
    /// Either count outside 1 to [`MAXIMUM_CELLS`], an empty value, or a value that is not a whole
    /// number of entries is [`ErrorKind::BadValue`] at `value_at`.
    pub(crate) fn new(
        value: &'a [u8],
        value_at: usize,
        parent_bus_address_cells: u32,
        size_cells: u32,
    ) -> Result<Self, Error> {
        let refused = Error::new(ErrorKind::BadValue, value_at);
        let counts = 1..=MAXIMUM_CELLS;
        if !counts.contains(&parent_bus_address_cells) || !counts.contains(&size_cells) {
            return Err(refused);
        }
        // At most 3 + 4 + 4 cells, so neither the sum nor the product can overflow.
        let entry_size_bytes =
            (PCI_BUS_ADDRESS_CELLS + parent_bus_address_cells + size_cells) as usize * 4;
        if value.is_empty() || !value.len().is_multiple_of(entry_size_bytes) {
            return Err(refused);
        }
        Ok(PciRanges {
            rest: value,
            rest_at: value_at,
            parent_bus_address_cells,
            entry_size_bytes,
        })
    }

    /// Decode `entry`, which starts at `entry_at` in the blob.
    fn decode(&self, entry: &[u8], entry_at: usize) -> Result<PciRange, Error> {
        let refused = |kind| Error::new(kind, entry_at);
        let (high, rest) = entry.split_at(4);
        let (pci_bus_address, rest) = rest.split_at(8);
        let (parent_bus_address, size) = rest.split_at(self.parent_bus_address_cells as usize * 4);
        let high = u32::from_be_bytes([high[0], high[1], high[2], high[3]]);
        if high & RESERVED_BITS != 0 {
            return Err(refused(ErrorKind::BadValue));
        }
        let pci_bus_address = cells(pci_bus_address).map_err(refused)?;
        let parent_bus_address = cells(parent_bus_address).map_err(refused)?;
        let size_bytes = cells(size).map_err(refused)?;
        if pci_bus_address.checked_add(size_bytes).is_none()
            || parent_bus_address.checked_add(size_bytes).is_none()
        {
            return Err(refused(ErrorKind::RegionOverflow));
        }
        Ok(PciRange {
            pci_address_high_cell: PciAddressHighCell(high),
            pci_bus_address,
            parent_bus_address: BusAddress::new(parent_bus_address),
            size_bytes,
        })
    }
}

impl Iterator for PciRanges<'_> {
    type Item = Result<PciRange, Error>;

    fn next(&mut self) -> Option<Result<PciRange, Error>> {
        if self.rest.is_empty() {
            return None;
        }
        // `new` checked the value is a whole number of entries, so one is here.
        let (entry, rest) = self.rest.split_at(self.entry_size_bytes);
        let decoded = self.decode(entry, self.rest_at);
        if decoded.is_ok() {
            self.rest = rest;
            // The value lies inside the blob, so this cannot wrap.
            self.rest_at += entry.len();
        } else {
            self.rest = &[];
        }
        Some(decoded)
    }

    /// At least one item while an entry is left, since an entry yields a window or its refusal; at
    /// most one per entry.
    fn size_hint(&self) -> (usize, Option<usize>) {
        let entries = self.entries_left();
        (entries.min(1), Some(entries))
    }
}

impl core::iter::FusedIterator for PciRanges<'_> {}

impl PciRanges<'_> {
    /// The whole entries not yet handed out; none once a refusal has ended the walk.
    fn entries_left(&self) -> usize {
        self.rest.len() / self.entry_size_bytes
    }
}

impl<'a> Node<'a> {
    /// The entries of this node's `ranges`, read as a PCI host bridge's; `Ok(None)` without one.
    ///
    /// The node must say `device_type = "pci"`; a `simple-bus` with a `ranges` is not a bridge. An empty `ranges;` is refused: it means an identity mapping, which a PCI child address of three
    /// cells cannot have, and OpenBSD's `pciecam` driver fails to attach on it. The bridge must
    /// declare its own `#address-cells`, which must be 3, and its own `#size-cells`, because nothing above it describes its children's PCI addresses; a parent bus address takes the count its own
    /// `reg` does. Each entry's first cell keeps every bit, in a [`PciAddressHighCell`].
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadValue`] at the `ranges` value when the node's `device_type` is missing or
    ///   not `"pci"`, the bridge's own `#address-cells` is missing or not 3, its own `#size-cells`
    ///   is missing or outside 1 to [`MAXIMUM_CELLS`], the parent's `#address-cells` is outside
    ///   1 to [`MAXIMUM_CELLS`], or the value is empty or not a whole number of entries. A
    ///   bridge's own count that is not one cell long counts as missing.
    /// - [`ErrorKind::AmbiguousCellCounts`] at a silent parent the mode refuses, [`ErrorKind::Untranslatable`] at the root.
    /// - Each item: [`ErrorKind::BadValue`] at the entry for a first cell whose bits 28 to 26 are
    ///   not zero, or a value wider than 64 bits; [`ErrorKind::RegionOverflow`] at the entry for a
    ///   window whose end does not fit in 64 bits, on either side.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob, PciAddressSpace, Region};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let bridge = tree.find_node("/soc/pci").expect("a host bridge");
    /// let window = bridge.pci_host_bridge_ranges()?.expect("a `ranges`").nth(1).unwrap()?;
    /// assert_eq!(window.pci_address_high_cell().space(), PciAddressSpace::Memory32Bit);
    /// assert_eq!(window.parent_bus_address(), BusAddress::new(0x4000_0000));
    /// // The window is on the bridge's bus; translate it to the root's address space.
    /// let on_bus = BusRegion::new(window.parent_bus_address(), window.size_bytes());
    /// assert_eq!(bridge.translate_to_root(on_bus)?, Region::new(0x4000_0000, 0x4000_0000));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "ranges")]
    #[doc(alias = "of_pci_range_parser")]
    #[doc(alias = "ofw_pci_range")]
    pub fn pci_host_bridge_ranges(&self) -> Result<Option<PciRanges<'a>>, Error> {
        let Some(value) = self.property_bytes(b"ranges") else {
            return Ok(None);
        };
        let value_at = self.tree.offset_of(value);
        let refused = Error::new(ErrorKind::BadValue, value_at);
        if self.property_bytes(b"device_type") != Some(PCI_DEVICE_TYPE) {
            return Err(refused);
        }
        if self.own_cells(b"#address-cells") != Some(PCI_BUS_ADDRESS_CELLS) {
            return Err(refused);
        }
        let size_cells = self.own_cells(b"#size-cells").ok_or(refused)?;
        let parent_bus_address_cells = self.tree.parent_bus_address_cells(self)?;
        PciRanges::new(value, value_at, parent_bus_address_cells, size_cells).map(Some)
    }
}

impl DeviceTreeBlob<'_> {
    /// The `#address-cells` that applies to `node`'s own addresses: its parent's, or, when the
    /// parent declares none, what the tree's [`MissingCellCounts`](crate::MissingCellCounts) reads.
    fn parent_bus_address_cells(&self, node: &Node<'_>) -> Result<u32, Error> {
        // The root sits on no bus, so no count describes its addresses, in any mode.
        if node.depth == 1 {
            return Err(Error::new(ErrorKind::Untranslatable, node.contents_at));
        }
        // A node of this tree is found above; a node of another tree reads as the root does.
        let mut ancestry = Ancestry::new(self);
        if ancestry.walk_to(node)? {
            ancestry.bus_address_cells(node.depth - 1)
        } else {
            Err(Error::new(ErrorKind::Untranslatable, node.contents_at))
        }
    }
}
