//! What the integration tests share.

use device_tree_blob::Error;

/// Writes the regions `items` yields into `out` and returns how many, or the first refusal.
///
/// The tests compare a whole answer against an array they size to it, so a test whose array is too
/// short has a mistake in it and panics here.
pub fn fill<T>(
    items: impl Iterator<Item = Result<T, Error>>,
    out: &mut [T],
) -> Result<usize, Error> {
    let mut count = 0;
    for item in items {
        *out.get_mut(count)
            .expect("the test sizes its array to every region") = item?;
        count += 1;
    }
    Ok(count)
}
