//! The console that `/chosen` names in its `stdout-path`, and the options a boot program passes it.
//!
//! The Devicetree Specification (section 3.6) gives `/chosen` a `stdout-path`: a device path, which
//! section 3.3 lets start with an alias, then optionally `:` and options the console reads, such as
//! `"serial0:115200n8"`. This module reads that value whole, so no caller cuts it at the `:`,
//! drops the zero byte and resolves the alias itself.

use crate::{DeviceTreeBlob, Error, ErrorKind, Node};

/// The console that `/chosen`'s `stdout-path` names: its node, and the options after the `:`.
///
/// [`DeviceTreeBlob::stdout`] hands one out. It is `Copy` and borrows the blob, as [`Node`] does.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy, Debug)]
pub struct Stdout<'a> {
    node: Node<'a>,
    options: Option<&'a [u8]>,
}

impl<'a> Stdout<'a> {
    /// The node the device path before the `:` names.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn node(&self) -> Node<'a> {
        self.node
    }

    /// The bytes after the first `:`, without the terminating zero byte, such as `b"115200n8"`;
    /// `None` when the value has no `:`.
    ///
    /// A value that ends in a bare `:` has an empty slice here, so `"serial0"` and `"serial0:"` are
    /// told apart. The bytes are the console's to read: the specification gives them no format.
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn options(&self) -> Option<&'a [u8]> {
        self.options
    }
}

impl<'a> DeviceTreeBlob<'a> {
    /// The console that `/chosen`'s `stdout-path` names, and its options; `Ok(None)` when the tree
    /// has no `/chosen` node or that node has no `stdout-path`.
    ///
    /// The value is a device path, optionally followed by `:` and options, ending in a zero byte,
    /// such as `"serial0:115200n8"` or `"/soc/serial@10000000"`. The part before the first `:` is
    /// read by [`find_device_path`](Self::find_device_path), so it may be a path from the root, an
    /// alias, or an alias followed by `/` and nodes below it, as Linux's `of_find_node_opts_by_path`
    /// and libfdt's `fdt_path_offset` read it. [`Stdout::options`] holds what follows the `:`.
    ///
    /// When `/chosen` has no `stdout-path`, its `linux,stdout-path` is read the same way: older
    /// firmware wrote the console under that name, and FreeBSD and Linux both fall back to it.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::BadValue`] at the value when it has no terminating zero byte, a zero byte
    ///   before its end, or an empty device path before the `:`.
    /// - [`ErrorKind::BadValue`] at an alias's value when the device path starts with an alias whose
    ///   value [`alias_path`](Self::alias_path) refuses.
    /// - [`ErrorKind::NotFound`] at the value when it is well formed and names no node: the path
    ///   leads nowhere, or the alias is undeclared or names no node.
    ///
    /// # Examples
    ///
    /// The JH7110 board names its console by alias, with options:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let console = tree.stdout()?.expect("the board names a console");
    /// assert_eq!(console.node().name(), b"serial@10000000");
    /// assert_eq!(console.options(), Some(&b"115200n8"[..]));
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "stdout-path")]
    #[doc(alias = "linux,stdout-path")]
    #[doc(alias = "of_stdout")]
    #[doc(alias = "of_find_node_opts_by_path")]
    pub fn stdout(&self) -> Result<Option<Stdout<'a>>, Error> {
        let Some(chosen) = self.find_node(b"/chosen") else {
            return Ok(None);
        };
        let value = match chosen.property_bytes(b"stdout-path") {
            Some(value) => value,
            None => match chosen.property_bytes(b"linux,stdout-path") {
                Some(value) => value,
                None => return Ok(None),
            },
        };
        self.console(value).map(Some)
    }

    /// The console `value`, a `stdout-path` value the walk handed out, names.
    fn console(&self, value: &'a [u8]) -> Result<Stdout<'a>, Error> {
        let value_at = self.offset_of(value);
        let refused = |kind| Error::new(kind, value_at);
        let Some(string) = value.strip_suffix(&[0]) else {
            return Err(refused(ErrorKind::BadValue));
        };
        if string.contains(&0) {
            return Err(refused(ErrorKind::BadValue));
        }
        let (path, options) = match string.iter().position(|&byte| byte == b':') {
            Some(colon) => (&string[..colon], Some(&string[colon + 1..])),
            None => (string, None),
        };
        if path.is_empty() {
            return Err(refused(ErrorKind::BadValue));
        }
        let node = self
            .find_device_path(path)?
            .ok_or_else(|| refused(ErrorKind::NotFound))?;
        Ok(Stdout { node, options })
    }
}
