//! The `/aliases` node: the short names a bootloader or an operating system gives devices, the
//! paths they stand for, and the device paths that start with one.
//!
//! The Devicetree Specification (section 3.3) makes every property of `/aliases` an alias: the
//! property name is the alias, and its value is the full path of a node. A client program that
//! reads a device path, the `/chosen` `stdout-path` of section 3.5 included, must detect an alias
//! there and use it. This module is that read, so no caller writes the walk itself.
//!
//! A value that is not one path from the root, ending in a zero byte, is refused rather than read,
//! as libfdt's `fdt_get_alias_namelen` refuses one, because the path it would give is a prefix of
//! some other string or a path relative to wherever the caller stands.
//!
//! [`find_node`](DeviceTreeBlob::find_node) takes absolute paths only and resolves no alias; the
//! device-path lookup here is the call that does.

use crate::{DeviceTreeBlob, Error, ErrorKind, Node, names_node};

impl<'a> DeviceTreeBlob<'a> {
    /// The path the alias `alias` names in the root's `/aliases` node; `Ok(None)` when the tree has
    /// no `/aliases` node or that node has no property `alias`.
    ///
    /// `alias` is the property name, `"serial0"`, not the path it stands for. The path comes back
    /// without its terminating zero byte, and is the full path of a node, so a caller hands it to
    /// [`find_node`](Self::find_node), which reads it as it reads any other path. An alias may name
    /// a node that has children, as section 3.3 allows: the value is a path, and the node need not
    /// be a leaf. [`find_device_path`](Self::find_device_path) reads an alias and the path below
    /// it in one call.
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
                return device_path(property.value(), self.offset_of(property.value())).map(Some);
            }
        }
        Ok(None)
    }

    /// The node a device path names, as section 3.3 of the Devicetree Specification reads one;
    /// `Ok(None)` when no node is there.
    ///
    /// A path that starts with `/` is read as [`find_node`](Self::find_node) reads it. Any other
    /// path starts with an alias name and ends at the first `/` or at its end: the alias is resolved
    /// through [`alias_path`](Self::alias_path), and the components after the `/` name nodes below
    /// the node the alias names. So `"serial0"` is the node the alias `serial0` names, and
    /// `"serial0/port"` a child of it. An empty component (`"serial0/"`, `"serial0//port"`) names
    /// no node, as it does in a path from the root.
    ///
    /// The `:` and the options after it in a `/chosen` `stdout-path` value such as
    /// `"serial0:115200n8"` are no part of a device path, so the caller cuts them off first.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadValue`] at the alias's value when the path starts with an alias whose value
    /// [`alias_path`](Self::alias_path) refuses. An alias the tree does not declare, or one with
    /// no `/aliases` node to declare it, is `Ok(None)`.
    ///
    /// # Examples
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let serial = tree.find_device_path("serial0")?.expect("the console's alias");
    /// assert_eq!(serial.name(), b"serial@10000000");
    /// let by_path = tree.find_device_path("/soc/serial@10000000")?.expect("the console");
    /// assert_eq!(by_path.name(), serial.name());
    /// assert!(tree.find_device_path("no-such-alias")?.is_none());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "fdt_path_offset")]
    #[doc(alias = "of_find_node_by_path")]
    pub fn find_device_path(&self, path: impl AsRef<[u8]>) -> Result<Option<Node<'a>>, Error> {
        let path = path.as_ref();
        if path.starts_with(b"/") {
            return Ok(self.find_node(path));
        }
        let (alias, below) = match path.iter().position(|&byte| byte == b'/') {
            Some(slash) => (&path[..slash], Some(&path[slash + 1..])),
            None => (path, None),
        };
        // The path `alias_path` hands out starts with `/`, so `find_node` reads it whole and this
        // never reaches an alias twice.
        let Some(aliased) = self.alias_path(alias)? else {
            return Ok(None);
        };
        let Some(node) = self.find_node(aliased) else {
            return Ok(None);
        };
        Ok(match below {
            None => Some(node),
            Some(below) => descend(node, below),
        })
    }
}

/// The node the components of `below` name, walking down from `node`; `None` when one names no
/// child. An empty component names nothing, so a `below` that is empty or ends in `/` finds nothing.
fn descend<'a>(mut node: Node<'a>, below: &[u8]) -> Option<Node<'a>> {
    for component in below.split(|&byte| byte == b'/') {
        node = node
            .children()
            .find(|child| names_node(component, child.name))?;
    }
    Some(node)
}

/// `value`, an `/aliases` property value that starts at `value_at` in the blob, as the device path
/// it holds.
///
/// A path is one string that starts at the root and ends in a zero byte, so a value with no
/// terminating zero byte, a second string after the first, or a first byte other than `/` is
/// [`ErrorKind::BadValue`] at `value_at`. libfdt's `fdt_get_alias_namelen` refuses the first and
/// third as it reads an alias; the second it accepts and reads as its first string, up to the first
/// zero byte, so this crate is the stricter of the two.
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
