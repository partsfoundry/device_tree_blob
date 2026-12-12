//! A node's interrupt specifiers, from `interrupts` or `interrupts-extended`, and the interrupt
//! parent they belong to.
//!
//! The Devicetree Specification (release 0.4, section 2.4.1) defines both properties.
//! `interrupts` is a list of specifiers whose width is the interrupt parent's `#interrupt-cells`;
//! `interrupts-extended` pairs each specifier with its parent's handle, so one node can name more
//! than one parent, and it takes precedence when a node declares both. A node's interrupt parent
//! is the node its `interrupt-parent` names, or else its devicetree parent. A parent with no
//! `#interrupt-cells` is no interrupt parent, so the search goes on from it.
//!
//! This module holds what every reader of interrupts shares: the cell bound, the cell reader,
//! the `#interrupt-cells` check and that search. The specifier walk is in `specifier`, and a
//! nexus's `interrupt-map` is in `map`.
//!
//! Prior art: OpenBSD's `arm_intr_get_parent` (`sys/arch/arm64/arm64/intr.c`) runs the same
//! search, stopping at a node with `interrupt-controller`, and `arm_intr_establish_fdt_idx_cpu`
//! in the same file prefers `interrupts-extended`. Linux's `of_irq_find_parent`
//! (`drivers/of/irq.c`) cross-checks the search, stopping at `#interrupt-cells`, as FreeBSD's
//! `ofw_bus_search_iparent` (`sys/dev/ofw/ofw_bus_subr.c`) does. FreeBSD's `ofw_bus_intr_to_rl`
//! reads `interrupts` first and falls back to `interrupts-extended`, the other order.

mod map;
mod specifier;

#[cfg(kani)]
pub(crate) use map::{EntryWidths, split_parent, split_prefix};
pub use map::{InterruptMap, InterruptMapEntry};
#[cfg(kani)]
pub(crate) use specifier::next_specifier;
pub use specifier::{Interrupt, Interrupts};

use crate::ancestry::Ancestry;
use crate::{Error, ErrorKind, MAXIMUM_CELLS, Node};

/// The most cells one specifier can hold, the same bound `#address-cells` and `#size-cells` get.
pub(crate) const MAXIMUM_SPECIFIER_CELLS: usize = MAXIMUM_CELLS as usize;

/// The `#interrupt-cells` `node` declares, when it lies in 1 to [`MAXIMUM_CELLS`]; `None` when it
/// declares none, its value is not one cell long, or the count is outside the range.
pub(crate) fn interrupt_cell_count(node: &Node<'_>) -> Option<u32> {
    let cell = <[u8; 4]>::try_from(node.property_bytes(b"#interrupt-cells")?).ok()?;
    let cell_count = u32::from_be_bytes(cell);
    (1..=MAXIMUM_CELLS)
        .contains(&cell_count)
        .then_some(cell_count)
}

/// Read at most [`MAXIMUM_SPECIFIER_CELLS`] big-endian cells from `bytes`, which is a whole
/// number of them.
pub(crate) fn read_cells(bytes: &[u8]) -> [u32; MAXIMUM_SPECIFIER_CELLS] {
    let mut cells = [0; MAXIMUM_SPECIFIER_CELLS];
    let (whole, _) = bytes.as_chunks::<4>();
    for (cell, chunk) in cells.iter_mut().zip(whole) {
        *cell = u32::from_be_bytes(*chunk);
    }
    cells
}

impl<'a> Node<'a> {
    /// The interrupt parent this node's `interrupts` belong to; `None` when the search reaches the
    /// root without finding one.
    ///
    /// The search follows section 2.4.1 of the specification, as `Node::interrupts` documents it.
    /// The node's own `interrupt-parent` names the parent. Without one, the devicetree parent is
    /// the interrupt parent when it declares `#interrupt-cells`, and otherwise the search repeats
    /// from it. A node named by `interrupt-parent` ends the search whether or not it declares
    /// `#interrupt-cells`; the caller refuses one that does not, where Linux and FreeBSD search on
    /// from it. Every step that does not end the search moves one level up, so the search ends
    /// without a bound of its own and an `interrupt-parent` cycle cannot stall it.
    ///
    /// The result is the node an `interrupts` specifier is read against, an interrupt controller
    /// or a nexus. A reader of `interrupt-map` takes a nexus's own parent the same way.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadValue`] at an `interrupt-parent` value on the way that is not one cell long,
    /// and [`ErrorKind::NotFound`] at one whose handle names no node.
    pub(crate) fn interrupt_parent(&self) -> Result<Option<Node<'a>>, Error> {
        if let Some(value) = self.property_bytes(b"interrupt-parent") {
            return self.node_named_by(value).map(Some);
        }
        let mut ancestry = Ancestry::new(&self.tree);
        if !ancestry.walk_to(self)? {
            return Ok(None);
        }
        for depth in (1..self.depth).rev() {
            if ancestry.declares_interrupt_cells(depth) {
                return Ok(ancestry.node(depth));
            }
            if let Some(value) = ancestry.interrupt_parent(depth) {
                return self.node_named_by(value).map(Some);
            }
        }
        Ok(None)
    }

    /// The node whose pointer handle is the one `value` holds, or an error at the value:
    /// [`ErrorKind::BadValue`] when it is not one cell, [`ErrorKind::NotFound`] when the handle
    /// names no node.
    fn node_named_by(&self, value: &'a [u8]) -> Result<Node<'a>, Error> {
        let at = self.tree.offset_of(value);
        let Ok(cell) = <[u8; 4]>::try_from(value) else {
            return Err(Error::new(ErrorKind::BadValue, at));
        };
        self.tree
            .find_pointer_handle(u32::from_be_bytes(cell))
            .ok_or(Error::new(ErrorKind::NotFound, at))
    }
}
