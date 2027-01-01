//! Optional read-only action 22 of command 89. Selection is a zero-based page.
use super::{Error, valid_race};

pub const ACTION: u8 = 22;
pub const SIZE: usize = 12;

pub(super) fn valid_search(search: &str) -> bool {
    search.len() <= 128 && !search.chars().any(char::is_control)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Page {
    pub page: u16,
    pub total: u16,
    pub search: String,
    pub races: Vec<String>,
}

impl Page {
    pub fn has_next(&self) -> bool {
        (usize::from(self.page) + 1) * SIZE < usize::from(self.total)
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let start = usize::from(self.page) * SIZE;
        if !valid_search(&self.search)
            || (self.page != 0 && start >= usize::from(self.total))
            || self.races.len() != usize::from(self.total).saturating_sub(start).min(SIZE)
            || self.races.windows(2).any(|w| w[0] >= w[1])
            || self.races.iter().any(|race| !valid_race(race))
        {
            return Err(Error::Malformed);
        }
        let mut bytes = b"TC1".to_vec();
        bytes.extend(self.page.to_be_bytes());
        bytes.extend(self.total.to_be_bytes());
        for value in std::iter::once(&self.search).chain(&self.races) {
            bytes.push(u8::try_from(value.len()).map_err(|_| Error::LimitExceeded)?);
            bytes.extend(value.as_bytes());
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let [b'T', b'C', b'1', a, b, c, d, input @ ..] = bytes else {
            return Err(Error::Malformed);
        };
        let mut rest = input;
        let mut values = Vec::new();
        while let Some((&len, tail)) = rest.split_first() {
            if values.len() > SIZE {
                return Err(Error::LimitExceeded);
            }
            let (raw, next) = tail
                .split_at_checked(usize::from(len))
                .ok_or(Error::Malformed)?;
            values.push(
                std::str::from_utf8(raw)
                    .map_err(|_| Error::Malformed)?
                    .to_owned(),
            );
            rest = next;
        }
        let mut fields = values.into_iter();
        let reply = Self {
            page: u16::from_be_bytes([*a, *b]),
            total: u16::from_be_bytes([*c, *d]),
            search: fields.next().ok_or(Error::Malformed)?,
            races: fields.collect(),
        };
        reply.encode()?;
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_is_bounded_sorted_and_complete() -> Result<(), Error> {
        let mut page = Page {
            page: 1,
            total: 13,
            search: "rat".into(),
            races: vec!["oteryn:creature.rat".into()],
        };
        let encoded = page.encode()?;
        assert_eq!(Page::decode(&encoded)?, page);
        for n in 0..encoded.len() {
            assert!(Page::decode(&encoded[..n]).is_err());
        }
        page.total = 14;
        assert!(page.encode().is_err());
        page.races.push("oteryn:creature.rat".into());
        assert!(page.encode().is_err());
        page.races.clear();
        page.total = 0;
        assert!(page.encode().is_err());
        page.page = 0;
        assert_eq!(Page::decode(&page.encode()?)?, page);
        Ok(())
    }
}
