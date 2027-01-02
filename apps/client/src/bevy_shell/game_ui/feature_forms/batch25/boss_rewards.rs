//! The Boss rewards window: which reward a click takes, and what stays when the backpack is full.
use super::{super::services::picks::row, id, press, reads, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
        texts,
    },
};
use oteryn_protocol_oteryn::boss_encounter::{
    BOSS_REWARD_EXPIRY_MS, BossRewardChestEntry, COMMAND_TYPE_BOSS_REWARD_OPEN, encode_reward_chest,
};
use oteryn_protocol_oteryn::boss_rewards::{
    BossRewardStatus, BrowseReply, BrowseRequest, CAPABILITY_BOSS_REWARDS_V1,
    COMMAND_TYPE_BOSS_REWARD_BROWSE, COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
    COMMAND_TYPE_BOSS_REWARD_TAKE, CollectAllRequest, CollectReply, RewardRow, TakeRequest,
    decode_take_request, encode_browse_reply, encode_browse_request, encode_collect_all_request,
    encode_collect_reply, encode_take_request,
};
use oteryn_session::test_support::wire::{DomainSnapshot, item_view};

const DEATH: [u8; 16] = id(9);
/// The lists of the bosses and of their rewards.
const BOSSES: usize = 0;
const REWARDS: usize = 1;
/// The rewards expire on 15 January 2027.
const EXPIRES: u64 = 1_800_000_000_000;
/// Boss rewards need the item views (4, 6) and the boss encounter (117).
const CAPABILITIES: [u32; 4] = [4, 6, 117, CAPABILITY_BOSS_REWARDS_V1];

fn reward(ordinal: u16) -> RewardRow {
    RewardRow {
        ordinal,
        definition_reference: 2000 + u32::from(ordinal),
        quantity: 3,
    }
}

/// `boss_rewards_wire` (`dispatch-quests`, `boss_rewards.rs`) over the rewards still in the
/// chest. The backpack has room for `room` more; `remaining` counts what the request selected.
fn answer(
    chest: &mut Vec<u16>,
    room: &mut u16,
    kind: u32,
    payload: &[u8],
) -> Result<Answer, String> {
    let collected = |status, moved, remaining: usize| {
        encode_collect_reply(&CollectReply {
            status,
            moved,
            remaining: u32::try_from(remaining).map_err(fault)?,
        })
        .map_err(fault)
    };
    let reply = match kind {
        COMMAND_TYPE_BOSS_REWARD_BROWSE => encode_browse_reply(&BrowseReply {
            status: BossRewardStatus::Ok,
            death: DEATH,
            expires_at_unix_ms: EXPIRES,
            rows: chest.iter().copied().map(reward).collect(),
            more: false,
        })
        .map_err(fault),
        COMMAND_TYPE_BOSS_REWARD_TAKE => {
            let taken = decode_take_request(payload).map_err(fault)?.ordinal;
            if *room == 0 {
                collected(BossRewardStatus::NoRoom, 0, 1)
            } else {
                *room -= 1;
                chest.retain(|ordinal| *ordinal != taken);
                collected(BossRewardStatus::Ok, 1, 0)
            }
        }
        COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL if *room == 0 => {
            collected(BossRewardStatus::NoRoom, 0, chest.len())
        }
        COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL => {
            *room -= 1;
            chest.remove(0);
            collected(BossRewardStatus::Ok, 1, chest.len())
        }
        COMMAND_TYPE_BOSS_REWARD_OPEN => encode_reward_chest(
            EXPIRES - 1,
            &[BossRewardChestEntry {
                death: DEATH,
                boss_key: "oteryn:boss.dragon_lord".into(),
                minted_at_unix_ms: EXPIRES - BOSS_REWARD_EXPIRY_MS,
                expires_at_unix_ms: EXPIRES,
                item_count: 9,
            }],
        )
        .map_err(fault),
        _ => Err("no boss reward command".into()),
    };
    reply.map(Answer::accept)
}

/// The window with the three rewards of the only boss in its list.
fn browsed(size: [u32; 2], room: u16) -> TestResult<Played> {
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(fault)?;
    let container =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
    let domains = [
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, &container),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    let (mut chest, mut room) = (vec![1, 2, 3], room);
    let mut played = Played::new(size, &CAPABILITIES, &domains, move |kind, payload| {
        answer(&mut chest, &mut room, kind, payload)
    })?;
    let client = &mut played.client;
    client.wait("the boss rewards of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.boss_rewards_panel().selected)
    })?;
    client.press_chord("Ctrl+Shift+1")?;
    reads(client, "Choose a boss, or type the death id and browse")?;
    reads(client, "9 items")?;
    // The click on the boss reads its rewards.
    row(client, BOSSES, "Dragon Lord")?;
    browse_sent(&mut played)?;
    listed(&mut played.client, &[1, 2, 3])?;
    reads(&mut played.client, "Dragon Lord\nExpires: 2027-01-15")?;
    Ok(played)
}

/// Waits until the window lists these rewards and no other.
fn listed(client: &mut Client, ordinals: &[u16]) -> TestResult {
    let wanted: Vec<String> = ordinals
        .iter()
        .map(|ordinal| format!("#{ordinal}: item 200{ordinal} x3 (name unavailable)"))
        .collect();
    client.wait(&wanted.join(", "), |app| {
        let Some(root) = window(app) else {
            return false;
        };
        let text = texts(app.world(), root);
        let mut rows: Vec<&str> = text.lines().filter(|line| line.starts_with('#')).collect();
        rows.sort_unstable();
        rows == wanted
    })
}

fn browse_sent(played: &mut Played) -> TestResult {
    let expected = encode_browse_request(&BrowseRequest {
        death: DEATH,
        after_ordinal: 0,
    })
    .map_err(fault)?;
    assert_eq!(played.sent(COMMAND_TYPE_BOSS_REWARD_BROWSE)?, expected);
    Ok(())
}

fn browse(played: &mut Played, ordinals: &[u16]) -> TestResult {
    press(&mut played.client, "Browse")?;
    browse_sent(played)?;
    listed(&mut played.client, ordinals)
}

/// Chooses the second reward and takes it.
fn take_the_second(played: &mut Played) -> TestResult {
    row(
        &mut played.client,
        REWARDS,
        "#2: item 2002 x3 (name unavailable)",
    )?;
    press(&mut played.client, "Take item")?;
    let expected = encode_take_request(&TakeRequest {
        death: DEATH,
        ordinal: 2,
    })
    .map_err(fault)?;
    assert_eq!(played.sent(COMMAND_TYPE_BOSS_REWARD_TAKE)?, expected);
    Ok(())
}

fn collect_all(played: &mut Played) -> TestResult {
    press(&mut played.client, "Collect all")?;
    let expected = encode_collect_all_request(&CollectAllRequest { death: None }).map_err(fault)?;
    assert_eq!(played.sent(COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL)?, expected);
    Ok(())
}

#[test]
fn the_second_reward_is_taken_and_a_full_backpack_keeps_the_list() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = browsed(size, 1)?;
            take_the_second(&mut played)?;
            reads(&mut played.client, "Moved 1. 0 remaining.")?;
            // The others stay on the list without another Browse, and the server agrees.
            listed(&mut played.client, &[1, 3])?;
            assert!(
                played.unread(COMMAND_TYPE_BOSS_REWARD_BROWSE).is_empty(),
                "the list was read again"
            );
            browse(&mut played, &[1, 3])?;
            row(
                &mut played.client,
                REWARDS,
                "#3: item 2003 x3 (name unavailable)",
            )?;
            press(&mut played.client, "Take item")?;
            played.sent(COMMAND_TYPE_BOSS_REWARD_TAKE)?;
            reads(&mut played.client, "There is no room in your backpack")?;
            listed(&mut played.client, &[1, 3])?;
            assert!(played.unread(COMMAND_TYPE_BOSS_REWARD_TAKE).is_empty());
        }
        Ok(())
    })
}

#[test]
fn collect_all_with_a_partly_full_backpack_lists_the_rest() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = browsed(size, 1)?;
            collect_all(&mut played)?;
            // The rest of the browsed death is read again.
            browse_sent(&mut played)?;
            reads(&mut played.client, "Moved 1. 2 remaining.")?;
            listed(&mut played.client, &[2, 3])?;
            collect_all(&mut played)?;
            reads(&mut played.client, "There is no room in your backpack")?;
            listed(&mut played.client, &[2, 3])?;
            assert!(played.unread(COMMAND_TYPE_BOSS_REWARD_BROWSE).is_empty());
        }
        Ok(())
    })
}
