//! How a node that declares no `#address-cells` or `#size-cells` is read, and the counts that
//! apply to each open node's children on a walk.

use crate::{DEPTH_SLOTS, Error, ErrorKind, PropertyName};

/// How a node that declares no `#address-cells` or no `#size-cells` gives its children their
/// counts, chosen when the tree is read with
/// [`DeviceTreeBlob::from_bytes_with_options`](crate::DeviceTreeBlob::from_bytes_with_options) and
/// [`ReadOptions`](crate::ReadOptions).
///
/// A node's own declaration always applies to its children. Where a node is silent, the
/// Devicetree Specification (release 0.4, section 2.3.5) says the properties are not inherited and
/// "shall be explicitly defined", and that a client program should assume 2 and 1 where they are
/// missing. The readers in use disagree with it and with each other:
///
/// | Reader | A silent node's children take | When no node on the path declares |
/// |---|---|---|
/// | Devicetree Specification, libfdt, the `fdt` crate | 2 and 1 | 2 and 1 |
/// | FreeBSD | 2 and 1 for `reg` (`fdt_addrsize_cells`); the nearest declaring ancestor's address count for the parent address width of `ranges` (`fdt_parent_addr_cells`, `simplebus_fill_ranges`) | 2 and 1 for `reg`; 2 for the parent address width in `fdt_parent_addr_cells`, a failure in `simplebus_fill_ranges` |
/// | Linux | the nearest declaring ancestor's | 1 and 1; 2 and 1 on Scalable Processor Architecture (SPARC) |
/// | OpenBSD | the nearest declaring ancestor's | 1 and 1 in `fdt_get_cells`; `EINVAL` in `OF_translate` |
/// | NetBSD | 2 and 0, never inherited (`fdtbus_get_addr_cells`, `fdtbus_get_size_cells`) | 2 and 0 |
/// | [`Strict`](Self::Strict), the default | 2 and 1, when the nearest declaring ancestor agrees | 1 for a size count, which the specification and Linux agree on; an address count is refused |
///
/// A tree whose silent nodes sit under ancestors that say 2 and 1 reads the same in every mode.
/// The root's children, the memory nodes among them, are on a path where nothing declares when
/// the root is silent.
/// Choose [`Inherited`](Self::Inherited) to read a tree as Linux boots it, and
/// [`SpecificationDefaults`](Self::SpecificationDefaults) to read it as the specification and
/// libfdt do.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[doc(alias = "#address-cells")]
#[doc(alias = "#size-cells")]
pub enum MissingCellCounts {
    /// Read a count only where the specification and Linux agree on it. A silent node's children
    /// take 2 and 1 when its nearest declaring ancestor says the same. Where no node on the path
    /// declares a size count, they take 1, which both give. Otherwise, and where no node on the
    /// path declares an address count, a lookup that needs the count fails with
    /// [`ErrorKind::AmbiguousCellCounts`].
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[default]
    Strict,
    /// A silent node's children take its nearest declaring ancestor's count, and 1 and 1 when no
    /// node on the path declares one, as Linux's `of_n_addr_cells` and `of_n_size_cells` read a
    /// tree.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "of_n_addr_cells")]
    Inherited,
    /// A silent node's children take the specification's defaults, 2 and 1, whatever its
    /// ancestors declare, as libfdt's `fdt_address_cells` and the `fdt` crate read a tree.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "fdt_address_cells")]
    SpecificationDefaults,
}

/// The specification's `#address-cells` and `#size-cells` for a node that declares neither.
pub(crate) const SPECIFICATION_DEFAULTS: (u32, u32) = (2, 1);
/// Linux's count, address and size alike, when no node on the path declares one.
const INHERITED_FALLBACK_CELLS: u32 = 1;

/// One count, `#address-cells` or `#size-cells`, for each open node, one slot per depth. Depth 0
/// is the slot above the root, where nothing is declared.
#[derive(Clone, Debug)]
struct Count {
    /// The count of the nearest node at or above this depth that declares one; `None` when none
    /// on the path does.
    nearest: [Option<u32>; DEPTH_SLOTS],
    /// Whether the node at this depth declares the count itself.
    declared: [bool; DEPTH_SLOTS],
}

impl Count {
    const fn new() -> Self {
        Self {
            nearest: [None; DEPTH_SLOTS],
            declared: [false; DEPTH_SLOTS],
        }
    }

    fn begin(&mut self, depth: usize) {
        self.nearest[depth] = self.nearest[depth - 1];
        self.declared[depth] = false;
    }

    fn declare(&mut self, depth: usize, count: u32) {
        self.nearest[depth] = Some(count);
        self.declared[depth] = true;
    }

    /// The count the node at `depth` gives its children under `mode`; `None` when `mode` refuses
    /// to choose.
    fn for_children_of(&self, depth: usize, default: u32, mode: MissingCellCounts) -> Option<u32> {
        children_count(self.declared[depth], self.nearest[depth], default, mode)
    }
}

/// The count a node gives its children under `mode`, given whether it declares one itself and the
/// count of the nearest node at or above it that does; `None` when `mode` refuses to choose.
pub(crate) fn children_count(
    declared: bool,
    nearest: Option<u32>,
    default: u32,
    mode: MissingCellCounts,
) -> Option<u32> {
    if declared {
        return nearest;
    }
    match mode {
        MissingCellCounts::Strict => match nearest {
            Some(count) => (count == default).then_some(count),
            // No node on the path declares: the specification's default and Linux's
            // fallback must agree for the count to be read.
            None => (default == INHERITED_FALLBACK_CELLS).then_some(default),
        },
        MissingCellCounts::Inherited => Some(nearest.unwrap_or(INHERITED_FALLBACK_CELLS)),
        MissingCellCounts::SpecificationDefaults => Some(default),
    }
}

/// Both counts for each open node on a walk, and where each node's begin token starts, to report
/// a refusal at.
#[derive(Clone, Debug)]
pub(crate) struct OpenCounts {
    mode: MissingCellCounts,
    bus_address_cells: Count,
    /// (`bus_size_cells`, the Devicetree Specification's `#size-cells`) The size count.
    #[doc(alias = "size cell count")]
    bus_size_cells: Count,
    begin_at: [usize; DEPTH_SLOTS],
}

impl OpenCounts {
    pub(crate) const fn new(mode: MissingCellCounts) -> Self {
        Self {
            mode,
            bus_address_cells: Count::new(),
            bus_size_cells: Count::new(),
            begin_at: [0; DEPTH_SLOTS],
        }
    }

    /// A node opens at `depth`, its begin token at `token_at`; it has declared nothing yet.
    pub(crate) fn begin(&mut self, depth: usize, token_at: usize) {
        self.bus_address_cells.begin(depth);
        self.bus_size_cells.begin(depth);
        self.begin_at[depth] = token_at;
    }

    /// The node open at `depth` has property `name`. A count that is not one cell long is not a
    /// declaration.
    pub(crate) fn property(&mut self, depth: usize, name: PropertyName<'_>, value: &[u8]) {
        let Ok(cell) = <[u8; 4]>::try_from(value) else {
            return;
        };
        if name.is(b"#address-cells") {
            self.bus_address_cells
                .declare(depth, u32::from_be_bytes(cell));
        } else if name.is(b"#size-cells") {
            self.bus_size_cells.declare(depth, u32::from_be_bytes(cell));
        }
    }

    /// The `#address-cells` the node open at `depth` gives its children.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::AmbiguousCellCounts`] at the node's begin token when the mode is
    /// [`MissingCellCounts::Strict`], the node declares none, and its nearest declaring ancestor
    /// does not say the default or none declares one.
    pub(crate) fn bus_address_cells(&self, depth: usize) -> Result<u32, Error> {
        self.bus_address_cells
            .for_children_of(depth, SPECIFICATION_DEFAULTS.0, self.mode)
            .ok_or_else(|| self.ambiguous(depth))
    }

    /// The `#size-cells` the node open at `depth` gives its children, as
    /// [`bus_address_cells`](Self::bus_address_cells) reads the other count.
    pub(crate) fn size_cells(&self, depth: usize) -> Result<u32, Error> {
        self.bus_size_cells
            .for_children_of(depth, SPECIFICATION_DEFAULTS.1, self.mode)
            .ok_or_else(|| self.ambiguous(depth))
    }

    /// Both counts the node open at `depth` gives its children.
    pub(crate) fn for_children_of(&self, depth: usize) -> Result<(u32, u32), Error> {
        Ok((self.bus_address_cells(depth)?, self.size_cells(depth)?))
    }

    fn ambiguous(&self, depth: usize) -> Error {
        Error::new(ErrorKind::AmbiguousCellCounts, self.begin_at[depth])
    }
}
