//! Photographs two records share, compared by perceptual hash (dHash).
//!
//! A hash holds 64 bits. Each says whether one cell of a tiny grey copy is brighter than the cell
//! to its right. Suppliers scale and re-encode one photograph, which flips a few of them; unrelated
//! photographs differ in about half.

use std::collections::HashSet;

/// How many bits two hashes of one photograph may differ in, after re-encoding or trimming.
const SAME_PHOTO_BITS: u32 = 8;

/// The distinct hashes that can identify a photograph: not a flat image, whose bits are nearly all
/// equal, and not one many properties carry.
pub(super) fn telling(hashes: &[u64], generic: Option<&HashSet<u64>>) -> Vec<u64> {
    let mut telling = Vec::with_capacity(hashes.len());
    for hash in hashes {
        let flat = !matches!(hash.count_ones(), 5..60);
        if !flat && !generic.is_some_and(|generic| generic.contains(hash)) && !telling.contains(hash) {
            telling.push(*hash);
        }
    }
    telling
}

/// How many photographs two sets share, each counted once: every image of `a` takes the nearest
/// image of `b` still free.
///
/// Without that a photograph listed twice would pass for two, and two are enough for a merge. The
/// images of `a` choose in their order, as in Go, so another order can give another count.
pub(super) fn shared(a: &[u64], b: &[u64]) -> usize {
    let mut free = b.to_vec();
    let mut shared = 0;
    for hash in a {
        let bits = |other: &u64| (hash ^ other).count_ones();
        let nearest = free.iter().enumerate().min_by_key(|(_, other)| bits(other));
        if let Some((at, _)) = nearest.filter(|(_, other)| bits(other) <= SAME_PHOTO_BITS) {
            free.remove(at);
            shared += 1;
        }
    }
    shared
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTO: u64 = 0x0123_4567_89AB_CDEF;

    #[test]
    fn a_photo_counts_once_however_often_it_is_listed() {
        assert_eq!(shared(&[PHOTO, PHOTO ^ 1], &[PHOTO ^ 3]), 1);
        assert_eq!(telling(&[PHOTO, PHOTO], None), [PHOTO]);
    }

    #[test]
    fn flat_and_generic_images_identify_nothing() {
        assert!(telling(&[0, u64::MAX, 0b1111], None).is_empty());
        assert!(telling(&[PHOTO], Some(&HashSet::from([PHOTO]))).is_empty());
    }

    #[test]
    fn nine_bits_apart_is_another_photo() {
        assert_eq!(shared(&[PHOTO], &[PHOTO ^ 0xFF]), 1);
        assert_eq!(shared(&[PHOTO], &[PHOTO ^ 0x1FF]), 0);
    }
}
