//! Exact activity capability continuity within the existing 0628 SQL array bound.

const STORAGE_LIMIT: usize = 128;
const PACKED_SELECTION: u32 = u32::MAX;
const BLOCK_BITS: u32 = 16;

pub(super) fn valid(ids: &[u32]) -> bool {
    ids.len() <= oteryn_protocol_oteryn::MAX_CAPABILITY_COUNT
        && ids.first().is_none_or(|id| *id != 0)
        && ids.last().is_none_or(|id| *id != PACKED_SELECTION)
        && ids.windows(2).all(|pair| pair[0] < pair[1])
}

pub(super) fn encode(ids: &[u32]) -> Option<Vec<i64>> {
    if !valid(ids) {
        return None;
    }
    if ids.len() <= STORAGE_LIMIT {
        return Some(ids.iter().copied().map(i64::from).collect());
    }

    // The upper half identifies a block of 16 consecutive capability IDs.
    // The lower half records exactly which IDs in the block were selected.
    // Block order keeps the stored values strictly increasing for PostgreSQL.
    let mut words: Vec<u32> = Vec::new();
    for &id in ids {
        let block = id / BLOCK_BITS;
        if block >= u32::from(u16::MAX) {
            return None;
        }
        let bit = 1 << (id % BLOCK_BITS);
        if let Some(last) = words.last_mut().filter(|word| **word >> BLOCK_BITS == block) {
            *last |= bit;
        } else {
            words.push((block << BLOCK_BITS) | bit);
        }
    }
    words.push(PACKED_SELECTION);
    (words.len() <= STORAGE_LIMIT).then(|| words.into_iter().map(i64::from).collect())
}

pub(super) fn decode(stored: Vec<i64>) -> Option<Vec<u32>> {
    if stored.len() > STORAGE_LIMIT {
        return None;
    }
    let words = stored
        .iter()
        .map(|word| u32::try_from(*word))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let Some((&PACKED_SELECTION, blocks)) = words.split_last() else {
        return valid(&words).then_some(words);
    };

    let mut ids = Vec::new();
    for &word in blocks {
        let start = (word >> BLOCK_BITS) * BLOCK_BITS;
        for bit in 0..BLOCK_BITS {
            if word & (1 << bit) != 0 {
                ids.push(start + bit);
            }
        }
    }
    // Reject noncanonical or malformed storage, including overlapping blocks.
    (ids.len() > STORAGE_LIMIT && encode(&ids).as_ref() == Some(&stored)).then_some(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_selection_keeps_legacy_array_and_round_trips_wide_sparse_selection() {
        let legacy = vec![4, 11, 117, 604];
        assert_eq!(encode(&[4, 11, 117, 604]), Some(legacy.clone()));
        assert_eq!(decode(legacy), Some(vec![4, 11, 117, 604]));

        let wide: Vec<_> = (1..=170).filter(|id| id % 7 != 0).chain([604, 3700]).collect();
        let stored = encode(&wide).unwrap_or_default();
        assert!(stored.len() < STORAGE_LIMIT);
        assert_eq!(stored.last(), Some(&i64::from(PACKED_SELECTION)));
        assert_eq!(decode(stored.clone()), Some(wide));

        let mut malformed = stored;
        malformed.insert(0, 0);
        assert_eq!(decode(malformed), None);
    }
}
