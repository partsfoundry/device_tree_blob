//! The console: the `stdout-path` of `/chosen` and the aliases it may name it by.
//!
//! A tree names its console one of two ways. The value is either an absolute path to the node, or
//! an alias that the root's `/aliases` node maps to one. Both forms are read here, and the alias
//! form is the one section 3.3 of the Devicetree Specification describes.

use crate::{DeviceTreeBlob, Error, ErrorKind, Node};

impl<'a> DeviceTreeBlob<'a> {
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
    /// When `/chosen` or `stdout-path` is absent, this tries `linux,stdout-path`, the name some
    /// firmware (notably U-Boot before 2014) used. If neither property exists, it returns `Ok(None)`.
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
    /// use device_tree_blob::DeviceTreeBlob;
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
    /// The JH7110 board names its console by alias and gives it options; `tests/stdout_path.rs`
    /// covers both.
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
        let Some(path_and_options) = value.strip_suffix(&[0]) else {
            return Err(Error::new(ErrorKind::BadValue, value_at));
        };

        // Split at the first ':' to separate path/alias from options.
        let (path_or_alias, options) = match path_and_options.iter().position(|&b| b == b':') {
            Some(pos) => (&path_and_options[..pos], &path_and_options[pos + 1..]),
            None => (path_and_options, &[][..]),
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
}
