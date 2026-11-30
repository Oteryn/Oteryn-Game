use super::fixture::Harness;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    authored_bindings::Bindings,
    reward_callbacks::{self, MonetaryFee, ProgressRequirements},
};
use oteryn_protocol_oteryn::{character_info::CharacterTitle, npc_service::NpcIntentDisposition};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(super) const CASE: &str = "qengine-rewards-live-progress";
const QUEST: &str = "oteryn:quest.fixture.live_progress_exchange";
const TRACK: &str = "oteryn:quest-progress/fixture/live_progress_exchange";
const ACHIEVEMENT: &str = "oteryn:achievement/reason_to_celebrate";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let title = CharacterTitle::CompetentBeastslayer.id();
    let mut reward = reward_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-reward/l12-dragon-slayer-base")
        .ok_or("Dragon Slayer hand-in")?;
    reward.key = "oteryn:quest-reward/fixture/live-progress".into();
    reward.quest = QUEST.into();
    reward.keywords = vec!["progress exchange".into()];
    reward.requires_premium = false;
    reward.storage.truncate(1);
    reward.storage[0].track = TRACK.into();
    reward.storage[0].minimum = 0;
    reward.storage[0].maximum = 0;
    reward.storage[0].set = 1;
    reward.fee = Some(MonetaryFee {
        gold: 100,
        include_bank: false,
    });
    reward.progress_requirements = Some(ProgressRequirements {
        minimum_drome_points: Some(10_000),
        titles: vec![title],
        achievements: vec![ACHIEVEMENT.into()],
    });
    let stages = serde_json::json!([{"key": "s1", "completes": false, "trigger": {
        "kind": "npc_dialogue", "callback": reward
    }}]);
    let digest = Sha256::digest(serde_json::to_vec(&stages)?)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let document = serde_json::json!({
        "schema": 1,
        "quests": [{
            "quest": QUEST,
            "recipe_sha256": digest,
            "tracks": [{"key": TRACK, "initial": 0, "minimum": 0, "maximum": 1}],
            "stages": stages,
            "sources": ["engine fixture for the live progress predicate"]
        }]
    });
    let base = QuestStateCatalogue::empty(
        owner
            .quest_catalogue
            .as_ref()
            .ok_or("catalogue")?
            .content_revision(),
    )
    .ok_or("empty catalogue")?;
    owner.quest_catalogue = Some(Arc::new(
        Bindings::parse(&serde_json::to_vec(&document)?)?.attach(&base)?,
    ));

    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 4, 6, 11, 15, 18, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    owner.states.chat.admit(
        admitted.game_session_id,
        "Exchange witness",
        owner.owner_now(),
    );
    let [npc] =
        super::classic_quests_fixtures::install(owner, admitted, [reward.npc.as_str()]).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;

    use super::qengine_voucher_stories_fixtures::{mint, quantity};
    let mut ordinal = 30_000;
    mint(owner, admitted, 3035, 1, &mut ordinal).await?;
    for item in &reward.take {
        let id = item
            .item
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("item ID")?
            .parse()?;
        ordinal += 1;
        mint(owner, admitted, id, item.count, &mut ordinal).await?;
    }
    let character = admitted.item_fence.ok_or("item fence")?.character_id;
    let mut record = crate::durability::tibiadrome::Record::default();
    let before = (
        quantity(h, 3035).await?,
        quantity(h, 5920).await?,
        quantity(h, 5882).await?,
    );

    // Add each missing fact in turn. Every refusal must preserve all payment.
    for step in 0..3 {
        assert_eq!(
            super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, &reward, false)
                .await?
                .0,
            NpcIntentDisposition::Rejected
        );
        assert_eq!(
            (
                quantity(h, 3035).await?,
                quantity(h, 5920).await?,
                quantity(h, 5882).await?
            ),
            before
        );
        match step {
            0 => {
                record.progress.points = 10_000;
                sqlx::query("INSERT INTO game_character_tibiadrome(character_id,body) VALUES(encode($1,'hex')::uuid,$2) ON CONFLICT (character_id) DO UPDATE SET body=excluded.body")
                    .bind(character.as_bytes().as_slice()).bind(serde_json::to_value(&record)?)
                    .execute(&h.pool).await?;
            }
            1 => {
                sqlx::query("INSERT INTO game_character_titles(character_id,title,earned_at_unix_ms) VALUES(encode($1,'hex')::uuid,$2,0)")
                    .bind(character.as_bytes().as_slice()).bind(i16::from(title))
                    .execute(&h.pool).await?;
            }
            _ => {
                sqlx::query("WITH request AS (INSERT INTO game_account_achievement_grant_requests (source_kind,source_event_id,achievement_key,achievement_revision,account_id,character_id,earned_at) SELECT 'fixture:live-progress',$1,$2,'1',account_id,character_id,0 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid RETURNING account_id,achievement_key,source_kind,source_event_id) INSERT INTO game_account_achievements SELECT * FROM request")
                    .bind(character.as_bytes().as_slice()).bind(ACHIEVEMENT)
                    .execute(&h.pool).await?;
            }
        }
    }

    assert_eq!(
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, &reward, true)
            .await?
            .0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(quantity(h, 3035).await?, before.0 - 1);
    assert_eq!(
        quantity(h, 5920).await?,
        before.1 - i64::from(reward.take[0].count)
    );
    assert_eq!(
        quantity(h, 5882).await?,
        before.2 - i64::from(reward.take[1].count)
    );
    let phase: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
    )
    .bind(QUEST)
    .bind(TRACK)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(phase, 1);
    Ok(())
}
