//! Container sort command 168. The payload is four canonical bytes: view, key,
//! descending, recursive. Key bit 7 opts out of grouping containers first.
pub const CAPABILITY_CONTAINER_SORT_V1: u32 = 146;
pub const COMMAND_TYPE_CONTAINER_SORT: u32 = 168;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SortKey {
    Name = 1,
    Weight = 2,
    Expiry = 3,
    StackSize = 4,
    Charges = 5,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub view: u8,
    pub key: SortKey,
    pub descending: bool,
    pub recursive: bool,
    pub containers_first: bool,
}
impl Request {
    pub fn encode(self) -> Option<[u8; 4]> {
        (self.view <= 15).then_some([
            self.view,
            self.key as u8 | if self.containers_first { 0 } else { 0x80 },
            u8::from(self.descending),
            u8::from(self.recursive),
        ])
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let [view @ 0..=15, key, descending @ 0..=1, recursive @ 0..=1] = *bytes else {
            return None;
        };
        Some(Self {
            view,
            containers_first: key & 0x80 == 0,
            key: match key & 0x7f {
                1 => SortKey::Name,
                2 => SortKey::Weight,
                3 => SortKey::Expiry,
                4 => SortKey::StackSize,
                5 => SortKey::Charges,
                _ => return None,
            },
            descending: descending == 1,
            recursive: recursive == 1,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn container_sort_canonical_wire() -> Result<(), &'static str> {
        for key in [
            SortKey::Name,
            SortKey::Weight,
            SortKey::Expiry,
            SortKey::StackSize,
            SortKey::Charges,
        ] {
            for descending in [false, true] {
                for recursive in [false, true] {
                    for containers_first in [false, true] {
                        let request = Request {
                            view: 15,
                            key,
                            descending,
                            recursive,
                            containers_first,
                        };
                        assert_eq!(
                            Request::decode(&request.encode().ok_or("valid sort request")?),
                            Some(request)
                        );
                    }
                }
            }
        }
        let legacy = Request::decode(&[0, 1, 0, 0]).ok_or("legacy request")?;
        assert!(legacy.containers_first);
        assert_eq!(
            Request {
                containers_first: false,
                ..legacy
            }
            .encode(),
            Some([0, 129, 0, 0])
        );
        for bytes in [
            &[0, 128, 0, 0][..],
            &[0, 134, 0, 0][..],
            &[][..],
            &[0, 1, 0][..],
            &[16, 1, 0, 0][..],
            &[0, 0, 0, 0][..],
            &[0, 1, 2, 0][..],
            &[0, 1, 0, 2][..],
            &[0, 1, 0, 0, 0][..],
        ] {
            assert_eq!(Request::decode(bytes), None);
        }
        Ok(())
    }
}
