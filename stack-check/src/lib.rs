//! One out-of-line wrapper for each public function whose stack frame `stack-check/frames`
//! bounds. Each is compiled with the crate's code inlined into it, so its frame is what a caller
//! in a kernel with link-time optimization pays.

#![no_std]

use core::panic::PanicInfo;
use device_tree_blob::{BusRegion, DeviceTreeBlob, Error, Node, Region};

#[panic_handler]
fn panic(_: &PanicInfo<'_>) -> ! {
    loop {}
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn frame_translate_to_root(node: &Node<'_>, region: BusRegion) -> Result<Region, Error> {
    node.translate_to_root(region)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn frame_pci_host_bridge_ranges(node: &Node<'_>) -> usize {
    node.pci_host_bridge_ranges()
        .map_or(0, |ranges| ranges.map_or(0, Iterator::count))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn frame_memory_reservations(tree: &DeviceTreeBlob<'_>) -> usize {
    tree.memory_reservations().count()
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn frame_memory_regions(tree: &DeviceTreeBlob<'_>) -> usize {
    tree.memory_regions().count()
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn frame_reserved_memory_regions(tree: &DeviceTreeBlob<'_>) -> usize {
    tree.reserved_memory_regions().count()
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn frame_node_register_regions(
    tree: &DeviceTreeBlob<'_>,
    name: &[u8],
) -> usize {
    tree.node_register_regions(name).count()
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn frame_register_regions(node: &Node<'_>) -> usize {
    node.register_regions().count()
}
