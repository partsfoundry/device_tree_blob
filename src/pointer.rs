//! Reading a blob behind a raw pointer.

use crate::{DeviceTreeBlob, Error, ErrorKind, MAGIC, ReadOptions, check_total_size, header_field};

impl<'a> DeviceTreeBlob<'a> {
    /// Parse the blob at `pointer`, whose length the blob's own header gives.
    ///
    /// Reads the first 8 bytes alone, the magic and `totalsize`, and builds a slice over the
    /// whole blob only once the magic matches and the size is at most [`MAXIMUM_TOTAL_SIZE_BYTES`](crate::MAXIMUM_TOTAL_SIZE_BYTES). Every read is byte-wise, so `pointer` needs no alignment.
    ///
    /// # Safety
    ///
    /// `pointer` must point at a device tree blob, and for the whole of `'a`:
    ///
    /// - the blob's first 8 bytes, and then the `totalsize` bytes its header declares (at most
    ///   [`MAXIMUM_TOTAL_SIZE_BYTES`](crate::MAXIMUM_TOTAL_SIZE_BYTES)), must be readable memory, one allocation or mapping from
    ///   `pointer` on;
    /// - nothing may write to those bytes, neither this program nor a device nor other firmware,
    ///   since the tree hands out `&'a [u8]` borrows of them.
    ///
    /// The 8 bytes are read before anything is validated, which is the one leap of faith: a wrong pointer almost certainly fails the magic check that follows, but an unreadable one faults.
    ///
    /// # Errors
    ///
    /// Those of [`from_bytes`](Self::from_bytes), and [`ErrorKind::TooLarge`] when the header's
    /// `totalsize` is above [`MAXIMUM_TOTAL_SIZE_BYTES`](crate::MAXIMUM_TOTAL_SIZE_BYTES).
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
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "from_ptr")]
    pub unsafe fn from_pointer(pointer: *const u8) -> Result<Self, Error> {
        // SAFETY: the caller's contract for `from_pointer` is the one `from_pointer_with_options`
        // states under the default cap, and the default options carry that same cap.
        unsafe { Self::from_pointer_with_options(pointer, ReadOptions::default()) }
    }

    /// Parse the blob at `pointer` with `options`, whose
    /// [`maximum_total_size_bytes`](ReadOptions::maximum_total_size_bytes) is the largest
    /// `totalsize` to believe.
    ///
    /// Reads the first 8 bytes alone, the magic and `totalsize`, and builds a slice over the
    /// whole blob only once the magic matches and the size is at most the cap. Every read is
    /// byte-wise, so `pointer` needs no alignment, and a known larger tree reads without a copy.
    ///
    /// # Safety
    ///
    /// `pointer` must point at a device tree blob, and for the whole of `'a`:
    ///
    /// - the blob's first 8 bytes, and then the `totalsize` bytes its header declares (at most
    ///   the options' cap, read as `isize::MAX` when above it, so a cap of `usize::MAX` still
    ///   bounds the slice), must be readable memory, one allocation or mapping from `pointer` on;
    /// - nothing may write to those bytes, neither this program nor a device nor other firmware,
    ///   since the tree hands out `&'a [u8]` borrows of them.
    ///
    /// The 8 bytes are read before anything is validated, which is the one leap of faith: a wrong
    /// pointer almost certainly fails the magic check that follows, but an unreadable one faults.
    ///
    /// # Errors
    ///
    /// Those of [`from_bytes`](Self::from_bytes), and [`ErrorKind::TooLarge`] when the header's
    /// `totalsize` is above the options' cap, which [`ReadOptions::maximum_total_size_bytes`] sets.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub unsafe fn from_pointer_with_options(
        pointer: *const u8,
        options: ReadOptions,
    ) -> Result<Self, Error> {
        // Read just enough to learn how long the thing claims to be.
        // SAFETY: the caller's contract is that `pointer` points at a blob valid for `'a`. This reads only the magic and the size, the deliberate leap of faith the magic check on the next line exists to catch.
        let header = unsafe { core::slice::from_raw_parts(pointer, 8) };
        let magic = header_field(header, 0)?;
        if magic != MAGIC {
            return Err(Error::new(ErrorKind::BadMagic { found: magic }, 0));
        }
        let total = header_field(header, 4)? as usize;
        check_total_size(total, options.maximum_total_size_bytes)?;

        // SAFETY: the magic checked out, so `pointer` really is a blob, and `total` is the length it
        // declares for itself, now bounded by the cap and by `isize::MAX` as `from_raw_parts`
        // requires; the caller's contract covers the whole of it for `'a`.
        let bytes = unsafe { core::slice::from_raw_parts(pointer, total) };
        Self::from_bytes_with_options(bytes, options)
    }
}
