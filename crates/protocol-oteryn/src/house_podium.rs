//! Capability 150, commands 174..=176: bounded house-podium mutation/query and
//! viewer projection. Strings are UTF-8 and length-prefixed with one byte.
pub const CAPABILITY_HOUSE_PODIUM_V1: u32 = 150;
pub const COMMAND_QUERY: u32 = 174;
pub const COMMAND_SET: u32 = 175;
pub const COMMAND_PROJECTION: u32 = 176;
pub const MAX_KEY_BYTES: usize = 160;
/// Capability 489: command 175 and the 174/176 projections carry the podium visibility flags.
pub const CAPABILITY_HOUSE_PODIUM_FLAGS_V1: u32 = 489;

/// Negotiates the extended Renown appearance on the existing podium commands.
pub const CAPABILITY_HOUSE_PODIUM_PROJECTION_V2: u32 = 631;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutfitSex {
    Female,
    Male,
}

/// The primary key is the outfit when both components are set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenownAppearance {
    pub outfit_sex: Option<OutfitSex>,
    pub addons: u8,
    pub illuminated: bool,
    pub mount_key: Option<String>,
}

impl RenownAppearance {
    pub fn valid_for(&self, display_kind: u8) -> bool {
        match display_kind {
            1 => {
                self.outfit_sex.is_some()
                    && self.addons <= 3
                    && self
                        .mount_key
                        .as_ref()
                        .is_none_or(|key| !key.is_empty() && key.len() <= MAX_KEY_BYTES)
            }
            2 => self.outfit_sex.is_none() && self.addons == 0 && self.mount_key.is_none(),
            _ => false,
        }
    }

    fn append(&self, bytes: &mut Vec<u8>, display_kind: u8) -> Option<()> {
        if !self.valid_for(display_kind) {
            return None;
        }
        let sex = match self.outfit_sex {
            None => 0,
            Some(OutfitSex::Female) => 1,
            Some(OutfitSex::Male) => 2,
        };
        let mount = self.mount_key.as_deref().unwrap_or_default();
        bytes.extend([
            sex,
            self.addons,
            u8::from(self.illuminated),
            u8::try_from(mount.len()).ok()?,
        ]);
        bytes.extend_from_slice(mount.as_bytes());
        Some(())
    }

    fn decode(bytes: &[u8], display_kind: u8) -> Option<Self> {
        let [sex, addons, illuminated, len, mount @ ..] = bytes else {
            return None;
        };
        if usize::from(*len) != mount.len() {
            return None;
        }
        let appearance = Self {
            outfit_sex: match sex {
                0 => None,
                1 => Some(OutfitSex::Female),
                2 => Some(OutfitSex::Male),
                _ => return None,
            },
            addons: *addons,
            illuminated: match illuminated {
                0 => false,
                1 => true,
                _ => return None,
            },
            mount_key: if mount.is_empty() {
                None
            } else {
                Some(std::str::from_utf8(mount).ok()?.to_owned())
            },
        };
        appearance.valid_for(display_kind).then_some(appearance)
    }
}

/// Which parts of a podium display are shown (Crystal `PODIUM_SHOW_PLATFORM`,
/// `PODIUM_SHOW_OUTFIT`, `PODIUM_SHOW_MOUNT`). Each flag is one byte, `0` or `1`, in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayFlags {
    pub show_platform: bool,
    pub show_outfit: bool,
    pub show_mount: bool,
}
impl Default for DisplayFlags {
    /// A display stored without flags shows every part.
    fn default() -> Self {
        Self {
            show_platform: true,
            show_outfit: true,
            show_mount: true,
        }
    }
}
impl DisplayFlags {
    pub const BYTES: usize = 3;
    pub fn encode(self) -> [u8; Self::BYTES] {
        [
            u8::from(self.show_platform),
            u8::from(self.show_outfit),
            u8::from(self.show_mount),
        ]
    }
    pub fn decode(v: &[u8]) -> Option<Self> {
        let flag = |byte: u8| match byte {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        match v {
            [platform, outfit, mount] => Some(Self {
                show_platform: flag(*platform)?,
                show_outfit: flag(*outfit)?,
                show_mount: flag(*mount)?,
            }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetRequest {
    pub item: [u8; 16],
    pub expected_revision: u64,
    pub display_kind: u8,
    pub direction: u8,
    pub key: String,
}
impl SetRequest {
    pub fn encode(&self) -> Option<Vec<u8>> {
        let key = self.key.as_bytes();
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            return None;
        }
        let mut v = Vec::with_capacity(27 + key.len());
        v.extend(self.item);
        v.extend(self.expected_revision.to_be_bytes());
        v.extend([self.display_kind, self.direction, key.len() as u8]);
        v.extend(key);
        Some(v)
    }
    pub fn decode(v: &[u8]) -> Option<Self> {
        if v.len() < 27 {
            return None;
        }
        let n = v[26] as usize;
        if n == 0 || n > MAX_KEY_BYTES || v.len() != 27 + n {
            return None;
        }
        Some(Self {
            item: v[..16].try_into().ok()?,
            expected_revision: u64::from_be_bytes(v[16..24].try_into().ok()?),
            display_kind: match v[24] {
                1..=3 => v[24],
                _ => return None,
            },
            direction: match v[25] {
                0..=3 => v[25],
                _ => return None,
            },
            key: std::str::from_utf8(&v[27..]).ok()?.to_owned(),
        })
    }
}
impl SetRequest {
    /// Command 175 with capability 489 selected: the V1 request followed by the three flags.
    pub fn encode_flagged(&self, flags: DisplayFlags) -> Option<Vec<u8>> {
        let mut v = self.encode()?;
        v.extend(flags.encode());
        Some(v)
    }
    /// Command 175 as the session's selection shapes it: flags only when `flagged`.
    pub fn decode_selected(flagged: bool, v: &[u8]) -> Option<(Self, Option<DisplayFlags>)> {
        if !flagged {
            return Self::decode(v).map(|request| (request, None));
        }
        let split = v.len().checked_sub(DisplayFlags::BYTES)?;
        let (request, flags) = v.split_at(split);
        Some((Self::decode(request)?, Some(DisplayFlags::decode(flags)?)))
    }
}

impl SetRequest {
    pub fn encode_full(
        &self,
        flags: DisplayFlags,
        appearance: &RenownAppearance,
    ) -> Option<Vec<u8>> {
        let mut bytes = self.encode_flagged(flags)?;
        appearance.append(&mut bytes, self.display_kind)?;
        Some(bytes)
    }

    pub fn decode_full(bytes: &[u8]) -> Option<(Self, DisplayFlags, RenownAppearance)> {
        let split = 27 + usize::from(*bytes.get(26)?) + DisplayFlags::BYTES;
        let (request, appearance) = bytes.split_at_checked(split)?;
        let (request, flags) = Self::decode_selected(true, request)?;
        let appearance = RenownAppearance::decode(appearance, request.display_kind)?;
        Some((request, flags?, appearance))
    }
}

/// Commands 174 and 176 carry only the podium item UUID.
pub fn decode_item(v: &[u8]) -> Option<[u8; 16]> {
    v.try_into().ok()
}

/// A clicked podium may be addressed by its session-scoped item handle. The original
/// 16-byte UUID encoding remains canonical and accepted for older clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryItem {
    Instance([u8; 16]),
    Handle(crate::item_view::ItemHandle),
}

impl QueryItem {
    pub fn encode(self) -> Vec<u8> {
        match self {
            Self::Instance(item) => item.to_vec(),
            Self::Handle(handle) => {
                let mut bytes = vec![1];
                bytes.extend(handle.get().to_be_bytes());
                bytes
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if let [1, handle @ ..] = bytes
            && handle.len() == 8
        {
            return Some(Self::Handle(crate::item_view::ItemHandle::new(
                u64::from_be_bytes(handle.try_into().ok()?),
            )?));
        }
        decode_item(bytes).map(Self::Instance)
    }
}

/// The committed display of one podium, or `None` when it shows nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projection {
    pub podium_kind: u8,
    pub display_kind: u8,
    pub direction: u8,
    pub revision: u64,
    pub key: String,
}
impl Projection {
    /// `0` for an empty podium, else `1`, podium kind, display kind, direction, revision
    /// (`u64` big endian), key length and key: at most 174 bytes.
    pub fn encode(projection: Option<&Self>) -> Option<Vec<u8>> {
        let Some(p) = projection else {
            return Some(vec![0]);
        };
        let key = p.key.as_bytes();
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            return None;
        }
        let mut v = Vec::with_capacity(13 + key.len());
        v.extend([1, p.podium_kind, p.display_kind, p.direction]);
        v.extend(p.revision.to_be_bytes());
        v.push(key.len() as u8);
        v.extend(key);
        Some(v)
    }
    pub fn decode(v: &[u8]) -> Option<Option<Self>> {
        match v {
            [0] => Some(None),
            [1, podium_kind, display_kind, direction, rest @ ..] if rest.len() > 9 => {
                let n = rest[8] as usize;
                if n == 0 || n > MAX_KEY_BYTES || rest.len() != 9 + n {
                    return None;
                }
                Some(Some(Self {
                    podium_kind: *podium_kind,
                    display_kind: *display_kind,
                    direction: *direction,
                    revision: u64::from_be_bytes(rest[..8].try_into().ok()?),
                    key: std::str::from_utf8(&rest[9..]).ok()?.to_owned(),
                }))
            }
            _ => None,
        }
    }
}

impl Projection {
    /// Command 176 with capability 489 selected: a shown display is followed by its three
    /// flags; an empty podium stays `0`.
    pub fn encode_flagged(projection: Option<(&Self, DisplayFlags)>) -> Option<Vec<u8>> {
        let Some((projection, flags)) = projection else {
            return Some(vec![0]);
        };
        let mut v = Self::encode(Some(projection))?;
        v.extend(flags.encode());
        Some(v)
    }
    pub fn decode_flagged(v: &[u8]) -> Option<Option<(Self, DisplayFlags)>> {
        if v == [0] {
            return Some(None);
        }
        let split = v.len().checked_sub(DisplayFlags::BYTES)?;
        let (projection, flags) = v.split_at(split);
        Some(Some((
            Self::decode(projection)??,
            DisplayFlags::decode(flags)?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullProjection {
    pub display: Projection,
    pub flags: DisplayFlags,
    pub renown: Option<RenownAppearance>,
}

/// A capability 631 projection, including the podium kind when it has no display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FullProjectionState {
    Empty { podium_kind: u8 },
    Display(FullProjection),
}

impl FullProjectionState {
    pub fn encode(&self) -> Option<Vec<u8>> {
        match self {
            Self::Empty { podium_kind } => Some(vec![0, *podium_kind]),
            Self::Display(projection) => FullProjection::encode(Some(projection.clone())),
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0, podium_kind] => Some(Self::Empty {
                podium_kind: *podium_kind,
            }),
            _ => FullProjection::decode(bytes)?.map(Self::Display),
        }
    }
}

impl FullProjection {
    pub fn encode(projection: Option<Self>) -> Option<Vec<u8>> {
        let Some(projection) = projection else {
            return Some(vec![0]);
        };
        let mut bytes = Projection::encode_flagged(Some((&projection.display, projection.flags)))?;
        if let Some(appearance) = projection.renown {
            if projection.display.podium_kind != 1 {
                return None;
            }
            appearance.append(&mut bytes, projection.display.display_kind)?;
        }
        Some(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Option<Option<Self>> {
        if bytes == [0] {
            return Some(None);
        }
        let split = 13 + usize::from(*bytes.get(12)?) + DisplayFlags::BYTES;
        let (legacy, appearance) = bytes.split_at_checked(split)?;
        let (display, flags) = Projection::decode_flagged(legacy)??;
        let renown = if appearance.is_empty() {
            None
        } else {
            if display.podium_kind != 1 {
                return None;
            }
            Some(RenownAppearance::decode(appearance, display.display_kind)?)
        };
        Some(Some(Self {
            display,
            flags,
            renown,
        }))
    }
}

/// Reply to 175: a status byte and, when accepted, the committed revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetResult {
    Accepted { revision: u64 },
    Refused(SetRefusal),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SetRefusal {
    StaleSession = 1,
    NoAccess = 2,
    NotHouseItem = 3,
    WrongItem = 4,
    WrongDisplay = 5,
    UnknownContent = 6,
    NotOwned = 7,
    Changed = 8,
    InvalidInput = 9,
}
impl SetResult {
    pub fn encode(self) -> Vec<u8> {
        match self {
            Self::Accepted { revision } => {
                let mut v = vec![0];
                v.extend(revision.to_be_bytes());
                v
            }
            Self::Refused(refusal) => vec![refusal as u8],
        }
    }
    pub fn decode(v: &[u8]) -> Option<Self> {
        use SetRefusal::*;
        Some(match v {
            [0, revision @ ..] => Self::Accepted {
                revision: u64::from_be_bytes(revision.try_into().ok()?),
            },
            [code] => Self::Refused(match code {
                1 => StaleSession,
                2 => NoAccess,
                3 => NotHouseItem,
                4 => WrongItem,
                5 => WrongDisplay,
                6 => UnknownContent,
                7 => NotOwned,
                8 => Changed,
                9 => InvalidInput,
                _ => return None,
            }),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn set_wire_is_canonical() {
        let r = SetRequest {
            item: [7; 16],
            expected_revision: 9,
            display_kind: 1,
            direction: 3,
            key: "oteryn:content.outfit.citizen".into(),
        };
        let encoded = r.encode().unwrap_or_default();
        assert!(!encoded.is_empty());
        assert_eq!(SetRequest::decode(&encoded), Some(r));
        assert!(SetRequest::decode(&[0; 26]).is_none());
    }
    #[test]
    fn display_flags_follow_the_v1_bytes_only_when_selected() {
        let r = SetRequest {
            item: [7; 16],
            expected_revision: 9,
            display_kind: 1,
            direction: 3,
            key: "oteryn:content.outfit.citizen".into(),
        };
        let flags = DisplayFlags {
            show_platform: false,
            show_outfit: true,
            show_mount: false,
        };
        let plain = r.encode().unwrap_or_default();
        let flagged = r.encode_flagged(flags).unwrap_or_default();
        assert_eq!(flagged[..plain.len()], plain[..]);
        assert_eq!(flagged[plain.len()..], [0, 1, 0]);
        assert_eq!(
            SetRequest::decode_selected(true, &flagged),
            Some((r.clone(), Some(flags)))
        );
        assert_eq!(
            SetRequest::decode_selected(false, &plain),
            Some((r.clone(), None))
        );
        assert!(SetRequest::decode_selected(false, &flagged).is_none());
        assert!(SetRequest::decode_selected(true, &plain).is_none());
        let mut bad = flagged.clone();
        if let Some(last) = bad.last_mut() {
            *last = 2;
        }
        assert!(SetRequest::decode_selected(true, &bad).is_none());
        let p = Projection {
            podium_kind: 1,
            display_kind: 1,
            direction: 2,
            revision: 5,
            key: "k".repeat(MAX_KEY_BYTES),
        };
        let shown = Projection::encode_flagged(Some((&p, flags))).unwrap_or_default();
        assert_eq!(shown.len(), 13 + MAX_KEY_BYTES + DisplayFlags::BYTES);
        assert_eq!(
            Projection::decode_flagged(&shown),
            Some(Some((p.clone(), flags)))
        );
        assert_eq!(Projection::encode_flagged(None), Some(vec![0]));
        assert_eq!(Projection::decode_flagged(&[0]), Some(None));
        assert!(Projection::decode_flagged(&shown[..shown.len() - 1]).is_none());
        let plain = Projection::encode(Some(&p)).unwrap_or_default();
        assert!(Projection::decode_flagged(&plain).is_none());
        assert_eq!(
            DisplayFlags::default().encode(),
            [1, 1, 1],
            "a display stored without flags shows every part"
        );
    }

    #[test]
    fn projection_and_result_wire_are_canonical_and_bounded() {
        let p = Projection {
            podium_kind: 3,
            display_kind: 3,
            direction: 2,
            revision: 5,
            key: "k".repeat(MAX_KEY_BYTES),
        };
        let encoded = Projection::encode(Some(&p)).unwrap_or_default();
        assert_eq!(encoded.len(), 13 + MAX_KEY_BYTES);
        assert!(encoded.len() <= 4096);
        assert_eq!(Projection::decode(&encoded), Some(Some(p.clone())));
        assert_eq!(Projection::encode(None), Some(vec![0]));
        assert_eq!(Projection::decode(&[0]), Some(None));
        assert!(Projection::decode(&encoded[..encoded.len() - 1]).is_none());
        let long = Projection {
            key: "k".repeat(MAX_KEY_BYTES + 1),
            ..p
        };
        assert!(Projection::encode(Some(&long)).is_none());
        for result in [
            SetResult::Accepted { revision: u64::MAX },
            SetResult::Refused(SetRefusal::NotOwned),
            SetResult::Refused(SetRefusal::InvalidInput),
        ] {
            let encoded = result.encode();
            assert!(encoded.len() <= 9);
            assert_eq!(SetResult::decode(&encoded), Some(result));
        }
        assert!(SetResult::decode(&[10]).is_none());
        assert!(SetResult::decode(&[0, 1]).is_none());
        assert_eq!(decode_item(&[4; 16]), Some([4; 16]));
        assert!(decode_item(&[4; 17]).is_none());
    }

    #[test]
    fn full_empty_projection_roundtrips_with_podium_kind() {
        let projection = FullProjectionState::Empty { podium_kind: 3 };
        let encoded = projection.encode().unwrap_or_default();
        assert_eq!(encoded, [0, 3]);
        assert_eq!(FullProjectionState::decode(&encoded), Some(projection));
    }

    #[test]
    fn podium_query_item_handle_is_additive_and_round_trips() {
        let legacy = QueryItem::Instance([4; 16]);
        assert_eq!(legacy.encode(), [4; 16]);
        assert_eq!(QueryItem::decode(&legacy.encode()), Some(legacy));

        let handle = QueryItem::Handle(crate::item_view::ItemHandle::MAX);
        assert_eq!(QueryItem::decode(&handle.encode()), Some(handle));
        assert!(QueryItem::decode(&[0; 9]).is_none());
        assert_eq!(
            QueryItem::decode(&[1; 16]),
            Some(QueryItem::Instance([1; 16]))
        );
    }
}

#[path = "house_podium/preview.rs"]
pub mod preview;
