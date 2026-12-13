//! The open ancestors of one node, and what each declares, read from the blob when asked.
//!
//! A walk to a node keeps only where each ancestor begins, four bytes a depth. What an ancestor
//! declares (its `#address-cells`, `#size-cells` and `ranges`) is read from its own properties,
//! which sit right after its begin token because `from_bytes` refuses a property after a node's
//! first child. A walk that kept every ancestor's declarations in arrays one slot per depth held
//! kilobytes on the stack; this one holds a quarter of a kilobyte and reads a few properties again.
//!
//! The walk starts at the root. It is skipped for a node two or three levels deep, since
//! the node carries its parent's begin and the root's begin is known from the tree; a deeper node
//! still walks.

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

    /// Record where each of `node`'s ancestors begins; `false` when `node` is never met, as the
    /// root, or a node of another tree, is never met.
    ///
    /// A node two or three levels deep skips the walk from the root: it carries its parent's
    /// begin, and the root's begin is known from the tree. A deeper node still walks.
    pub(crate) fn walk_to(&mut self, node: &Node<'_>) -> Result<bool, Error> {
        if self.fill_from_links(node) {
            return Ok(true);
        }
        self.walk_from_root(node)
    }

    /// Fill the slots from the links a node of this tree carries, and return `true`; return
    /// `false` and write nothing for the root, a node of another tree, a node deeper than three
    /// levels, and a depth-three node that does not know its parent.
    fn fill_from_links(&mut self, node: &Node<'_>) -> bool {
        // Compares address and length: a node of another tree must take the walk.
        if !core::ptr::eq(node.tree.bytes, self.tree.bytes) {
            return false;
        }
        let Some(root) = self.tree.root().begin_at() else {
            return false;
        };
        match (node.depth, node.parent_begin_at) {
            (2, _) => self.begin_at[1] = root,
            (3, Some(parent)) => {
                self.begin_at[1] = root;
                self.begin_at[2] = parent;
            }
            _ => return false,
        }
        true
    }

    /// Walk from the root to `node`; the same answer as [`walk_to`](Self::walk_to) gives.
    fn walk_from_root(&mut self, node: &Node<'_>) -> Result<bool, Error> {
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
                // Slot `depth - 1` is the parent's begin; the root's slot is never written.
                parent_begin_at: (depth >= 2).then(|| self.begin_at[depth - 1]),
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

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/",
                $name
            )) as &[u8]
        };
    }

    const FIXTURES: [&[u8]; 6] = [
        fixture!("qemu-riscv64-virt.dtb"),
        fixture!("qemu-aarch64-virt.dtb"),
        fixture!("qemu-aarch64-virt-initial-ramdisk.dtb"),
        fixture!("qemu-aarch64-virt-smc.dtb"),
        fixture!("qemu-aarch64-virt-smp4.dtb"),
        fixture!("jh7110-starfive-visionfive-2-v1.3b.dtb"),
    ];

    /// A node name, padded to a multiple of four bytes, after its begin token.
    fn begin(structure: &mut Vec<u8>, name: &[u8]) {
        structure.extend_from_slice(&1u32.to_be_bytes());
        structure.extend_from_slice(name);
        structure.push(0);
        while !structure.len().is_multiple_of(4) {
            structure.push(0);
        }
    }

    fn end(structure: &mut Vec<u8>) {
        structure.extend_from_slice(&2u32.to_be_bytes());
    }

    /// A tree five levels deep, with an `FDT_NOP` before the root's begin token, before `a`'s and
    /// before `b`'s, so a begin token's start is not always just after the previous token's end:
    /// `/a/b/c/d`, `/a/e`, `/f`.
    fn deep_tree() -> Vec<u8> {
        let mut structure = Vec::new();
        structure.extend_from_slice(&4u32.to_be_bytes());
        begin(&mut structure, b"");
        structure.extend_from_slice(&4u32.to_be_bytes());
        begin(&mut structure, b"a");
        structure.extend_from_slice(&4u32.to_be_bytes());
        begin(&mut structure, b"b");
        begin(&mut structure, b"c");
        begin(&mut structure, b"d");
        for _ in 0..3 {
            end(&mut structure);
        }
        begin(&mut structure, b"e");
        end(&mut structure);
        end(&mut structure);
        begin(&mut structure, b"f");
        end(&mut structure);
        end(&mut structure);
        structure.extend_from_slice(&9u32.to_be_bytes());
        let structure_at = 40 + 16;
        let total = structure_at + structure.len();
        let header = [
            0xd00d_feedu32,
            total as u32,
            structure_at as u32,
            total as u32,
            40,
            17,
            16,
            0,
            0,
            structure.len() as u32,
        ];
        let mut blob: Vec<u8> = header.iter().flat_map(|word| word.to_be_bytes()).collect();
        blob.extend_from_slice(&[0; 16]);
        blob.extend_from_slice(&structure);
        blob
    }

    /// Every blob the tests walk: the fixtures and the deep tree.
    fn blobs() -> Vec<Vec<u8>> {
        let mut blobs: Vec<Vec<u8>> = FIXTURES.iter().map(|bytes| bytes.to_vec()).collect();
        blobs.push(deep_tree());
        blobs
    }

    fn collect_children<'a>(node: Node<'a>, found: &mut Vec<Node<'a>>) {
        let limit = found.len() + node.tree.nodes().count();
        collect_children_within(node, found, limit);
    }

    /// The recursive walk, which panics as soon as `found` holds more than `limit` nodes. A
    /// `children()` that ran past its parent's end would visit nodes again and again, so without
    /// the bound the walk would not end.
    fn collect_children_within<'a>(node: Node<'a>, found: &mut Vec<Node<'a>>, limit: usize) {
        assert!(
            found.len() <= limit,
            "children() yielded more nodes than the tree holds"
        );
        found.push(node);
        for child in node.children() {
            collect_children_within(child, found, limit);
        }
    }

    /// Nodes by `nodes()`, by a recursive `children()` walk, and by `Ancestry::node` after a walk
    /// from the root to each of them.
    fn every_way<'a>(tree: &DeviceTreeBlob<'a>) -> Vec<Node<'a>> {
        let mut found: Vec<Node<'_>> = tree.nodes().collect();
        collect_children(tree.root(), &mut found);
        let mut from_ancestry = Vec::new();
        for node in &found {
            let mut ancestry = Ancestry::new(tree);
            if ancestry.walk_from_root(node) == Ok(true) {
                for depth in 2..node.depth {
                    from_ancestry.push(ancestry.node(depth).expect("an ancestor's begin token"));
                }
            }
        }
        found.extend(from_ancestry);
        found
    }

    #[test]
    fn the_links_fill_what_the_walk_fills() {
        let mut deepest = 0;
        for bytes in blobs() {
            let tree = DeviceTreeBlob::from_bytes(&bytes).expect("a whole blob");
            for node in every_way(&tree) {
                deepest = deepest.max(node.depth);
                let mut walked = Ancestry::new(&tree);
                let mut linked = Ancestry::new(&tree);
                assert_eq!(
                    walked.walk_from_root(&node),
                    linked.walk_to(&node),
                    "{node:?}"
                );
                assert_eq!(
                    walked.begin_at[1..node.depth],
                    linked.begin_at[1..node.depth],
                    "{node:?}"
                );
            }
        }
        assert!(deepest >= 5);
    }

    #[test]
    fn a_node_at_depth_two_or_three_skips_the_walk() {
        let mut two = 0;
        let mut three = 0;
        for bytes in blobs() {
            let tree = DeviceTreeBlob::from_bytes(&bytes).expect("a whole blob");
            let mut by_children = Vec::new();
            collect_children(tree.root(), &mut by_children);
            let by_nodes: Vec<Node<'_>> = tree.nodes().collect();
            for node in by_children.into_iter().chain(by_nodes) {
                let filled = Ancestry::new(&tree).fill_from_links(&node);
                assert_eq!(filled, (2..=3).contains(&node.depth), "{node:?}");
                two += usize::from(node.depth == 2);
                three += usize::from(node.depth == 3);
            }
        }
        assert!(two > 0 && three > 0);
    }

    #[test]
    fn a_link_names_the_parent_the_walk_finds() {
        for bytes in blobs() {
            let tree = DeviceTreeBlob::from_bytes(&bytes).expect("a whole blob");
            let mut by_children = Vec::new();
            collect_children(tree.root(), &mut by_children);
            let by_nodes: Vec<Node<'_>> = tree.nodes().collect();
            // The root is never a child; `children()` carries a link at every depth, and `nodes()`
            // carries one at depth two and three only.
            for (index, node) in by_children.iter().chain(&by_nodes).enumerate() {
                let from_nodes = index >= by_children.len();
                let mut walked = Ancestry::new(&tree);
                assert_eq!(walked.walk_from_root(node), Ok(true));
                let expected = (node.depth >= 2 && (!from_nodes || node.depth <= 3))
                    .then(|| walked.begin_at[node.depth - 1]);
                assert_eq!(node.parent_begin_at, expected, "{node:?}");
            }
            // A node read back from the ancestry knows its parent too.
            for node in &by_nodes {
                let mut ancestry = Ancestry::new(&tree);
                assert_eq!(ancestry.walk_from_root(node), Ok(true));
                for depth in 2..node.depth {
                    let ancestor = ancestry.node(depth).expect("an ancestor's begin token");
                    assert_eq!(
                        ancestor.parent_begin_at,
                        Some(ancestry.begin_at[depth - 1]),
                        "{ancestor:?}"
                    );
                    let filled = Ancestry::new(&tree).fill_from_links(&ancestor);
                    assert_eq!(filled, depth <= 3, "{ancestor:?}");
                }
            }
        }
    }

    #[test]
    fn a_node_of_another_tree_is_not_filled() {
        for bytes in blobs() {
            let copy = bytes.clone();
            let tree = DeviceTreeBlob::from_bytes(&bytes).expect("a whole blob");
            let other = DeviceTreeBlob::from_bytes(&copy).expect("a whole blob");
            for node in other.nodes() {
                let mut ancestry = Ancestry::new(&tree);
                assert!(!ancestry.fill_from_links(&node), "{node:?}");
                assert_eq!(ancestry.begin_at, [0; DEPTH_SLOTS]);
                // The walk names a node by where its contents start, so a copy at the same offsets
                // is met; the shortcut changes nothing about that.
                let mut walked = Ancestry::new(&tree);
                assert_eq!(ancestry.walk_to(&node), walked.walk_from_root(&node));
            }
        }
    }
}
