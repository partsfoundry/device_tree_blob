//! The settings a tree is read with.

use crate::MissingCellCounts;

/// The settings [`DeviceTreeBlob::from_bytes_with_options`](crate::DeviceTreeBlob::from_bytes_with_options)
/// reads a tree with. The default is what [`DeviceTreeBlob::from_bytes`](crate::DeviceTreeBlob::from_bytes)
/// uses.
///
/// # Examples
///
/// ```
/// use device_tree_blob::{MissingCellCounts, ReadOptions};
///
/// let options = ReadOptions::default().missing_cell_counts(MissingCellCounts::Inherited);
/// assert_eq!(options.missing_cell_counts_mode(), MissingCellCounts::Inherited);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReadOptions {
    missing_cell_counts: MissingCellCounts,
}

impl ReadOptions {
    /// These options with `missing_cell_counts` as the way to read a node that declares no
    /// `#address-cells` or `#size-cells`. [`MissingCellCounts::Strict`] is the default.
    #[must_use]
    #[doc(alias = "#address-cells")]
    #[doc(alias = "#size-cells")]
    pub const fn missing_cell_counts(mut self, missing_cell_counts: MissingCellCounts) -> Self {
        self.missing_cell_counts = missing_cell_counts;
        self
    }

    /// How these options read a node that declares no `#address-cells` or `#size-cells`.
    #[must_use]
    #[doc(alias = "#address-cells")]
    #[doc(alias = "#size-cells")]
    pub const fn missing_cell_counts_mode(&self) -> MissingCellCounts {
        self.missing_cell_counts
    }
}
