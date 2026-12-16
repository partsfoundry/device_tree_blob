//! [`Interrupt`] and [`Interrupts`], and [`Node::interrupts`], which hands them out.

use super::{MAXIMUM_SPECIFIER_CELLS, interrupt_cell_count, read_cells};
use crate::{DeviceTreeBlob, Error, ErrorKind, MAXIMUM_CELLS, Node};

/// One interrupt a node declares: its interrupt parent, and the specifier cells that parent's
/// `#interrupt-cells` gives their width.
///
/// [`Node::interrupts`] hands these out. The fields are private and read through
/// [`interrupt_parent`](Self::interrupt_parent) and [`specifier`](Self::specifier), so a later field or a
/// change of representation breaks no caller.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy)]
pub struct Interrupt<'a> {
    interrupt_parent: Node<'a>,
    specifier: [u32; MAXIMUM_SPECIFIER_CELLS],
    cell_count: usize,
}

impl<'a> Interrupt<'a> {
    /// The interrupt parent the specifier belongs to (the Devicetree Specification's term,
    /// section 2.4): the node [`Node::interrupts`] resolves for a plain `interrupts`, or the one
    /// `interrupts-extended` names for this entry.
    ///
    /// It is an interrupt controller, or a nexus: a node such as a PCI host bridge whose
    /// `interrupt-map` translates the specifier into its own parent's domain. A nexus declares
    /// `interrupt-map` beside its `#interrupt-cells`, and a caller that meets one translates the
    /// specifier further before programming a controller.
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
    /// assert_eq!(interrupt.interrupt_parent().name(), b"plic@c000000");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "iparent")]
    pub fn interrupt_parent(&self) -> Node<'a> {
        self.interrupt_parent
    }

    /// The specifier cells, in the interrupt parent's domain: the cells its `#interrupt-cells`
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
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn specifier(&self) -> &[u32] {
        &self.specifier[..self.cell_count]
    }
}

impl core::fmt::Debug for Interrupt<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Interrupt")
            .field(
                "interrupt_parent",
                &format_args!("{}", self.interrupt_parent.name().escape_ascii()),
            )
            .field("specifier", &self.specifier())
            .finish()
    }
}

/// Where an [`Interrupts`] walk reads its interrupt parents from.
#[derive(Clone, Copy, Debug)]
enum Source<'a> {
    /// Every specifier of `interrupts` belongs to one interrupt parent.
    Shared {
        interrupt_parent: Node<'a>,
        cell_count: u32,
    },
    /// Each entry starts with its interrupt parent's handle, so the widths of one value can differ.
    Extended,
}

/// A node's interrupt specifiers, in the order the tree holds them; [`Node::interrupts`].
///
/// Each item is an [`Interrupt`] or the refusal of one. The walk ends after a refusal, so a
/// malformed entry is never skipped and nothing after it is read.
///
/// Name: ratified 2026-12-16 (UTC).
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
        let (interrupt_parent, cell_count, handle_bytes) = match self.source {
            Source::Shared {
                interrupt_parent,
                cell_count,
            } => (interrupt_parent, cell_count, 0),
            Source::Extended => {
                // One handle cell says which interrupt parent gives the specifier that follows its
                // width.
                let Some(handle) = self.rest.get(..4) else {
                    self.rest = &[];
                    return Some(Err(refused));
                };
                let handle = u32::from_be_bytes(handle.try_into().expect("one cell"));
                let Some(interrupt_parent) = self.tree.find_pointer_handle(handle) else {
                    self.rest = &[];
                    return Some(Err(Error::new(ErrorKind::NotFound, entry_at)));
                };
                let Some(cell_count) = interrupt_cell_count(&interrupt_parent) else {
                    self.rest = &[];
                    return Some(Err(refused));
                };
                (interrupt_parent, cell_count, 4)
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
        // its end. A stride of zero would stall the walk, which no whole entry can produce.
        let consumed = handle_bytes + specifier_bytes;
        debug_assert_ne!(
            consumed, 0,
            "a specifier and its handle take at least one cell"
        );
        self.rest = &self.rest[consumed..];
        self.rest_at += consumed;
        Some(Ok(Interrupt {
            interrupt_parent,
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

impl<'a> Node<'a> {
    /// The node's interrupts, one specifier at a time; `Ok(None)` with neither property.
    ///
    /// The Devicetree Specification (release 0.4, section 2.4.1) gives both rules. A node's `interrupts-extended` wins over its `interrupts`; each entry names an interrupt parent's
    /// handle, and that parent's `#interrupt-cells` gives the specifier its width. A plain
    /// `interrupts` belongs to the node's own `interrupt-parent`, or else to its devicetree parent
    /// when that has `#interrupt-cells`, the search otherwise repeating from there. A device under a bus that is an interrupt controller belongs to the bus, whatever the root names.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadValue`] at the `interrupts` value when it is not whole specifiers, no
    ///   interrupt parent is found, or the parent's `#interrupt-cells` is missing or outside 1 to
    ///   [`MAXIMUM_CELLS`]; a named parent without one is refused, where Linux searches on.
    /// - [`ErrorKind::BadValue`] at an `interrupt-parent` value that is not one cell, and
    ///   [`ErrorKind::NotFound`] at one whose handle names no node.
    /// - [`ErrorKind::BadValue`] at the `interrupts-extended` value when it is not whole
    ///   cells, and at an item whose entry ends early or names an interrupt parent with no
    ///   usable `#interrupt-cells`; [`ErrorKind::NotFound`] at an item whose handle names no
    ///   node.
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
    /// let interrupt = serial.interrupts()?.expect("the UART is wired").next().unwrap()?;
    /// assert_eq!(interrupt.interrupt_parent().name(), b"plic@c000000");
    /// assert_eq!(interrupt.specifier(), [10]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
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
        let Some(interrupt_parent) = self.interrupt_parent()? else {
            return Err(refused);
        };
        let Some(cell_count) = interrupt_cell_count(&interrupt_parent) else {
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
                interrupt_parent,
                cell_count,
            },
        }))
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

    /// **An `interrupts-extended` item whose handle names no node refuses with `NotFound`.** Each
    /// item names its own interrupt parent, so a handle that is the `phandle` of no node is a
    /// reference leading nowhere rather than a malformed specifier.
    #[test]
    fn a_specifier_whose_parent_names_no_node_refuses_with_not_found() {
        let blob = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/interrupts-extended-parent-names-no-node.dtb"
        ));
        let tree = DeviceTreeBlob::from_bytes(blob).expect("the blob is well formed");
        let mut interrupts = tree
            .root()
            .interrupts()
            .expect("the value is whole cells")
            .expect("the root declares interrupts-extended");
        let error = interrupts
            .next()
            .expect("one item")
            .expect_err("the item's handle names no node");
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert!(error.offset() < blob.len(), "the item lies inside the blob");
    }
}
