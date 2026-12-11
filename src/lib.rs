//! A minimal flattened device tree (FDT) parser: bytes in, regions and property values out.
//!
//! The blob is the machine describing itself (where RAM, the serial port and the interrupt
//! controller are, how many CPUs exist), handed over by firmware: a bootloader, a Unified Extensible Firmware Interface (UEFI) loader or
//! QEMU. Every integer in it is big-endian, so every read goes through `be32` or `be64`. The blob
//! is untrusted input: every offset is checked, every walk is bounded, and a malformed blob is an
//! [`Error`] rather than a panic. The crate is pure logic with no target code, so its tests run on
//! the host against trees dumped from QEMU's `virt` machines and against hand-built hostile blobs.
//!
//! The format is the flattened one that chapter 5 of the Devicetree Specification (release 0.4)
//! defines, and the one libfdt reads.
//!
//! # Examples
//!
//! Parse a blob once, then ask it questions. QEMU's riscv64 `virt` machine, as the crate's test
//! fixture holds it:
//!
//! ```
//! use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob, Region};
//!
//! let blob = include_bytes!(concat!(
//!     env!("CARGO_MANIFEST_DIR"),
//!     "/tests/fixtures/qemu-riscv64-virt.dtb"
//! ));
//! let tree = DeviceTreeBlob::from_bytes(blob)?;
//!
//! let mut ram = [Region::default(); 4];
//! let banks = tree.memory_regions(&mut ram)?;
//! assert_eq!(&ram[..banks], [Region::new(0x8000_0000, 0x800_0000)]);
//!
//! // A device found by what it is, whatever this machine calls its node. Its `reg` is an address
//! // on the bus it sits on, translated to a physical one through every `ranges` above it.
//! let serial = tree.find_compatible("ns16550a").expect("QEMU's UART");
//! let mut uart = [BusRegion::default(); 1];
//! let found = serial.register_regions(&mut uart)?;
//! assert_eq!(&uart[..found], [BusRegion::new(BusAddress::new(0x1000_0000), 0x100)]);
//! assert_eq!(serial.translate_to_root(uart[0])?, Region::new(0x1000_0000, 0x100));
//! # Ok::<(), device_tree_blob::Error>(())
//! ```

#![no_std]

/// A contiguous span of the root's address space, the processor's physical one: an address and a
/// length in bytes.
///
/// The memory and reservation lookups, [`DeviceTreeBlob::initial_ramdisk`] and
/// [`Node::translate_to_root`] hand these out. A register lookup hands out a [`BusRegion`].
///
/// Ordered by `start`, then by `size_bytes`, so a sorted memory map lists its regions by address.
///
/// The fields are private and read through [`start`](Self::start) and
/// [`size_bytes`](Self::size_bytes), so a later check on a decoded value, or a later field (the
/// node a region came from, say), breaks no caller. Build one with [`Region::new`] or
/// [`Region::default`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Region {
    start: u64,
    size_bytes: u64,
}

impl Region {
    /// A region of `size_bytes` bytes from `start`.
    ///
    /// A caller outside the crate builds one here, or takes [`Region::default`] (zero bytes at address zero) to fill an output array. Nothing is checked:
    /// a region whose end wraps is representable, and [`end`](Self::end) saturates for it.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::Region;
    ///
    /// let uart = Region::new(0x1000_0000, 0x100);
    /// assert_eq!(uart.end(), 0x1000_0100);
    /// let mut out = [Region::default(); 8];
    /// out[0] = uart;
    /// ```
    #[must_use]
    pub const fn new(start: u64, size_bytes: u64) -> Self {
        Region { start, size_bytes }
    }

    /// The address of the first byte.
    pub const fn start(&self) -> u64 {
        self.start
    }

    /// Length in bytes.
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// One past the last byte, **saturating**.
    ///
    /// Saturating because anyone can build one with [`Region::new`] whose
    /// `start + size_bytes` wraps, and a caller placing an allocator over every RAM region may call this
    /// before it can report a failure; a plain add would panic there under overflow checks
    /// (regression in `tests/hostile.rs`). A saturated end is still wrong, so the parser refuses a
    /// wrapping region with [`ErrorKind::RegionOverflow`]; this is the backstop, not the check.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::Region;
    ///
    /// assert_eq!(Region::new(0x1000, 0x100).end(), 0x1100);
    /// assert_eq!(Region::new(u64::MAX, 2).end(), u64::MAX);
    /// ```
    pub const fn end(&self) -> u64 {
        self.start.saturating_add(self.size_bytes)
    }
}

mod ancestry;
mod bus_address;
mod cell_counts;
mod error;
mod read_options;

use bus_address::FromPair;
pub use bus_address::{BusAddress, BusRegion};
pub use cell_counts::MissingCellCounts;
use cell_counts::OpenCounts;
use error::AtOffset;
pub use error::{Error, ErrorKind};
pub use read_options::ReadOptions;

// Structure-block tokens.
const FDT_BEGIN_NODE: u32 = 0x1;
const FDT_END_NODE: u32 = 0x2;
const FDT_PROP: u32 = 0x3;
const FDT_NOP: u32 = 0x4;
const FDT_END: u32 = 0x9;

const MAGIC: u32 = 0xd00d_feed;
const HEADER_BYTES: usize = 40;
/// The header version this parser reads, and the oldest it accepts.
const VERSION: u32 = 17;
/// One memory reservation entry: a 64-bit address and a 64-bit size.
const RESERVATION_ENTRY_BYTES: usize = 16;

/// The largest `totalsize` [`DeviceTreeBlob::from_pointer`] will believe, 2 MiB.
///
/// `from_pointer` trusts the header's length before anything is validated, and the magic says only
/// that the pointer is at a blob. Without this ceiling a `totalsize` of `0xffff_ffff` becomes a
/// 4 GiB slice read past the end of RAM, a fault on the boot path before any handler can say why.
/// The specification states no maximum, so 2 MiB is this crate's own choice; QEMU's `virt` blobs are
/// under 64 KiB.
#[doc(alias = "MAX_FDT_SIZE")]
#[doc(alias = "totalsize")]
pub const MAXIMUM_TOTAL_SIZE_BYTES: usize = 2 * 1024 * 1024;

/// The most cells a `#address-cells` or `#size-cells` declaration may give a `reg` value, as
/// libfdt's `FDT_MAX_NCELLS`. A `reg` read under a larger count is [`ErrorKind::BadValue`].
#[doc(alias = "FDT_MAX_NCELLS")]
pub const MAXIMUM_CELLS: u32 = 4;

/// How deeply the structure block may nest, the root counting as depth 1. The specification states
/// no maximum, so 64 is this crate's own choice.
///
/// A lookup keeps a few words per open node on the caller's stack, so the nesting has a bound. A
/// tree nested deeper is refused with [`ErrorKind::TooDeep`] by every lookup alike, rather than read by
/// some and not others. Real trees nest well under ten deep.
pub const MAXIMUM_DEPTH: usize = 64;

fn be32(bytes: &[u8], at: usize) -> Result<u32, ErrorKind> {
    // `at + 4` is a checked add, not a bare one: `at` comes straight out of the (untrusted) blob,
    // and a near-`usize::MAX` offset would otherwise panic on the overflow before `get` ever runs.
    // Proved total in the verification module.
    let end = at.checked_add(4).ok_or(ErrorKind::Truncated)?;
    let slice = bytes.get(at..end).ok_or(ErrorKind::Truncated)?;
    Ok(u32::from_be_bytes(slice.try_into().unwrap()))
}

fn be64(bytes: &[u8], at: usize) -> Result<u64, ErrorKind> {
    let end = at.checked_add(8).ok_or(ErrorKind::Truncated)?;
    let slice = bytes.get(at..end).ok_or(ErrorKind::Truncated)?;
    Ok(u64::from_be_bytes(slice.try_into().unwrap()))
}

/// A header field: the big-endian word at `at`, refused at its own offset.
fn header_field(bytes: &[u8], at: usize) -> Result<u32, Error> {
    be32(bytes, at).at_offset(at)
}

/// A parsed, borrowed device tree blob.
///
/// Each lookup walks the structure block from its first token, so a lookup costs one pass over the
/// tree and holds nothing between calls. Every walk refuses the same faults when it reaches them:
/// a tree whose nesting does not balance ([`ErrorKind::BadStructure`]), one nested deeper than
/// [`MAXIMUM_DEPTH`] ([`ErrorKind::TooDeep`]), and a structure block that ends before its end token
/// ([`ErrorKind::Truncated`]). A lookup that finds its answer first returns it without walking on.
///
/// The tree is `Copy`: it is a borrow of the blob and a few offsets, so two consumers can each hold
/// one. Its `Debug` prints the total size and the block offsets, never the blob's bytes.
#[derive(Clone, Copy)]
pub struct DeviceTreeBlob<'a> {
    bytes: &'a [u8],
    /// The structure block alone, as the prefix of the blob that ends where the block does, so an
    /// offset into it is an offset into the blob and a read past the block is a read past the end.
    structure: &'a [u8],
    structure_offset: usize,
    strings_offset: usize,
    /// The strings block alone, `size_dt_strings` bytes from `off_dt_strings`. A property's name is
    /// found inside it and must end inside it, as libfdt's `fdt_get_string` reads one.
    strings: &'a [u8],
    reservations_offset: usize,
    /// The root node: its name, and where its contents start in the structure block. `from_bytes`
    /// finds it in its walk.
    root_name: &'a [u8],
    root_at: usize,
    /// How a node that declares no cell counts gives its children theirs.
    missing_cell_counts: MissingCellCounts,
}

impl core::fmt::Debug for DeviceTreeBlob<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("DeviceTreeBlob")
            .field("total_size_bytes", &self.bytes.len())
            .field("structure_offset", &self.structure_offset)
            .field(
                "structure_size",
                &self.structure.len().saturating_sub(self.structure_offset),
            )
            .field("strings_offset", &self.strings_offset)
            .field("strings_size", &self.strings.len())
            .field("reservations_offset", &self.reservations_offset)
            .field("missing_cell_counts", &self.missing_cell_counts)
            .finish()
    }
}

impl<'a> DeviceTreeBlob<'a> {
    /// Parse the blob at `pointer`, whose length the blob's own header gives.
    ///
    /// Reads the first 8 bytes alone, the magic and `totalsize`, and builds a slice over the
    /// whole blob only once the magic matches and the size is at most
    /// [`MAXIMUM_TOTAL_SIZE_BYTES`]. Every read is byte-wise, so `pointer` needs no alignment.
    ///
    /// # Safety
    ///
    /// `pointer` must point at a device tree blob, and for the whole of `'a`:
    ///
    /// - the blob's first 8 bytes, and then the `totalsize` bytes its header declares (at most
    ///   [`MAXIMUM_TOTAL_SIZE_BYTES`]), must be readable memory, one allocation or mapping from
    ///   `pointer` on;
    /// - nothing may write to those bytes, neither this program nor a device nor other firmware,
    ///   since the tree hands out `&'a [u8]` borrows of them.
    ///
    /// The 8 bytes are read before anything is validated, which is the one leap of faith: a wrong
    /// pointer almost certainly fails the magic check that follows, but an unreadable one faults.
    ///
    /// # Errors
    ///
    /// Those of [`from_bytes`](Self::from_bytes), and [`ErrorKind::TooLarge`] when the header's
    /// `totalsize` is above [`MAXIMUM_TOTAL_SIZE_BYTES`].
    ///
    /// # Examples
    ///
    /// A blob in this program's own memory stands in for the one firmware hands over:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob: &'static [u8] = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// // SAFETY: `blob` is a whole device tree blob, readable and never written for the whole program.
    /// let tree = unsafe { DeviceTreeBlob::from_pointer(blob.as_ptr()) }?;
    /// assert_eq!(tree.total_size_bytes(), blob.len());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "from_ptr")]
    pub unsafe fn from_pointer(pointer: *const u8) -> Result<Self, Error> {
        // Read just enough to learn how long the thing claims to be.
        // SAFETY: the caller's contract is that `pointer` points at a blob valid for `'a`. This reads only the magic and the size, the deliberate leap of faith the magic check on the next line exists to catch.
        let header = unsafe { core::slice::from_raw_parts(pointer, 8) };
        let magic = header_field(header, 0)?;
        if magic != MAGIC {
            return Err(Error::new(ErrorKind::BadMagic { found: magic }, 0));
        }
        let total = header_field(header, 4)? as usize;
        if total > MAXIMUM_TOTAL_SIZE_BYTES {
            return Err(Error::new(
                ErrorKind::TooLarge {
                    total_size_bytes: total,
                },
                4,
            ));
        }

        // SAFETY: the magic checked out, so `pointer` really is a blob, and `total` is the length it
        // declares for itself, now bounded by `MAXIMUM_TOTAL_SIZE_BYTES`; the caller's contract covers the
        // whole of it for `'a`.
        let bytes = unsafe { core::slice::from_raw_parts(pointer, total) };
        Self::from_bytes(bytes)
    }

    /// Parse a blob already in hand as a safe slice. [`from_pointer`](Self::from_pointer) builds
    /// one once it has trusted the header, and calls this.
    ///
    /// A `bytes` longer than the header's `totalsize` is accepted and trimmed to it, so a blob
    /// read into a larger buffer parses as itself. [`MAXIMUM_TOTAL_SIZE_BYTES`] bounds
    /// [`from_pointer`](Self::from_pointer) only: a slice in hand is already as long as it is.
    ///
    /// It checks the header at least as strictly as libfdt's `fdt_check_header`, though it does not
    /// read `boot_cpuid_phys`, then walks the memory reservation block and the whole structure
    /// block once, so a tree it returns is whole: a later lookup meets only tokens, names and
    /// nesting this walk accepted, and fails, if at all, on the shape of a value it reads or a full
    /// output slice.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadMagic`] when the first word is not `0xd00dfeed`.
    /// - [`ErrorKind::UnsupportedVersion`] for a version this parser does not read, and
    ///   [`ErrorKind::BadLayout`] for a block inside the header, off its alignment, out of the
    ///   specification's order (section 5.1) or overlapping another.
    /// - [`ErrorKind::Truncated`] when the header, a block or a value runs past the blob, or the
    ///   structure block ends before its `FDT_END`; [`ErrorKind::BadToken`] for a token the
    ///   specification does not define; [`ErrorKind::BadValue`] for a name with no terminating zero
    ///   byte; [`ErrorKind::TooDeep`] for nesting deeper than [`MAXIMUM_DEPTH`].
    /// - [`ErrorKind::BadStructure`] for nesting that does not balance, no root node or a second one, a
    ///   property outside every node, or a property after its node's first child.
    /// - [`ErrorKind::RegionOverflow`] for a reservation entry that wraps the address space.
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
    /// assert_eq!(tree.total_size_bytes(), blob.len());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::from_bytes_with_options(bytes, ReadOptions::default())
    }

    /// Check and borrow a device tree blob, as [`from_bytes`](Self::from_bytes) does, reading it
    /// with `options`: a node that declares no `#address-cells` or `#size-cells` is read as
    /// [`ReadOptions::missing_cell_counts`] says. The table on [`MissingCellCounts`] shows which
    /// systems read a tree which way.
    ///
    /// # Errors
    ///
    /// Those of [`from_bytes`](Self::from_bytes); the options are used only by later lookups.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, MissingCellCounts, ReadOptions};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// // Read silent nodes as Linux does.
    /// let options = ReadOptions::default().missing_cell_counts(MissingCellCounts::Inherited);
    /// let tree = DeviceTreeBlob::from_bytes_with_options(blob, options)?;
    /// assert_eq!(tree.total_size_bytes(), blob.len());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn from_bytes_with_options(bytes: &'a [u8], options: ReadOptions) -> Result<Self, Error> {
        let mut tree = Self::from_header(bytes)?;
        tree.missing_cell_counts = options.missing_cell_counts;
        tree.check_reservations()?;
        (tree.root_name, tree.root_at) = tree.check_structure()?;
        Ok(tree)
    }

    /// The header checks of [`from_bytes`](Self::from_bytes), without its walks over the
    /// reservation and structure blocks: a tree whose blocks lie inside the blob, after the header,
    /// aligned and in the specification's order, and nothing more.
    fn from_header(bytes: &'a [u8]) -> Result<Self, Error> {
        let magic = header_field(bytes, 0)?;
        if magic != MAGIC {
            return Err(Error::new(ErrorKind::BadMagic { found: magic }, 0));
        }

        let total = header_field(bytes, 4)? as usize;
        if bytes.len() < total || total < HEADER_BYTES {
            return Err(Error::new(ErrorKind::Truncated, 4));
        }

        // This parser reads version 17, which is everything made since about 2005. The
        // `last_compatible_version` field is the blob telling us the oldest reader it is still
        // compatible with, and a blob is never older than that reader.
        let version = header_field(bytes, 20)?;
        let last_compatible_version = header_field(bytes, 24)?;
        let unsupported = ErrorKind::UnsupportedVersion {
            version,
            last_compatible_version,
        };
        if last_compatible_version > VERSION {
            return Err(Error::new(unsupported, 24));
        }
        if version < VERSION || version < last_compatible_version {
            return Err(Error::new(unsupported, 20));
        }

        let structure_start = header_field(bytes, 8)? as usize;
        let strings_offset = header_field(bytes, 12)? as usize;
        let reservations_offset = header_field(bytes, 16)? as usize;

        // The blocks follow the header in the specification's order (section 5.1): the
        // reservation block on an 8-byte boundary, then the structure block on a 4-byte one, then
        // the strings block, none overlapping the next. The reservation block holds at least its
        // all-zero terminator, so the structure block starts 16 bytes after it or later. Each
        // fault is refused at the field that places the block it misplaces.
        if reservations_offset < HEADER_BYTES || !reservations_offset.is_multiple_of(8) {
            return Err(Error::new(ErrorKind::BadLayout, 16));
        }
        if !structure_start.is_multiple_of(4)
            || structure_start < reservations_offset.saturating_add(RESERVATION_ENTRY_BYTES)
        {
            return Err(Error::new(ErrorKind::BadLayout, 8));
        }

        // Where the structure block ends: `size_dt_struct` bytes on. A walk that reaches this end
        // without `FDT_END` is truncated; without the bound it would read the strings block as
        // tokens. A block that ends outside the blob is refused at the size field.
        let structure_end = structure_start
            .checked_add(header_field(bytes, 36)? as usize)
            .filter(|&end| end <= total)
            .ok_or(Error::new(ErrorKind::Truncated, 36))?;
        if strings_offset < structure_end {
            return Err(Error::new(ErrorKind::BadLayout, 12));
        }

        // The strings block must lie inside the blob, as libfdt's `fdt_check_header` requires.
        // Every property name is looked up inside it and nowhere else. An empty block may start
        // at the blob's end, where a tree with no properties puts it, as libfdt allows; an offset
        // past the end is refused at the field that places the block.
        if strings_offset > total {
            return Err(Error::new(ErrorKind::Truncated, 12));
        }
        let strings_end = strings_offset
            .checked_add(header_field(bytes, 32)? as usize)
            .filter(|&end| end <= total)
            .ok_or(Error::new(ErrorKind::Truncated, 32))?;

        Ok(DeviceTreeBlob {
            structure_offset: structure_start,
            strings_offset,
            // `strings_offset` is at most `strings_end`, which is at most `total`, so this range
            // is inside the blob; it is read with `get` all the same.
            strings: bytes
                .get(strings_offset..strings_end)
                .ok_or(Error::new(ErrorKind::Truncated, 32))?,
            reservations_offset,
            bytes: &bytes[..total],
            structure: &bytes[..structure_end],
            root_name: &[],
            root_at: structure_start,
            missing_cell_counts: MissingCellCounts::Strict,
        })
    }

    /// Walk the memory reservation block to its all-zero terminator, refusing an entry that wraps
    /// ([`ErrorKind::RegionOverflow`]), as [`memory_reservations`](Self::memory_reservations)
    /// would, and a list whose terminator does not end by the start of the structure block
    /// ([`ErrorKind::BadLayout`], at the entry that would cross into it).
    fn check_reservations(&self) -> Result<(), Error> {
        // The block ends before the structure block starts, so the walk stops there whatever the
        // entries read. An entry that would cross into the structure block is refused at the entry.
        let mut at = self.reservations_offset;
        while at.saturating_add(RESERVATION_ENTRY_BYTES) <= self.structure_offset {
            if self.reservation(at)?.is_none() {
                return Ok(());
            }
            at += RESERVATION_ENTRY_BYTES;
        }
        Err(Error::new(ErrorKind::BadLayout, at))
    }

    /// The memory reservation entry at `at`: its region, or `None` for the all-zero entry that
    /// ends the list.
    ///
    /// Refuses an entry whose address or size field runs past the blob ([`ErrorKind::Truncated`],
    /// at that field) and one whose `start + size` wraps ([`ErrorKind::RegionOverflow`], at the
    /// entry). An entry it returns lies inside the blob, so `at + 16` does not wrap.
    fn reservation(&self, at: usize) -> Result<Option<Region>, Error> {
        let start = be64(self.bytes, at).at_offset(at)?;
        // `be64` read 8 bytes at `at` inside the blob, so this cannot wrap.
        let size_at = at + 8;
        let size = be64(self.bytes, size_at).at_offset(size_at)?;
        if start == 0 && size == 0 {
            return Ok(None);
        }
        if start.checked_add(size).is_none() {
            return Err(Error::new(ErrorKind::RegionOverflow, at));
        }
        Ok(Some(Region {
            start,
            size_bytes: size,
        }))
    }

    /// Walk the whole structure block once, so that every later walk over it meets only what this
    /// one accepted.
    ///
    /// Refuses every fault a walk can reach: a token it does not know ([`ErrorKind::BadToken`]), a
    /// block that ends before its end token or a value past the block ([`ErrorKind::Truncated`]), a
    /// node or property name with no terminator ([`ErrorKind::BadValue`]), nesting deeper than
    /// [`MAXIMUM_DEPTH`] ([`ErrorKind::TooDeep`]), and a shape the specification's section 5.4 rules
    /// out ([`ErrorKind::BadStructure`]): nesting that does not balance, no root node or a second one,
    /// a property outside every node, and a property after its node's first child.
    ///
    /// Returns the root node's name and where its contents start.
    fn check_structure(&self) -> Result<(&'a [u8], usize), Error> {
        // Per open node: whether a child has opened inside it, after which no property of its
        // own may follow.
        let mut has_child = [false; DEPTH_SLOTS];
        let mut root = None;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name } => {
                    if depth == 1 {
                        if root.is_some() {
                            return Err(Error::new(ErrorKind::BadStructure, tokens.token_at));
                        }
                        root = Some((name, tokens.at));
                    }
                    has_child[depth - 1] = true;
                    has_child[depth] = false;
                }
                Token::EndNode => {}
                Token::Property { name, .. } => {
                    name.read().at_offset(tokens.token_at)?;
                    if depth == 0 || has_child[depth] {
                        return Err(Error::new(ErrorKind::BadStructure, tokens.token_at));
                    }
                }
            }
        }
        // The walk ended at `FDT_END`, which is where a tree with no root is refused.
        root.ok_or(Error::new(ErrorKind::BadStructure, tokens.token_at))
    }

    /// How many bytes the blob occupies: the header's `totalsize`, which a longer slice given to
    /// [`from_bytes`](Self::from_bytes) is trimmed to.
    ///
    /// The blob usually lies in RAM that the memory nodes describe, so a caller that hands out that
    /// RAM reserves these bytes for as long as it reads the tree, or copies the blob elsewhere first.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Region};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// // The span to keep out of the frame allocator while the tree is still read.
    /// let keep = Region::new(blob.as_ptr() as u64, tree.total_size_bytes() as u64);
    /// assert_eq!(keep.size_bytes(), blob.len() as u64);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn total_size_bytes(&self) -> usize {
        self.bytes.len()
    }

    /// The memory reservation block: regions the bootloader is telling us **not to
    /// touch**, before a single node is parsed.
    ///
    /// This is a separate, deliberately dead-simple structure precisely so that a
    /// kernel can honor it without having to parse anything. QEMU's `virt` leaves it
    /// empty, but a real board's firmware often does not, and a kernel that skips it
    /// will happily allocate over the firmware's own tables.
    ///
    /// An entry whose `start + size` does not fit in 64 bits is [`ErrorKind::RegionOverflow`], as a
    /// `reg` pair of the same shape is. The block lies on an 8-byte boundary between the header and
    /// the structure block, as [`from_bytes`](Self::from_bytes) checked.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BufferTooSmall`] when `out` is full before the list ends. A wrapping entry was already
    /// refused by [`from_bytes`](Self::from_bytes).
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it, reserves nothing here:
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Region};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let mut reserved = [Region::default(); 8];
    /// assert_eq!(tree.memory_reservations(&mut reserved)?, 0);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn memory_reservations(&self, out: &mut [Region]) -> Result<usize, Error> {
        let mut at = self.reservations_offset;
        let mut n = 0;

        // The list is terminated by an all-zero entry.
        while let Some(region) = self.reservation(at)? {
            *out.get_mut(n)
                .ok_or(Error::new(ErrorKind::BufferTooSmall, at))? = region;
            n += 1;
            at += 16;
        }
        Ok(n)
    }

    /// Every memory node's `reg` property: the actual RAM, written into `out`.
    ///
    /// A memory node is a child of the root that is named `memory` or `memory@<address>`, or that
    /// says `device_type = "memory"`, and that the firmware has not disabled: a `status` other than
    /// `"okay"` (or the older `"ok"`) leaves the node out. Its `reg` is decoded with the root's
    /// cell counts; where the root declares none, [`MissingCellCounts`] says how to read it.
    /// Linux's `linux,usable-memory`, which a kexec loader writes to narrow a bank, is not read.
    ///
    /// Returns how many regions it wrote; refuses a full `out` with [`ErrorKind::BufferTooSmall`] and a
    /// wrapping pair with [`ErrorKind::RegionOverflow`].
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Region};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let mut ram = [Region::default(); 4];
    /// let banks = tree.memory_regions(&mut ram)?;
    /// assert_eq!(&ram[..banks], [Region::new(0x8000_0000, 0x800_0000)]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BufferTooSmall`] when `out` is full before the last region.
    /// - [`ErrorKind::RegionOverflow`] for a pair whose `start + size` wraps the address space.
    /// - [`ErrorKind::BadValue`] for a `reg` that is not a whole number of (address, size) pairs, or cell
    ///   counts above [`MAXIMUM_CELLS`], or a cell value wider than 64 bits.
    /// - [`ErrorKind::AmbiguousCellCounts`] at the root's begin token when the root declares no
    ///   `#address-cells` and the mode is [`MissingCellCounts::Strict`].
    pub fn memory_regions(&self, out: &mut [Region]) -> Result<usize, Error> {
        // `reg` is a list of (address, size) pairs, but how many 32-bit cells each of those takes
        // is not fixed. It is declared by #address-cells and #size-cells on the PARENT node, which
        // for a memory node is the root; where the root declares none, the mode decides.
        let mut counts = OpenCounts::new(self.missing_cell_counts);

        let mut found = 0;
        // What the depth-2 node now open has said so far. `device_type` and `status` may follow
        // `reg`, so the node is judged when it closes. Keyed on depth 2: a child of a memory node,
        // which no real tree has, neither adds to nor clears its parent's answer.
        let mut named_memory = false;
        let mut typed_memory = false;
        let mut available = true;
        let mut register_value: Option<&[u8]> = None;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name } => {
                    counts.begin(depth, tokens.token_at);
                    if depth == 2 {
                        named_memory = names_node(b"memory", name);
                        typed_memory = false;
                        available = true;
                        register_value = None;
                    }
                }
                Token::EndNode => {
                    if depth == 2
                        && (named_memory || typed_memory)
                        && available
                        && let Some(value) = register_value
                    {
                        let value_at = self.offset_of(value);
                        let (bus_address_cells, bus_size_cells) = counts.for_children_of(1)?;
                        let remaining = out
                            .get_mut(found..)
                            .ok_or(Error::new(ErrorKind::BufferTooSmall, value_at))?;
                        found += decode_regions(
                            value,
                            value_at,
                            bus_address_cells,
                            bus_size_cells,
                            remaining,
                        )?;
                    }
                }
                Token::Property { name, value } => {
                    // A node's properties precede its children, so by the time a memory node
                    // closes the root's counts are known.
                    counts.property(depth, name, value);
                    if depth == 2 {
                        if name.is(b"reg") {
                            register_value = Some(value);
                        } else if name.is(b"device_type") {
                            typed_memory = value == b"memory\0";
                        } else if name.is(b"status") {
                            available = value == b"okay\0" || value == b"ok\0";
                        }
                    }
                }
            }
        }
        Ok(found)
    }

    /// The register regions (`reg`, the Devicetree Specification's abbreviation for the
    /// property) of the first node below the root that `node` names, searched at any depth.
    ///
    /// `node` names a node by its full name (`"serial@10000000"`), or by the name without its unit
    /// address (`"serial"` names `serial@10000000`, and never `serial-bus`), as the Devicetree
    /// Specification's section 2.2.1 lets a node be named and as libfdt's `fdt_subnode_offset`
    /// matches one. An empty `node` names no node.
    ///
    /// Decodes with the node's **parent**'s `#address-cells` and `#size-cells`, or as the tree's
    /// [`MissingCellCounts`] says where it declares none, so a device under `/soc` reads as well as
    /// one under the root. Each region is a [`BusRegion`], on the node's bus; to translate it, take the
    /// node from [`find_compatible`](Self::find_compatible) and use [`Node::register_regions`] and
    /// [`Node::translate_to_root`]. A generic interrupt controller (GIC) decodes to two regions,
    /// distributor first, as its binding orders them. The first match is the answer: one with no
    /// `reg` yields zero regions, never a later match's `reg`.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BufferTooSmall`] when `out` is full before the last region.
    /// - [`ErrorKind::RegionOverflow`] for a pair whose `start + size` wraps the address space.
    /// - [`ErrorKind::BadValue`] for a `reg` not a whole number of pairs, cell counts above
    ///   [`MAXIMUM_CELLS`], or a cell value wider than 64 bits.
    /// - [`ErrorKind::AmbiguousCellCounts`] at the parent's begin token when [`MissingCellCounts`] refuses.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{BusAddress, BusRegion, DeviceTreeBlob};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let mut uart = [BusRegion::default(); 1];
    /// let found = tree.node_register_regions("serial", &mut uart)?;
    /// assert_eq!(&uart[..found], [BusRegion::new(BusAddress::new(0x1000_0000), 0x100)]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "reg")]
    pub fn node_register_regions(
        &self,
        node: impl AsRef<[u8]>,
        out: &mut [BusRegion],
    ) -> Result<usize, Error> {
        self.node_register_regions_bytes(node.as_ref(), out)
    }

    /// The body of [`node_register_regions`](Self::node_register_regions), with `node` as bytes.
    fn node_register_regions_bytes(
        &self,
        node: &[u8],
        out: &mut [BusRegion],
    ) -> Result<usize, Error> {
        let mut counts = OpenCounts::new(self.missing_cell_counts);
        let mut target_at: Option<usize> = None;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name } => {
                    // A node's properties, its counts among them, come before its children.
                    counts.begin(depth, tokens.token_at);
                    if depth >= 2 && target_at.is_none() && names_node(node, name) {
                        target_at = Some(depth);
                    }
                }
                Token::EndNode => {
                    if target_at == Some(depth) {
                        // The whole node has been walked. Had it a `reg`, the property arm would
                        // have answered, so it has none. The first match is the answer, as for
                        // `node_property`: zero regions, and a later node's `reg` is not a substitute.
                        return Ok(0);
                    }
                }
                Token::Property { name, value } => {
                    counts.property(depth, name, value);
                    if target_at == Some(depth) && name.is(b"reg") {
                        // A node's own `reg` uses its parent's cells, one level up.
                        let (bus_address_cells, size_cells) = counts.for_children_of(depth - 1)?;
                        return decode_regions(
                            value,
                            self.offset_of(value),
                            bus_address_cells,
                            size_cells,
                            out,
                        );
                    }
                }
            }
        }
        Ok(0)
    }

    /// The raw bytes of property `name` on the first node whose `compatible` property lists the
    /// entry `compatible`, searched at any depth. `Ok(None)` when no such node exists, or the node has no
    /// such property. Pass the entry without a trailing zero byte: `"ns16550a"`, not `"ns16550a\0"`.
    ///
    /// The first match below the root in document order is the answer, as for
    /// [`find_compatible`](Self::find_compatible). It exists because labels differ between machines:
    /// the platform-level interrupt controller (PLIC) is `plic@c000000` on QEMU `virt` and `interrupt-controller@c000000` on the JH7110.
    ///
    /// # Errors
    ///
    /// None on a tree [`from_bytes`](Self::from_bytes) built: the value is returned raw, and that
    /// walk already accepted every token, name and nesting this one meets.
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let sources = tree.node_property_compatible("riscv,plic0", "riscv,ndev")?;
    /// assert_eq!(sources, Some(&0x5f_u32.to_be_bytes()[..]));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn node_property_compatible(
        &self,
        compatible: impl AsRef<[u8]>,
        name: impl AsRef<[u8]>,
    ) -> Result<Option<&'a [u8]>, Error> {
        self.property_compatible_up(compatible.as_ref(), name.as_ref(), 0)
    }

    /// The raw bytes of property `name` on the **parent** of the first node whose `compatible`
    /// property lists the entry `compatible`. `Ok(None)` when no such node exists, or its parent
    /// has no such property. Pass the entry without a trailing zero byte: `"ns16550a"`, not `"ns16550a\0"`.
    ///
    /// For a device described as a child of its bus, such as a power management chip under one of seven identical
    /// `snps,designware-i2c` controllers on the JH7110, whose `clocks` and `resets` sit on
    /// the bus. The matched node is the first below the root in document order, as for
    /// [`find_compatible`](Self::find_compatible).
    ///
    /// # Errors
    ///
    /// None on a tree [`from_bytes`](Self::from_bytes) built: the value is returned raw, and that
    /// walk already accepted every token, name and nesting this one meets.
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// // The UART sits under `/soc`, whose addresses are two cells wide.
    /// let cells = tree.parent_property_compatible("ns16550a", "#address-cells")?;
    /// assert_eq!(cells, Some(&2_u32.to_be_bytes()[..]));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn parent_property_compatible(
        &self,
        compatible: impl AsRef<[u8]>,
        name: impl AsRef<[u8]>,
    ) -> Result<Option<&'a [u8]>, Error> {
        self.property_compatible_up(compatible.as_ref(), name.as_ref(), 1)
    }

    /// The shared walk behind the two `*_property_compatible` reads: property `name` on the node `up`
    /// levels above the first node whose `compatible` property lists the argument (0 for the node itself, 1 for its parent).
    fn property_compatible_up(
        &self,
        compatible: &[u8],
        name: &[u8],
        up: usize,
    ) -> Result<Option<&'a [u8]>, Error> {
        // Per open node: `name`'s value, and whether `compatible` matched.
        let mut found = [None::<&'a [u8]>; DEPTH_SLOTS];
        let mut matched = [false; DEPTH_SLOTS];
        let mut tokens = self.tokens();

        // A node's properties are complete at its first child or at its end, whichever comes
        // first, so a match is answered there: in document order, a node before its descendants.
        // Depth 1 is the root, which is skipped; `up <= 1` keeps the answer at the root or below.
        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { .. } => {
                    if depth >= 3 && matched[depth - 1] {
                        return Ok(found[depth - 1 - up]);
                    }
                    found[depth] = None;
                    matched[depth] = false;
                }
                Token::EndNode => {
                    if depth >= 2 && matched[depth] {
                        return Ok(found[depth - up]);
                    }
                }
                Token::Property {
                    name: property_name,
                    value,
                    ..
                } => {
                    // Two independent `if`s, so asking for `compatible` itself still answers.
                    if property_name.is(name) {
                        found[depth] = Some(value);
                    }
                    if property_name.is(b"compatible") {
                        matched[depth] = lists_entry(value, compatible);
                    }
                }
            }
        }
        Ok(None)
    }

    /// The raw bytes of property `name` on the first node below the root that `node` names,
    /// searched at any depth. `Ok(None)` when no such node, or the node has no such property.
    ///
    /// `node` names a node as in [`node_register_regions`](Self::node_register_regions): the full
    /// name, or the name without its unit address.
    ///
    /// The generic escape hatch next to the decoded accessors above: some properties have
    /// per-binding layouts no general decoder can know (`interrupt-map` is the motivating case:
    /// its entry width depends on three different nodes' cell counts). The caller gets the bytes
    /// (big-endian cells, as the specification lays them out) and owns the interpretation.
    ///
    /// # Errors
    ///
    /// None on a tree [`from_bytes`](Self::from_bytes) built: the value is returned raw, and that
    /// walk already accepted every token, name and nesting this one meets.
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let console = tree.node_property("chosen", "stdout-path")?;
    /// assert_eq!(console, Some(&b"/soc/serial@10000000\0"[..]));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn node_property(
        &self,
        node: impl AsRef<[u8]>,
        name: impl AsRef<[u8]>,
    ) -> Result<Option<&'a [u8]>, Error> {
        self.node_property_bytes(node.as_ref(), name.as_ref())
    }

    /// The body of [`node_property`](Self::node_property), with `node` and `name` as bytes.
    fn node_property_bytes(&self, node: &[u8], name: &[u8]) -> Result<Option<&'a [u8]>, Error> {
        let mut target_at: Option<usize> = None;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name: node_name } => {
                    if depth >= 2 && target_at.is_none() && names_node(node, node_name) {
                        target_at = Some(depth);
                    }
                }
                Token::EndNode => {
                    if target_at == Some(depth) {
                        // Walked the whole matched node: it has no such property.
                        return Ok(None);
                    }
                }
                Token::Property {
                    name: property_name,
                    value,
                    ..
                } => {
                    if target_at == Some(depth) && property_name.is(name) {
                        return Ok(Some(value));
                    }
                }
            }
        }
        Ok(None)
    }

    /// Property `name` on the first node below the root that `node` names (as in
    /// [`node_register_regions`](Self::node_register_regions)), **falling back to the nearest
    /// ancestor** that carries it. `Ok(None)` when no such node, or neither the node nor
    /// any ancestor has the property.
    ///
    /// For the properties the spec defines as inheritable, such as `interrupt-parent`, which QEMU's
    /// two `virt` boards and the JH7110 dtsi each write at a different level. The nearest enclosing
    /// value wins, per the spec. A node's properties precede its children, so one walk suffices:
    /// the answer is taken at the target's `END_NODE`.
    ///
    /// # Errors
    ///
    /// None on a tree [`from_bytes`](Self::from_bytes) built: the value is returned raw, and that
    /// walk already accepted every token, name and nesting this one meets.
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// // The hart has no `timebase-frequency` of its own; `/cpus` carries it.
    /// let timebase = tree.node_property_inherited("cpu", "timebase-frequency")?;
    /// assert_eq!(timebase, Some(&10_000_000_u32.to_be_bytes()[..]));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn node_property_inherited(
        &self,
        node: impl AsRef<[u8]>,
        name: impl AsRef<[u8]>,
    ) -> Result<Option<&'a [u8]>, Error> {
        self.node_property_inherited_bytes(node.as_ref(), name.as_ref())
    }

    /// The body of [`node_property_inherited`](Self::node_property_inherited), with `node` and
    /// `name` as bytes.
    fn node_property_inherited_bytes(
        &self,
        node: &[u8],
        name: &[u8],
    ) -> Result<Option<&'a [u8]>, Error> {
        // `name`'s value on the node open at each depth, `None` where it has none. A node's
        // beginning resets its own slot, so a closed sibling's value never reaches the ancestor
        // scan (which reads only the depths still open above the target anyway).
        let mut values = [None::<&'a [u8]>; DEPTH_SLOTS];
        let mut target_at: Option<usize> = None;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name: node_name } => {
                    values[depth] = None;
                    if depth >= 2 && target_at.is_none() && names_node(node, node_name) {
                        target_at = Some(depth);
                    }
                }
                Token::EndNode => {
                    if target_at == Some(depth) {
                        // The whole target node has been walked: its own value if it had one,
                        // else the nearest open ancestor's, root included.
                        return Ok(values[1..=depth].iter().rev().find_map(|value| *value));
                    }
                }
                Token::Property {
                    name: property_name,
                    value,
                    ..
                } => {
                    if property_name.is(name) {
                        values[depth] = Some(value);
                    }
                }
            }
        }
        Ok(None)
    }

    /// The raw bytes of property `name` on the node whose pointer handle (`phandle`, the
    /// Devicetree Specification's name for a node's numeric handle, which other nodes use to refer
    /// to it) is `pointer_handle`. `Ok(None)` when no node carries that pointer handle, or the node
    /// has no such property.
    ///
    /// How a property that refers to another node is followed, such as `interrupt-parent` to the
    /// controller's `#interrupt-cells`. Both `phandle` and the legacy `linux,phandle` are honored,
    /// because old dtc wrote the latter. The answer is taken when the matching node closes, since
    /// its `phandle` may follow the property.
    ///
    /// # Errors
    ///
    /// None on a tree [`from_bytes`](Self::from_bytes) built: the value is returned raw, and that
    /// walk already accepted every token, name and nesting this one meets.
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// // Every device's `interrupt-parent` is pointer handle 3, the interrupt controller.
    /// let parent = tree.node_property("serial", "interrupt-parent")?.expect("the UART interrupts");
    /// let handle = u32::from_be_bytes(parent.try_into().expect("one cell"));
    /// let sources = tree.pointer_handle_property(handle, "riscv,ndev")?;
    /// assert_eq!(sources, Some(&0x5f_u32.to_be_bytes()[..]));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "phandle")]
    pub fn pointer_handle_property(
        &self,
        pointer_handle: u32,
        name: impl AsRef<[u8]>,
    ) -> Result<Option<&'a [u8]>, Error> {
        self.pointer_handle_property_bytes(pointer_handle, name.as_ref())
    }

    /// The body of [`pointer_handle_property`](Self::pointer_handle_property), with `name` as
    /// bytes.
    fn pointer_handle_property_bytes(
        &self,
        pointer_handle: u32,
        name: &[u8],
    ) -> Result<Option<&'a [u8]>, Error> {
        // Per open node: `name`'s value, and whether its pointer handle matched.
        let mut found = [None::<&'a [u8]>; DEPTH_SLOTS];
        let mut matched = [false; DEPTH_SLOTS];
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { .. } => {
                    found[depth] = None;
                    matched[depth] = false;
                }
                Token::EndNode => {
                    // Depth 1 is the root, which no pointer handle names in practice.
                    if depth >= 2 && matched[depth] {
                        return Ok(found[depth]);
                    }
                }
                Token::Property {
                    name: property_name,
                    value,
                    ..
                } => {
                    if property_name.is(name) {
                        found[depth] = Some(value);
                    }
                    if (property_name.is(b"phandle") || property_name.is(b"linux,phandle"))
                        && <[u8; 4]>::try_from(value)
                            .is_ok_and(|cell| u32::from_be_bytes(cell) == pointer_handle)
                    {
                        matched[depth] = true;
                    }
                }
            }
        }
        Ok(None)
    }

    /// Property `name` on **every** node below the root that `node` names (as in
    /// [`node_register_regions`](Self::node_register_regions)), in tree order: `"cpu"` names each
    /// `cpu@<unit address>`.
    ///
    /// For a node that repeats, such as each hart's `cpu@` on a heterogeneous RISC-V machine like
    /// the JH7110, whose harts differ in their `riscv,isa`. `out[i]` is `None` when the *i*th match has no
    /// such property, which differs from there being no *i*th match. Returns the number of matching
    /// **nodes**, and refuses a full `out` with [`ErrorKind::BufferTooSmall`], as the region lookups
    /// refuse theirs: a caller never reads a short answer as the whole one.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it, has one hart:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let mut isa = [None; 8];
    /// let harts = tree.node_properties("cpu", "riscv,isa-base", &mut isa)?;
    /// assert_eq!(isa[..harts], [Some(&b"rv64i\0"[..])]);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BufferTooSmall`] when `out` is full before the last matching node.
    pub fn node_properties(
        &self,
        node: impl AsRef<[u8]>,
        name: impl AsRef<[u8]>,
        out: &mut [Option<&'a [u8]>],
    ) -> Result<usize, Error> {
        self.node_properties_bytes(node.as_ref(), name.as_ref(), out)
    }

    /// The body of [`node_properties`](Self::node_properties), with `node` and `name` as bytes.
    fn node_properties_bytes(
        &self,
        node: &[u8],
        name: &[u8],
        out: &mut [Option<&'a [u8]>],
    ) -> Result<usize, Error> {
        // The depth of the node being read, `None` outside every match. Nested matches are
        // impossible by construction: a node becomes the target only while there is none, so a
        // `cpu@0/cpu@1` (which no binding produces) reads as one node.
        let mut target_at: Option<usize> = None;
        let mut matched = 0usize;
        let mut tokens = self.tokens();

        for slot in out.iter_mut() {
            *slot = None;
        }

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name: node_name } => {
                    if depth >= 2 && target_at.is_none() && names_node(node, node_name) {
                        if matched == out.len() {
                            return Err(Error::new(ErrorKind::BufferTooSmall, tokens.token_at));
                        }
                        target_at = Some(depth);
                        matched += 1;
                    }
                }
                Token::EndNode => {
                    if target_at == Some(depth) {
                        target_at = None;
                    }
                }
                Token::Property {
                    name: property_name,
                    value,
                    ..
                } => {
                    if target_at == Some(depth) && property_name.is(name) {
                        // `matched` counts this node and is at most `out.len()`, so the slot exists.
                        if let Some(slot) = out.get_mut(matched - 1) {
                            *slot = Some(value);
                        }
                    }
                }
            }
        }
        Ok(matched)
    }

    /// The regions carved out by the root's `reserved-memory` node's children. A node of that name
    /// anywhere deeper is not the reservation list and is not read.
    ///
    /// The other place firmware names memory the OS must not touch, beside the block
    /// [`memory_reservations`](Self::memory_reservations) reads; on RISC-V, `OpenSBI` reserves its physical-memory-protection-guarded
    /// region here, and missing it faults the first write into it. Each depth-3 child's `reg` is
    /// decoded with `/reserved-memory`'s own cell counts; where it declares none, the tree's
    /// [`MissingCellCounts`] says what applies, as for every `reg`.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BufferTooSmall`] when `out` is full before the last region.
    /// - [`ErrorKind::RegionOverflow`] for a pair whose `start + size` wraps the address space.
    /// - [`ErrorKind::BadValue`] for a `reg` that is not a whole number of (address, size) pairs, or cell
    ///   counts above [`MAXIMUM_CELLS`], or a cell value wider than 64 bits.
    /// - [`ErrorKind::AmbiguousCellCounts`] at `/reserved-memory`'s begin token when it declares
    ///   no count and the mode refuses to choose one: under [`MissingCellCounts::Strict`], unless
    ///   the root declares an `#address-cells` of 2 and no `#size-cells` other than 1.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it, with the two regions
    /// `OpenSBI` reserves:
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Region};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let mut kept = [Region::default(); 8];
    /// let carved = tree.reserved_memory_regions(&mut kept)?;
    /// assert_eq!(
    ///     &kept[..carved],
    ///     [Region::new(0x8000_0000, 0x4_0000), Region::new(0x8004_0000, 0x4_0000)]
    /// );
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn reserved_memory_regions(&self, out: &mut [Region]) -> Result<usize, Error> {
        let mut counts = OpenCounts::new(self.missing_cell_counts);
        // Whether the depth-2 node now open is `/reserved-memory`. A child of the root only, as
        // `memory_regions` reads `/memory`: one nested under another node is not the reservation
        // list, and its children would be decoded with the root's cell counts rather than their
        // own parent's.
        let mut in_reserved_memory = false;
        let mut found = 0;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name } => {
                    counts.begin(depth, tokens.token_at);
                    if depth == 2 && name == b"reserved-memory" {
                        in_reserved_memory = true;
                    }
                }
                Token::EndNode => {
                    if depth == 2 && in_reserved_memory {
                        // Walked the whole /reserved-memory node; nothing more to find.
                        return Ok(found);
                    }
                }
                Token::Property { name, value } => {
                    counts.property(depth, name, value);
                    if depth == 3 && in_reserved_memory && name.is(b"reg") {
                        // `/reserved-memory`'s own counts, or the defaults where the root agrees.
                        let (bus_address_cells, bus_size_cells) = counts.for_children_of(2)?;
                        let value_at = self.offset_of(value);
                        let remaining = out
                            .get_mut(found..)
                            .ok_or(Error::new(ErrorKind::BufferTooSmall, value_at))?;
                        found += decode_regions(
                            value,
                            value_at,
                            bus_address_cells,
                            bus_size_cells,
                            remaining,
                        )?;
                    }
                }
            }
        }
        Ok(found)
    }

    /// The initial ramdisk, if the bootloader placed one.
    ///
    /// Declared in `/chosen` as `linux,initrd-start` and `linux,initrd-end`.
    ///
    /// **This memory is the kernel's to protect.** The bootloader loaded a file into RAM for it
    /// and said where it put it. A kernel that does not reserve it lets its frame allocator hand it
    /// out to the first caller, and the initial ramdisk is destroyed before anything reads a byte of
    /// it, a bug that shows up far from its cause.
    ///
    /// `Ok(None)` when either property is missing, or when the end is not above the start: the
    /// end is exclusive, so an equal pair is an empty ramdisk. Neither case is an error, so a
    /// caller that wants to catch a bootloader's mistake checks for one property without the other.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadValue`] when `linux,initrd-start` or `linux,initrd-end` is neither 4 nor 8 bytes
    /// long.
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it, was started without one:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// assert_eq!(tree.initial_ramdisk()?, None);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn initial_ramdisk(&self) -> Result<Option<Region>, Error> {
        let mut start: Option<u64> = None;
        let mut end: Option<u64> = None;
        let mut in_chosen = false;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name } => {
                    if depth == 2 {
                        in_chosen = name == b"chosen";
                    }
                }
                // A property at depth 2 always follows a depth-2 BEGIN_NODE, which sets
                // `in_chosen` afresh, so closing a node needs no step of its own.
                Token::EndNode => {}
                Token::Property { name, value } => {
                    if depth == 2 && in_chosen {
                        if name.is(b"linux,initrd-start") {
                            start = Some(integer(value, self.offset_of(value))?);
                        } else if name.is(b"linux,initrd-end") {
                            end = Some(integer(value, self.offset_of(value))?);
                        }
                    }
                }
            }
        }

        Ok(match (start, end) {
            // `linux,initrd-end` is exclusive, so an empty initial ramdisk (start == end) is a
            // "no".
            (Some(start), Some(end)) if end > start => Some(Region {
                start,
                size_bytes: end - start,
            }),
            _ => None,
        })
    }

    /// **The kernel's command line**: `/chosen/bootargs`, without its terminating zero byte, or
    /// `Ok(None)` when the tree has no `/chosen` or no such property.
    ///
    /// QEMU writes it from `-append`, U-Boot from its `bootargs` variable, and a UEFI loader from
    /// the device-tree patch it applies. Only the root's own `chosen` child counts, as for
    /// [`Self::initial_ramdisk`]. The value ends at its first zero byte, so a value holding several
    /// strings returns the first. A value with no zero byte is returned whole, since the property's
    /// length bounds it either way.
    ///
    /// # Errors
    ///
    /// None on a tree [`from_bytes`](Self::from_bytes) built: the value is returned raw, and that
    /// walk already accepted every token, name and nesting this one meets.
    ///
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine, as the crate's test fixture holds it, was started without `-append`:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let command_line = tree.boot_arguments()?.unwrap_or(b"");
    /// assert_eq!(command_line, b"");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "bootargs")]
    pub fn boot_arguments(&self) -> Result<Option<&'a [u8]>, Error> {
        let mut in_chosen = false;
        let mut tokens = self.tokens();

        while let Some((depth, token)) = tokens.step()? {
            match token {
                Token::BeginNode { name } => {
                    if depth == 2 && name == b"chosen" {
                        in_chosen = true;
                    }
                }
                Token::EndNode => {
                    if depth == 2 && in_chosen {
                        return Ok(None);
                    }
                }
                Token::Property { name, value, .. } => {
                    if depth == 2 && in_chosen && name.is(b"bootargs") {
                        let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
                        return Ok(Some(&value[..end]));
                    }
                }
            }
        }
        Ok(None)
    }

    /// The path the alias `alias` names in the root's `/aliases` node; `Ok(None)` when the tree has
    /// no `/aliases` node or that node has no property `alias`.
    ///
    /// `alias` is the property name, `"serial0"`, not the path it stands for. The path comes back
    /// without its terminating zero byte, and is the full path of a node, so a caller hands it to
    /// [`find_node`](Self::find_node), which reads it as it reads any other path. An alias may name
    /// a node that has children, as section 3.3 allows: the value is a path, and the node need not
    /// be a leaf.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadValue`] at the value when it is not one absolute path ending in a zero byte:
    /// no terminating zero byte, a second string after the first, or a path that does not start with
    /// `/`. A value the firmware wrote wrong is an error and not `Ok(None)` because a caller reading
    /// `/chosen` at boot wants to know the console's alias is unusable rather than absent.
    ///
    /// An empty `alias` names no alias and is `Ok(None)`: section 3.3 gives an alias name one
    /// character or more, and an empty property name is still one the strings block can hold.
    ///
    /// # Examples
    ///
    /// The JH7110 board's tree, whose `/chosen` names its console by alias:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// assert_eq!(tree.alias_path("serial0")?, Some(&b"/soc/serial@10000000"[..]));
    /// assert_eq!(tree.alias_path("no-such-alias")?, None);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "fdt_get_alias")]
    #[doc(alias = "fdt_get_alias_namelen")]
    pub fn alias_path(&self, alias: impl AsRef<[u8]>) -> Result<Option<&'a [u8]>, Error> {
        let alias = alias.as_ref();
        // Section 3.3 makes an alias name one character or longer, and an empty property name is
        // still a name the strings block can hold, so the empty name is refused here rather than
        // matched against one.
        if alias.is_empty() {
            return Ok(None);
        }
        let Some(aliases) = self.find_node(b"/aliases") else {
            return Ok(None);
        };
        for property in aliases.properties() {
            if property.name() == alias {
                return Self::device_path(property.value(), self.offset_of(property.value()))
                    .map(Some);
            }
        }
        Ok(None)
    }

    /// The console node and its options, from `/chosen/stdout-path` (or the fallback
    /// `linux,stdout-path`).
    ///
    /// The value is a path or an alias, optionally followed by `:` and options, and ends with a
    /// zero byte, as in `"serial0:115200n8"` or `"/soc/serial@10000000:115200n8"`. This function
    /// splits the value at the first `:`, resolves the path or alias to a node, and returns the
    /// node and the options (without the colon). The options include the terminating zero byte if
    /// the value had one; a value without a colon has no options.
    ///
    /// When `/chosen` or `stdout-path` is absent, this tries `linux,stdout-path` as a fallback,
    /// because some firmware (notably U-Boot before 2014) used that name. If neither property
    /// exists, the function returns `Ok(None)`.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadValue`] at the value when it does not end in a zero byte, or when the
    ///   path/alias part is empty.
    /// - [`ErrorKind::BadValue`] from [`alias_path`](Self::alias_path) when an alias value is not a
    ///   valid absolute path.
    /// - [`ErrorKind::NotFound`] when the path or resolved alias names no node in the tree.
    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine uses a plain path without options:
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Node};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let (node, options) = tree.stdout_path()?.expect("QEMU has a console");
    /// assert_eq!(node.name(), b"serial@10000000");
    /// assert_eq!(options, b"");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// The JH7110 board uses an alias with options:
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, Node};
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let (node, options) = tree.stdout_path()?.expect("VisionFive 2 has a console");
    /// assert_eq!(node.name(), b"serial@10000000");
    /// // options may be empty or contain the baud rate etc.
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "stdout-path")]
    #[doc(alias = "linux,stdout-path")]
    #[doc(alias = "of_find_node_opts_by_path")]
    #[doc(alias = "fdt_find_chosen_node")]
    pub fn stdout_path(&self) -> Result<Option<(Node<'a>, &'a [u8])>, Error> {
        // First try the standard property name.
        if let Some((node, options)) = self.read_stdout_path(b"stdout-path")? {
            return Ok(Some((node, options)));
        }
        // Fall back to the older name used by some firmware.
        self.read_stdout_path(b"linux,stdout-path")
    }

    /// Read a single `stdout-path` property and parse it into a node and options.
    fn read_stdout_path(
        &self,
        property_name: &[u8],
    ) -> Result<Option<(Node<'a>, &'a [u8])>, Error> {
        let Some(chosen) = self.find_node(b"/chosen") else {
            return Ok(None);
        };
        let Some(value) = chosen.property_bytes(property_name) else {
            return Ok(None);
        };
        let value_at = self.offset_of(value);

        // The value must end in a zero byte (as the spec says "zero-byte terminated string").
        let Some(path_and_opts) = value.strip_suffix(&[0]) else {
            return Err(Error::new(ErrorKind::BadValue, value_at));
        };

        // Split at the first ':' to separate path/alias from options.
        let (path_or_alias, options) = match path_and_opts.iter().position(|&b| b == b':') {
            Some(pos) => (&path_and_opts[..pos], &path_and_opts[pos + 1..]),
            None => (path_and_opts, &[][..]),
        };

        // The path/alias part must not be empty.
        if path_or_alias.is_empty() {
            return Err(Error::new(ErrorKind::BadValue, value_at));
        }

        // Resolve the path or alias to a node.
        let node = if path_or_alias.starts_with(b"/") {
            // Absolute path: use find_node directly.
            self.find_node(path_or_alias)
        } else {
            // Alias: resolve it through /aliases, then find the node.
            let path = self
                .alias_path(path_or_alias)?
                .ok_or_else(|| Error::new(ErrorKind::NotFound, value_at))?;
            self.find_node(path)
        };

        let Some(node) = node else {
            return Err(Error::new(ErrorKind::NotFound, value_at));
        };

        Ok(Some((node, options)))
    }

    /// `value`, an `/aliases` property value that starts at `value_at` in the blob, as the device path
    /// it holds.
    ///
    /// A path is one string that starts at the root and ends in a zero byte, so a value with no
    /// terminating zero byte, a second string after the first, or a first byte other than `/` is
    /// [`ErrorKind::BadValue`] at `value_at`. libfdt's `fdt_get_alias_namelen` refuses the first and
    /// third as it reads an alias; the second it would read as far as the first `/` of the second
    /// string, so this crate is the stricter of the two.
    fn device_path(value: &[u8], value_at: usize) -> Result<&[u8], Error> {
        let refused = Error::new(ErrorKind::BadValue, value_at);
        let Some(path) = value.strip_suffix(&[0]) else {
            return Err(refused);
        };
        if !path.starts_with(b"/") || path.contains(&0) {
            return Err(refused);
        }
        Ok(path)
    }

    /// The root node, the one every other node lies below.
    ///
    /// [`from_bytes`](Self::from_bytes) found it, so this reads nothing.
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
    /// let root = tree.root();
    /// assert_eq!(root.name(), b"");
    /// assert_eq!(root.property("model"), Some(&b"riscv-virtio,qemu\0"[..]));
    /// assert!(root.children().any(|child| child.name() == b"chosen"));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn root(&self) -> Node<'a> {
        Node {
            tree: *self,
            name: self.root_name,
            contents_at: self.root_at,
            depth: 1,
        }
    }

    /// Every node of the tree, the root first, in the order the blob holds them: each node before
    /// its children, and its children before its next sibling. libfdt's `fdt_next_node` walks
    /// the same order.
    ///
    /// # Examples
    ///
    /// Every node whose `status` is `okay`:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let enabled = tree
    ///     .nodes()
    ///     .filter(|node| node.property("status") == Some(b"okay\0"))
    ///     .count();
    /// assert_eq!(tree.nodes().next().map(|root| root.name()), Some(&b""[..]));
    /// assert!(enabled <= tree.nodes().count());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn nodes(&self) -> Nodes<'a> {
        Nodes {
            tokens: Some(self.tokens()),
        }
    }

    /// The node at `path`, such as `"/soc/serial@10000000"`; `None` when no node is there.
    ///
    /// A path starts with `/`, which alone names the root, and names one node per component below
    /// it. Each component names a child as the lookups by name do: its whole name, or, when the
    /// component carries no unit address, its name before one, so `"/soc/serial"` finds
    /// `/soc/serial@10000000`. The first child that matches is taken. A path that does not start
    /// with `/`, or has an empty component (`"//soc"`, `"/soc/"`), names no node. Aliases are
    /// not resolved.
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
    /// let serial = tree.find_node("/soc/serial@10000000").expect("QEMU's UART");
    /// assert_eq!(serial.property("compatible"), Some(&b"ns16550a\0"[..]));
    /// assert_eq!(tree.find_node("/soc/serial").map(|node| node.name()), Some(serial.name()));
    /// assert!(tree.find_node("/").is_some());
    /// assert!(tree.find_node("soc").is_none());
    /// // An alias (no leading `/`) resolves through /aliases and then descends.
    /// assert_eq!(tree.find_node("serial0").map(|node| node.name()), Some(serial.name()));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn find_node(&self, path: impl AsRef<[u8]>) -> Option<Node<'a>> {
        self.find_node_bytes(path.as_ref())
    }

    /// The body of [`find_node`](Self::find_node), with `path` as bytes.
    ///
    /// An alias is resolved through [`alias_path`](Self::alias_path) and the path it hands back is
    /// absolute, so the two lookups take the other's branch and can never call each other in a
    /// loop.
    fn find_node_bytes(&self, path: &[u8]) -> Option<Node<'a>> {
        let Some(below_root) = path.strip_prefix(b"/") else {
            // No leading `/`, so the first component is an alias name, and whatever follows it
            // names nodes below the one the alias names.
            let (alias, rest) = Self::split_first_component(path);
            let node = self.find_node_bytes(self.alias_path(alias).ok()??)?;
            return match rest {
                None => Some(node),
                Some(rest) => Self::descend(node, rest),
            };
        };
        if below_root.is_empty() {
            return Some(self.root());
        }
        Self::descend(self.root(), below_root)
    }

    /// Split `path` at the first `/`, returning the first component and the rest (without the leading `/`).
    /// Returns `None` for the rest if there is no `/`.
    fn split_first_component(path: &[u8]) -> (&[u8], Option<&[u8]>) {
        match path.iter().position(|&b| b == b'/') {
            Some(pos) => (&path[..pos], Some(&path[pos + 1..])),
            None => (path, None),
        }
    }

    /// Descend from `node` through each `/`-separated component of `path`.
    fn descend<'b>(mut node: Node<'a>, path: &'b [u8]) -> Option<Node<'a>> {
        for component in path.split(|&b| b == b'/') {
            node = node
                .children()
                .find(|child| names_node(component, child.name))?;
        }
        Some(node)
    }

    /// Where `value`, a property value the walk handed out, starts in the blob. The value is a
    /// slice of `structure`, which starts at the blob's first byte, so the distance between the two
    /// addresses is the offset. The walk hands out values without it, since only a refusal reads it.
    fn offset_of(&self, value: &[u8]) -> usize {
        value.as_ptr() as usize - self.structure.as_ptr() as usize
    }

    /// A walk over the structure block's tokens, from its first.
    fn tokens(&self) -> Tokens<'a> {
        Tokens {
            tree: *self,
            at: self.structure_offset,
            token_at: self.structure_offset,
            depth: 0,
        }
    }

    /// The header of the property whose `FDT_PROP` token ended just before `at`: its value's length,
    /// the offset of its name in the strings block, where its value starts, and where the next
    /// token starts (after the value's padding).
    ///
    /// Every sum is checked, because `len` and the name offset are `u32`s from the blob and a target
    /// whose `usize` is 32 bits wide can overflow them. The value's whole extent must lie inside
    /// the structure block, so a caller can slice `value_at..value_at + len` without a further check.
    fn property_header(&self, at: usize) -> Result<PropertyHeader, ErrorKind> {
        let len = be32(self.structure, at)? as usize;
        let name_offset = be32(
            self.structure,
            at.checked_add(4).ok_or(ErrorKind::Truncated)?,
        )? as usize;
        let value_at = at.checked_add(8).ok_or(ErrorKind::Truncated)?;
        let value_end = value_at.checked_add(len).ok_or(ErrorKind::Truncated)?;
        if value_end > self.structure.len() {
            return Err(ErrorKind::Truncated);
        }
        Ok(PropertyHeader {
            length_bytes: len,
            name_offset,
            value_at,
            next: skip_padded(value_at, len)?,
        })
    }

    /// A property's name: the string at `name_offset` in the strings block, which must start and
    /// end inside it.
    ///
    /// The rules are libfdt's `fdt_get_string`: an offset at or past `size_dt_strings` is refused
    /// (there `FDT_ERR_BADOFFSET`, here [`ErrorKind::Truncated`]), and the search for the terminating
    /// zero byte stops at the block's end, so a name with no terminator inside the block is refused
    /// ([`ErrorKind::BadValue`], as a node name with none inside the structure block is) rather than
    /// read on into whatever follows the block. libfdt applies the bound from version 17; here it
    /// applies to every version, since `from_bytes` checks the block lies inside the blob for all
    /// of them, as libfdt's header check does.
    fn property_name(&self, name_offset: usize) -> Result<PropertyName<'a>, ErrorKind> {
        if name_offset >= self.strings.len() {
            return Err(ErrorKind::Truncated);
        }
        Ok(PropertyName {
            rest: &self.strings[name_offset..],
        })
    }

    /// A node's name: the string at `at` in the structure block, which must end inside it.
    fn node_name(&self, at: usize) -> Result<&'a [u8], ErrorKind> {
        let rest = self.structure.get(at..).ok_or(ErrorKind::Truncated)?;
        let end = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or(ErrorKind::BadValue)?;
        Ok(&rest[..end])
    }
}

mod node;

pub use node::{Children, CompatibleNodes, Node, Nodes, Properties, Property};

mod pci;

pub use pci::{PciAddressSpace, PciBusAddressHighCell, PciRange, PciRanges};

/// One slot per depth a walk can reach, and one for depth 0 above the root, so a per-depth stack
/// indexed by a depth [`Tokens`] hands out is never out of bounds.
const DEPTH_SLOTS: usize = MAXIMUM_DEPTH + 1;

/// One token of the structure block, as [`Tokens`] hands it out. `FDT_NOP` is skipped and
/// `FDT_END` ends the walk, so neither appears.
enum Token<'a> {
    /// A node opens. Its depth is its own.
    BeginNode { name: &'a [u8] },
    /// The node open at this depth closes.
    EndNode,
    /// A property of the node open at this depth: where its name starts in the strings block, and
    /// its value, a slice of the structure block ([`DeviceTreeBlob::offset_of`] says where).
    Property {
        name: PropertyName<'a>,
        value: &'a [u8],
    },
}

/// A property's name, not yet read: the strings block from the name's first byte on.
///
/// The walk hands this out instead of the name, so a lookup that compares no property name never
/// scans one for its terminator, and one that does compares only as many bytes as it wants.
/// [`DeviceTreeBlob::from_bytes`] has read every name once, so each one ends inside the block.
#[derive(Clone, Copy)]
struct PropertyName<'a> {
    rest: &'a [u8],
}

impl<'a> PropertyName<'a> {
    /// Whether this is the name `wanted`: the same bytes, then the zero byte that ends the name.
    /// A `wanted` with a zero byte in it is no name, and matches nothing.
    fn is(self, wanted: &[u8]) -> bool {
        self.rest.get(wanted.len()) == Some(&0)
            && self.rest[..wanted.len()] == *wanted
            && !wanted.contains(&0)
    }

    /// The name, up to its terminating zero byte; [`ErrorKind::BadValue`] when the strings block ends
    /// first.
    fn read(self) -> Result<&'a [u8], ErrorKind> {
        let end = self
            .rest
            .iter()
            .position(|&b| b == 0)
            .ok_or(ErrorKind::BadValue)?;
        Ok(&self.rest[..end])
    }
}

/// The one walk over the structure block that every lookup uses.
///
/// It carries the checks every lookup needs in one place: each token advances the cursor, the walk
/// never leaves the structure block, the nesting balances, and it never goes deeper than
/// [`MAXIMUM_DEPTH`]. So a depth it hands out is between 0 and `MAXIMUM_DEPTH`, and a node's depth
/// is at least 1. libfdt's `fdt_next_tag` is the same shape.
#[derive(Clone, Debug)]
struct Tokens<'a> {
    tree: DeviceTreeBlob<'a>,
    at: usize,
    /// Where the token read last starts: the one handed out, or the one refused.
    token_at: usize,
    /// How many nodes are open.
    depth: usize,
}

impl<'a> Tokens<'a> {
    /// The next token, with the depth of the node it belongs to; `Ok(None)` at `FDT_END`.
    ///
    /// A refusal carries the offset of the token it refused, and each token read records where it
    /// starts in [`token_at`](Self::token_at), so an `FDT_NOP` it skips is never the one blamed.
    /// The error is built here, at each refusal, rather than by converting every result on the way
    /// out: that conversion copied each token handed out and made the walk about a fifth slower.
    fn step(&mut self) -> Result<Option<(usize, Token<'a>)>, Error> {
        loop {
            let token_at = self.at;
            self.token_at = token_at;
            let token = be32(self.tree.structure, self.at).at_offset(token_at)?;
            // `be32` succeeded, so four bytes lay inside the block at `at`, and this cannot wrap.
            self.at += 4;
            match token {
                FDT_BEGIN_NODE => {
                    let name = self.tree.node_name(self.at).at_offset(token_at)?;
                    self.at = skip_name(self.at, name).at_offset(token_at)?;
                    if self.depth == MAXIMUM_DEPTH {
                        return Err(Error::new(ErrorKind::TooDeep, token_at));
                    }
                    self.depth += 1;
                    return Ok(Some((self.depth, Token::BeginNode { name })));
                }
                FDT_END_NODE => {
                    let depth = self.depth;
                    self.depth = depth
                        .checked_sub(1)
                        .ok_or(Error::new(ErrorKind::BadStructure, token_at))?;
                    return Ok(Some((depth, Token::EndNode)));
                }
                FDT_PROP => {
                    let header = self.tree.property_header(self.at).at_offset(token_at)?;
                    self.at = header.next;
                    let name = self
                        .tree
                        .property_name(header.name_offset)
                        .at_offset(token_at)?;
                    // `property_header` checked the value lies inside the structure block.
                    let value = &self.tree.structure
                        [header.value_at..header.value_at + header.length_bytes];
                    return Ok(Some((self.depth, Token::Property { name, value })));
                }
                FDT_NOP => {}
                FDT_END if self.depth == 0 => return Ok(None),
                FDT_END => return Err(Error::new(ErrorKind::BadStructure, token_at)),
                other => {
                    return Err(Error::new(ErrorKind::BadToken { token: other }, token_at));
                }
            }
        }
    }
}

/// Whether `wanted` names the node called `node_name`: the same name, or, when `wanted` carries no
/// unit address, the same name followed by `@` and one. libfdt's `fdt_nodename_eq_` is the same
/// rule. An empty `wanted` names nothing.
fn names_node(wanted: &[u8], node_name: &[u8]) -> bool {
    match node_name.strip_prefix(wanted) {
        Some(rest) if !wanted.is_empty() => {
            rest.is_empty() || (rest[0] == b'@' && !wanted.contains(&b'@'))
        }
        _ => false,
    }
}

/// Whether a `compatible` value, a list of zero byte-terminated strings, lists `entry`. The empty piece
/// after the final zero byte is not an entry, so an empty `entry` matches nothing.
fn lists_entry(value: &[u8], entry: &[u8]) -> bool {
    value
        .split(|&b| b == 0)
        .any(|piece| !piece.is_empty() && piece == entry)
}

/// An integer property.
///
/// The specification lets these be either 32 or 64 bits wide, and **the only way to tell is the
/// property's length**. QEMU writes `linux,initrd-start` as 8 bytes; a 32-bit platform writes 4.
/// Assume one and you silently misread the other. Any other length is [`ErrorKind::BadValue`] at
/// `value_at`, where the value starts.
fn integer(value: &[u8], value_at: usize) -> Result<u64, Error> {
    if let Ok(word) = <[u8; 4]>::try_from(value) {
        Ok(u64::from(u32::from_be_bytes(word)))
    } else if let Ok(double) = <[u8; 8]>::try_from(value) {
        Ok(u64::from_be_bytes(double))
    } else {
        Err(Error::new(ErrorKind::BadValue, value_at))
    }
}

/// Decode a `reg` property: a packed list of (address, size) pairs, where each value is `cells`
/// 32-bit big-endian words concatenated.
///
/// A cell count above [`MAXIMUM_CELLS`], or a `value` that is not a whole number of pairs, is
/// [`ErrorKind::BadValue`] at `value_at`, where the value starts.
/// A pair is refused at its own offset: [`ErrorKind::BadValue`] for a cell value wider than 64
/// bits, [`ErrorKind::RegionOverflow`] for one that wraps, and [`ErrorKind::BufferTooSmall`] for
/// one that finds `out` full.
fn decode_regions<R: FromPair>(
    value: &[u8],
    value_at: usize,
    bus_address_cells: u32,
    bus_size_cells: u32,
    out: &mut [R],
) -> Result<usize, Error> {
    if bus_address_cells > MAXIMUM_CELLS || bus_size_cells > MAXIMUM_CELLS {
        return Err(Error::new(ErrorKind::BadValue, value_at));
    }
    // At most four cells each, so neither product nor the sum can overflow.
    let start_size_bytes = bus_address_cells as usize * 4;
    let pair_size_bytes = start_size_bytes + bus_size_cells as usize * 4;
    if pair_size_bytes == 0 {
        return Ok(0);
    }
    if !value.len().is_multiple_of(pair_size_bytes) {
        return Err(Error::new(ErrorKind::BadValue, value_at));
    }

    let mut n = 0;
    for (index, pair) in value.chunks_exact(pair_size_bytes).enumerate() {
        // The value lies inside the blob, so no pair's offset wraps.
        let pair_at = value_at + index * pair_size_bytes;
        let (start, size) = pair.split_at(start_size_bytes);
        let start = cells(start).at_offset(pair_at)?;
        let size = cells(size).at_offset(pair_at)?;

        // A zero-size region is legal and useless. Skip it rather than handing the allocator an
        // empty range to reason about.
        if size == 0 {
            continue;
        }

        // A region that runs past the top of the address space is not a region. Refused rather
        // than skipped, because a zero-size entry is a *legal* thing firmware writes and this is
        // not: see `ErrorKind::RegionOverflow`.
        if start.checked_add(size).is_none() {
            return Err(Error::new(ErrorKind::RegionOverflow, pair_at));
        }

        *out.get_mut(n)
            .ok_or(Error::new(ErrorKind::BufferTooSmall, pair_at))? = R::from_pair(start, size);
        n += 1;
    }

    Ok(n)
}

/// Concatenate 32-bit big-endian cells into one u64. A nonzero cell above the low two is a value
/// wider than 64 bits, which a [`Region`] cannot hold, so it is [`ErrorKind::BadValue`] rather than
/// truncated to its low 64 bits.
fn cells(value: &[u8]) -> Result<u64, ErrorKind> {
    let mut number = 0u64;
    let (whole, _) = value.as_chunks::<4>();
    for cell in whole {
        if number >> 32 != 0 {
            return Err(ErrorKind::BadValue);
        }
        // An add, not an or: the shift leaves the low 32 bits zero, so the two agree, and an add
        // has no twin (`^` reads the same as `|` here) for a mutation run to report as alive.
        number = (number << 32) + u64::from(u32::from_be_bytes(*cell));
    }
    Ok(number)
}

/// A property header, as [`DeviceTreeBlob::property_header`] reads it.
struct PropertyHeader {
    length_bytes: usize,
    name_offset: usize,
    value_at: usize,
    next: usize,
}

/// Everything in the structure block is padded to a 4-byte boundary. `None` for a length so close
/// to `usize::MAX` that rounding up wraps, which only a 32-bit target's `u32` length can reach.
fn align4(n: usize) -> Option<usize> {
    n.checked_add(3).map(|up| up & !3)
}

/// Where the token after `n` bytes of padded data at `at` starts, or `Truncated` when the sum wraps.
fn skip_padded(at: usize, n: usize) -> Result<usize, ErrorKind> {
    align4(n)
        .and_then(|padded| at.checked_add(padded))
        .ok_or(ErrorKind::Truncated)
}

/// Where the token after a node's name starts: the name, its zero byte, and the padding to four bytes.
fn skip_name(at: usize, name: &[u8]) -> Result<usize, ErrorKind> {
    skip_padded(at, name.len().checked_add(1).ok_or(ErrorKind::Truncated)?)
}

/// The cursor arithmetic, on the values a 32-bit target's `usize` would overflow, which a 64-bit
/// host cannot reach through a blob (a blob's lengths are `u32`).
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_step_that_would_wrap_is_refused_and_a_normal_one_is_not() {
        assert_eq!(skip_padded(8, 5), Ok(16));
        assert_eq!(skip_padded(0, 0), Ok(0));
        assert_eq!(skip_padded(usize::MAX - 2, 4), Err(ErrorKind::Truncated));
        assert_eq!(skip_padded(0, usize::MAX - 2), Err(ErrorKind::Truncated));
        assert_eq!(skip_padded(0, usize::MAX), Err(ErrorKind::Truncated));
        assert_eq!(align4(usize::MAX - 3), Some(usize::MAX - 3));
        assert_eq!(align4(usize::MAX - 2), None);
        assert_eq!(skip_name(4, b"abc"), Ok(8));
    }
}

/// Machine-checked proofs, with Kani, of the device-tree parser's readers.
///
/// The device tree is untrusted boot input. The leaves are proved for every input: the big-endian
/// readers every field goes through, the padding helper, `cells` and `decode_regions`. `align4` is
/// proved for every `usize`, and overflows only within 3 of `usize::MAX`, where no caller reaches:
/// every length it is given comes from a blob, which is at most `MAXIMUM_TOTAL_SIZE_BYTES` through
/// `from_pointer` and at most `u32::MAX` bytes of header-declared length otherwise. Above the leaves,
/// the header checks of `from_bytes` and one step of the token walk are proved total over blobs of
/// a bounded size, which is as far as bounded model checking reaches; the model checker runs out
/// of memory on the whole walk even over 8 bytes of structure. The fuzz target
/// `device_tree_blob_walk` covers the whole walk from the other side.
#[cfg(kani)]
mod verification;
