//! The `/aliases` node: the short names a bootloader or an operating system gives devices, the
//! paths they stand for, and the device paths that start with one.
//!
//! The Devicetree Specification (section 3.3) makes every property of `/aliases` an alias: the
//! property name is the alias, and its value is the full path of a node. A client program that
//! reads a device path, the `/chosen` `stdout-path` of section 3.6 included, must detect an alias
//! there and use it. This module is that read, so no caller writes the walk itself. `aliases` lists
//! every alias at once.
//!
//! A value that is not one path from the root, ending in a zero byte, is refused rather than read,
//! as libfdt's `fdt_get_alias_namelen` refuses one, because the path it would give is a prefix of
//! some other string or a path relative to wherever the caller stands.
//!
//! [`find_node`](DeviceTreeBlob::find_node) takes absolute paths only and resolves no alias; the
//! device-path lookup here is the call that does.

use crate::node::Properties;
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
    ///
    /// Name: ratified 2026-12-16 (UTC).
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
    ///
    /// Name: ratified 2026-12-16 (UTC).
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

    /// Every alias in the root's `/aliases` node, as an iterator of [`Alias`].
    ///
    /// The aliases come in the order the blob holds them. A tree with no `/aliases` node, or an
    /// empty one, lists none. A property with an empty name is skipped, because
    /// [`alias_path`](Self::alias_path) reads the empty name as naming no alias; every other
    /// property is listed, and two with one name are both listed, each with its own value; for the
    /// second, [`alias_path`](Self::alias_path) gives the first one's path. A `phandle` property in
    /// `/aliases` is listed like any other, and [`Alias::path`] reads its four-byte cell as
    /// `alias_path("phandle")` does: a cell below `0x2F00_0000`, which covers every phandle `dtc`
    /// assigns, does not start with `/` and is [`ErrorKind::BadValue`]. A value that is not one
    /// absolute path is reported by [`Alias::path`] at that alias, and the walk goes on to the next
    /// one.
    ///
    /// # Examples
    ///
    /// The JH7110 board's tree, which declares nine aliases:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/jh7110-starfive-visionfive-2-v1.3b.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// let serial: Vec<&[u8]> = tree
    ///     .aliases()
    ///     .map(|alias| alias.name())
    ///     .filter(|name| name.starts_with(b"serial"))
    ///     .collect();
    /// assert_eq!(serial, [b"serial0"]);
    /// assert_eq!(tree.aliases().count(), 9);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    #[doc(alias = "of_alias_scan")]
    pub fn aliases(&self) -> Aliases<'a> {
        Aliases {
            properties: self.find_node(b"/aliases").map(|node| node.properties()),
        }
    }
}

/// Every alias of a tree; [`DeviceTreeBlob::aliases`] hands this out.
///
/// Name: ratified 2026-12-16 (UTC).
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Aliases<'a> {
    /// The properties of `/aliases`; `None` when the tree has no such node.
    properties: Option<Properties<'a>>,
}

impl<'a> Iterator for Aliases<'a> {
    type Item = Alias<'a>;

    fn next(&mut self) -> Option<Alias<'a>> {
        loop {
            let property = self.properties.as_mut()?.next()?;
            if property.name().is_empty() {
                continue;
            }
            return Some(Alias {
                name: property.name,
                value: property.value,
                value_at: property.value_at,
            });
        }
    }
}

impl core::iter::FusedIterator for Aliases<'_> {}

/// One property of `/aliases`: the alias and the value that names its path.
///
/// [`DeviceTreeBlob::aliases`] hands these out. The item is an `Alias` and not a `Result` so that
/// a malformed value is reported by [`path`](Self::path) while the caller still holds the alias's
/// name, and the walk goes on to the next property.
///
/// Name: ratified 2026-12-16 (UTC).
#[derive(Clone, Copy)]
pub struct Alias<'a> {
    name: &'a [u8],
    value: &'a [u8],
    /// Where the value starts in the blob, so a refusal names it.
    value_at: usize,
}

impl core::fmt::Debug for Alias<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Alias")
            .field("name", &format_args!("{}", self.name.escape_ascii()))
            .field("value", &format_args!("{}", self.value.escape_ascii()))
            .finish()
    }
}

impl<'a> Alias<'a> {
    /// The alias, the property's name: `b"serial0"`.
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
    /// let first = tree.aliases().next().expect("the board declares aliases");
    /// assert_eq!(first.name(), b"ethernet0");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn name(&self) -> &'a [u8] {
        self.name
    }

    /// The path the alias names, without its terminating zero byte, checked as
    /// [`alias_path`](DeviceTreeBlob::alias_path) checks a value. For an alias whose name an earlier
    /// property already holds, `alias_path` gives the earlier one's path.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadValue`] at the value when it is not one absolute path ending in a zero
    /// byte: no terminating zero byte, a second string after the first, or a path that does not
    /// start with `/`.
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
    /// let serial = tree
    ///     .aliases()
    ///     .find(|alias| alias.name() == b"serial0")
    ///     .expect("the console's alias");
    /// assert_eq!(serial.path()?, b"/soc/serial@10000000");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    ///
    /// Name: ratified 2026-12-16 (UTC).
    pub fn path(&self) -> Result<&'a [u8], Error> {
        device_path(self.value, self.value_at)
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
pub(crate) fn device_path(value: &[u8], value_at: usize) -> Result<&[u8], Error> {
    let refused = Error::new(ErrorKind::BadValue, value_at);
    let Some(path) = value.strip_suffix(&[0]) else {
        return Err(refused);
    };
    if !path.starts_with(b"/") || path.contains(&0) {
        return Err(refused);
    }
    Ok(path)
}
