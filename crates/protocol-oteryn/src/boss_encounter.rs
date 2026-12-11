//! BOSS-ENCOUNTER-1 server cooldown-list command. Identity is the admitted Character.
use crate::charm_wire::{
    CyclopediaWireError as Error, push_message_field, push_varint_field, read_bytes, read_varint,
};

pub use crate::COMMAND_BUSY_REFUSAL;

pub const CAPABILITY_BOSS_ENCOUNTER_V1: u32 = 117;
pub const COMMAND_TYPE_BOSS_COOLDOWNS: u32 = 133;
pub const COMMAND_TYPE_BOSS_LEVER: u32 = 178;
pub const COMMAND_TYPE_BOSS_DEFEATED: u32 = 179;
pub const COMMAND_TYPE_BOSS_TIMEOUT: u32 = 180;
/// Opens the admitted character's personal boss reward chest.
pub const COMMAND_TYPE_BOSS_REWARD_OPEN: u32 = 340;
pub const MAX_BOSS_KEY_BYTES: usize = 512;
pub const COOLDOWN_PAGE_SIZE: usize = 64;
pub const MAX_QUERY_BYTES: usize = 515;
pub const MAX_TAINT_QUERY_BYTES: usize = MAX_QUERY_BYTES + 2;
pub const MAX_RESULT_BYTES: usize = 34_400;
pub const REWARD_CHEST_PAGE_SIZE: usize = 64;
pub const MAX_REWARD_CHEST_QUERY_BYTES: usize = 18;
pub const BOSS_REWARD_EXPIRY_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

/// Canonical room key for the Soul War lever, shared by dispatch and the boss gallery.
pub fn soul_war_room_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "oteryn:boss.goshnar_s_greed" | "oteryn:creature.goshnar_s_greed" => {
            "oteryn:boss.goshnar_s_greed"
        }
        "oteryn:boss.goshnar_s_malice" | "oteryn:creature.goshnar_s_malice" => {
            "oteryn:boss.goshnar_s_malice"
        }
        "oteryn:boss.goshnar_s_spite" | "oteryn:creature.goshnar_s_spite" => {
            "oteryn:boss.goshnar_s_spite"
        }
        "oteryn:boss.goshnar_s_hatred" | "oteryn:creature.goshnar_s_hatred" => {
            "oteryn:boss.goshnar_s_hatred"
        }
        "oteryn:boss.goshnar_s_cruelty" | "oteryn:creature.goshnar_s_cruelty" => {
            "oteryn:boss.goshnar_s_cruelty"
        }
        "oteryn:boss.goshnar_s_megalomania"
        | "oteryn:creature.goshnar_s_megalomania_purple"
        | "oteryn:creature.goshnar_s_megalomania_blue"
        | "oteryn:creature.goshnar_s_megalomania_green" => "oteryn:boss.goshnar_s_megalomania",
        _ => return None,
    })
}

/// Empty remains the legacy first page. Capability 224 adds the last returned
/// death id as strict protobuf field 1; the server resolves its retained order.
pub fn decode_reward_chest_query(payload: &[u8]) -> Result<Option<[u8; 16]>, Error> {
    if payload.is_empty() {
        return Ok(None);
    }
    if payload.len() > MAX_REWARD_CHEST_QUERY_BYTES {
        return Err(Error::LimitExceeded);
    }
    if payload.len() != MAX_REWARD_CHEST_QUERY_BYTES || payload[..2] != [10, 16] {
        return Err(Error::Malformed);
    }
    let death: [u8; 16] = payload[2..].try_into().map_err(|_| Error::Malformed)?;
    if death == [0; 16] {
        return Err(Error::Malformed);
    }
    Ok(Some(death))
}

pub fn encode_reward_chest_query(after: Option<[u8; 16]>) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    if let Some(death) = after {
        if death == [0; 16] {
            return Err(Error::Malformed);
        }
        push_message_field(&mut out, 1, &death);
    }
    Ok(out)
}

#[cfg(test)]
mod reward_chest_query_tests {
    use super::*;

    #[test]
    fn reward_group_cursor_preserves_legacy_empty_and_refuses_malformed_forms() -> Result<(), Error>
    {
        assert_eq!(encode_reward_chest_query(None)?, Vec::<u8>::new());
        assert_eq!(decode_reward_chest_query(&[])?, None);
        let bytes = encode_reward_chest_query(Some([7; 16]))?;
        assert_eq!(bytes.len(), MAX_REWARD_CHEST_QUERY_BYTES);
        assert_eq!(decode_reward_chest_query(&bytes)?, Some([7; 16]));
        for end in 1..bytes.len() {
            assert!(decode_reward_chest_query(&bytes[..end]).is_err());
        }
        let mut wrong_field = bytes.clone();
        wrong_field[0] = 18;
        assert!(decode_reward_chest_query(&wrong_field).is_err());
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(decode_reward_chest_query(&trailing).is_err());
        let mut repeated = bytes.clone();
        repeated.extend_from_slice(&bytes);
        assert!(decode_reward_chest_query(&repeated).is_err());
        let mut zero = bytes;
        zero[2..].fill(0);
        assert!(decode_reward_chest_query(&zero).is_err());
        assert!(encode_reward_chest_query(Some([0; 16])).is_err());
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BossCooldownEntry {
    pub boss_key: String,
    pub available_at_unix_ms: u64,
}

/// Durable per-character progress shown by the Cyclopedia Bosstiary window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BosstiaryProgressEntry {
    pub boss_key: String,
    pub kill_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BossRewardChestEntry {
    pub death: [u8; 16],
    pub boss_key: String,
    pub minted_at_unix_ms: u64,
    pub expires_at_unix_ms: u64,
    pub item_count: u32,
}

/// Encodes the private, oldest-first chest view. Expired rewards are never encoded by the
/// durable owner; the explicit deadline lets a client render the remaining lifetime.
pub fn encode_reward_chest(
    now_unix_ms: u64,
    entries: &[BossRewardChestEntry],
) -> Result<Vec<u8>, Error> {
    if entries.len() > REWARD_CHEST_PAGE_SIZE || now_unix_ms > i64::MAX as u64 {
        return Err(Error::LimitExceeded);
    }
    let mut out = Vec::new();
    push_varint_field(&mut out, 1, now_unix_ms);
    for entry in entries {
        if !valid_key(&entry.boss_key)
            || entry.minted_at_unix_ms > entry.expires_at_unix_ms
            || entry
                .expires_at_unix_ms
                .saturating_sub(entry.minted_at_unix_ms)
                != BOSS_REWARD_EXPIRY_MS
            || entry.expires_at_unix_ms <= now_unix_ms
            || entry.item_count > 1_000
        {
            return Err(Error::Malformed);
        }
        let mut value = Vec::new();
        push_message_field(&mut value, 1, &entry.death);
        push_message_field(&mut value, 2, entry.boss_key.as_bytes());
        push_varint_field(&mut value, 3, entry.minted_at_unix_ms);
        push_varint_field(&mut value, 4, entry.expires_at_unix_ms);
        push_varint_field(&mut value, 5, u64::from(entry.item_count));
        push_message_field(&mut out, 2, &value);
    }
    if out.len() > MAX_RESULT_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}

// Activity intent/outcome codecs; admission authority remains with the native owner.
#[path = "boss_encounter_staged.rs"]
mod staged;
pub use staged::{
    BossActivityRefusal, BossActivityReply, BossLeverRequest, decode_boss_activity_reply,
    decode_boss_key, encode_boss_activity_reply, encode_boss_key, encode_instance_receipt,
};

/// An empty cursor starts a list; subsequent cursors are the last key of a full page.
/// Unknown/repeated fields, invalid keys and oversized requests fail closed.
pub fn decode_cooldown_query(payload: &[u8]) -> Result<&str, Error> {
    let payload = if let Some(cursor) = payload.strip_suffix(&[16, 1]) {
        // Canonical opt-in is last, after an optional nonempty cursor. Preserve
        // rejection of explicit empty cursors followed by other fields.
        if cursor == [10, 0] {
            return Err(Error::Malformed);
        }
        cursor
    } else {
        payload
    };
    if payload.len() > MAX_QUERY_BYTES {
        return Err(Error::LimitExceeded);
    }
    if payload.is_empty() {
        return Ok("");
    }
    let mut at = 0;
    if read_varint(payload, &mut at)? != 10 {
        return Err(Error::Malformed);
    }
    let key = std::str::from_utf8(read_bytes(payload, &mut at)?).map_err(|_| Error::Malformed)?;
    if at != payload.len() || (!key.is_empty() && !valid_key(key)) {
        return Err(Error::Malformed);
    }
    Ok(key)
}

fn valid_key(key: &str) -> bool {
    key.len() <= MAX_BOSS_KEY_BYTES
        && key
            .split_once(':')
            .is_some_and(|(namespace, local)| !namespace.is_empty() && !local.is_empty())
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'_' | b'.' | b'-' | b'/'))
}

/// Absolute deadlines are reported without inventing a current boosted-boss/reset producer.
/// Expired rows remain visible; a zero deadline is eligible. No progression is written.
pub fn encode_cooldown_list(
    now_unix_ms: u64,
    entries: &[BossCooldownEntry],
    more: bool,
) -> Result<Vec<u8>, Error> {
    encode_bosstiary_list(now_unix_ms, entries, more, &[], 0, false)
}

/// Encode cooldowns and Bosstiary progress in one bounded snapshot. Fields 1-3 retain the
/// original cooldown wire contract; progress is field 4 and earned boss points are field 5.
pub fn encode_bosstiary_list(
    now_unix_ms: u64,
    entries: &[BossCooldownEntry],
    more: bool,
    progress: &[BosstiaryProgressEntry],
    boss_points: u64,
    progress_more: bool,
) -> Result<Vec<u8>, Error> {
    if entries.len() > COOLDOWN_PAGE_SIZE || (more && entries.len() != COOLDOWN_PAGE_SIZE) {
        return Err(Error::LimitExceeded);
    }
    if now_unix_ms > i64::MAX as u64
        || entries
            .iter()
            .any(|e| !valid_key(&e.boss_key) || e.available_at_unix_ms > i64::MAX as u64)
        || entries.windows(2).any(|e| e[0].boss_key >= e[1].boss_key)
    {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    push_varint_field(&mut out, 1, now_unix_ms);
    for entry in entries {
        let mut value = Vec::new();
        push_message_field(&mut value, 1, entry.boss_key.as_bytes());
        push_varint_field(&mut value, 2, entry.available_at_unix_ms);
        push_message_field(&mut out, 2, &value);
    }
    if more {
        let last = entries.last().ok_or(Error::Malformed)?;
        push_message_field(&mut out, 3, last.boss_key.as_bytes());
    }
    if progress.len() > COOLDOWN_PAGE_SIZE
        || (progress_more && progress.len() != COOLDOWN_PAGE_SIZE)
        || progress.iter().any(|entry| !valid_key(&entry.boss_key))
        || progress
            .windows(2)
            .any(|pair| pair[0].boss_key >= pair[1].boss_key)
    {
        return Err(Error::LimitExceeded);
    }
    for entry in progress {
        let mut value = Vec::new();
        push_message_field(&mut value, 1, entry.boss_key.as_bytes());
        push_varint_field(&mut value, 2, entry.kill_count);
        push_message_field(&mut out, 4, &value);
    }
    push_varint_field(&mut out, 5, boss_points);
    if progress_more {
        push_message_field(
            &mut out,
            6,
            progress.last().ok_or(Error::Malformed)?.boss_key.as_bytes(),
        );
    }
    if out.len() > MAX_RESULT_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}

#[cfg(test)]
#[path = "boss_encounter_tests.rs"]
mod tests;

#[cfg(test)]
mod reward_tests {
    use super::*;

    #[test]
    fn reward_chest_encodes_only_live_seven_day_personal_groups() {
        let now = 10;
        let minted = 1;
        let result = encode_reward_chest(
            now,
            &[BossRewardChestEntry {
                death: [7; 16],
                boss_key: "oteryn:boss.fixture".into(),
                minted_at_unix_ms: minted,
                expires_at_unix_ms: minted + BOSS_REWARD_EXPIRY_MS,
                item_count: 2,
            }],
        );
        assert!(result.is_ok());
        let bytes = result.unwrap_or_default();
        assert!(!bytes.is_empty());

        let mut expired = BossRewardChestEntry {
            death: [7; 16],
            boss_key: "oteryn:boss.fixture".into(),
            minted_at_unix_ms: minted,
            expires_at_unix_ms: now,
            item_count: 2,
        };
        assert_eq!(
            encode_reward_chest(now, &[expired.clone()]),
            Err(Error::Malformed)
        );
        expired.expires_at_unix_ms = minted + BOSS_REWARD_EXPIRY_MS - 1;
        assert_eq!(encode_reward_chest(now, &[expired]), Err(Error::Malformed));
    }
}

/// Private Quest-owned taint projection within the opted-in boss status reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BossTaints {
    pub soul_war: u8,
    pub rotten_blood: u8,
    pub rotten_blood_flags: u8,
    pub rotten_blood_final: bool,
}

pub fn append_boss_taints(payload: &mut Vec<u8>, taints: BossTaints) -> Result<(), Error> {
    if taints.soul_war > 5 || taints.rotten_blood > 4 || taints.rotten_blood_flags > 15 {
        return Err(Error::Malformed);
    }
    if payload
        .len()
        .checked_add(10)
        .is_none_or(|len| len > MAX_RESULT_BYTES)
    {
        return Err(Error::LimitExceeded);
    }
    push_message_field(
        payload,
        7,
        &[
            8,
            taints.soul_war,
            16,
            taints.rotten_blood,
            24,
            taints.rotten_blood_flags,
            32,
            u8::from(taints.rotten_blood_final),
        ],
    );
    Ok(())
}

pub mod catalogue;
