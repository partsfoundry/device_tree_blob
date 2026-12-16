//! The iterators the region lookups return.
//!
//! Each region lookup hands out its regions one at a time, so a caller needs no count in advance
//! and no output array, and one that wants the first region only reads the first region. Each item
//! is the region or the refusal of the value it was read from, so a malformed value is met where it
//! lies, as [`PciRanges`](crate::PciRanges) hands out the entries of a PCI host bridge's `ranges`.
//! A refusal is the last item.

use crate::{
    BusRegion, DeviceTreeBlob, Error, ErrorKind, FromPair, MAXIMUM_CELLS, Node, OpenCounts,
    RESERVATION_ENTRY_BYTES, Region, Token, Tokens, ancestry::Ancestry, cells, names_node,
};
use core::marker::PhantomData;

/// The (address, size) pairs of one `reg` value not yet handed out.
///
/// A zero-size pair is skipped, as every lookup of the crate skips one. A refusal ends the walk,
/// so a malformed pair is never skipped and nothing after it is read.
#[derive(Clone, Debug)]
pub(crate) struct RegionPairs<'a, R> {
    /// The pairs not yet decoded; empty once the walk has ended.
    rest: &'a [u8],
    /// Where `rest` starts in the blob.
    rest_at: usize,
    /// How many bytes one address takes.
    start_size_bytes: usize,
    /// The length of one (address, size) pair.
    pair_size_bytes: usize,
    marker: PhantomData<R>,
}

impl<'a, R: FromPair> RegionPairs<'a, R> {
    /// The pairs of `value`, a `reg` value at `value_at` in the blob, under the cell counts.
    ///
    /// A count above [`MAXIMUM_CELLS`], or a value that is not a whole number of pairs, is
    /// [`ErrorKind::BadValue`] at `value_at`. Counts of zero make no pair at all, so the value
    /// yields no region and no error.
    pub(crate) fn new(
        value: &'a [u8],
        value_at: usize,
        bus_address_cells: u32,
        bus_size_cells: u32,
    ) -> Result<Self, Error> {
        if bus_address_cells > MAXIMUM_CELLS || bus_size_cells > MAXIMUM_CELLS {
            return Err(Error::new(ErrorKind::BadValue, value_at));
        }
        // At most four cells each, so neither product nor the sum can overflow.
        let start_size_bytes = bus_address_cells as usize * 4;
        let pair_size_bytes = start_size_bytes + bus_size_cells as usize * 4;
        if pair_size_bytes != 0 && !value.len().is_multiple_of(pair_size_bytes) {
            return Err(Error::new(ErrorKind::BadValue, value_at));
        }
        Ok(RegionPairs {
            rest: if pair_size_bytes == 0 { &[] } else { value },
            rest_at: value_at,
            start_size_bytes,
            pair_size_bytes,
            marker: PhantomData,
        })
    }
}

impl<'a, R: FromPair> RegionPairs<'a, R> {
    /// The next region or refusal, beside the offset of the pair it was read from; `None` at the
    /// end. The offset is what the proof of this decoder holds to the value's bounds.
    pub(crate) fn step(&mut self) -> Option<(Result<R, Error>, usize)> {
        while !self.rest.is_empty() {
            let pair_at = self.rest_at;
            // `new` checked the value is a whole number of pairs, so one is here.
            let (pair, rest) = self.rest.split_at(self.pair_size_bytes);
            let (start, size) = pair.split_at(self.start_size_bytes);
            self.rest = rest;
            // The value lies inside the blob, so this cannot wrap.
            self.rest_at += self.pair_size_bytes;
            let start = match cells(start) {
                Ok(start) => start,
                Err(kind) => return Some(self.end(Error::new(kind, pair_at), pair_at)),
            };
            let size = match cells(size) {
                Ok(size) => size,
                Err(kind) => return Some(self.end(Error::new(kind, pair_at), pair_at)),
            };
            // A zero-size region is legal and useless. Skip it rather than hand the allocator an
            // empty range to reason about.
            if size == 0 {
                continue;
            }
            // A region that runs past the top of the address space is not a region. Refused
            // rather than skipped, because a zero-size entry is a *legal* thing firmware writes
            // and this is not: see `ErrorKind::RegionOverflow`.
            if start.checked_add(size).is_none() {
                let error = Error::new(ErrorKind::RegionOverflow, pair_at);
                return Some(self.end(error, pair_at));
            }
            return Some((Ok(R::from_pair(start, size)), pair_at));
        }
        None
    }
}

impl<'a, R: FromPair> RegionPairs<'a, R> {
    /// `error` as the pair walk's last item, with the walk ended.
    fn end(&mut self, error: Error, pair_at: usize) -> (Result<R, Error>, usize) {
        self.rest = &[];
        (Err(error), pair_at)
    }
}

/// The next item of the `reg` value being handed out, if there is one. A refusal ends the whole
/// walk, not just the value: `done` is set, so a caller that skips the `Err` meets no later region
/// as though the refused one had never been there.
fn next_pair<R: FromPair>(
    pairs: &mut Option<RegionPairs<'_, R>>,
    done: &mut bool,
) -> Option<Result<R, Error>> {
    let item = pairs.as_mut()?.step().map(|(item, _)| item);
    match item {
        Some(Ok(_)) => {}
        Some(Err(_)) => {
            *pairs = None;
            *done = true;
        }
        None => *pairs = None,
    }
    item
}

/// The memory reservation block, one region at a time;
/// [`DeviceTreeBlob::memory_reservations`].
///
/// The list ends at the all-zero entry that terminates it, which yields no region. A wrapping
/// entry was already refused by [`DeviceTreeBlob::from_bytes`](crate::DeviceTreeBlob::from_bytes),
/// so the walk of an accepted tree yields regions alone.
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct MemoryReservations<'a> {
    tree: DeviceTreeBlob<'a>,
    /// Where the next entry starts.
    at: usize,
    done: bool,
}

impl<'a> MemoryReservations<'a> {
    pub(crate) fn new(tree: DeviceTreeBlob<'a>) -> Self {
        Self {
            tree,
            at: tree.reservations_offset,
            done: false,
        }
    }
}

impl Iterator for MemoryReservations<'_> {
    type Item = Result<Region, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let at = self.at;
        match self.tree.reservation(at) {
            Ok(Some(region)) => {
                self.at += RESERVATION_ENTRY_BYTES;
                Some(Ok(region))
            }
            // The all-zero entry ends the list. `from_bytes` already refused a wrapping entry and
            // found that terminator, so a refusal here cannot happen.
            Ok(None) | Err(_) => {
                self.done = true;
                None
            }
        }
    }
}

impl core::iter::FusedIterator for MemoryReservations<'_> {}

/// Every memory node's `reg`, one region at a time; [`DeviceTreeBlob::memory_regions`].
///
/// A memory node is a child of the root named `memory` or `memory@<address>`, or one that says
/// `device_type = "memory"`, and is not disabled. Its `reg` is read with the root's cell counts.
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct MemoryRegions<'a> {
    /// The token walk; `None` once it has ended.
    tokens: Option<Tokens<'a>>,
    counts: OpenCounts,
    /// The regions of the memory node that closed last, not yet handed out.
    pairs: Option<RegionPairs<'a, Region>>,
    /// What the depth-2 node now open has said so far.
    named_memory: bool,
    typed_memory: bool,
    available: bool,
    register_value: Option<&'a [u8]>,
    done: bool,
}

impl<'a> MemoryRegions<'a> {
    pub(crate) fn new(tree: &DeviceTreeBlob<'a>) -> Self {
        Self {
            tokens: Some(tree.tokens()),
            counts: OpenCounts::new(tree.missing_cell_counts),
            pairs: None,
            named_memory: false,
            typed_memory: false,
            available: true,
            register_value: None,
            done: false,
        }
    }
}

impl Iterator for MemoryRegions<'_> {
    type Item = Result<Region, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        loop {
            if let Some(item) = next_pair(&mut self.pairs, &mut self.done) {
                return Some(item);
            }
            let Some(tokens) = self.tokens.as_mut() else {
                self.done = true;
                return None;
            };
            let Ok(step) = tokens.step() else {
                // `from_bytes` walked the same tokens, so this cannot happen; one would end it.
                self.done = true;
                return None;
            };
            let Some((depth, token)) = step else {
                self.done = true;
                return None;
            };
            match token {
                Token::BeginNode { name } => {
                    self.counts.begin(depth, tokens.token_at);
                    if depth == 2 {
                        self.named_memory = names_node(b"memory", name);
                        self.typed_memory = false;
                        self.available = true;
                        self.register_value = None;
                    }
                }
                Token::EndNode => {
                    if depth == 2
                        && (self.named_memory || self.typed_memory)
                        && self.available
                        && let Some(value) = self.register_value
                    {
                        let value_at = tokens.tree.offset_of(value);
                        let (bus_address_cells, bus_size_cells) =
                            match self.counts.for_children_of(1) {
                                Ok(counts) => counts,
                                Err(error) => {
                                    self.done = true;
                                    return Some(Err(error));
                                }
                            };
                        let pairs = match RegionPairs::new(
                            value,
                            value_at,
                            bus_address_cells,
                            bus_size_cells,
                        ) {
                            Ok(pairs) => pairs,
                            Err(error) => {
                                self.done = true;
                                return Some(Err(error));
                            }
                        };
                        self.pairs = Some(pairs);
                    }
                }
                Token::Property { name, value, .. } => {
                    // A node's properties precede its children, so by the time a memory node
                    // closes the root's counts are known.
                    self.counts.property(depth, name, value);
                    if depth == 2 {
                        if name.is(b"reg") {
                            self.register_value = Some(value);
                        } else if name.is(b"device_type") {
                            self.typed_memory = value == b"memory\0";
                        } else if name.is(b"status") {
                            self.available = value == b"okay\0" || value == b"ok\0";
                        }
                    }
                }
            }
        }
    }
}

impl core::iter::FusedIterator for MemoryRegions<'_> {}

/// The regions of the first node below the root that a name matches, one at a time;
/// [`DeviceTreeBlob::node_register_regions`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct NodeRegisterRegions<'a, 'c> {
    tokens: Option<Tokens<'a>>,
    counts: OpenCounts,
    /// The name asked for, as [`names_node`] matches one.
    node: &'c [u8],
    /// The depth of the node matched, once one is.
    target_at: Option<usize>,
    pairs: Option<RegionPairs<'a, BusRegion>>,
    done: bool,
}

impl<'a, 'c> NodeRegisterRegions<'a, 'c> {
    pub(crate) fn new(tree: &DeviceTreeBlob<'a>, node: &'c [u8]) -> Self {
        Self {
            tokens: Some(tree.tokens()),
            counts: OpenCounts::new(tree.missing_cell_counts),
            node,
            target_at: None,
            pairs: None,
            done: false,
        }
    }
}

impl Iterator for NodeRegisterRegions<'_, '_> {
    type Item = Result<BusRegion, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        loop {
            if let Some(item) = next_pair(&mut self.pairs, &mut self.done) {
                return Some(item);
            }
            let Some(tokens) = self.tokens.as_mut() else {
                self.done = true;
                return None;
            };
            let Ok(step) = tokens.step() else {
                // `from_bytes` walked the same tokens, so this cannot happen; one would end it.
                self.done = true;
                return None;
            };
            let Some((depth, token)) = step else {
                self.done = true;
                return None;
            };
            match token {
                Token::BeginNode { name } => {
                    // A node's properties, its counts among them, come before its children.
                    self.counts.begin(depth, tokens.token_at);
                    if depth >= 2 && self.target_at.is_none() && names_node(self.node, name) {
                        self.target_at = Some(depth);
                    }
                }
                Token::EndNode => {
                    // The whole first match has been walked: no `reg`, or its regions were handed
                    // out. A later node's `reg` is not a substitute.
                    if self.target_at == Some(depth) {
                        self.done = true;
                        return None;
                    }
                }
                Token::Property { name, value, .. } => {
                    self.counts.property(depth, name, value);
                    if self.target_at == Some(depth) && name.is(b"reg") {
                        // A node's own `reg` uses its parent's cells, one level up.
                        let value_at = tokens.tree.offset_of(value);
                        let (bus_address_cells, size_cells) =
                            match self.counts.for_children_of(depth - 1) {
                                Ok(counts) => counts,
                                Err(error) => {
                                    self.done = true;
                                    return Some(Err(error));
                                }
                            };
                        let pairs = match RegionPairs::new(
                            value,
                            value_at,
                            bus_address_cells,
                            size_cells,
                        ) {
                            Ok(pairs) => pairs,
                            Err(error) => {
                                self.done = true;
                                return Some(Err(error));
                            }
                        };
                        self.pairs = Some(pairs);
                    }
                }
            }
        }
    }
}

impl core::iter::FusedIterator for NodeRegisterRegions<'_, '_> {}

/// The children of `/reserved-memory`, one region at a time;
/// [`DeviceTreeBlob::reserved_memory_regions`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct ReservedMemoryRegions<'a> {
    tokens: Option<Tokens<'a>>,
    counts: OpenCounts,
    pairs: Option<RegionPairs<'a, Region>>,
    /// Whether the depth-2 node now open is `/reserved-memory`.
    in_reserved_memory: bool,
    done: bool,
}

impl<'a> ReservedMemoryRegions<'a> {
    pub(crate) fn new(tree: &DeviceTreeBlob<'a>) -> Self {
        Self {
            tokens: Some(tree.tokens()),
            counts: OpenCounts::new(tree.missing_cell_counts),
            pairs: None,
            in_reserved_memory: false,
            done: false,
        }
    }
}

impl Iterator for ReservedMemoryRegions<'_> {
    type Item = Result<Region, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        loop {
            if let Some(item) = next_pair(&mut self.pairs, &mut self.done) {
                return Some(item);
            }
            let Some(tokens) = self.tokens.as_mut() else {
                self.done = true;
                return None;
            };
            let Ok(step) = tokens.step() else {
                // `from_bytes` walked the same tokens, so this cannot happen; one would end it.
                self.done = true;
                return None;
            };
            let Some((depth, token)) = step else {
                self.done = true;
                return None;
            };
            match token {
                Token::BeginNode { name } => {
                    self.counts.begin(depth, tokens.token_at);
                    if depth == 2 && name == b"reserved-memory" {
                        self.in_reserved_memory = true;
                    }
                }
                Token::EndNode => {
                    if depth == 2 && self.in_reserved_memory {
                        // Walked the whole `/reserved-memory` node; nothing more to find.
                        self.done = true;
                        return None;
                    }
                }
                Token::Property { name, value, .. } => {
                    self.counts.property(depth, name, value);
                    if depth == 3 && self.in_reserved_memory && name.is(b"reg") {
                        // `/reserved-memory`'s own counts, or the defaults where the root agrees.
                        let value_at = tokens.tree.offset_of(value);
                        let (bus_address_cells, bus_size_cells) =
                            match self.counts.for_children_of(2) {
                                Ok(counts) => counts,
                                Err(error) => {
                                    self.done = true;
                                    return Some(Err(error));
                                }
                            };
                        let pairs = match RegionPairs::new(
                            value,
                            value_at,
                            bus_address_cells,
                            bus_size_cells,
                        ) {
                            Ok(pairs) => pairs,
                            Err(error) => {
                                self.done = true;
                                return Some(Err(error));
                            }
                        };
                        self.pairs = Some(pairs);
                    }
                }
            }
        }
    }
}

impl core::iter::FusedIterator for ReservedMemoryRegions<'_> {}

/// The `reg` of a node in hand, one region at a time; [`Node::register_regions`].
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct RegisterRegions<'a> {
    /// The node whose `reg` is not read yet.
    node: Option<Node<'a>>,
    pairs: Option<RegionPairs<'a, BusRegion>>,
    done: bool,
}

impl<'a> RegisterRegions<'a> {
    pub(crate) fn new(node: &Node<'a>) -> Self {
        Self {
            node: Some(*node),
            pairs: None,
            done: false,
        }
    }
}

impl Iterator for RegisterRegions<'_> {
    type Item = Result<BusRegion, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if let Some(node) = self.node.take() {
            // The root sits on no bus, and a node with no `reg` has no region.
            if node.depth < 2 {
                self.done = true;
                return None;
            }
            let Some(value) = node.property_bytes(b"reg") else {
                self.done = true;
                return None;
            };
            let mut ancestry = Ancestry::new(&node.tree);
            if let Err(error) = node.walk_ancestry(&mut ancestry) {
                self.done = true;
                return Some(Err(error));
            }
            let (bus_address_cells, size_cells) = match ancestry.for_children_of(node.depth - 1) {
                Ok(counts) => counts,
                Err(error) => {
                    self.done = true;
                    return Some(Err(error));
                }
            };
            let pairs = match RegionPairs::new(
                value,
                node.tree.offset_of(value),
                bus_address_cells,
                size_cells,
            ) {
                Ok(pairs) => pairs,
                Err(error) => {
                    self.done = true;
                    return Some(Err(error));
                }
            };
            self.pairs = Some(pairs);
        }
        next_pair(&mut self.pairs, &mut self.done)
    }
}

impl core::iter::FusedIterator for RegisterRegions<'_> {}
