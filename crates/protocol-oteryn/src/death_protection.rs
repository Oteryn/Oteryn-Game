//! C20c: immutable protection consumed by one committed death, retained across login.
pub const CAPABILITY_DEATH_PROTECTION_V1: u32 = 382;
pub const COMMAND_TYPE_DEATH_PROTECTION_QUERY: u32 = 664;
pub const MAX_DEATH_PROTECTION_REPLY_BYTES: usize = 4146;
const MAX_BLESSINGS: usize = 32;
const MAX_KEY_BYTES: usize = 128;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeathProtection {
    pub occurrence: [u8; 16],
    /// Exact immutable receipt difference; an empty list means this death consumed none.
    pub consumed: Vec<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeathProtectionReply(pub Option<DeathProtection>);
impl DeathProtectionReply {
    pub fn encode(&self) -> Option<Vec<u8>> {
        let Some(value) = &self.0 else {
            return Some(vec![0]);
        };
        if crate::decode_uuid_v7(&value.occurrence).is_err() || value.consumed.len() > MAX_BLESSINGS
        {
            return None;
        }
        let mut bytes = vec![1];
        bytes.extend_from_slice(&value.occurrence);
        bytes.push(u8::try_from(value.consumed.len()).ok()?);
        let mut previous = "";
        for key in &value.consumed {
            if key.is_empty()
                || key.len() > MAX_KEY_BYTES
                || key.as_str() <= previous
                || !key.starts_with("oteryn:blessing.")
                || !key
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || matches!(byte, b':' | b'.' | b'_'))
            {
                return None;
            }
            previous = key;
            bytes.push(u8::try_from(key.len()).ok()?);
            bytes.extend_from_slice(key.as_bytes());
        }
        Some(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes == [0] {
            return Some(Self(None));
        }
        if bytes.len() > MAX_DEATH_PROTECTION_REPLY_BYTES {
            return None;
        }
        let (protection, remaining) = Self::decode_present(bytes)?;
        remaining.is_empty().then_some(Self(Some(protection)))
    }

    fn decode_present(bytes: &[u8]) -> Option<(DeathProtection, &[u8])> {
        if bytes.len() < 18 || bytes[0] != 1 || usize::from(bytes[17]) > MAX_BLESSINGS {
            return None;
        }
        let occurrence = crate::decode_uuid_v7(&bytes[1..17]).ok()?;
        let mut consumed = Vec::with_capacity(usize::from(bytes[17]));
        let mut remaining = &bytes[18..];
        for _ in 0..bytes[17] {
            let (&len, tail) = remaining.split_first()?;
            let (key, tail) = tail.split_at_checked(usize::from(len))?;
            consumed.push(std::str::from_utf8(key).ok()?.to_owned());
            remaining = tail;
        }
        let value = Self(Some(DeathProtection {
            occurrence,
            consumed,
        }));
        value
            .encode()
            .filter(|canonical| canonical == &bytes[..bytes.len() - remaining.len()])?;
        Some((value.0?, remaining))
    }
}
pub const CAPABILITY_DEATH_AND_BLESSINGS_V1: u32 = 584;
pub const CAPABILITY_DEATH_OUTCOME_V1: u32 = 692;
pub const COMMAND_TYPE_DEATH_REPORT_QUERY: u32 = 6331;
const PENALTY_BYTES: usize = 9;
pub const MAX_DEATH_REPORT_REPLY_BYTES: usize = MAX_DEATH_PROTECTION_REPLY_BYTES + PENALTY_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DeathType {
    Unknown = 0,
    Pve = 1,
    Pvp = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeathReport {
    pub protection: DeathProtection,
    pub death_type: DeathType,
    pub experience_lost: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeathReportReply(pub Option<DeathReport>);

impl DeathReportReply {
    pub fn encode(self) -> Option<Vec<u8>> {
        let Some(report) = self.0 else {
            return Some(vec![0]);
        };
        if report.experience_lost > i64::MAX as u64 {
            return None;
        }
        let mut bytes = DeathProtectionReply(Some(report.protection)).encode()?;
        bytes.push(report.death_type as u8);
        bytes.extend_from_slice(&report.experience_lost.to_le_bytes());
        Some(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes == [0] {
            return Some(Self(None));
        }
        if bytes.len() > MAX_DEATH_REPORT_REPLY_BYTES {
            return None;
        }
        let (report, remaining) = Self::decode_present(bytes)?;
        remaining.is_empty().then_some(Self(Some(report)))
    }

    /// Encodes the extension for a session that selected capability 692.
    pub fn encode_with_outcome(self, outcome: &DeathOutcome) -> Option<Vec<u8>> {
        let has_report = self.0.is_some();
        let mut bytes = self.encode()?;
        if has_report {
            outcome.append(&mut bytes)?;
        }
        Some(bytes)
    }

    /// Decodes a 6331 reply after selecting capability 692.
    pub fn decode_with_outcome(bytes: &[u8]) -> Option<(Self, Option<DeathOutcome>)> {
        if bytes == [0] {
            return Some((Self(None), None));
        }
        if bytes.len() > MAX_DEATH_OUTCOME_REPLY_BYTES {
            return None;
        }
        let (report, remaining) = Self::decode_present(bytes)?;
        Some((Self(Some(report)), Some(DeathOutcome::decode(remaining)?)))
    }

    fn decode_present(bytes: &[u8]) -> Option<(DeathReport, &[u8])> {
        let (protection, remaining) = DeathProtectionReply::decode_present(bytes)?;
        let (penalty, remaining) = remaining.split_at_checked(PENALTY_BYTES)?;
        let death_type = match penalty[0] {
            0 => DeathType::Unknown,
            1 => DeathType::Pve,
            2 => DeathType::Pvp,
            _ => return None,
        };
        let experience_lost = u64::from_le_bytes(penalty[1..].try_into().ok()?);
        (experience_lost <= i64::MAX as u64).then_some((
            DeathReport {
                protection,
                death_type,
                experience_lost,
            },
            remaining,
        ))
    }
}

pub const MAX_DEATH_OUTCOME_REPLY_BYTES: usize = crate::MAX_COMMAND_RESULT_PAYLOAD_BYTES;
const MAX_SKILL_LOSSES: usize = 8;
const MAX_ITEM_TYPE_BYTES: usize = 512;
const SKILL_LOSS_BYTES: usize = 5;
const ITEM_LOSS_FIXED_BYTES: usize = 20;
const LOSS_COUNT_BYTES: usize = 3; // u8 skill count and u16 item count.
/// Maximum number of items that fit even with all blessings, skills, and maximum-width keys.
pub const MAX_DEATH_ITEM_LOSSES: usize = (MAX_DEATH_OUTCOME_REPLY_BYTES
    - MAX_DEATH_REPORT_REPLY_BYTES
    - LOSS_COUNT_BYTES
    - MAX_SKILL_LOSSES * SKILL_LOSS_BYTES)
    / (ITEM_LOSS_FIXED_BYTES + MAX_ITEM_TYPE_BYTES);
const UNKNOWN_PROGRESS_LOSS: i16 = i16::MIN;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeathOutcome {
    pub skills: Vec<DeathSkillLoss>,
    pub items: Vec<DeathItemLoss>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathSkillLoss {
    /// Magic, fist, club, sword, axe, distance, shielding, fishing (0–7).
    pub family: u8,
    pub levels_lost: u16,
    /// Before minus after progress toward the respective next levels, in hundredths
    /// of a percent. May be negative after losing a level. None means the original
    /// training formula is unavailable for a historical receipt.
    pub progress_bps_lost: Option<i16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeathItemLoss {
    pub instance: [u8; 16],
    pub item_type: String,
    pub count: u8,
    pub backpack: bool,
}

impl DeathOutcome {
    fn append(&self, bytes: &mut Vec<u8>) -> Option<()> {
        if self.skills.len() > MAX_SKILL_LOSSES
            || !self.skills.is_sorted_by(|a, b| a.family < b.family)
            || self.items.len() > MAX_DEATH_ITEM_LOSSES
            || !self.items.is_sorted_by(|a, b| a.instance < b.instance)
        {
            return None;
        }
        bytes.push(u8::try_from(self.skills.len()).ok()?);
        for skill in &self.skills {
            let progress = skill.progress_bps_lost.unwrap_or(UNKNOWN_PROGRESS_LOSS);
            if usize::from(skill.family) >= MAX_SKILL_LOSSES
                || skill
                    .progress_bps_lost
                    .is_some_and(|v| v.unsigned_abs() > 10_000)
            {
                return None;
            }
            bytes.push(skill.family);
            bytes.extend_from_slice(&skill.levels_lost.to_le_bytes());
            bytes.extend_from_slice(&progress.to_le_bytes());
        }
        bytes.extend_from_slice(&u16::try_from(self.items.len()).ok()?.to_le_bytes());
        for item in &self.items {
            if item.instance == [0; 16]
                || !(1..=100).contains(&item.count)
                || !(1..=MAX_ITEM_TYPE_BYTES).contains(&item.item_type.len())
                || item.item_type.chars().any(char::is_control)
                || bytes.len() + ITEM_LOSS_FIXED_BYTES + item.item_type.len()
                    > MAX_DEATH_OUTCOME_REPLY_BYTES
            {
                return None;
            }
            bytes.extend_from_slice(&item.instance);
            bytes.push(item.count);
            bytes.push(u8::from(item.backpack));
            bytes.extend_from_slice(&u16::try_from(item.item_type.len()).ok()?.to_le_bytes());
            bytes.extend_from_slice(item.item_type.as_bytes());
        }
        Some(())
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let (&skill_count, mut remaining) = bytes.split_first()?;
        let skill_count = usize::from(skill_count);
        if skill_count > MAX_SKILL_LOSSES {
            return None;
        }
        let mut skills = Vec::with_capacity(skill_count);
        for _ in 0..skill_count {
            let (row, tail) = remaining.split_at_checked(5)?;
            remaining = tail;
            let progress = i16::from_le_bytes(row[3..5].try_into().ok()?);
            skills.push(DeathSkillLoss {
                family: row[0],
                levels_lost: u16::from_le_bytes(row[1..3].try_into().ok()?),
                progress_bps_lost: (progress != UNKNOWN_PROGRESS_LOSS).then_some(progress),
            });
        }
        let (item_count, mut remaining) = remaining.split_first_chunk::<2>()?;
        let item_count = usize::from(u16::from_le_bytes(*item_count));
        if item_count > MAX_DEATH_ITEM_LOSSES || remaining.len() / 21 < item_count {
            return None;
        }
        let mut items = Vec::with_capacity(item_count);
        for _ in 0..item_count {
            let (row, tail) = remaining.split_at_checked(20)?;
            let length = u16::from_le_bytes(row[18..20].try_into().ok()?);
            let (key, tail) = tail.split_at_checked(usize::from(length))?;
            remaining = tail;
            items.push(DeathItemLoss {
                instance: row[..16].try_into().ok()?,
                count: row[16],
                backpack: match row[17] {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
                item_type: std::str::from_utf8(key).ok()?.to_owned(),
            });
        }
        let outcome = Self { skills, items };
        let mut canonical = Vec::with_capacity(bytes.len());
        outcome.append(&mut canonical)?;
        (canonical == bytes).then_some(outcome)
    }
}

#[cfg(test)]
const TEST_RECEIPT: [u8; 16] = [7, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn death_report_preserves_committed_penalty_and_rejects_invalid_type()
    -> Result<(), &'static str> {
        let report = DeathReportReply(Some(DeathReport {
            protection: DeathProtection {
                occurrence: TEST_RECEIPT,
                consumed: vec![],
            },
            death_type: DeathType::Pvp,
            experience_lost: 1234,
        }));
        let mut bytes = report.clone().encode().ok_or("report")?;
        assert_eq!(DeathReportReply::decode(&bytes), Some(report));
        assert_eq!(DeathReportReply::decode(&[0]), Some(DeathReportReply(None)));
        for end in 0..bytes.len() {
            assert!(DeathReportReply::decode(&bytes[..end]).is_none());
        }
        bytes[18] = 3;
        assert!(DeathReportReply::decode(&bytes).is_none());
        Ok(())
    }

    #[test]
    fn death_outcome_golden_and_bounds() {
        let report = DeathReportReply(Some(DeathReport {
            protection: DeathProtection {
                occurrence: TEST_RECEIPT,
                consumed: vec![],
            },
            death_type: DeathType::Pvp,
            experience_lost: 1234,
        }));
        let mut golden = vec![1];
        golden.extend_from_slice(&TEST_RECEIPT);
        golden.extend_from_slice(&[0, 2, 210, 4, 0, 0, 0, 0, 0, 0]);
        assert_eq!(report.clone().encode().as_deref(), Some(golden.as_slice()));
        let empty = [golden.as_slice(), &[0, 0, 0]].concat();
        assert_eq!(
            report.clone().encode_with_outcome(&DeathOutcome::default()),
            Some(empty)
        );
        assert_eq!(
            DeathReportReply::decode_with_outcome(&[0]),
            Some((DeathReportReply(None), None))
        );
        golden.extend_from_slice(&[2, 0, 1, 0, 250, 255, 7, 0, 0, 0, 128, 1, 0]);
        golden.extend_from_slice(&[9; 16]);
        golden.extend_from_slice(&[1, 1, 23, 0]);
        golden.extend_from_slice(b"oteryn:item.tibia.i2854");
        let outcome = DeathOutcome {
            skills: vec![
                DeathSkillLoss {
                    family: 0,
                    levels_lost: 1,
                    progress_bps_lost: Some(-6),
                },
                DeathSkillLoss {
                    family: 7,
                    levels_lost: 0,
                    progress_bps_lost: None,
                },
            ],
            items: vec![DeathItemLoss {
                instance: [9; 16],
                item_type: "oteryn:item.tibia.i2854".into(),
                count: 1,
                backpack: true,
            }],
        };
        assert_eq!(
            report.clone().encode_with_outcome(&outcome).as_deref(),
            Some(golden.as_slice())
        );
        assert_eq!(
            DeathReportReply::decode_with_outcome(&golden),
            Some((report.clone(), Some(outcome.clone())))
        );
        assert!(DeathReportReply::decode(&golden).is_none());
        for end in 0..golden.len() {
            assert!(DeathReportReply::decode_with_outcome(&golden[..end]).is_none());
        }
        for (index, invalid) in [(27, 9), (28, 8), (38, 255), (56, 0), (57, 2)] {
            let mut malformed = golden.clone();
            malformed[index] = invalid;
            assert!(
                DeathReportReply::decode_with_outcome(&malformed).is_none(),
                "{index}"
            );
        }
        golden.push(0);
        assert!(DeathReportReply::decode_with_outcome(&golden).is_none());
        assert!(
            DeathReportReply::decode_with_outcome(&vec![1; MAX_DEATH_OUTCOME_REPLY_BYTES + 1])
                .is_none()
        );
        let mut oversized = outcome;
        oversized.items[0].item_type = "a".repeat(MAX_ITEM_TYPE_BYTES + 1);
        assert!(report.encode_with_outcome(&oversized).is_none());
    }

    #[test]
    fn death_outcome_maximum_width_rows_fit_command_result() -> Result<(), &'static str> {
        let report = DeathReportReply(Some(DeathReport {
            protection: DeathProtection {
                occurrence: TEST_RECEIPT,
                consumed: (b'a'..=b'z')
                    .flat_map(|first| (b'a'..=b'z').map(move |second| (first, second)))
                    .take(MAX_BLESSINGS)
                    .map(|(first, second)| {
                        let prefix = format!(
                            "oteryn:blessing.{}{}",
                            char::from(first),
                            char::from(second)
                        );
                        format!("{prefix}{}", "a".repeat(MAX_KEY_BYTES - prefix.len()))
                    })
                    .collect(),
            },
            death_type: DeathType::Pvp,
            experience_lost: i64::MAX as u64,
        }));
        let mut outcome = DeathOutcome {
            skills: (0..u8::try_from(MAX_SKILL_LOSSES).map_err(|_| "skill count")?)
                .map(|family| DeathSkillLoss {
                    family,
                    levels_lost: u16::MAX,
                    progress_bps_lost: Some(10_000),
                })
                .collect(),
            items: (1..=115)
                .map(|id| DeathItemLoss {
                    instance: [id; 16],
                    item_type: "a".repeat(MAX_ITEM_TYPE_BYTES),
                    count: 100,
                    backpack: false,
                })
                .collect(),
        };
        let bytes = report
            .clone()
            .encode_with_outcome(&outcome)
            .ok_or("maximum report")?;
        assert_eq!(bytes.len(), 65_378);
        assert!(bytes.len() <= crate::MAX_COMMAND_RESULT_PAYLOAD_BYTES);
        assert_eq!(
            DeathReportReply::decode_with_outcome(&bytes),
            Some((report.clone(), Some(outcome.clone())))
        );
        outcome.items.push(DeathItemLoss {
            instance: [u8::MAX; 16],
            item_type: "short".into(),
            count: 1,
            backpack: false,
        });
        assert!(report.encode_with_outcome(&outcome).is_none());
        Ok(())
    }

    #[test]
    fn death_protection_codec_retains_empty_consumption_and_rejects_malformed()
    -> Result<(), &'static str> {
        for consumed in [vec![], vec!["oteryn:blessing.twist_of_fate".into()]] {
            let value = DeathProtectionReply(Some(DeathProtection {
                occurrence: TEST_RECEIPT,
                consumed,
            }));
            let bytes = value.encode().ok_or("encode")?;
            assert_eq!(DeathProtectionReply::decode(&bytes), Some(value));
            for end in 0..bytes.len() {
                assert!(DeathProtectionReply::decode(&bytes[..end]).is_none());
            }
            let mut extra = bytes;
            extra.push(0);
            assert!(DeathProtectionReply::decode(&extra).is_none());
        }
        assert_eq!(
            DeathProtectionReply::decode(&[0]),
            Some(DeathProtectionReply(None))
        );
        assert!(DeathProtectionReply::decode(&[0, 1]).is_none());
        Ok(())
    }
}

pub const CAPABILITY_COMBAT_OCCURRENCES_V1: u32 = 595;
pub const COMMAND_TYPE_DEATH_OCCURRENCE: u32 = 6352;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FinalBlowKind {
    Unattributed = 0,
    Environment = 1,
    Creature = 2,
    Player = 3,
}

impl FinalBlowKind {
    pub fn decode(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Unattributed,
            1 => Self::Environment,
            2 => Self::Creature,
            3 => Self::Player,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathOccurrence {
    pub occurrence: [u8; 16],
    pub final_blow: FinalBlowKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathOccurrenceReply(pub Option<DeathOccurrence>);

impl DeathOccurrenceReply {
    pub fn encode(self) -> Option<Vec<u8>> {
        let Some(death) = self.0 else {
            return Some(vec![0]);
        };
        if crate::decode_uuid_v7(&death.occurrence).is_err() {
            return None;
        }
        let mut bytes = Vec::with_capacity(18);
        bytes.push(2);
        bytes.extend_from_slice(&death.occurrence);
        bytes.push(death.final_blow as u8);
        Some(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0] => Some(Self(None)),
            [2, occurrence @ .., kind] => Some(Self(Some(DeathOccurrence {
                occurrence: crate::decode_uuid_v7(occurrence).ok()?,
                final_blow: FinalBlowKind::decode(*kind)?,
            }))),
            _ => None,
        }
    }
}

#[cfg(test)]
#[test]
fn occurrence_death_kind_is_bound_to_one_occurrence() -> Result<(), &'static str> {
    for final_blow in [
        FinalBlowKind::Unattributed,
        FinalBlowKind::Environment,
        FinalBlowKind::Creature,
        FinalBlowKind::Player,
    ] {
        let reply = DeathOccurrenceReply(Some(DeathOccurrence {
            occurrence: TEST_RECEIPT,
            final_blow,
        }));
        let mut wire = reply.encode().ok_or("encode")?;
        assert_eq!(DeathOccurrenceReply::decode(&wire), Some(reply));
        assert!(DeathProtectionReply::decode(&wire).is_none());
        wire[17] = 4;
        assert!(DeathOccurrenceReply::decode(&wire).is_none());
    }
    Ok(())
}

#[test]
fn death_receipt_wire_boundaries_require_version_seven_and_rfc_variant() {
    let mut accepted = Vec::new();
    for (label, version, variant) in [
        ("UUIDv8", 0x80, 0x80),
        ("wrong variant", 0x70, 0xc0),
        ("arbitrary nonzero", 0x10, 0x10),
    ] {
        let mut id = [0x19; 16];
        id[6] = version;
        id[8] = variant;
        let mut protection = [vec![1], id.to_vec(), vec![0]].concat();
        if DeathProtectionReply::decode(&protection).is_some() {
            accepted.push((label, "664"));
        }
        protection.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0]);
        if DeathReportReply::decode(&protection).is_some() {
            accepted.push((label, "6331"));
        }
        protection.extend_from_slice(&[0, 0, 0]);
        if DeathReportReply::decode_with_outcome(&protection).is_some() {
            accepted.push((label, "6331/692"));
        }
        if DeathOccurrenceReply::decode(&[vec![2], id.to_vec(), vec![3]].concat()).is_some() {
            accepted.push((label, "595"));
        }
    }
    assert!(
        accepted.is_empty(),
        "invalid receipt IDs accepted: {accepted:?}"
    );
}
