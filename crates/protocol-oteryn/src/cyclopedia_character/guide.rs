//! Self-only progress for the four basic topics and eight articles.
pub const CAPABILITY_GUIDE_PROGRESS_V1: u32 = 807;
pub const SELECTOR: u8 = 137;
pub const ALL: u16 = 0xfff;
pub const TOPICS: u16 = 0xf;

/// A zero mask is a query. Reads of multiple unlocked articles can be coalesced.
pub fn request(mask: u16) -> Option<Vec<u8>> {
    let [a, b] = mask.to_be_bytes();
    (mask & !ALL == 0).then(|| vec![SELECTOR, a, b])
}

pub fn decode_request(bytes: &[u8]) -> Option<u16> {
    let [SELECTOR, a, b] = bytes else {
        return None;
    };
    let mask = u16::from_be_bytes([*a, *b]);
    (mask & !ALL == 0).then_some(mask)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Progress {
    pub unlocked: u16,
    pub read: u16,
}

impl Progress {
    pub fn encode(self) -> Option<Vec<u8>> {
        if self.unlocked & TOPICS != TOPICS
            || self.unlocked & !ALL != 0
            || self.read & !self.unlocked != 0
        {
            return None;
        }
        let [a, b] = self.unlocked.to_be_bytes();
        let [c, d] = self.read.to_be_bytes();
        Some(vec![SELECTOR, a, b, c, d])
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let [SELECTOR, a, b, c, d] = bytes else {
            return None;
        };
        let p = Self {
            unlocked: u16::from_be_bytes([*a, *b]),
            read: u16::from_be_bytes([*c, *d]),
        };
        p.encode()?;
        Some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guide_read_mask_is_bounded_and_cannot_name_locked_pages() {
        for mask in [0, 1, 1 << 11, ALL] {
            assert_eq!(
                decode_request(&request(mask).unwrap_or_default()),
                Some(mask)
            );
            let p = Progress {
                unlocked: ALL,
                read: mask,
            };
            assert_eq!(Progress::decode(&p.encode().unwrap_or_default()), Some(p));
        }
        assert!(decode_request(&[SELECTOR, 0x10, 0]).is_none());
        assert!(decode_request(&[SELECTOR, 0, 0, 0]).is_none());
        assert!(Progress::decode(&[SELECTOR, 0, 15, 0, 16]).is_none());
    }
}
