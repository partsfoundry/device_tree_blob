use super::*;
use crate::regions::RegionPairs;

/// Enough bytes to place a `be64` read at a few different offsets.
const N: usize = 12;

/// The first place the header checks let a structure block start: after the header and the
/// reservation block's 16-byte terminator.
const FIRST_STRUCTURE_OFFSET: usize = HEADER_BYTES + RESERVATION_ENTRY_BYTES;

/// Falsification: replayable `falsifications/verification.be32_is_total.patch`
/// **`be32` is total: no offset panics.** For any bytes and any offset, `be32` returns `Ok` or
/// `Err(Truncated)`, never panicking, even at `usize::MAX` where the old `at + 4` would have
/// wrapped. This is the hardening proved.
#[kani::proof]
fn be32_is_total() {
    let bytes: [u8; N] = kani::any();
    let at: usize = kani::any();
    let _ = be32(&bytes, at);
}

/// Falsification: replayable `falsifications/verification.be64_is_total.patch`
/// **`be64` is total: no offset panics.** As `be32`, for the 8-byte read.
#[kani::proof]
fn be64_is_total() {
    let bytes: [u8; N] = kani::any();
    let at: usize = kani::any();
    let _ = be64(&bytes, at);
}

/// Falsification: replayable `falsifications/verification.be32_reads_big_endian_when_in_bounds.patch`
/// **An in-bounds `be32` reads four big-endian bytes.** When it returns `Ok`, the value is
/// exactly `bytes[at..at+4]` most-significant-byte first, so the endianness conversion the whole
/// crate depends on is correct, for every input.
#[kani::proof]
fn be32_reads_big_endian_when_in_bounds() {
    let bytes: [u8; N] = kani::any();
    let at: usize = kani::any();
    if let Ok(v) = be32(&bytes, at) {
        let expected = ((bytes[at] as u32) << 24)
            | ((bytes[at + 1] as u32) << 16)
            | ((bytes[at + 2] as u32) << 8)
            | (bytes[at + 3] as u32);
        assert_eq!(v, expected);
    }
}

/// Falsification: replayable `falsifications/verification.align4_rounds_up_to_a_multiple_of_four.patch`
/// **`align4` rounds up to a multiple of four.** For any length, `align4(n)` is either `None`
/// (only when rounding up would wrap) or a multiple of 4 that is at least `n` and less than
/// `n + 4`.
#[kani::proof]
fn align4_rounds_up_to_a_multiple_of_four() {
    let n: usize = kani::any();
    match align4(n) {
        Some(a) => {
            assert!(a.is_multiple_of(4));
            assert!(a >= n);
            assert!(a - n < 4);
        }
        None => assert!(n > usize::MAX - 3),
    }
}

/// Falsification: replayable `falsifications/verification.skip_padded_never_wraps.patch`
/// **Stepping over padded data is total.** For any position and length, `skip_padded` returns
/// a position at least as far along or refuses; it never panics or wraps.
#[kani::proof]
fn skip_padded_never_wraps() {
    let at: usize = kani::any();
    let n: usize = kani::any();
    if let Ok(next) = skip_padded(at, n) {
        assert!(next >= at);
        assert!(next - at >= n);
    }
}

/// Falsification: replayable `falsifications/verification.cells_refuses_a_value_wider_than_64_bits.patch`
/// **`cells` refuses a value wider than 64 bits.** For any value of up to five cells, an `Ok`
/// means every cell above the low two is zero and the answer is the low two, most significant
/// first; a nonzero cell above them is refused rather than shifted out.
#[kani::proof]
#[kani::unwind(14)]
fn cells_refuses_a_value_wider_than_64_bits() {
    let bytes: [u8; 20] = kani::any();
    let count: usize = kani::any();
    kani::assume(count <= 5);
    let value = &bytes[..count * 4];
    let low = count.saturating_sub(2) * 4;
    match cells(value) {
        Ok(number) => {
            assert!(value[..low].iter().all(|&byte| byte == 0));
            let mut expected = 0u64;
            for &byte in &value[low..] {
                expected = (expected << 8) | byte as u64;
            }
            assert_eq!(number, expected);
        }
        Err(error) => {
            assert_eq!(error, ErrorKind::BadValue);
            assert!(value[..low].iter().any(|&byte| byte != 0));
        }
    }
}

/// Falsification: replayable `falsifications/verification.region_pairs_stay_inside_their_value.patch`
/// **The `reg` pair decoder never panics, reads only whole pairs of its value, and stops at a
/// refusal.** For any value of up to 16 bytes (two pairs of one-cell addresses and sizes, four of a
/// one-cell field alone, or one pair with four cells on a side) and any cell counts, `RegionPairs` either refuses to start or hands out
/// items that each name a whole pair inside the value, every one past the one before. A region it
/// hands out is nonempty and does not wrap, nothing follows a refusal, and it hands out no more
/// items than the value holds pairs.
#[kani::proof]
#[kani::unwind(5)]
fn region_pairs_stay_inside_their_value() {
    let bytes: [u8; 16] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let bus_address_cells: u32 = kani::any();
    let bus_size_cells: u32 = kani::any();
    let Ok(mut pairs) =
        RegionPairs::<Region>::new(&bytes[..length], 0, bus_address_cells, bus_size_cells)
    else {
        return;
    };
    // `new` accepted the counts, so each is at most `MAXIMUM_CELLS` and this cannot overflow.
    let pair_size_bytes = (bus_address_cells + bus_size_cells) as usize * 4;
    let mut previous: Option<usize> = None;
    let mut items = 0;
    while let Some((item, at)) = pairs.step() {
        items += 1;
        assert!(pair_size_bytes > 0);
        assert!(at.is_multiple_of(pair_size_bytes));
        assert!(at + pair_size_bytes <= length);
        if let Some(previous) = previous {
            assert!(at > previous);
        }
        previous = Some(at);
        match item {
            Ok(region) => {
                assert!(region.size_bytes != 0);
                assert!(region.start.checked_add(region.size_bytes).is_some());
            }
            Err(_) => {
                assert!(pairs.step().is_none());
                break;
            }
        }
    }
    assert!(items * pair_size_bytes <= length);
}

/// Falsification: replayable `falsifications/verification.the_header_checks_are_total.patch`
/// **The header checks are total.** For any buffer of up to 64 bytes (a header, a reservation
/// terminator and a little more), the header checks of `from_bytes` return a tree or an error and
/// never panic, and a tree they return lies inside the buffer. The walks `from_bytes` adds are loops over the token step the
/// next harness proves; the model checker runs out of memory on them whole, so the fuzz target
/// runs them whole instead.
#[kani::proof]
fn the_header_checks_are_total() {
    let bytes: [u8; 64] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    if let Ok(tree) = DeviceTreeBlob::from_header(&bytes[..length]) {
        assert!(tree.total_size_bytes() <= length);
        assert!(tree.structure.len() <= tree.total_size_bytes());
    }
}

/// Falsification: replayable `falsifications/verification.the_pointer_size_ceiling_is_exact.patch`
/// **The pointer read's size cap is exact.** For any `totalsize` and any cap, the check that
/// guards the slice a pointer read builds accepts exactly the sizes at or below both the cap and
/// `isize::MAX`, and refuses a larger one with `TooLarge`, naming that size at the header's size
/// field.
#[kani::proof]
fn the_pointer_size_ceiling_is_exact() {
    let total: usize = kani::any();
    let maximum: usize = kani::any();
    match check_total_size(total, maximum) {
        Ok(()) => {
            assert!(total <= maximum);
            assert!(total <= isize::MAX as usize);
        }
        Err(error) => {
            assert!(total > maximum || total > isize::MAX as usize);
            assert_eq!(error.offset(), 4);
            assert!(matches!(
                error.kind(),
                ErrorKind::TooLarge { total_size_bytes } if total_size_bytes == total
            ));
        }
    }
}

/// Falsification: replayable `falsifications/verification.a_raised_ceiling_never_exceeds_the_largest_isize.patch`
/// **A raised ceiling stays under `isize::MAX`.** For any `totalsize` and any cap, even
/// `usize::MAX`, a size the check admits is at most `isize::MAX`, the longest length
/// `from_raw_parts` accepts. On a 32-bit target a corrupt `totalsize` can exceed it, so without the
/// clamp a caller who wants no bound would reach `from_raw_parts` with an invalid length.
#[kani::proof]
fn a_raised_ceiling_never_exceeds_the_largest_isize() {
    let total: usize = kani::any();
    let maximum: usize = kani::any();
    if check_total_size(total, maximum).is_ok() {
        assert!(total <= isize::MAX as usize);
    }
}

/// Falsification: replayable `falsifications/verification.a_header_refusal_names_a_header_field.patch`
/// **A header refusal names a header field.** For any buffer of up to 64 bytes, an error from the
/// header checks of `from_bytes` carries the offset of one of the header's 4-byte fields, so a
/// caller reading the offset of a bad header is pointed at the field to blame and never past the
/// header.
#[kani::proof]
fn a_header_refusal_names_a_header_field() {
    let bytes: [u8; 64] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    if let Err(error) = DeviceTreeBlob::from_header(&bytes[..length]) {
        assert!(error.offset() < HEADER_BYTES);
        assert!(error.offset().is_multiple_of(4));
    }
}

/// Falsification: replayable `falsifications/verification.a_returned_header_places_its_blocks_in_order.patch`
/// **A tree the header checks return places its blocks as the specification orders them.** For
/// any buffer of up to 64 bytes, a tree the header checks of `from_bytes` return has its
/// reservation block after the header on an 8-byte boundary and its terminator's 16 bytes before
/// the structure block, the structure block on a 4-byte boundary, and the strings block at or
/// after the structure block's end and inside the blob, so no block overlaps the header or another.
#[kani::proof]
fn a_returned_header_places_its_blocks_in_order() {
    let bytes: [u8; 64] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    if let Ok(tree) = DeviceTreeBlob::from_header(&bytes[..length]) {
        assert!(tree.reservations_offset >= HEADER_BYTES);
        assert!(tree.reservations_offset.is_multiple_of(8));
        assert!(tree.reservations_offset + RESERVATION_ENTRY_BYTES <= tree.structure_offset);
        assert!(tree.structure_offset.is_multiple_of(4));
        assert!(tree.structure.len() <= tree.strings_offset);
        assert!(tree.strings_offset + tree.strings.len() <= tree.total_size_bytes());
    }
}

/// Falsification: replayable `falsifications/verification.a_token_refusal_names_its_token.patch`
/// **A refusal of the token walk names the token it refused.** Over the blobs of the next
/// harness, an error from any of three steps carries the offset where the refused token starts,
/// which the walk records in `token_at` and which lies at or after where the step began, so an
/// `FDT_NOP` the step skipped is never the one blamed.
#[kani::proof]
#[kani::unwind(17)]
fn a_token_refusal_names_its_token() {
    let bytes: [u8; 72] = kani::any();
    let Ok(tree) = DeviceTreeBlob::from_header(&bytes) else {
        return;
    };
    kani::assume(tree.structure_offset == FIRST_STRUCTURE_OFFSET);
    let mut tokens = tree.tokens();
    for _ in 0..3 {
        let before = tokens.at;
        match tokens.step() {
            Ok(Some(_)) => {}
            Ok(None) => return,
            Err(error) => {
                assert_eq!(error.offset(), tokens.token_at);
                assert!(error.offset() >= before);
                return;
            }
        }
    }
}

/// Falsification: replayable `falsifications/verification.a_token_step_is_total_and_moves_forward.patch`
/// **One step of the token walk is total, moves forward, and keeps the depth in bounds.** Over
/// any 72-byte blob whose header `from_bytes` accepts and whose structure block starts at byte 56,
/// right after the header and a reservation terminator, whatever the blocks hold, three steps each
/// return a token, the end or an error without panicking; each token moves the cursor forward, so
/// no walk can stall, and the depth never passes `MAXIMUM_DEPTH`. Starting the structure block
/// there, with the strings block after it, bounds every name scan at 16 bytes, which is what keeps
/// the unwinding small; the bytes of the blocks themselves are unconstrained.
#[kani::proof]
#[kani::unwind(17)]
fn a_token_step_is_total_and_moves_forward() {
    let bytes: [u8; 72] = kani::any();
    let Ok(tree) = DeviceTreeBlob::from_header(&bytes) else {
        return;
    };
    kani::assume(tree.structure_offset == FIRST_STRUCTURE_OFFSET);
    let mut tokens = tree.tokens();
    for _ in 0..3 {
        let before = tokens.at;
        match tokens.step() {
            Ok(Some((depth, _))) => {
                assert!(tokens.at > before);
                assert!(depth <= MAXIMUM_DEPTH);
                assert!(tokens.depth <= MAXIMUM_DEPTH);
            }
            Ok(None) | Err(_) => return,
        }
    }
}

/// Falsification: replayable `falsifications/verification.the_pci_high_cell_fields_partition_it.patch`
/// **Each field of a PCI address's first cell reads its own bits, and together they are the whole
/// cell.** For any 32-bit cell, the space, the three attribute bits and the bus, device, function
/// and register numbers each read the bits the binding gives them, and putting them back where the
/// binding places them, beside the three reserved bits, rebuilds the cell.
#[kani::proof]
fn the_pci_high_cell_fields_partition_it() {
    let bits: u32 = kani::any();
    let cell = PciBusAddressHighCell::from_bits(bits);
    let space = match cell.space() {
        PciAddressSpace::Configuration => 0,
        PciAddressSpace::Io => 1,
        PciAddressSpace::Memory32Bit => 2,
        PciAddressSpace::Memory64Bit => 3,
    };
    assert_eq!(space, (bits >> 24) & 0b11);
    assert_eq!(cell.is_relocatable(), bits >> 31 == 0);
    assert_eq!(cell.is_prefetchable(), (bits >> 30) & 1 == 1);
    assert_eq!(cell.is_aliased_or_below_limit(), (bits >> 29) & 1 == 1);
    assert!(cell.device_number() < 32 && cell.function_number() < 8);
    let rebuilt = (u32::from(!cell.is_relocatable()) << 31)
        | (u32::from(cell.is_prefetchable()) << 30)
        | (u32::from(cell.is_aliased_or_below_limit()) << 29)
        | (bits & 0x1c00_0000)
        | (space << 24)
        | (u32::from(cell.bus_number()) << 16)
        | (u32::from(cell.device_number()) << 11)
        | (u32::from(cell.function_number()) << 8)
        | u32::from(cell.register_number());
    assert_eq!(rebuilt, bits);
    assert_eq!(cell.bits(), bits);
}

/// Falsification: replayable `falsifications/verification.pci_ranges_refuse_a_short_or_misaligned_value.patch`
/// **A `ranges` value is accepted exactly when it is a whole, nonempty number of entries.** For any
/// value of up to 48 bytes and any two cell counts, building the walk succeeds if and only if both
/// counts lie in 1 to `MAXIMUM_CELLS` and the value is nonempty and a multiple of the entry's
/// length; every refusal is `BadValue` at the value's own offset, and an accepted walk hands out an
/// entry or its refusal before it ends.
#[kani::proof]
#[kani::unwind(5)]
fn pci_ranges_refuse_a_short_or_misaligned_value() {
    let bytes: [u8; 48] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let parent_bus_address_cells: u32 = kani::any();
    let size_cells: u32 = kani::any();
    let value_at: usize = kani::any();
    kani::assume(value_at <= usize::MAX - bytes.len());
    let counts = 1..=MAXIMUM_CELLS;
    let whole = counts.contains(&parent_bus_address_cells)
        && counts.contains(&size_cells)
        && length > 0
        && length.is_multiple_of((3 + parent_bus_address_cells + size_cells) as usize * 4);
    match pci::PciRanges::new(
        &bytes[..length],
        value_at,
        parent_bus_address_cells,
        size_cells,
    ) {
        Ok(mut ranges) => {
            assert!(whole);
            assert!(ranges.next().is_some());
        }
        Err(error) => {
            assert!(!whole);
            assert_eq!(error, Error::new(ErrorKind::BadValue, value_at));
        }
    }
}

/// Enough bytes for a property value of up to three cells.
const VALUE_N: usize = 12;

/// Falsification: replayable `falsifications/verification.to_u32_is_total.patch`
/// **`to_u32` is total: no offset panics.** For any value and offset, `to_u32` returns `Ok` or
/// `Err(BadValue)`, never panicking; an `Ok` means the value was exactly four big-endian bytes and
/// the error carries the value's own offset.
#[kani::proof]
fn to_u32_is_total() {
    let bytes: [u8; VALUE_N] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value_at: usize = kani::any();
    let value = &bytes[..length];
    let property = Property {
        name: &[],
        value,
        value_at,
    };
    match property.to_u32() {
        Ok(value_read) => {
            assert_eq!(length, 4);
            assert_eq!(value_read, u32::from_be_bytes(value.try_into().unwrap()));
        }
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::BadValue);
            assert_eq!(error.offset(), value_at);
        }
    }
}

/// Falsification: replayable `falsifications/verification.to_u64_is_total.patch`
/// **`to_u64` is total: no offset panics.** As `to_u32`, for the 8-byte read.
#[kani::proof]
fn to_u64_is_total() {
    let bytes: [u8; VALUE_N] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value_at: usize = kani::any();
    let value = &bytes[..length];
    let property = Property {
        name: &[],
        value,
        value_at,
    };
    match property.to_u64() {
        Ok(value_read) => {
            assert_eq!(length, 8);
            assert_eq!(value_read, u64::from_be_bytes(value.try_into().unwrap()));
        }
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::BadValue);
            assert_eq!(error.offset(), value_at);
        }
    }
}

/// Falsification: replayable `falsifications/verification.to_cells_is_total.patch`
/// **`to_cells` is total: no offset panics.** For any value and offset, `to_cells` returns `Ok` or
/// `Err(BadValue)`, never panicking; an `Ok` means the value is a whole number of cells and the
/// iterator yields exactly those big-endian cells.
#[kani::proof]
#[kani::unwind(8)]
fn to_cells_is_total() {
    let bytes: [u8; VALUE_N] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value_at: usize = kani::any();
    let value = &bytes[..length];
    let property = Property {
        name: &[],
        value,
        value_at,
    };
    match property.to_cells() {
        Ok(cells) => {
            assert!(length.is_multiple_of(4));
            let mut count = 0;
            for cell in cells {
                let cell_bytes = &value[count * 4..count * 4 + 4];
                assert_eq!(cell, u32::from_be_bytes(cell_bytes.try_into().unwrap()));
                count += 1;
            }
            assert_eq!(count, length / 4);
        }
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::BadValue);
            assert_eq!(error.offset(), value_at);
        }
    }
}

/// Enough bytes for every shape the string readers tell apart: an interior NUL with text on
/// both sides (`a\0b\0`), an empty entry (`\0\0`), three entries (`a\0\0\0`) and a two-byte
/// UTF-8 character before a NUL. Each harness finishes in under two minutes at this bound.
const STRING_N: usize = 5;

/// Falsification: replayable `falsifications/verification.to_str_is_total.patch`
/// **`to_str` is total and returns exactly one string.** For any value and offset, `to_str`
/// returns `Ok` or `Err(BadValue)` at the value's offset, never panicking. An `Ok` means the value
/// ended with its only NUL byte and the string is every byte before it.
#[kani::proof]
#[kani::unwind(7)]
fn to_str_is_total() {
    let bytes: [u8; STRING_N] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value_at: usize = kani::any();
    let value = &bytes[..length];
    let property = Property {
        name: &[],
        value,
        value_at,
    };
    match property.to_str() {
        Ok(text) => {
            assert_eq!(text.len() + 1, length);
            assert_eq!(text.as_bytes(), &value[..length - 1]);
            assert_eq!(value[length - 1], 0);
            assert!(!text.as_bytes().contains(&0));
        }
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::BadValue);
            assert_eq!(error.offset(), value_at);
        }
    }
}

/// Falsification: replayable `falsifications/verification.to_str_list_is_total.patch`
/// **`to_str_list` is total and its entries rebuild the value.** For any value and offset,
/// `to_str_list` returns `Ok` or `Err(BadValue)` at the value's offset, never panicking. On `Ok`,
/// walking the list never panics either, yields one entry per NUL byte, and the entries, each
/// followed by a NUL, are the value byte for byte.
#[kani::proof]
#[kani::unwind(7)]
fn to_str_list_is_total() {
    let bytes: [u8; STRING_N] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value_at: usize = kani::any();
    let value = &bytes[..length];
    let property = Property {
        name: &[],
        value,
        value_at,
    };
    match property.to_str_list() {
        Ok(entries) => {
            assert_eq!(value.last(), Some(&0));
            let mut at = 0;
            let mut count = 0;
            for entry in entries {
                let end = at + entry.len();
                assert_eq!(entry.as_bytes(), &value[at..end]);
                assert_eq!(value[end], 0);
                at = end + 1;
                count += 1;
            }
            assert_eq!(at, length);
            assert_eq!(count, value.iter().filter(|&&b| b == 0).count());
        }
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::BadValue);
            assert_eq!(error.offset(), value_at);
        }
    }
}

/// Falsification: replayable
/// `falsifications/verification.interrupt_map_entries_stay_inside_their_value.patch`
/// **An `interrupt-map` entry splits only inside its value, and its width is bounded.** For any
/// four cell counts and any value of up to 68 bytes, the widths are valid exactly when every
/// address count is at most `MAXIMUM_CELLS` and both interrupt counts lie in 1 to
/// `MAXIMUM_CELLS`; each half consumes exactly its counts' cells or refuses `BadValue` at the
/// entry, and a whole entry never runs past the value.
#[kani::proof]
#[kani::unwind(12)]
fn interrupt_map_entries_stay_inside_their_value() {
    let child_unit_cells: u32 = kani::any();
    let child_interrupt_cells: u32 = kani::any();
    let parent_unit_cells: u32 = kani::any();
    let parent_interrupt_cells: u32 = kani::any();
    let bytes: [u8; 68] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value = &bytes[..length];

    let widths = interrupt::EntryWidths::new(
        child_unit_cells,
        child_interrupt_cells,
        parent_unit_cells,
        parent_interrupt_cells,
    );

    match widths {
        Some(widths) => {
            assert!(child_unit_cells <= MAXIMUM_CELLS);
            assert!((1..=MAXIMUM_CELLS).contains(&child_interrupt_cells));
            assert!(parent_unit_cells <= MAXIMUM_CELLS);
            assert!((1..=MAXIMUM_CELLS).contains(&parent_interrupt_cells));
            assert!(widths.bytes() <= (4 + 4 + 1 + 4 + 4) * 4);
            assert_eq!(widths.bytes() % 4, 0);

            match interrupt::split_prefix(value, 0, child_unit_cells, child_interrupt_cells) {
                Ok((prefix, prefix_bytes)) => {
                    let prefix_cells =
                        child_unit_cells as usize + child_interrupt_cells as usize + 1;
                    assert_eq!(prefix_bytes, prefix_cells * 4);
                    assert!(prefix_bytes <= length);
                    assert_eq!(prefix.child_unit_cells, child_unit_cells as usize);
                    assert_eq!(prefix.child_specifier_cells, child_interrupt_cells as usize);
                    match interrupt::split_parent(
                        &value[prefix_bytes..],
                        0,
                        parent_unit_cells,
                        parent_interrupt_cells,
                    ) {
                        Ok((parent, parent_bytes)) => {
                            let parent_cells =
                                parent_unit_cells as usize + parent_interrupt_cells as usize;
                            assert_eq!(parent_bytes, parent_cells * 4);
                            assert_eq!(prefix_bytes + parent_bytes, widths.bytes());
                            assert!(widths.bytes() <= length);
                            assert_eq!(parent.unit_cells, parent_unit_cells as usize);
                            assert_eq!(parent.specifier_cells, parent_interrupt_cells as usize);
                        }
                        Err(error) => {
                            assert_eq!(error, Error::new(ErrorKind::BadValue, 0));
                            assert!(length < widths.bytes());
                        }
                    }
                }
                Err(error) => {
                    assert_eq!(error, Error::new(ErrorKind::BadValue, 0));
                    let prefix_cells =
                        child_unit_cells as usize + child_interrupt_cells as usize + 1;
                    assert!(length < prefix_cells * 4);
                }
            }
        }
        None => assert!(
            child_unit_cells > MAXIMUM_CELLS
                || child_interrupt_cells == 0
                || child_interrupt_cells > MAXIMUM_CELLS
                || parent_unit_cells > MAXIMUM_CELLS
                || parent_interrupt_cells == 0
                || parent_interrupt_cells > MAXIMUM_CELLS
        ),
    }
}

/// Falsification: replayable
/// `falsifications/verification.interrupt_specifiers_stay_inside_their_value.patch`
/// **An interrupt specifier splits only inside its value, and its width is the count's cells.**
/// For any cell count and any value of up to four cells, `next_specifier` accepts exactly when
/// the count lies in 1 to `MAXIMUM_CELLS` and the value holds that many cells; an accepted
/// specifier takes exactly its count's bytes, lies inside the value, and decodes each cell
/// big-endian.
#[kani::proof]
#[kani::unwind(6)]
fn interrupt_specifiers_stay_inside_their_value() {
    let cell_count: u32 = kani::any();
    let bytes: [u8; 16] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value = &bytes[..length];
    let valid = (1..=MAXIMUM_CELLS).contains(&cell_count);

    match interrupt::next_specifier(value, 0, cell_count) {
        Ok((specifier, consumed)) => {
            assert!(valid);
            assert_eq!(consumed, cell_count as usize * 4);
            assert!(consumed <= length);
            for (index, cell) in specifier[..cell_count as usize].iter().enumerate() {
                let at = index * 4;
                let expected =
                    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
                assert_eq!(*cell, expected);
            }
        }
        Err(error) => {
            assert_eq!(error, Error::new(ErrorKind::BadValue, 0));
            assert!(!valid || length < cell_count as usize * 4);
        }
    }
}

/// Falsification: replayable
/// `falsifications/verification.device_path_accepts_exactly_one_absolute_path.patch`
/// **A device path is one absolute string and nothing else.** For any value of up to six bytes
/// and any offset, `device_path` accepts exactly when the value is nonempty, ends in a zero byte,
/// starts with `/` and holds no zero byte before its last; an accepted value comes back without
/// its terminator, and a refusal is `BadValue` at the value's offset.
#[kani::proof]
#[kani::unwind(8)]
fn device_path_accepts_exactly_one_absolute_path() {
    let bytes: [u8; 6] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let value_at: usize = kani::any();
    let value = &bytes[..length];
    let valid = !value.is_empty()
        && value[length - 1] == 0
        && value[0] == b'/'
        && !value[..length - 1].contains(&0);

    match aliases::device_path(value, value_at) {
        Ok(path) => {
            assert!(valid);
            assert_eq!(path, &value[..length - 1]);
        }
        Err(error) => {
            assert!(!valid);
            assert_eq!(error, Error::new(ErrorKind::BadValue, value_at));
        }
    }
}
