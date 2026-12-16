//! The settings a tree is read with.

use crate::{Error, ErrorKind, MAXIMUM_TOTAL_SIZE_BYTES, MissingCellCounts};

/// The settings a tree is read with. [`DeviceTreeBlob::from_bytes_with_options`](crate::DeviceTreeBlob::from_bytes_with_options)
/// and [`DeviceTreeBlob::from_pointer_with_options`](crate::DeviceTreeBlob::from_pointer_with_options)
/// read a tree with these; the default is what [`DeviceTreeBlob::from_bytes`](crate::DeviceTreeBlob::from_bytes)
/// and [`DeviceTreeBlob::from_pointer`](crate::DeviceTreeBlob::from_pointer) use.
///
/// # Examples
///
/// ```
/// use device_tree_blob::{MissingCellCounts, ReadOptions};
///
/// let options = ReadOptions::default().missing_cell_counts(MissingCellCounts::Inherited);
/// assert_ne!(options, ReadOptions::default());
/// ```
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReadOptions {
    pub(crate) missing_cell_counts: MissingCellCounts,
    pub(crate) maximum_total_size_bytes: usize,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self {
            missing_cell_counts: MissingCellCounts::default(),
            maximum_total_size_bytes: MAXIMUM_TOTAL_SIZE_BYTES,
        }
    }
}

impl ReadOptions {
    /// These options with `missing_cell_counts` as the way to read a node that declares no
    /// `#address-cells` or `#size-cells`. [`MissingCellCounts::Strict`] is the default.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[must_use]
    #[doc(alias = "#address-cells")]
    #[doc(alias = "#size-cells")]
    pub const fn missing_cell_counts(mut self, missing_cell_counts: MissingCellCounts) -> Self {
        self.missing_cell_counts = missing_cell_counts;
        self
    }

    /// These options with `maximum_total_size_bytes` as the largest `totalsize`
    /// [`DeviceTreeBlob::from_pointer_with_options`](crate::DeviceTreeBlob::from_pointer_with_options)
    /// will believe, refusing a larger one with [`ErrorKind::TooLarge`](crate::ErrorKind::TooLarge)
    /// before it builds a slice. [`MAXIMUM_TOTAL_SIZE_BYTES`], 2 MiB, is the default.
    ///
    /// A caller that knows its tree is larger raises the cap; one that wants a tighter bound than
    /// the default lowers it. A cap above `isize::MAX` reads as `isize::MAX`, the longest slice
    /// Rust can build, so a corrupt header is refused even with no bound wanted. A slice in hand
    /// needs no cap, so
    /// [`from_bytes_with_options`](crate::DeviceTreeBlob::from_bytes_with_options) ignores it.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::{DeviceTreeBlob, ReadOptions};
    ///
    /// let blob: &'static [u8] = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let options = ReadOptions::default().maximum_total_size_bytes(4 * 1024 * 1024);
    /// // SAFETY: `blob` is a whole device tree blob, readable and never written for the whole program.
    /// let tree = unsafe { DeviceTreeBlob::from_pointer_with_options(blob.as_ptr(), options) }?;
    /// assert_eq!(tree.total_size_bytes(), blob.len());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[must_use]
    #[doc(alias = "MAX_FDT_SIZE")]
    pub const fn maximum_total_size_bytes(mut self, maximum_total_size_bytes: usize) -> Self {
        self.maximum_total_size_bytes = maximum_total_size_bytes;
        self
    }
}

/// Refuse a header's `totalsize` above the cap a pointer read was given, or above `isize::MAX`
/// whatever the cap, at the size field. `from_raw_parts` requires a length of at most
/// `isize::MAX`, which a 32-bit `usize` can exceed. Proved exact in the verification module.
pub(crate) fn check_total_size(total: usize, maximum: usize) -> Result<(), Error> {
    if total > maximum.min(isize::MAX as usize) {
        return Err(Error::new(
            ErrorKind::TooLarge {
                total_size_bytes: total,
            },
            4,
        ));
    }
    Ok(())
}
