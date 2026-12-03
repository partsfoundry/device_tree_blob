# Changelog

Dates are UTC. One line per release, what changed and why, so a reader of the diff has the
sentence beside it.

## Unreleased

- `MAXIMUM_DEPTH` loses its `FDT_MAX_DEPTH` search alias, and the size and depth limits say they are
  this crate's own choices. No value changes.

## 0.1.0-pre.1

- First version.
- `from_bytes` accepts an empty strings block that starts at the blob's end, where a tree with no
  properties puts it and libfdt accepts it. A strings block offset past the end is still
  `Truncated` at byte 12.
- A lookup reads a property name from inside the strings block alone, as the specification and
  libfdt read one. The header must place the block (`size_dt_strings` bytes) inside the blob. A
  name offset at or past the block's end is `Truncated`. A name with no terminating zero byte
  inside the block is `BadValue`.
- `from_bytes` walks the reservation block and the whole structure block once and refuses a blob
  that is not one tree, so every lookup answers an accepted blob the same way. A lookup then fails
  only on the shape of a value it reads or a full output slice.
- A lookup by name takes the whole name or the name before its unit address. `b"serial"` no
  longer names `serial-bus`, and an empty name names no node. A caller that passed `b"x@"` passes
  `b"x"`.
- `node_properties` refuses a full output slice with `BufferTooSmall`, as the region lookups do.
- `Error` is a struct of a kind and a byte offset. `Error::kind` returns an `ErrorKind`, which holds
  the variants `Error` held, and `Error::offset` returns where in the blob the walk stopped. A
  caller that matched `Err(Error::Truncated)` matches `err.kind()` against
  `ErrorKind::Truncated`. `Error` displays its kind and its offset.
- `TooManyRegions` is now `BufferTooSmall`, the name of a full output slice for all six lookups
  that fill one, `node_properties` among them.
- The variants with a value name it: `BadMagic { found }`, `BadToken { token }`,
  `UnsupportedVersion { last_compatible_version }` and `TooLarge { total_size_bytes }`. Each is
  `#[non_exhaustive]`, so a pattern ends in `..`.
- `Error` and `ErrorKind` are `Clone`, `Copy`, `PartialEq`, `Eq` and `Hash`, and each message is
  lower case with no closing period. `BadStructure` reads "device tree structure is not one tree",
  since it covers a missing or second root and a misplaced property as well as unbalanced nodes.
- `root`, `nodes` and `find_node` hand out a `Node`, which walks its `children` and `properties`
  and reads one `property`, so a caller can visit the whole tree.
- `Region` is `#[non_exhaustive]`, gains `Region::new`, `Default`, `PartialOrd`, `Ord` and `Hash`,
  and `DeviceTreeBlob` is `Copy`, with a `Debug` that prints the layout and not the bytes.
- `from_pointer` states in full what its caller promises: the bytes are readable and nothing
  writes them for as long as the tree lives.
- Each walk reads a property name only when a lookup compares it, which takes about 30 percent off
  a lookup that finds nothing on the fixtures.
- Every public function has an example and says which errors it returns.
- The package ships the source, the tests and their fixtures, and the documents, without the
  repository's tooling.

## BUGS

- The template's lag check guards the CI pin, not this file; a change that matters to a user of
  the crate belongs in a release line here.
