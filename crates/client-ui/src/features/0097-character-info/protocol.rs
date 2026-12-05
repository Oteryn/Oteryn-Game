use super::Panel;
pub fn request(panel: &mut Panel, kind: u32) -> bool {
    panel.begin(kind)
}

pub fn placement_request(placement: [u8; 16]) -> [u8; 16] {
    placement
}
