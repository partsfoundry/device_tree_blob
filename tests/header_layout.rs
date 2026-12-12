//! The header's versions and the placement of its blocks, checked as strictly as libfdt and
//! dtoolkit check them.
//!
//! Each test starts from QEMU's riscv64 `virt` blob, whose header places the memory reservation
//! block at byte 40, right after the header, and the structure block at byte 56, right after the
//! reservation block's terminator, and changes one field. A check that is stricter now can be
//! relaxed later without breaking a caller; one that is looser cannot be tightened.

use device_tree_blob::{DeviceTreeBlob, ErrorKind, Region};

mod common;
use common::fill;

const FIXTURE: &[u8] = include_bytes!("fixtures/qemu-riscv64-virt.dtb");

const STRUCTURE_OFFSET_FIELD_BYTES: usize = 8;
const STRINGS_OFFSET_FIELD_BYTES: usize = 12;
const RESERVATIONS_OFFSET_FIELD_BYTES: usize = 16;
const VERSION_AT: usize = 20;
const LAST_COMPATIBLE_VERSION_AT: usize = 24;

/// A copy of the fixture with the big-endian word at `at` set to `value`.
fn with(at: usize, value: u32) -> Vec<u8> {
    let mut blob = FIXTURE.to_vec();
    blob[at..at + 4].copy_from_slice(&value.to_be_bytes());
    blob
}

/// The header word at `at`.
fn word(blob: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(blob[at..at + 4].try_into().unwrap())
}

/// Where `from_bytes` refuses the blob: the kind of fault and its byte offset.
fn refused_at(blob: &[u8]) -> Option<(ErrorKind, usize)> {
    DeviceTreeBlob::from_bytes(blob)
        .err()
        .map(|error| (error.kind(), error.offset()))
}

#[test]
fn the_fixture_places_its_blocks_as_these_tests_expect() {
    assert_eq!(word(FIXTURE, RESERVATIONS_OFFSET_FIELD_BYTES), 40);
    assert_eq!(word(FIXTURE, STRUCTURE_OFFSET_FIELD_BYTES), 56);
    assert_eq!(word(FIXTURE, VERSION_AT), 17);
    assert_eq!(word(FIXTURE, LAST_COMPATIBLE_VERSION_AT), 16);
    assert!(DeviceTreeBlob::from_bytes(FIXTURE).is_ok());
}

/// **A reservation block inside the header is refused, not read.** With the block at byte 24, the
/// reservation walk once returned a region built from the header's own `last_compatible_version`,
/// `boot_cpuid_phys`, `size_dt_strings` and `size_dt_struct` fields, a phantom reservation the
/// firmware never made. libfdt's `check_off_` refuses any block that starts inside the header.
#[test]
fn a_reservation_block_inside_the_header_is_refused() {
    for offset in [0, 8, 24, 32] {
        assert_eq!(
            refused_at(&with(RESERVATIONS_OFFSET_FIELD_BYTES, offset)),
            Some((ErrorKind::BadLayout, RESERVATIONS_OFFSET_FIELD_BYTES)),
            "{offset}"
        );
    }
}

/// A structure or strings block inside the header is refused at the field that places it.
#[test]
fn a_structure_or_strings_block_inside_the_header_is_refused() {
    for offset in [0, 24, 36] {
        assert_eq!(
            refused_at(&with(STRUCTURE_OFFSET_FIELD_BYTES, offset)),
            Some((ErrorKind::BadLayout, STRUCTURE_OFFSET_FIELD_BYTES)),
            "structure at {offset}"
        );
        assert_eq!(
            refused_at(&with(STRINGS_OFFSET_FIELD_BYTES, offset)),
            Some((ErrorKind::BadLayout, STRINGS_OFFSET_FIELD_BYTES)),
            "strings at {offset}"
        );
    }
}

/// **A `version` below its own `last_compatible_version` is refused**, as libfdt and dtoolkit
/// refuse it: a blob cannot be older than the oldest reader it claims to suit. A `version` equal
/// to it is accepted.
#[test]
fn a_version_below_its_last_compatible_version_is_refused() {
    let mut blob = with(VERSION_AT, 16);
    blob[LAST_COMPATIBLE_VERSION_AT..LAST_COMPATIBLE_VERSION_AT + 4]
        .copy_from_slice(&17u32.to_be_bytes());
    let error = DeviceTreeBlob::from_bytes(&blob).unwrap_err();
    assert!(matches!(
        error.kind(),
        ErrorKind::UnsupportedVersion {
            version: 16,
            last_compatible_version: 17,
            ..
        }
    ));
    assert_eq!(error.offset(), VERSION_AT);

    assert!(DeviceTreeBlob::from_bytes(&with(LAST_COMPATIBLE_VERSION_AT, 17)).is_ok());
}

/// **A version below 17 is refused**, even one whose blob is otherwise whole: this parser reads
/// `size_dt_struct` and `size_dt_strings`, which older headers lack. A newer version that still
/// declares itself compatible with 17 is accepted.
#[test]
fn a_version_below_17_is_refused_and_a_newer_one_compatible_with_17_is_not() {
    let error = DeviceTreeBlob::from_bytes(&with(VERSION_AT, 16)).unwrap_err();
    assert!(matches!(
        error.kind(),
        ErrorKind::UnsupportedVersion {
            version: 16,
            last_compatible_version: 16,
            ..
        }
    ));
    assert_eq!(error.offset(), VERSION_AT);
    assert!(DeviceTreeBlob::from_bytes(&with(VERSION_AT, 18)).is_ok());
}

/// **The reservation block must lie on an 8-byte boundary** (specification section 5.3), as
/// dtoolkit requires.
#[test]
fn an_unaligned_reservation_block_is_refused() {
    for offset in [41, 42, 44, 46] {
        assert_eq!(
            refused_at(&with(RESERVATIONS_OFFSET_FIELD_BYTES, offset)),
            Some((ErrorKind::BadLayout, RESERVATIONS_OFFSET_FIELD_BYTES)),
            "{offset}"
        );
    }
}

/// **The structure block must lie on a 4-byte boundary** (specification section 5.4), as dtoolkit
/// requires.
#[test]
fn an_unaligned_structure_block_is_refused() {
    for offset in [57, 58, 59] {
        assert_eq!(
            refused_at(&with(STRUCTURE_OFFSET_FIELD_BYTES, offset)),
            Some((ErrorKind::BadLayout, STRUCTURE_OFFSET_FIELD_BYTES)),
            "{offset}"
        );
    }
}

/// **The structure block starts after the reservation block's terminator.** A reservation block
/// that starts too late to end before the structure block, or one placed after it, overlaps it.
#[test]
fn a_reservation_block_that_reaches_the_structure_block_is_refused() {
    for offset in [48, 56, 64] {
        assert_eq!(
            refused_at(&with(RESERVATIONS_OFFSET_FIELD_BYTES, offset)),
            Some((ErrorKind::BadLayout, STRUCTURE_OFFSET_FIELD_BYTES)),
            "{offset}"
        );
    }
}

/// **A reservation list whose terminator would cross into the structure block is refused** at the
/// entry that would cross, so no lookup reads structure tokens as a reservation.
#[test]
fn a_reservation_list_that_runs_into_the_structure_block_is_refused() {
    // The fixture's only entry is its terminator; make it a real entry, and the next entry would
    // be the structure block's first 16 bytes.
    let mut blob = FIXTURE.to_vec();
    blob[40..56].copy_from_slice(&[0, 0, 0, 0, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10, 0]);
    assert_eq!(refused_at(&blob), Some((ErrorKind::BadLayout, 56)));
}

/// **The strings block starts at or after the structure block's end.** One that starts inside the
/// structure block overlaps it; one that starts exactly at its end, as the fixture's does, is
/// accepted.
#[test]
fn a_strings_block_that_overlaps_the_structure_block_is_refused() {
    let structure_end = word(FIXTURE, STRUCTURE_OFFSET_FIELD_BYTES) + word(FIXTURE, 36);
    assert_eq!(word(FIXTURE, STRINGS_OFFSET_FIELD_BYTES), structure_end);
    for offset in [56, structure_end - 4, structure_end - 1] {
        assert_eq!(
            refused_at(&with(STRINGS_OFFSET_FIELD_BYTES, offset)),
            Some((ErrorKind::BadLayout, STRINGS_OFFSET_FIELD_BYTES)),
            "{offset}"
        );
    }
    let tree = DeviceTreeBlob::from_bytes(FIXTURE).unwrap();
    let mut reserved = [Region::default(); 1];
    assert_eq!(fill(tree.memory_reservations(), &mut reserved), Ok(0));
}
