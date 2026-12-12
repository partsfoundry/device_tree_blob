//! The open ancestors of one node, and what each declares, read from the blob when asked.
//!
//! A walk to a node keeps only where each ancestor begins, four bytes a depth. What an ancestor
//! declares (its `#address-cells`, `#size-cells` and `ranges`) is read from its own properties,
//! which sit right after its begin token because `from_bytes` refuses a property after a node's
//! first child. A walk that kept every ancestor's declarations in arrays one slot per depth held
//! kilobytes on the stack; this one holds a quarter of a kilobyte and reads a few properties again.

use crate::cell_counts::{SPECIFICATION_DEFAULTS, children_count};
use crate::{
    DEPTH_SLOTS, DeviceTreeBlob, Error, ErrorKind, MAXIMUM_TOTAL_SIZE_BYTES, Node, Token, Tokens,
};

// A begin token's offset is held in 32 bits, so the largest blob must fit them.
const _: () = assert!(MAXIMUM_TOTAL_SIZE_BYTES <= u32::MAX as usize);

/// What one open node declares itself; the last valid declaration of a property wins.
#[derive(Default)]
struct Declared<'a> {
    bus_address_cells: Option<u32>,
    /// (`bus_size_cells`, the Devicetree Specification's `#size-cells`) The size count.
    #[doc(alias = "size cell count")]
    bus_size_cells: Option<u32>,
    ranges: Option<&'a [u8]>,
    interrupt_parent: Option<&'a [u8]>,
    /// Whether it has `#interrupt-cells`, whatever the value: the mark of an interrupt parent.
    interrupt_cells: bool,
}

/// The nodes open above one node, from the root down: where each begins. It is filled in place,
/// never returned, so that it is copied no more than its size is worth.
pub(crate) struct Ancestry<'t, 'a> {
    tree: &'t DeviceTreeBlob<'a>,
    /// Where the begin token of the node open at each depth starts. A slot at or below the walked
    /// node's own depth is not written.
    begin_at: [u32; DEPTH_SLOTS],
}

impl<'t, 'a> Ancestry<'t, 'a> {
    /// An ancestry of nothing yet; [`walk_to`](Self::walk_to) fills it.
    pub(crate) const fn new(tree: &'t DeviceTreeBlob<'a>) -> Self {
        Self {
            tree,
            begin_at: [0; DEPTH_SLOTS],
        }
    }

    /// Walk to `node` and record where each of its ancestors begins; `false` when the walk never
    /// meets it, as the root, or a node of another tree, is never met.
    pub(crate) fn walk_to(&mut self, node: &Node<'_>) -> Result<bool, Error> {
        let mut tokens = self.tree.tokens();
        while let Some((depth, token)) = tokens.step()? {
            if let Token::BeginNode { .. } = token {
                // Where a node's contents start names it: no two nodes share one.
                if tokens.at == node.contents_at {
                    return Ok(true);
                }
                // The blob is under `MAXIMUM_TOTAL_SIZE_BYTES`, which fits 32 bits.
                self.begin_at[depth] = tokens.token_at as u32;
            }
        }
        Ok(false)
    }

    /// Where the node open at `depth` begins.
    pub(crate) fn begin_at(&self, depth: usize) -> usize {
        self.begin_at[depth] as usize
    }

    /// What the node open at `depth` declares in its own properties.
    fn declared_by(&self, depth: usize) -> Declared<'a> {
        let begin_at = self.begin_at(depth);
        // The walk starts outside the node, so its first token is the node's own begin.
        let mut tokens = Tokens {
            tree: *self.tree,
            at: begin_at,
            token_at: begin_at,
            depth: depth - 1,
        };
        let mut declared = Declared::default();
        if tokens.step().is_err() {
            return declared;
        }
        // The first token that is not a property of this node ends them.
        while let Ok(Some((found, Token::Property { name, value, .. }))) = tokens.step()
            && found == depth
        {
            // A count that is not one cell long is not a declaration.
            let cell = <[u8; 4]>::try_from(value).map(u32::from_be_bytes).ok();
            if name.is(b"#address-cells") {
                declared.bus_address_cells = cell.or(declared.bus_address_cells);
            } else if name.is(b"#size-cells") {
                declared.bus_size_cells = cell.or(declared.bus_size_cells);
            } else if name.is(b"ranges") {
                declared.ranges = Some(value);
            } else if name.is(b"interrupt-parent") {
                declared.interrupt_parent = Some(value);
            } else if name.is(b"#interrupt-cells") {
                declared.interrupt_cells = true;
            }
        }
        declared
    }

    /// The `ranges` value of the node open at `depth`, when it has one.
    pub(crate) fn ranges(&self, depth: usize) -> Option<&'a [u8]> {
        self.declared_by(depth).ranges
    }

    /// The `interrupt-parent` value the node open at `depth` declares, when it has one.
    pub(crate) fn interrupt_parent(&self, depth: usize) -> Option<&'a [u8]> {
        self.declared_by(depth).interrupt_parent
    }

    /// Whether the node open at `depth` has `#interrupt-cells`.
    pub(crate) fn declares_interrupt_cells(&self, depth: usize) -> bool {
        self.declared_by(depth).interrupt_cells
    }

    /// The node open at `depth`, read from its begin token.
    pub(crate) fn node(&self, depth: usize) -> Option<Node<'a>> {
        let begin_at = self.begin_at(depth);
        let mut tokens = Tokens {
            tree: *self.tree,
            at: begin_at,
            token_at: begin_at,
            depth: depth - 1,
        };
        // A walk that starts one level up meets the node's begin token at the node's own depth.
        match tokens.step() {
            Ok(Some((_, Token::BeginNode { name }))) => Some(Node {
                tree: *self.tree,
                name,
                contents_at: tokens.at,
                depth,
            }),
            _ => None,
        }
    }

    /// The `#address-cells` the node open at `depth` gives its children, under the tree's mode.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::AmbiguousCellCounts`] at the node's begin token when the mode is
    /// [`MissingCellCounts::Strict`](crate::MissingCellCounts::Strict), the node declares none, and
    /// its nearest declaring ancestor does not say the default or none declares one.
    pub(crate) fn bus_address_cells(&self, depth: usize) -> Result<u32, Error> {
        self.count(depth, SPECIFICATION_DEFAULTS.0, |declared| {
            declared.bus_address_cells
        })
    }

    /// The `#size-cells` the node open at `depth` gives its children, as
    /// [`bus_address_cells`](Self::bus_address_cells) reads the other count.
    pub(crate) fn size_cells(&self, depth: usize) -> Result<u32, Error> {
        self.count(depth, SPECIFICATION_DEFAULTS.1, |declared| {
            declared.bus_size_cells
        })
    }

    /// Both counts the node open at `depth` gives its children.
    pub(crate) fn for_children_of(&self, depth: usize) -> Result<(u32, u32), Error> {
        Ok((self.bus_address_cells(depth)?, self.size_cells(depth)?))
    }

    /// One count of the node open at `depth`: its own, or the nearest declaring ancestor's, as
    /// the tree's mode reads a silent node.
    fn count(
        &self,
        depth: usize,
        default: u32,
        pick: fn(&Declared<'_>) -> Option<u32>,
    ) -> Result<u32, Error> {
        let own = pick(&self.declared_by(depth));
        let nearest = own.or_else(|| {
            (1..depth)
                .rev()
                .find_map(|above| pick(&self.declared_by(above)))
        });
        children_count(
            own.is_some(),
            nearest,
            default,
            self.tree.missing_cell_counts,
        )
        .ok_or(Error::new(
            ErrorKind::AmbiguousCellCounts,
            self.begin_at(depth),
        ))
    }
}
