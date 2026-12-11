//! A node's interrupt specifiers, from `interrupts` or `interrupts-extended`, and the
//! `interrupt-parent` they follow.
//!
//! The Devicetree Specification (release 0.4, sections 2.4.1 and 2.4.2) defines both properties.
//! `interrupts` is a list of specifiers whose width is the controller's `#interrupt-cells`;
//! `interrupts-extended` pairs each specifier with the controller's handle, so one node can name
//! more than one controller. `interrupt-parent` names the controller `interrupts` belongs to and is
//! inherited from the parent node, so a driver searches the node and then its ancestors for the
//! nearest declaration.
//!
//! Prior art: FreeBSD's `ofw_bus_intr_to_rl` (`sys/dev/ofw/ofw_bus_subr.c`) reads the parent's
//! `#interrupt-cells` and walks the specifiers; OpenBSD's `fdt_intr_establish`
//! (`sys/dev/ofw/fdt.c`) does the same. Linux's `of_irq_parse_one` (`drivers/of/irq.c`) prefers
//! `interrupts-extended` and `of_irq_find_parent` searches the parent chain for `interrupt-parent`.

use crate::ancestry::Ancestry;
use crate::{DeviceTreeBlob, Error, ErrorKind, MAXIMUM_CELLS, Node};

/// The most cells one specifier can hold, the same bound `#address-cells` and `#size-cells` get.
const MAXIMUM_SPECIFIER_CELLS: usize = MAXIMUM_CELLS as usize;

/// One interrupt a node declares: the controller it belongs to, and the specifier cells that
/// controller's `#interrupt-cells` gives their width.
///
/// [`Node::interrupts`] hands these out. The fields are private and read through
/// [`controller`](Self::controller) and [`specifier`](Self::specifier), so a later field or a
/// change of representation breaks no caller.
#[derive(Clone, Copy)]
pub struct Interrupt<'a> {
    controller: Node<'a>,
    specifier: [u32; MAXIMUM_SPECIFIER_CELLS],
    cell_count: usize,
}

impl<'a> Interrupt<'a> {
    /// The interrupt controller the specifier belongs to: the node `interrupt-parent` names, or
    /// the one `interrupts-extended` names for this entry.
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
    /// let interrupt = serial
    ///     .interrupts()?
    ///     .expect("the UART says where its interrupt goes")
    ///     .next()
    ///     .expect("one interrupt")?;
    /// assert_eq!(interrupt.controller().name(), b"plic@c000000");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn controller(&self) -> Node<'a> {
        self.controller
    }

    /// The specifier cells, in the controller's domain: the cells its `#interrupt-cells`
    /// declares. A platform-level interrupt controller (PLIC) takes one, the one naming the
    /// source; a generic interrupt controller (GIC) takes three, the type, number and flags.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-aarch64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let uart = tree.find_node("/pl011").expect("QEMU's UART");
    /// let interrupt = uart.interrupts()?.expect("the UART is wired").next().unwrap()?;
    /// assert_eq!(interrupt.specifier(), [0, 1, 4]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn specifier(&self) -> &[u32] {
        &self.specifier[..self.cell_count]
    }
}

impl core::fmt::Debug for Interrupt<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Interrupt")
            .field(
                "controller",
                &format_args!("{}", self.controller.name().escape_ascii()),
            )
            .field("specifier", &self.specifier())
            .finish()
    }
}

/// Where an [`Interrupts`] walk reads its controllers from.
#[derive(Clone, Copy, Debug)]
enum Source<'a> {
    /// Every specifier belongs to one controller, named by `interrupts`' `interrupt-parent`.
    Shared {
        controller: Node<'a>,
        cell_count: u32,
    },
    /// Each entry starts with its controller's handle, so the widths of one value can differ.
    Extended,
}

/// A node's interrupt specifiers, in the order the tree holds them; [`Node::interrupts`].
///
/// Each item is an [`Interrupt`] or the refusal of one. The walk ends after a refusal, so a
/// malformed entry is never skipped and nothing after it is read.
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Interrupts<'a> {
    tree: DeviceTreeBlob<'a>,
    /// The specifiers not yet decoded; empty once the walk has ended.
    rest: &'a [u8],
    /// Where `rest` starts in the blob.
    rest_at: usize,
    source: Source<'a>,
}

impl<'a> Iterator for Interrupts<'a> {
    type Item = Result<Interrupt<'a>, Error>;

    fn next(&mut self) -> Option<Result<Interrupt<'a>, Error>> {
        if self.rest.is_empty() {
            return None;
        }
        let entry_at = self.rest_at;
        let refused = Error::new(ErrorKind::BadValue, entry_at);
        let (controller, cell_count, handle_bytes) = match self.source {
            Source::Shared {
                controller,
                cell_count,
            } => (controller, cell_count, 0),
            Source::Extended => {
                // One handle cell says which controller gives the specifier that follows its
                // width.
                let Some(handle) = self.rest.get(..4) else {
                    self.rest = &[];
                    return Some(Err(refused));
                };
                let handle = u32::from_be_bytes(handle.try_into().expect("one cell"));
                let Some(controller) = self.tree.node_by_pointer_handle(handle) else {
                    self.rest = &[];
                    return Some(Err(refused));
                };
                let Some(cell_count) = interrupt_cells(&controller) else {
                    self.rest = &[];
                    return Some(Err(refused));
                };
                (controller, cell_count, 4)
            }
        };
        let (specifier, specifier_bytes) =
            match next_specifier(&self.rest[handle_bytes..], entry_at, cell_count) {
                Ok(found) => found,
                Err(error) => {
                    self.rest = &[];
                    return Some(Err(error));
                }
            };
        // The specifier lies inside the value, so neither the stride nor the offset can run past
        // its end.
        let consumed = handle_bytes + specifier_bytes;
        self.rest = &self.rest[consumed..];
        self.rest_at += consumed;
        Some(Ok(Interrupt {
            controller,
            specifier,
            cell_count: cell_count as usize,
        }))
    }

    /// At least one item while a specifier is left, since a short one is refused rather than
    /// skipped; at most one per shortest whole specifier.
    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.rest.is_empty() {
            return (0, Some(0));
        }
        let shortest = match self.source {
            Source::Shared { cell_count, .. } => cell_count as usize * 4,
            // A handle and a specifier of at least the one cell a count must declare.
            Source::Extended => 8,
        };
        (1, Some(self.rest.len().div_ceil(shortest)))
    }
}

impl core::iter::FusedIterator for Interrupts<'_> {}

/// The next `cell_count`-cell specifier at the start of `rest`, and the bytes it takes; `BadValue`
/// at `at` when the count is outside its range or the value ends first.
pub(crate) fn next_specifier(
    rest: &[u8],
    at: usize,
    cell_count: u32,
) -> Result<([u32; MAXIMUM_SPECIFIER_CELLS], usize), Error> {
    let refused = Error::new(ErrorKind::BadValue, at);
    if !(1..=MAXIMUM_CELLS).contains(&cell_count) {
        return Err(refused);
    }
    let bytes = cell_count as usize * 4;
    let Some(value) = rest.get(..bytes) else {
        return Err(refused);
    };
    Ok((read_cells(value), bytes))
}

/// The `#interrupt-cells` `controller` declares, when it lies in 1 to [`MAXIMUM_CELLS`]; `None`
/// when it declares none, its value is not one cell long, or the count is outside the range.
fn interrupt_cells(controller: &Node<'_>) -> Option<u32> {
    let cell = <[u8; 4]>::try_from(controller.property_bytes(b"#interrupt-cells")?).ok()?;
    let cell_count = u32::from_be_bytes(cell);
    (1..=MAXIMUM_CELLS)
        .contains(&cell_count)
        .then_some(cell_count)
}

/// Read at most four big-endian cells from `bytes`, which is a whole number of them.
fn read_cells(bytes: &[u8]) -> [u32; MAXIMUM_SPECIFIER_CELLS] {
    let mut cells = [0; MAXIMUM_SPECIFIER_CELLS];
    let (whole, _) = bytes.as_chunks::<4>();
    for (cell, chunk) in cells.iter_mut().zip(whole) {
        *cell = u32::from_be_bytes(*chunk);
    }
    cells
}

impl<'a> Node<'a> {
    /// The node's interrupts, read one at a time; `Ok(None)` when it declares neither
    /// `interrupts` nor `interrupts-extended`.
    ///
    /// `interrupts-extended` wins when a node declares both, as Linux's `of_irq_parse_one` reads
    /// it: each entry pairs a controller's handle with a specifier, and the controller's own
    /// `#interrupt-cells` gives that specifier its width. `interrupts` is read against the
    /// `interrupt-parent` the node declares, or the nearest one an ancestor declares, because the
    /// specification inherits the property from the parent node; that controller's
    /// `#interrupt-cells` gives every specifier in the value its width.
    ///
    /// The tree's [`MissingCellCounts`](crate::MissingCellCounts) mode does not apply. Section
    /// 2.4.1 says an interrupt controller declares its `#interrupt-cells`, and reads no default.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadValue`] at the `interrupts` value when it is not a whole number of
    ///   specifiers, when no node on the path declares an `interrupt-parent`, or when the
    ///   controller declares no `#interrupt-cells` or one outside 1 to [`MAXIMUM_CELLS`].
    /// - [`ErrorKind::BadValue`] at an `interrupt-parent` value when it is not one cell long or
    ///   its handle names no node.
    /// - [`ErrorKind::BadValue`] at the `interrupts-extended` value when it is not a whole number
    ///   of cells, and at each item when an entry ends before its handle or specifier, its handle
    ///   names no node, or that controller's `#interrupt-cells` is missing or out of range.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine wires its serial port to input 10 of the platform-level
    /// interrupt controller:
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
    /// let mut interrupts = serial.interrupts()?.expect("the UART is wired");
    /// let interrupt = interrupts.next().expect("one interrupt")?;
    /// assert_eq!(interrupt.controller().name(), b"plic@c000000");
    /// assert_eq!(interrupt.specifier(), [10]);
    /// assert!(interrupts.next().is_none());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// The controller itself may name more than one, which only `interrupts-extended` can express:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let plic = tree.find_node("/soc/plic").expect("QEMU's PLIC");
    /// let found: Vec<[u32; 1]> = plic
    ///     .interrupts()?
    ///     .expect("the PLIC states its contexts")
    ///     .map(|interrupt| {
    ///         let interrupt = interrupt.unwrap();
    ///         [interrupt.specifier()[0]]
    ///     })
    ///     .collect();
    /// assert_eq!(found, [[11], [9]]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "interrupts-extended")]
    #[doc(alias = "interrupt-parent")]
    #[doc(alias = "of_irq_parse_one")]
    #[doc(alias = "of_irq_count")]
    pub fn interrupts(&self) -> Result<Option<Interrupts<'a>>, Error> {
        if let Some(value) = self.property_bytes(b"interrupts-extended") {
            let value_at = self.tree.offset_of(value);
            if !value.len().is_multiple_of(4) {
                return Err(Error::new(ErrorKind::BadValue, value_at));
            }
            return Ok(Some(Interrupts {
                tree: self.tree,
                rest: value,
                rest_at: value_at,
                source: Source::Extended,
            }));
        }
        let Some(value) = self.property_bytes(b"interrupts") else {
            return Ok(None);
        };
        let value_at = self.tree.offset_of(value);
        let refused = Error::new(ErrorKind::BadValue, value_at);
        let Some(controller) = self.interrupt_parent()? else {
            return Err(refused);
        };
        let Some(cell_count) = interrupt_cells(&controller) else {
            return Err(refused);
        };
        if !value.len().is_multiple_of(cell_count as usize * 4) {
            return Err(refused);
        }
        Ok(Some(Interrupts {
            tree: self.tree,
            rest: value,
            rest_at: value_at,
            source: Source::Shared {
                controller,
                cell_count,
            },
        }))
    }

    /// The controller this node's `interrupts` belong to: the node's own `interrupt-parent`, or
    /// the nearest ancestor's; `None` when neither declares one.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadValue`] at a declaration's value when it is not one cell long or its
    /// handle names no node.
    fn interrupt_parent(&self) -> Result<Option<Node<'a>>, Error> {
        if let Some(value) = self.property_bytes(b"interrupt-parent") {
            return self.controller_named_by(value).map(Some);
        }
        let mut ancestry = Ancestry::new(&self.tree);
        if !ancestry.walk_to(self)? {
            return Ok(None);
        }
        match ancestry.inherited_interrupt_parent(self.depth) {
            Some(value) => self.controller_named_by(value).map(Some),
            None => Ok(None),
        }
    }

    /// The node whose pointer handle is the one `value` holds, or [`ErrorKind::BadValue`] at the
    /// value when it is not one cell or names no node.
    fn controller_named_by(&self, value: &'a [u8]) -> Result<Node<'a>, Error> {
        let value_at = self.tree.offset_of(value);
        let refused = Error::new(ErrorKind::BadValue, value_at);
        let Ok(cell) = <[u8; 4]>::try_from(value) else {
            return Err(refused);
        };
        self.tree
            .node_by_pointer_handle(u32::from_be_bytes(cell))
            .ok_or(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A specifier count is read only inside 1 to the maximum.** Zero names no interrupt, and a
    /// count above [`MAXIMUM_CELLS`] would need an output wider than the four cells the other
    /// counts get.
    #[test]
    fn a_specifier_count_lies_in_one_to_the_maximum() {
        for cell_count in 1..=MAXIMUM_CELLS {
            assert!(next_specifier(&[0; 16], 0, cell_count).is_ok());
        }
        for cell_count in [0, MAXIMUM_CELLS + 1, u32::MAX] {
            assert_eq!(
                next_specifier(&[0; 16], 7, cell_count),
                Err(Error::new(ErrorKind::BadValue, 7))
            );
        }
    }
}
