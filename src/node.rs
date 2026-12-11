//! The node handle and the walks over nodes, children and properties.

use crate::{DeviceTreeBlob, Token, Tokens, lists_entry, names_node};

/// One node of the tree: a handle to where it lies in the blob, which reads nothing until asked.
///
/// [`DeviceTreeBlob::root`], [`DeviceTreeBlob::nodes`], [`DeviceTreeBlob::find_node`],
/// [`DeviceTreeBlob::find_compatible`] and [`Node::children`] hand one out. It is `Copy` and borrows the blob, as the tree does, and every
/// walk from it finds only what [`DeviceTreeBlob::from_bytes`] accepted, so no walk from it meets a
/// malformed token. A method that returns a `Result` fails only on the shape of a value it reads or
/// on a full output slice.
#[derive(Clone, Copy)]
pub struct Node<'a> {
    pub(crate) tree: DeviceTreeBlob<'a>,
    pub(crate) name: &'a [u8],
    /// Where the node's properties start, just after its name.
    pub(crate) contents_at: usize,
    /// The node's own depth: 1 for the root.
    pub(crate) depth: usize,
}

impl<'a> DeviceTreeBlob<'a> {
    /// The first node, in the order of [`nodes`](Self::nodes), whose `compatible` property lists
    /// the entry `compatible`; `None` when no node does.
    ///
    /// A match on any zero-byte-separated entry counts, and the empty piece after the final zero
    /// byte is not an entry. Pass the entry without a trailing zero byte: `"ns16550a"`, not
    /// `"ns16550a\0"`. The root is searched too, as libfdt's
    /// `fdt_node_offset_by_compatible` and Linux's `of_find_compatible_node` search it. The node it
    /// returns reads its own registers with [`Node::register_regions`] and translates them with
    /// [`Node::translate_to_root`].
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
    /// let serial = tree.find_compatible("ns16550a").expect("QEMU's UART");
    /// assert_eq!(serial.name(), b"serial@10000000");
    /// assert!(tree.find_compatible("ns16550").is_none());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "fdt_node_offset_by_compatible")]
    #[doc(alias = "of_find_compatible_node")]
    #[doc(alias = "fdt_find_compatible")]
    pub fn find_compatible(&self, compatible: impl AsRef<[u8]>) -> Option<Node<'a>> {
        let compatible = compatible.as_ref();
        self.compatible_nodes(compatible).next()
    }

    /// Every node, in the order of [`nodes`](Self::nodes), whose `compatible` property lists the
    /// entry `compatible`, matched as [`find_compatible`](Self::find_compatible) matches one, root
    /// included. Pass the entry without a trailing zero byte: `"ns16550a"`, not `"ns16550a\0"`.    ///
    /// # Examples
    ///
    /// QEMU's riscv64 `virt` machine has eight `virtio,mmio` transports:
    ///
    /// ```
    /// use device_tree_blob::DeviceTreeBlob;
    ///
    /// let blob = include_bytes!(concat!(
    ///     env!("CARGO_MANIFEST_DIR"),
    ///     "/tests/fixtures/qemu-riscv64-virt.dtb"
    /// ));
    /// let tree = DeviceTreeBlob::from_bytes(blob)?;
    /// assert_eq!(tree.compatible_nodes("virtio,mmio").count(), 8);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "for_each_compatible_node")]
    pub fn compatible_nodes<'c>(
        &self,
        compatible: &'c (impl AsRef<[u8]> + ?Sized),
    ) -> CompatibleNodes<'a, 'c> {
        CompatibleNodes {
            nodes: self.nodes(),
            compatible: compatible.as_ref(),
        }
    }

    /// The node at `path`, such as `"/soc/serial@10000000"`; `None` when no node is there.
    ///
    /// A path that starts with `/` names the root alone, or one node per component below it. Each
    /// component names a child as the lookups by name do: its whole name, or, when the component
    /// carries no unit address, its name before one, so `"/soc/serial"` finds
    /// `/soc/serial@10000000`. The first child that matches is taken. A path with an empty
    /// component (`"//soc"`, `"/soc/"`) names no node.
    ///
    /// A path that does not start with `/` begins with an alias name, which section 3.3 of the
    /// Devicetree Specification lets a client program use as all or part of a device path:
    /// `"serial0"` is the node [`alias_path`](Self::alias_path) names, and `"serial0/port"` one of
    /// that node's children. A tree with no `/aliases` node, no alias of that name, or a malformed
    /// value for it names no node. The colon and what follows it in a `/chosen` `stdout-path` value
    /// such as `"serial0:115200n8"` are the caller's to cut off, since section 3.5 says the `:`
    /// ends the path; this reads a path and nothing else.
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
    /// assert_eq!(tree.find_node("serial0").map(|node| node.name()), Some(serial.name()));
    /// assert!(tree.find_node("soc").is_none());
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    #[doc(alias = "fdt_path_offset")]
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
            let (alias, rest) = split_first_component(path);
            let node = self.find_node_bytes(self.alias_path(alias).ok()??)?;
            return match rest {
                None => Some(node),
                Some(rest) => descend(node, rest),
            };
        };
        if below_root.is_empty() {
            return Some(self.root());
        }
        descend(self.root(), below_root)
    }
}

impl core::fmt::Debug for Node<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Node")
            .field("name", &format_args!("{}", self.name.escape_ascii()))
            .field("depth", &self.depth)
            .field("contents_offset", &self.contents_at)
            .finish()
    }
}

impl<'a> Node<'a> {
    /// The node's name, unit address included: `b"serial@10000000"`, or `b""` for the root.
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
    /// let serial = tree.find_node("/soc/serial").expect("QEMU's UART");
    /// assert_eq!(serial.name(), b"serial@10000000");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn name(&self) -> &'a [u8] {
        self.name
    }

    /// The raw value of the node's own property `name`; `None` when the node has none. Nothing is
    /// inherited from a parent.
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
    /// let chosen = tree.find_node("/chosen").expect("QEMU writes /chosen");
    /// assert!(chosen.property("stdout-path").is_some());
    /// assert_eq!(chosen.property("no-such-property"), None);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn property(&self, name: impl AsRef<[u8]>) -> Option<&'a [u8]> {
        self.property_bytes(name.as_ref())
    }

    /// The body of [`property`](Self::property), with `name` as bytes.
    pub(crate) fn property_bytes(&self, name: &[u8]) -> Option<&'a [u8]> {
        let mut tokens = self.walk();
        while let Ok(Some((
            depth,
            Token::Property {
                name: found, value, ..
            },
        ))) = tokens.step()
        {
            if depth == self.depth && found.is(name) {
                return Some(value);
            }
        }
        None
    }

    /// The node's own properties, in the order the blob holds them.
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
    /// assert!(root.properties().any(|property| property.name() == b"#address-cells"));
    /// for property in root.properties() {
    ///     assert!(!property.name().is_empty());
    /// }
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn properties(&self) -> Properties<'a> {
        Properties {
            tokens: Some(self.walk()),
            depth: self.depth,
        }
    }

    /// The node's children, in the order the blob holds them; their own children are not visited.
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
    /// let cpus = tree.find_node("/cpus").expect("QEMU writes /cpus");
    /// let harts = cpus
    ///     .children()
    ///     .filter(|child| child.property("device_type") == Some(b"cpu\0"))
    ///     .count();
    /// assert!(harts >= 1);
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn children(&self) -> Children<'a> {
        Children {
            tokens: Some(self.walk()),
            depth: self.depth,
        }
    }

    /// A walk over the node's contents, from its first property.
    fn walk(&self) -> Tokens<'a> {
        Tokens {
            tree: self.tree,
            at: self.contents_at,
            token_at: self.contents_at,
            depth: self.depth,
        }
    }
}

/// One property of a node: its name and its raw value, as the blob holds them.
///
/// [`Node::properties`] hands these out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Property<'a> {
    pub(crate) name: &'a [u8],
    pub(crate) value: &'a [u8],
}

impl<'a> Property<'a> {
    /// The property's name, from the strings block: `b"compatible"`.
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
    /// let serial = tree.find_node("/soc/serial").expect("QEMU's UART");
    /// let compatible = serial
    ///     .properties()
    ///     .find(|property| property.name() == b"compatible")
    ///     .expect("the UART says what it is");
    /// assert_eq!(compatible.value(), b"ns16550a\0");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn name(&self) -> &'a [u8] {
        self.name
    }

    /// The property's raw value, which may be empty: a property with no value is a flag.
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
    /// let serial = tree.find_node("/soc/serial").expect("QEMU's UART");
    /// let compatible = serial
    ///     .properties()
    ///     .find(|property| property.name() == b"compatible")
    ///     .expect("the UART says what it is");
    /// assert_eq!(compatible.value(), b"ns16550a\0");
    /// # Ok::<(), device_tree_blob::Error>(())
    /// ```
    pub fn value(&self) -> &'a [u8] {
        self.value
    }
}

/// Every node of a tree, in the order the blob holds them; [`DeviceTreeBlob::nodes`].
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Nodes<'a> {
    /// `None` once the walk has ended.
    pub(crate) tokens: Option<Tokens<'a>>,
}

impl<'a> Iterator for Nodes<'a> {
    type Item = Node<'a>;

    fn next(&mut self) -> Option<Node<'a>> {
        let tokens = self.tokens.as_mut()?;
        loop {
            match tokens.step() {
                Ok(Some((depth, Token::BeginNode { name }))) => {
                    return Some(Node {
                        tree: tokens.tree,
                        name,
                        contents_at: tokens.at,
                        depth,
                    });
                }
                Ok(Some(_)) => {}
                // `from_bytes` walked the same tokens, so the walk meets no error; one would end
                // it.
                Ok(None) | Err(_) => {
                    self.tokens = None;
                    return None;
                }
            }
        }
    }
}

impl core::iter::FusedIterator for Nodes<'_> {}

/// The children of one node; [`Node::children`].
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Children<'a> {
    /// `None` once the node has closed.
    pub(crate) tokens: Option<Tokens<'a>>,
    /// The parent's depth.
    pub(crate) depth: usize,
}

impl<'a> Iterator for Children<'a> {
    type Item = Node<'a>;

    fn next(&mut self) -> Option<Node<'a>> {
        let tokens = self.tokens.as_mut()?;
        loop {
            match tokens.step() {
                Ok(Some((depth, Token::BeginNode { name }))) if depth == self.depth + 1 => {
                    return Some(Node {
                        tree: tokens.tree,
                        name,
                        contents_at: tokens.at,
                        depth,
                    });
                }
                Ok(Some((depth, Token::EndNode))) if depth == self.depth => break,
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => break,
            }
        }
        self.tokens = None;
        None
    }
}

impl core::iter::FusedIterator for Children<'_> {}

/// The properties of one node; [`Node::properties`].
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct Properties<'a> {
    /// `None` once the node's properties have ended.
    pub(crate) tokens: Option<Tokens<'a>>,
    /// The node's depth.
    pub(crate) depth: usize,
}

impl<'a> Iterator for Properties<'a> {
    type Item = Property<'a>;

    fn next(&mut self) -> Option<Property<'a>> {
        let tokens = self.tokens.as_mut()?;
        // A node's properties come before its first child, as `from_bytes` checked, so the first
        // token that is not a property of this node ends them.
        if let Ok(Some((depth, Token::Property { name, value, .. }))) = tokens.step()
            && depth == self.depth
            && let Ok(name) = name.read()
        {
            return Some(Property { name, value });
        }
        self.tokens = None;
        None
    }
}

impl core::iter::FusedIterator for Properties<'_> {}

/// The nodes whose `compatible` property lists one entry, in document order;
/// [`DeviceTreeBlob::compatible_nodes`].
#[must_use = "iterators are lazy and do nothing unless consumed"]
#[derive(Clone, Debug)]
pub struct CompatibleNodes<'a, 'c> {
    nodes: Nodes<'a>,
    /// The entry asked for, without a trailing zero byte.
    compatible: &'c [u8],
}

impl<'a> Iterator for CompatibleNodes<'a, '_> {
    type Item = Node<'a>;

    fn next(&mut self) -> Option<Node<'a>> {
        let compatible = self.compatible;
        self.nodes.find(|node| {
            node.property_bytes(b"compatible")
                .is_some_and(|value| lists_entry(value, compatible))
        })
    }
}

impl core::iter::FusedIterator for CompatibleNodes<'_, '_> {}

/// A path's first component, and the rest of the path after the `/` that ends it; `None` when the
/// component is the whole path.
fn split_first_component(path: &[u8]) -> (&[u8], Option<&[u8]>) {
    match path.iter().position(|&b| b == b'/') {
        Some(end) => (&path[..end], Some(&path[end + 1..])),
        None => (path, None),
    }
}

/// The node the components of `below` name, walking down from `node`; `None` when one names no
/// child. An empty component names nothing, so a rest that ends in `/` finds nothing.
fn descend<'a>(mut node: Node<'a>, below: &[u8]) -> Option<Node<'a>> {
    for component in below.split(|&b| b == b'/') {
        node = node
            .children()
            .find(|child| names_node(component, child.name))?;
    }
    Some(node)
}
