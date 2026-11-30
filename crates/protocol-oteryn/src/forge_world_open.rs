//! Exaltation Forge activation from a world-map item.

pub const CAPABILITY_FORGE_WORLD_OPEN_V1: u32 = 675;
pub const COMMAND_TYPE_FORGE_WORLD_OPEN: u32 = 6391;
pub const REQUEST_BYTES: usize = 8;

/// Exact set accepted by the server route's `FORGE_ITEMS`
/// (`crates/gameplay/dispatch/src/gameplay_transport/forge_world_open.rs:17`, Crystal 201189f8).
pub const FORGE_ITEM_TYPE_IDS: [u16; 8] = [37122, 37128, 37129, 37131, 37132, 37133, 37153, 37157];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub x: u16,
    pub y: u16,
    pub z: u8,
    pub stack_index: u8,
    pub item_type_id: u16,
}

impl Request {
    pub fn encode(&self) -> [u8; 8] {
        let [x_lo, x_hi] = self.x.to_le_bytes();
        let [y_lo, y_hi] = self.y.to_le_bytes();
        let [item_lo, item_hi] = self.item_type_id.to_le_bytes();
        [
            x_lo,
            x_hi,
            y_lo,
            y_hi,
            self.z,
            self.stack_index,
            item_lo,
            item_hi,
        ]
    }

    pub fn decode(payload: &[u8]) -> Option<Self> {
        let &[x_lo, x_hi, y_lo, y_hi, z, stack_index, item_lo, item_hi] = payload else {
            return None;
        };
        Some(Self {
            x: u16::from_le_bytes([x_lo, x_hi]),
            y: u16::from_le_bytes([y_lo, y_hi]),
            z,
            stack_index,
            item_type_id: u16::from_le_bytes([item_lo, item_hi]),
        })
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Opened = 0,
    NotAForge = 1,
    OutOfReach = 2,
    Busy = 3,
    Unavailable = 4,
}

impl Status {
    pub const fn encode(self) -> [u8; 1] {
        [self as u8]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forge_world_open_request_round_trips() -> Result<(), &'static str> {
        let bytes = [0x23, 0x81, 0x45, 0x82, 7, 3, 0x02, 0x91];
        let request = Request::decode(&bytes).ok_or("valid Forge request")?;
        assert_eq!(request.encode(), bytes);
        Ok(())
    }

    #[test]
    fn decodes_exact_little_endian_request() {
        let bytes = [0x23, 0x81, 0x45, 0x82, 7, 3, 0x02, 0x91];
        assert_eq!(
            Request::decode(&bytes),
            Some(Request {
                x: 0x8123,
                y: 0x8245,
                z: 7,
                stack_index: 3,
                item_type_id: 37122,
            })
        );
        for len in 0..REQUEST_BYTES {
            assert_eq!(Request::decode(&bytes[..len]), None);
        }
        assert_eq!(Request::decode(&[0; REQUEST_BYTES + 1]), None);
    }
}
