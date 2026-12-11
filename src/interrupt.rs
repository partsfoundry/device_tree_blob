//! A nexus node's `interrupt-map`: the entries it holds, and the lookup that maps a child
//! interrupt to its parent.
//!
//! The format is the Devicetree Specification's (release 0.4, section 2.4.3). An entry has five
//! parts: a child unit address of the nexus's `#address-cells` cells, a child interrupt specifier
//! of its `#interrupt-cells` cells, one `phandle` cell naming the parent, a parent unit address of
//! the parent's `#address-cells` cells, and a parent interrupt specifier of the parent's
//! `#interrupt-cells` cells. The parent counts are read from each entry's own parent, so two
//! entries of one map can be different lengths.
//!
//! `interrupt-map-mask` has the child's cells, and a lookup compares only the bits it leaves set.
//! An absent mask leaves every bit set, as section 2.5.1.2 of the specification says of the
//! generic `<specifier>-map-mask` and FreeBSD's `ofw_bus_search_intrmap` reads it.
//!
//! Prior art: FreeBSD's `ofw_bus_search_intrmap` (`sys/dev/ofw/ofw_bus_subr.c`) applies the mask
//! and walks the entries, and Linux's `of_irq_parse_raw` and `of_irq_parse_imap_parent`
//! (`drivers/of/irq.c`) read each entry's parent and its two counts.

use crate::{DeviceTreeBlob, Error, ErrorKind, MAXIMUM_CELLS, Node};

/// The most cells one component of an entry can hold.
const MAXIMUM_CELL_COMPONENT: usize = MAXIMUM_CELLS as usize;

/// The most cells an entry's child address and child specifier together take, the mask's width.
const MAXIMUM_CHILD_CELLS: usize = MAXIMUM_CELL_COMPONENT * 2;

/// One `interrupt-map` entry: the child unit address and interrupt specifier it maps, the parent
/// node, and that parent's unit address and interrupt specifier.
///
/// [`Node::interrupt_map`] hands these out. Each component is the cells the tree holds, as `u32`s;
/// a component the binding does not use is empty. The fields are private and read through
/// accessors, so a later field or a change of representation breaks no caller.
#[derive(Clone, Copy)]
pub struct InterruptMapEntry<'a> {
    child_unit: [u32; MAXIMUM_CELL_COMPONENT],
    child_unit_cells: usize,
    child_specifier: [u32; MAXIMUM_CELL_COMPONENT],
    child_specifier_cells: usize,
    parent: Node<'a>,
    parent_unit: [u32; MAXIMUM_CELL_COMPONENT],
    parent_unit_cells: usize,
    parent_specifier: [u32; MAXIMUM_CELL_COMPONENT],
    parent_specifier_cells: usize,
}

impl<'a> InterruptMapEntry<'a> {
    /// **Child unit address** (`child_unit_address`, Devicetree Specification section 2.4.3): the
    /// cells the nexus's `#address-cells` declares, a Peripheral Component Interconnect (PCI)
    /// bridge's `phys.hi`, `phys.mid` and `phys.lo` among them.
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
    /// let bridge = tree.find_node("/soc/pci").expect("QEMU's PCI bridge");
    /// let entry = bridge
    ///     .interrupt_map()?
    ///     .expect("the bridge maps its pins")
    ///     .next()
    ///     .expect("an entry")
    ///     ?;
    /// assert_eq!(entry.child_unit_address(), [0, 0, 0]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "child unit address")]
    pub fn child_unit_address(&self) -> &[u32] {
        &self.child_unit[..self.child_unit_cells]
    }

    /// The interrupt specifier of the child node being mapped: the cells the nexus's
    /// `#interrupt-cells` declares. A PCI bridge's is the one-cell pin, 1 to 4.
    pub fn child_specifier(&self) -> &[u32] {
        &self.child_specifier[..self.child_specifier_cells]
    }

    /// The interrupt parent the entry names, the node its `phandle` cell points at.
    pub fn parent(&self) -> Node<'a> {
        self.parent
    }

    /// **Parent unit address** (`parent_unit_address`, Devicetree Specification section 2.4.3):
    /// the cells the parent's `#address-cells` declares, and empty when it declares zero.
    #[doc(alias = "parent unit address")]
    pub fn parent_unit_address(&self) -> &[u32] {
        &self.parent_unit[..self.parent_unit_cells]
    }

    /// The interrupt specifier in the parent's domain: the cells the parent's `#interrupt-cells`
    /// declares.
    pub fn parent_specifier(&self) -> &[u32] {
        &self.parent_specifier[..self.parent_specifier_cells]
    }

    /// Whether this entry's child unit address and specifier, masked cell by cell, equal
    /// `child_unit` and `specifier` masked the same way.
    fn matches(&self, child_unit: &[u32], specifier: &[u32], mask: &[u32]) -> bool {
        let found_unit = self.child_unit_address();
        let found_specifier = self.child_specifier();
        // The child unit is the first `A` cells of the mask; the specifier follows it.
        let (unit_mask, specifier_mask) = mask.split_at(found_unit.len());
        for ((found, wanted), mask) in found_unit.iter().zip(child_unit).zip(unit_mask) {
            if found & mask != wanted & mask {
                return false;
            }
        }
        for ((found, wanted), mask) in found_specifier.iter().zip(specifier).zip(specifier_mask) {
            if found & mask != wanted & mask {
                return false;
            }
        }
        true
    }
}

impl core::fmt::Debug for InterruptMapEntry<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("InterruptMapEntry")
            .field("child_unit_address", &self.child_unit_address())
            .field("child_specifier", &self.child_specifier())
            .field(
                "parent",
                &format_args!("{}", self.parent.name().escape_ascii()),
            )
            .field("parent_unit_address", &self.parent_unit_address())
            .field("parent_specifier", &self.parent_specifier())
            .finish()
    }
}

/// The entries of a nexus node's `interrupt-map`, in the order the tree holds them;
/// [`Node::interrupt_map`].
///
/// Each item is an [`InterruptMapEntry`] or the refusal of its entry. The walk ends after a
/// refusal, so a malformed entry is never skipped and nothing after it is read.
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct InterruptMap<'a> {
    tree: DeviceTreeBlob<'a>,
    /// The entries not yet decoded; empty once the walk has ended.
    rest: &'a [u8],
    /// Where `rest` starts in the blob.
    rest_at: usize,
    /// The nexus's own `#address-cells`, which every child unit address takes.
    unit_cells: u32,
    /// The nexus's own `#interrupt-cells`, which every child specifier takes.
    interrupt_cells: u32,
    /// The shortest an entry can be: both child parts, the phandle, and a one-cell parent
    /// specifier, with no parent unit address.
    minimum_entry_bytes: usize,
}

impl<'a> InterruptMap<'a> {
    /// The entries of the `interrupt-map` value of the nexus whose own counts are
    /// `unit_cells` and `interrupt_cells`.
    ///
    /// Either count outside its range, or a value that is not a whole number of cells, is
    /// [`ErrorKind::BadValue`] at `value_at`. An empty value is a map with no entries.
    fn new(
        tree: DeviceTreeBlob<'a>,
        value: &'a [u8],
        value_at: usize,
        unit_cells: u32,
        interrupt_cells: u32,
    ) -> Result<Self, Error> {
        let refused = Error::new(ErrorKind::BadValue, value_at);
        if unit_cells > MAXIMUM_CELLS
            || interrupt_cells == 0
            || interrupt_cells > MAXIMUM_CELLS
            || !value.len().is_multiple_of(4)
        {
            return Err(refused);
        }
        // Both counts are at most four, so the sum cannot overflow.
        let minimum_entry_bytes = (unit_cells as usize + interrupt_cells as usize + 2) * 4;
        Ok(InterruptMap {
            tree,
            rest: value,
            rest_at: value_at,
            unit_cells,
            interrupt_cells,
            minimum_entry_bytes,
        })
    }

    /// Where the first entry starts in the blob: the `interrupt-map` value's own offset.
    fn value_at(&self) -> usize {
        self.rest_at
    }
}

impl<'a> Iterator for InterruptMap<'a> {
    type Item = Result<InterruptMapEntry<'a>, Error>;

    fn next(&mut self) -> Option<Result<InterruptMapEntry<'a>, Error>> {
        if self.rest.is_empty() {
            return None;
        }
        let entry_at = self.rest_at;
        let refused = Error::new(ErrorKind::BadValue, entry_at);

        // The child half and the parent's handle are fixed by the nexus's counts. Decode them
        // first, because only the handle says how wide the parent half is.
        let (prefix, prefix_bytes) =
            match split_prefix(self.rest, entry_at, self.unit_cells, self.interrupt_cells) {
                Ok(found) => found,
                Err(error) => {
                    self.rest = &[];
                    return Some(Err(error));
                }
            };
        let Some(parent) = self
            .tree
            .node_by_pointer_handle(prefix.parent_pointer_handle)
        else {
            self.rest = &[];
            return Some(Err(refused));
        };
        // A parent that declares no `#address-cells` takes 0, as Linux's
        // `of_irq_parse_imap_parent` and FreeBSD's `ofw_bus_search_intrmap` read it.
        let parent_unit_cells = match cell_count(&parent, b"#address-cells") {
            Ok(None) => 0,
            Ok(Some(cells)) => cells,
            Err(()) => {
                self.rest = &[];
                return Some(Err(refused));
            }
        };
        let Some(parent_interrupt_cells) = required_cell_count(&parent, b"#interrupt-cells") else {
            self.rest = &[];
            return Some(Err(refused));
        };
        let Some(widths) = EntryWidths::new(
            self.unit_cells,
            self.interrupt_cells,
            parent_unit_cells,
            parent_interrupt_cells,
        ) else {
            self.rest = &[];
            return Some(Err(refused));
        };
        let (parent_cells, parent_bytes) = match split_parent(
            &self.rest[prefix_bytes..],
            entry_at,
            parent_unit_cells,
            parent_interrupt_cells,
        ) {
            Ok(found) => found,
            Err(error) => {
                self.rest = &[];
                return Some(Err(error));
            }
        };
        let consumed = widths.bytes();
        debug_assert_eq!(prefix_bytes + parent_bytes, consumed);
        let entry = InterruptMapEntry {
            child_unit: prefix.child_unit,
            child_unit_cells: prefix.child_unit_cells,
            child_specifier: prefix.child_specifier,
            child_specifier_cells: prefix.child_specifier_cells,
            parent,
            parent_unit: parent_cells.unit,
            parent_unit_cells: parent_cells.unit_cells,
            parent_specifier: parent_cells.specifier,
            parent_specifier_cells: parent_cells.specifier_cells,
        };
        // The value lies inside the blob, so the stride cannot run past its end or wrap.
        self.rest = &self.rest[consumed..];
        self.rest_at += consumed;
        Some(Ok(entry))
    }

    /// At least one item while an entry is left, since a short one is refused rather than skipped;
    /// at most one per whole `minimum_entry_bytes` plus a final refusal.
    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.rest.is_empty() {
            return (0, Some(0));
        }
        let entries = self.rest.len().div_ceil(self.minimum_entry_bytes);
        (1, Some(entries))
    }
}

impl core::iter::FusedIterator for InterruptMap<'_> {}

/// One entry's width in cells: the two child parts, the parent's handle, and the parent's two
/// parts, as the specification's section 2.4.3 divides them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntryWidths {
    pub(crate) child_unit_cells: u32,
    pub(crate) child_interrupt_cells: u32,
    pub(crate) parent_unit_cells: u32,
    pub(crate) parent_interrupt_cells: u32,
}

impl EntryWidths {
    /// The widths of an entry under the four counts; `None` when a count is outside its range.
    pub(crate) fn new(
        child_unit_cells: u32,
        child_interrupt_cells: u32,
        parent_unit_cells: u32,
        parent_interrupt_cells: u32,
    ) -> Option<Self> {
        if !valid_unit_cells(child_unit_cells)
            || !valid_interrupt_cells(child_interrupt_cells)
            || !valid_unit_cells(parent_unit_cells)
            || !valid_interrupt_cells(parent_interrupt_cells)
        {
            return None;
        }
        Some(EntryWidths {
            child_unit_cells,
            child_interrupt_cells,
            parent_unit_cells,
            parent_interrupt_cells,
        })
    }

    /// The entry's length in bytes. Every count is at most four and both interrupt counts at
    /// least one, so the sum is at most 17 cells.
    pub(crate) fn bytes(self) -> usize {
        (self.child_unit_cells as usize
            + self.child_interrupt_cells as usize
            + 1
            + self.parent_unit_cells as usize
            + self.parent_interrupt_cells as usize)
            * 4
    }
}

/// A count of address cells may be zero: the specification's section 2.4.3 says a nexus or parent
/// that needs no unit address declares `#address-cells = <0>`.
fn valid_unit_cells(count: u32) -> bool {
    count <= MAXIMUM_CELLS
}

/// A count of interrupt cells is 1 to the maximum: a specifier of zero cells names no interrupt.
fn valid_interrupt_cells(count: u32) -> bool {
    (1..=MAXIMUM_CELLS).contains(&count)
}

/// The child half of one entry, and the handle its parent is named by.
pub(crate) struct Prefix {
    pub(crate) child_unit: [u32; MAXIMUM_CELL_COMPONENT],
    pub(crate) child_unit_cells: usize,
    pub(crate) child_specifier: [u32; MAXIMUM_CELL_COMPONENT],
    pub(crate) child_specifier_cells: usize,
    pub(crate) parent_pointer_handle: u32,
}

/// The parent half of one entry.
pub(crate) struct ParentCells {
    pub(crate) unit: [u32; MAXIMUM_CELL_COMPONENT],
    pub(crate) unit_cells: usize,
    pub(crate) specifier: [u32; MAXIMUM_CELL_COMPONENT],
    pub(crate) specifier_cells: usize,
}

/// Split one entry's child half and parent handle from `rest`, or refuse at `entry_at` when the
/// value ends first. `InterruptMap::new` has checked both counts.
pub(crate) fn split_prefix(
    rest: &[u8],
    entry_at: usize,
    child_unit_cells: u32,
    child_interrupt_cells: u32,
) -> Result<(Prefix, usize), Error> {
    let refused = Error::new(ErrorKind::BadValue, entry_at);
    let unit_cells = child_unit_cells as usize;
    let specifier_cells = child_interrupt_cells as usize;
    // At most 3 + 1 + 1 cells, so neither the sum nor the product can overflow.
    let bytes = (unit_cells + specifier_cells + 1) * 4;
    let Some(entry) = rest.get(..bytes) else {
        return Err(refused);
    };
    let (unit, rest) = entry.split_at(unit_cells * 4);
    let (specifier, handle) = rest.split_at(specifier_cells * 4);
    Ok((
        Prefix {
            child_unit: read_cells(unit),
            child_unit_cells: unit_cells,
            child_specifier: read_cells(specifier),
            child_specifier_cells: specifier_cells,
            parent_pointer_handle: u32::from_be_bytes(handle.try_into().expect("one cell")),
        },
        bytes,
    ))
}

/// Split one entry's parent half from `rest`, or refuse at `entry_at` when the value ends first.
/// `EntryWidths::new` has checked both counts.
pub(crate) fn split_parent(
    rest: &[u8],
    entry_at: usize,
    parent_unit_cells: u32,
    parent_interrupt_cells: u32,
) -> Result<(ParentCells, usize), Error> {
    let refused = Error::new(ErrorKind::BadValue, entry_at);
    let unit_cells = parent_unit_cells as usize;
    let specifier_cells = parent_interrupt_cells as usize;
    let bytes = (unit_cells + specifier_cells) * 4;
    let Some(entry) = rest.get(..bytes) else {
        return Err(refused);
    };
    let (unit, specifier) = entry.split_at(unit_cells * 4);
    Ok((
        ParentCells {
            unit: read_cells(unit),
            unit_cells,
            specifier: read_cells(specifier),
            specifier_cells,
        },
        bytes,
    ))
}

/// Read at most four big-endian cells from `bytes`, which is a whole number of them.
fn read_cells(bytes: &[u8]) -> [u32; MAXIMUM_CELL_COMPONENT] {
    let mut cells = [0; MAXIMUM_CELL_COMPONENT];
    let (whole, _) = bytes.as_chunks::<4>();
    for (cell, chunk) in cells.iter_mut().zip(whole) {
        *cell = u32::from_be_bytes(*chunk);
    }
    cells
}

/// `node`'s own one-cell count `name`: `Ok(None)` when it has none, `Err(())` when the value is
/// not one cell long.
fn cell_count(node: &Node<'_>, name: &[u8]) -> Result<Option<u32>, ()> {
    let Some(value) = node.property_bytes(name) else {
        return Ok(None);
    };
    let cell = <[u8; 4]>::try_from(value).map_err(|_| ())?;
    Ok(Some(u32::from_be_bytes(cell)))
}

/// `node`'s own one-cell count `name`, which it must declare.
fn required_cell_count(node: &Node<'_>, name: &[u8]) -> Option<u32> {
    cell_count(node, name).ok().flatten()
}

impl<'a> Node<'a> {
    /// The entries of this node's `interrupt-map`, read one at a time; `Ok(None)` without one.
    ///
    /// The node is an interrupt nexus: its own `#address-cells` and `#interrupt-cells` give the
    /// child unit address and child interrupt specifier their widths. Each entry's handle names a
    /// parent whose own two counts give its halves theirs, so entries of one map can differ. The
    /// tree's [`MissingCellCounts`](crate::MissingCellCounts) mode does not apply: section 2.4.3
    /// says a nexus and an interrupt parent declare both counts, and a parent that omits
    /// `#address-cells` takes 0, as Linux and FreeBSD read it.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadValue`] at the `interrupt-map` value for a missing count, a count that
    ///   is not one cell or is out of range, or a value that is not whole cells.
    /// - Each item: [`ErrorKind::BadValue`] at the entry when it ends before all five parts, the
    ///   parent handle names no node, or the parent's counts cannot read the parent half.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine maps each Peripheral Component Interconnect (PCI) pin to the
    /// platform-level interrupt controller (PLIC):
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let bridge = tree.find_node("/soc/pci").expect("QEMU's PCI bridge");
    /// let mut entries = bridge.interrupt_map()?.expect("the bridge maps its pins");
    /// let entry = entries.next().expect("an entry")?;
    /// assert_eq!(entry.child_unit_address(), [0, 0, 0]);
    /// assert_eq!(entry.child_specifier(), [1]);
    /// assert_eq!(entry.parent().name(), b"plic@c000000");
    /// assert!(entry.parent_unit_address().is_empty());
    /// assert_eq!(entry.parent_specifier(), [32]);
    /// assert_eq!(entries.count(), 15);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "interrupt-map")]
    #[doc(alias = "ofw_bus_search_intrmap")]
    #[doc(alias = "of_irq_parse_raw")]
    pub fn interrupt_map(&self) -> Result<Option<InterruptMap<'a>>, Error> {
        let Some(value) = self.property_bytes(b"interrupt-map") else {
            return Ok(None);
        };
        let value_at = self.tree.offset_of(value);
        let refused = Error::new(ErrorKind::BadValue, value_at);
        let Some(unit_cells) = self.own_cells(b"#address-cells") else {
            return Err(refused);
        };
        let Some(interrupt_cells) = self.own_cells(b"#interrupt-cells") else {
            return Err(refused);
        };
        InterruptMap::new(self.tree, value, value_at, unit_cells, interrupt_cells).map(Some)
    }

    /// The entry of this node's `interrupt-map` that `child_unit_address` and `child_specifier`
    /// map to; `Ok(None)` when the node has no map or no entry matches.
    ///
    /// The lookup applies `interrupt-map-mask` cell by cell to both the incoming pair and each
    /// entry's child components, and the first entry whose bits all agree is the answer. An
    /// absent mask leaves every bit set, as section 2.5.1.2 of the specification says of the
    /// generic mask and FreeBSD's `ofw_bus_search_intrmap` reads it. The pair's widths must equal
    /// the nexus's own `#address-cells` and `#interrupt-cells`.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadValue`] as [`interrupt_map`](Self::interrupt_map) reports it, and at the
    ///   `interrupt-map` value when the pair's widths do not match the nexus's counts.
    /// - [`ErrorKind::BadValue`] at the `interrupt-map-mask` value when it is not exactly the
    ///   child's cells long.
    /// - [`ErrorKind::BadValue`] at an entry, as the walk reports it; the lookup never skips one.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine routes device 0x1800's pin 4 to PLIC input 34:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let bridge = tree.find_node("/soc/pci").expect("QEMU's PCI bridge");
    /// let entry = bridge
    ///     .interrupt_map_lookup(&[0x1800, 0, 0], &[4])?
    ///     .expect("device 0x1800's pin 4");
    /// assert_eq!(entry.parent().name(), b"plic@c000000");
    /// assert_eq!(entry.parent_specifier(), [34]);
    /// assert!(bridge.interrupt_map_lookup(&[0, 0, 0], &[5])?.is_none());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn interrupt_map_lookup(
        &self,
        child_unit: &[u32],
        child_specifier: &[u32],
    ) -> Result<Option<InterruptMapEntry<'a>>, Error> {
        let Some(map) = self.interrupt_map()? else {
            return Ok(None);
        };
        let value_at = map.value_at();
        let refused = Error::new(ErrorKind::BadValue, value_at);
        if child_unit.len() != map.unit_cells as usize
            || child_specifier.len() != map.interrupt_cells as usize
        {
            return Err(refused);
        }

        // An absent mask leaves every bit set.
        let mut mask = [u32::MAX; MAXIMUM_CHILD_CELLS];
        let child_cells = child_unit.len() + child_specifier.len();
        if let Some(value) = self.property_bytes(b"interrupt-map-mask") {
            let mask_at = self.tree.offset_of(value);
            if value.len() != child_cells * 4 {
                return Err(Error::new(ErrorKind::BadValue, mask_at));
            }
            let (whole, _) = value.as_chunks::<4>();
            for (slot, chunk) in mask.iter_mut().zip(whole) {
                *slot = u32::from_be_bytes(*chunk);
            }
        }

        for entry in map {
            let entry = entry?;
            if entry.matches(child_unit, child_specifier, &mask[..child_cells]) {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A count of zero or above the maximum is refused by `EntryWidths::new`.** Both address
    /// counts may be zero, and both interrupt counts must be at least one and at most the maximum.
    #[test]
    fn entry_widths_refuse_a_count_outside_its_range() {
        assert!(EntryWidths::new(4, 4, 4, 4).is_some());
        assert!(EntryWidths::new(0, 1, 0, 1).is_some());
        for (child_unit_cells, child_interrupt_cells, parent_unit_cells, parent_interrupt_cells) in [
            (5, 1, 0, 1),
            (0, 0, 0, 1),
            (0, 5, 0, 1),
            (0, 1, 5, 1),
            (0, 1, 0, 0),
            (0, 1, 0, 5),
        ] {
            assert!(
                EntryWidths::new(
                    child_unit_cells,
                    child_interrupt_cells,
                    parent_unit_cells,
                    parent_interrupt_cells
                )
                .is_none(),
                "{child_unit_cells}/{child_interrupt_cells}/{parent_unit_cells}/{parent_interrupt_cells}"
            );
        }
    }
}
