//! The error type: what a refusal was and where in the blob the parser met it.

// The items the documentation below links to.
#[cfg(doc)]
use crate::{
    DeviceTreeBlob, MAXIMUM_CELLS, MAXIMUM_DEPTH, MAXIMUM_TOTAL_SIZE_BYTES, Node, PciRange,
    ReadOptions, Region,
};

/// Why parsing the blob failed, and where.
///
/// [`kind`](Self::kind) names the fault and [`offset`](Self::offset) says where in the blob the
/// parser met it, as the standard library's `Utf8Error` keeps its position beside the fault rather
/// than inside it. Every refusal has a position, so every error carries one.
///
/// The fields are private and the type is `#[non_exhaustive]`, so a later field breaks no caller.
/// A caller matches on [`kind`](Self::kind):
///
/// ```
/// use device_tree_blob::{DeviceTreeBlob, ErrorKind};
///
/// let error = DeviceTreeBlob::from_bytes(&[0; 8]).unwrap_err();
/// assert!(matches!(error.kind(), ErrorKind::BadMagic { found: 0, .. }));
/// assert_eq!(error.offset(), 0);
/// assert_eq!(error.to_string(), "bad device tree magic 0x00000000 at byte offset 0x0");
/// ```
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Error {
    kind: ErrorKind,
    offset: usize,
}

/// Prints the offset in hexadecimal, as `Display` does and as a hex dump numbers its bytes.
impl core::fmt::Debug for Error {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Error")
            .field("kind", &self.kind)
            .field("offset", &format_args!("{:#x}", self.offset))
            .finish()
    }
}

impl Error {
    pub(crate) const fn new(kind: ErrorKind, offset: usize) -> Self {
        Error { kind, offset }
    }

    /// What was wrong.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, ErrorKind};
    ///
    /// let error = DeviceTreeBlob::from_bytes(&[0xd0, 0x0d]).unwrap_err();
    /// assert_eq!(error.kind(), ErrorKind::Truncated);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub const fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The byte offset, counted from the blob's first byte, of what the parser refused.
    ///
    /// - A fault in the header: the header field at fault. That is 0 for the magic, 4 for a
    ///   `totalsize` the blob does not hold or [`from_pointer`](DeviceTreeBlob::from_pointer)
    ///   will not believe, 24 for a `last_compatible_version` above 17, 20 for a `version` too
    ///   old, the field that places a block for a block out of place, and the field that places a block (or gives its size) for a block outside the blob.
    /// - A fault in the memory reservation block: the entry that wraps the address space, or the
    ///   one that would cross into the structure block.
    /// - A fault in the structure block's tokens, names or nesting: the token. A block that ends
    ///   before its end token reports where the next token would start.
    /// - A value of the wrong shape: the value. A `reg` pair that wraps the address space, or
    ///   holds a cell value wider than 64 bits, reports the pair; a `reg` of a CPU node that
    ///   holds no hardware ID or is not a whole number of them reports the value; and a `ranges`
    ///   entry of a Peripheral Component Interconnect (PCI) host bridge reports the entry. An
    ///   `interrupt-map` entry reports the entry, and a mask of the wrong width reports the mask.
    /// - A CPU node with no `reg`: where the node's contents start.
    /// - A bus address with no translation: the ancestor with no `ranges`, or the `ranges` value
    ///   with no window that holds the region.
    /// - A full output slice: the reservation entry, `reg` pair or node that found no room.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, ErrorKind};
    ///
    /// let mut blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ))
    /// .to_vec();
    /// blob[24..28].copy_from_slice(&18u32.to_be_bytes());
    /// let error = DeviceTreeBlob::from_bytes(&blob).unwrap_err();
    /// assert!(matches!(
    ///     error.kind(),
    ///     ErrorKind::UnsupportedVersion { last_compatible_version: 18, .. }
    /// ));
    /// assert_eq!(error.offset(), 24);
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub const fn offset(&self) -> usize {
        self.offset
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "{} at byte offset {:#x}", self.kind, self.offset)
    }
}

impl core::error::Error for Error {}

/// What was wrong with the blob: the [`kind`](Error::kind) of an [`Error`].
///
/// Each fault has its own variant, as libfdt separates `FDT_ERR_TRUNCATED`, `FDT_ERR_BADVALUE` and
/// `FDT_ERR_BADSTRUCTURE`, so a caller printing the error at boot names the fault the firmware made.
/// The enum is `#[non_exhaustive]`: a later fault gets its own variant without breaking a caller.
/// So is each variant with fields, so a later field breaks no caller either; match one with
/// `{ .. }`.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The first four bytes were not `0xd00dfeed`. Either the pointer is wrong or the
    /// bootloader did not hand over a device tree at all.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[non_exhaustive]
    BadMagic {
        /// The first four bytes, read big-endian.
        ///
        /// Name: ratified 2026-12-16 (UTC).
        found: u32,
    },
    /// The blob claims a version this parser does not read: its `last_compatible_version` is above
    /// 17, or its `version` is below 17 or below its own `last_compatible_version`.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[non_exhaustive]
    UnsupportedVersion {
        /// The header's `version`.
        ///
        /// Name: ratified 2026-12-16 (UTC).
        version: u32,
        /// The header's `last_compatible_version`.
        ///
        /// Name: ratified 2026-12-16 (UTC).
        last_compatible_version: u32,
    },
    /// The blob, or one of its blocks, ends before something it must hold: a block the header
    /// places runs past the blob's end, the strings block runs past the blob's end, a property's name
    /// offset lies past the strings block, a property's value runs past the structure block, or the
    /// walk reaches the end of the structure block without its end token.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    Truncated,
    /// A value has the wrong shape for what it holds: an integer property that is neither 4 nor 8
    /// bytes long, a node or property name with no terminating zero byte inside its block, a `reg`
    /// that does not fit a [`Region`] or a CPU node's hardware IDs, or a PCI host bridge's `ranges`
    /// that does not fit a [`PciRange`]. A `reg` does not fit for a cell count above
    /// [`MAXIMUM_CELLS`], a nonzero cell above the low two (a value wider than 64 bits), or a
    /// length that is not a whole number of (address, size) pairs, or of IDs on a CPU node; a CPU
    /// node's `reg` also does not fit for a zero cell count or an empty value.
    /// [`Node::pci_host_bridge_ranges`] lists how a `ranges` does not, and [`Node::interrupt_map`]
    /// how an `interrupt-map` entry does not.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    BadValue,
    /// A token this parser does not recognize. The structure block is malformed.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[non_exhaustive]
    BadToken {
        /// The token as read, big-endian.
        ///
        /// Name: ratified 2026-12-16 (UTC).
        token: u32,
    },
    /// The caller's output slice was full before
    /// [`node_properties`](DeviceTreeBlob::node_properties) had written a value for every matching
    /// node.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    BufferTooSmall,
    /// The structure block is not one tree: a node closes when none is open, the block's end
    /// token arrives while a node is still open, there is no root node or a second one, or a
    /// property lies outside every node or after its node's first child.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    BadStructure,
    /// The structure block nests deeper than [`MAXIMUM_DEPTH`].
    ///
    /// Name: ratified 2026-12-16 (UTC).
    TooDeep,
    /// The header's `totalsize` is larger than the cap the pointer read was given,
    /// [`MAXIMUM_TOTAL_SIZE_BYTES`] unless [`ReadOptions::maximum_total_size_bytes`] changes it, so
    /// [`from_pointer`](DeviceTreeBlob::from_pointer) or
    /// [`from_pointer_with_options`](DeviceTreeBlob::from_pointer_with_options) refused to build a
    /// slice of that length over memory nobody has checked.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[non_exhaustive]
    TooLarge {
        /// The size the header claims.
        ///
        /// Name: ratified 2026-12-16 (UTC).
        total_size_bytes: usize,
    },
    /// A `reg` pair whose `start + size` does not fit in 64 bits, so the region names memory that
    /// cannot exist, or a PCI host bridge's window whose end does not fit in 64 bits on either
    /// side.
    ///
    /// Refused rather than clamped, and here rather than left to [`Region::end`]: a caller deciding
    /// where RAM is should be told the firmware's memory map is impossible rather than quietly
    /// work around it.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    RegionOverflow,
    /// The header places its blocks where the specification forbids (section 5.1): a block starts
    /// inside the header, the memory reservation block is not on an 8-byte boundary or the
    /// structure block not on a 4-byte one, or the blocks are not in the order reservation,
    /// structure, strings, or one overlaps the next. A reservation list whose terminator does not
    /// end by the start of the structure block overlaps it.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "FDT_ERR_BADLAYOUT")]
    BadLayout,
    /// A bus address cannot be translated to the root's address space: a node between it and the
    /// root has no `ranges`, a translation barrier, or its `ranges` has no window that holds the
    /// whole region, or its child or parent addresses are wider than two cells, as a PCI bus's
    /// are; or the node is the root, which sits on no bus. [`Node::translate_to_root`] reports it,
    /// and so does [`Node::pci_host_bridge_ranges`] for a bridge that is the root, which has no
    /// parent bus whose address count could read its `ranges`.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    Untranslatable,
    /// A node declares no `#address-cells` or no `#size-cells`, and either the readings of that in
    /// use differ on what its children's addresses or sizes take, or no node on the path declares
    /// the count at all, so its children's `reg` or `ranges` cannot be read with confidence.
    /// Reported at the node's begin token, only by a tree read with
    /// [`MissingCellCounts::Strict`](crate::MissingCellCounts::Strict), the default.
    ///
    /// The Devicetree Specification (section 2.3.5) gives the node the defaults 2 and 1, as
    /// libfdt and the `fdt` crate read it; Linux takes the nearest declaring ancestor's count, and
    /// falls back to 1 and 1 when none declares one. The strict mode reads a count only when the
    /// specification and Linux agree on it: a default the nearest declaring ancestor repeats, or a
    /// size count of 1 where no node on the path declares one. It refuses an address count where
    /// no node on the path declares one, the root's children included. The table on
    /// [`MissingCellCounts`](crate::MissingCellCounts) lists the other readers.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    AmbiguousCellCounts,
    /// A reference that is well formed names no node: an `interrupt-parent`, an
    /// `interrupts-extended` entry or an `interrupt-map` entry whose handle is the `phandle` of no
    /// node, or a `/chosen` `stdout-path` whose device path leads nowhere
    /// ([`stdout`](DeviceTreeBlob::stdout)). Reported at the offset
    /// of the value that refers, so the caller sees which property points nowhere.
    ///
    /// A reference that is not well formed, such as an `interrupt-parent` value that is not one
    /// cell, is [`ErrorKind::BadValue`] instead.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    NotFound,
}

/// Prints the magic and the token in hexadecimal, as `Display` does; the other fields stay decimal.
impl core::fmt::Debug for ErrorKind {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ErrorKind::BadMagic { found } => formatter
                .debug_struct("BadMagic")
                .field("found", &format_args!("{found:#x}"))
                .finish(),
            ErrorKind::UnsupportedVersion {
                version,
                last_compatible_version,
            } => formatter
                .debug_struct("UnsupportedVersion")
                .field("version", version)
                .field("last_compatible_version", last_compatible_version)
                .finish(),
            ErrorKind::Truncated => formatter.write_str("Truncated"),
            ErrorKind::BadValue => formatter.write_str("BadValue"),
            ErrorKind::BadToken { token } => formatter
                .debug_struct("BadToken")
                .field("token", &format_args!("{token:#x}"))
                .finish(),
            ErrorKind::BufferTooSmall => formatter.write_str("BufferTooSmall"),
            ErrorKind::BadStructure => formatter.write_str("BadStructure"),
            ErrorKind::TooDeep => formatter.write_str("TooDeep"),
            ErrorKind::TooLarge { total_size_bytes } => formatter
                .debug_struct("TooLarge")
                .field("total_size_bytes", total_size_bytes)
                .finish(),
            ErrorKind::RegionOverflow => formatter.write_str("RegionOverflow"),
            ErrorKind::BadLayout => formatter.write_str("BadLayout"),
            ErrorKind::Untranslatable => formatter.write_str("Untranslatable"),
            ErrorKind::AmbiguousCellCounts => formatter.write_str("AmbiguousCellCounts"),
            ErrorKind::NotFound => formatter.write_str("NotFound"),
        }
    }
}

impl core::fmt::Display for ErrorKind {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ErrorKind::BadMagic { found } => {
                write!(formatter, "bad device tree magic {found:#010x}")
            }
            ErrorKind::UnsupportedVersion {
                version,
                last_compatible_version,
            } => write!(
                formatter,
                "unsupported device tree version {version} (last compatible version {last_compatible_version})"
            ),
            ErrorKind::Truncated => formatter.write_str("device tree truncated"),
            ErrorKind::BadValue => {
                formatter.write_str("malformed device tree property value or name")
            }
            ErrorKind::BadToken { token } => {
                write!(formatter, "unknown device tree token {token:#x}")
            }
            ErrorKind::BufferTooSmall => formatter.write_str("output slice too small"),
            ErrorKind::BadStructure => formatter.write_str("device tree structure is not one tree"),
            ErrorKind::TooDeep => formatter.write_str("device tree nests deeper than the maximum"),
            ErrorKind::TooLarge { total_size_bytes } => write!(
                formatter,
                "device tree claims {total_size_bytes} bytes, above the ceiling"
            ),
            ErrorKind::RegionOverflow => {
                formatter.write_str("region wraps the 64-bit address space")
            }
            ErrorKind::BadLayout => formatter.write_str("device tree blocks misplaced"),
            ErrorKind::Untranslatable => {
                formatter.write_str("bus address has no translation to the root")
            }
            ErrorKind::AmbiguousCellCounts => formatter.write_str(
                "cell counts undeclared: the readings differ, or no node on the path declares them",
            ),
            ErrorKind::NotFound => formatter.write_str("reference names no device tree node"),
        }
    }
}

/// Attaches the offset a refusal was met at to a private reader's [`ErrorKind`].
pub(crate) trait AtOffset<T> {
    fn at_offset(self, offset: usize) -> Result<T, Error>;
}

impl<T> AtOffset<T> for Result<T, ErrorKind> {
    fn at_offset(self, offset: usize) -> Result<T, Error> {
        self.map_err(|kind| Error::new(kind, offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern crate std;
    use std::string::{String, ToString};
    use std::vec::Vec;

    /// Each kind displays as its own message, in lower case and with no closing period, and an
    /// error displays its kind and its offset in hexadecimal.
    #[test]
    fn every_kind_displays_as_its_own_message() {
        let all = [
            ErrorKind::BadMagic { found: 0x1234_5678 },
            ErrorKind::UnsupportedVersion {
                version: 17,
                last_compatible_version: 18,
            },
            ErrorKind::Truncated,
            ErrorKind::BadValue,
            ErrorKind::BadToken { token: 7 },
            ErrorKind::BufferTooSmall,
            ErrorKind::BadStructure,
            ErrorKind::TooDeep,
            ErrorKind::TooLarge {
                total_size_bytes: 3 << 20,
            },
            ErrorKind::RegionOverflow,
            ErrorKind::BadLayout,
            ErrorKind::Untranslatable,
            ErrorKind::AmbiguousCellCounts,
            ErrorKind::NotFound,
        ];
        let shown: Vec<String> = all.iter().map(|kind| kind.to_string()).collect();
        for (index, text) in shown.iter().enumerate() {
            assert!(!text.is_empty());
            assert_eq!(*text, text.to_lowercase(), "{text:?} is not lower case");
            assert!(!text.ends_with('.'), "{text:?} ends with a period");
            assert!(
                !shown[..index].contains(text),
                "two kinds display as {text:?}"
            );
        }
        assert_eq!(shown[0], "bad device tree magic 0x12345678");
        assert_eq!(
            shown[1],
            "unsupported device tree version 17 (last compatible version 18)"
        );
        assert_eq!(shown[4], "unknown device tree token 0x7");
        assert_eq!(shown[5], "output slice too small");
        assert_eq!(shown[6], "device tree structure is not one tree");
        assert_eq!(shown[10], "device tree blocks misplaced");
        assert_eq!(shown[11], "bus address has no translation to the root");
        assert_eq!(
            shown[8],
            "device tree claims 3145728 bytes, above the ceiling"
        );
        assert_eq!(
            Error::new(ErrorKind::Truncated, 0x48).to_string(),
            "device tree truncated at byte offset 0x48"
        );
    }
}
