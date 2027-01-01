use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use oteryn_gameplay_quests::quest::reward_callbacks::{ItemAmount, RewardCallback};

use oteryn_gameplay_quests::quest::QuestStateCatalogue;

use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

use oteryn_protocol_oteryn::world_object::UseDisposition;

use std::collections::BTreeMap;

use std::sync::Arc;

async fn receipts(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_sources")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn material(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    id: u16,
    count: u16,
    ordinal: &mut u64,
) -> TestResult {
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_transfer::ItemStackClass;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let facts = crate::gameplay_transport::item_ref_admission::generation_item_facts(
        native,
        &TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{id}"),
            revision_ref: "definition-r1".into(),
        },
    )
    .map_err(debug)?;
    let maximum = match facts.stack {
        ItemStackClass::NonStackable => 1,
        ItemStackClass::Stackable { proven_maximum } => proven_maximum.unwrap_or(100),
        ItemStackClass::Unknown => return Err("unadmitted material".into()),
    };
    let mut left = u32::from(count);
    while left > 0 {
        let amount = left.min(maximum);
        super::qengine_voucher_stories_fixtures::mint(owner, admitted, id, u16::try_from(amount)?, ordinal)
            .await?;
        left -= amount;
    }
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    name: &str,
) -> TestResult {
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
        "Qualified witness",
        owner.owner_now(),
    );
    owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
    if name == "qengine-rewards-l11-makeshift-story" {
        return makeshift(owner, admitted, h).await;
    }
    let winter = name == "qengine-rewards-l11-dream-warrior-winter-story";
    let (family, prefix, npc_key, level, items, stages): (
        &str,
        &str,
        &str,
        u32,
        [u16; 2],
        &[&str],
    ) = match name {
        "qengine-rewards-l11-dream-warrior-story" | "qengine-rewards-l11-dream-warrior-winter-story" => (
            "dream_warrior",
            "dream-warrior",
            if winter { "oteryn:npc.undal" } else { "oteryn:npc.vanys" },
            250,
            [30169, 30168],
            if winter { &["base", "first", "second"] } else { &["base", "first", "second", "task-base"] },
        ),
        "qengine-rewards-l11-issavi-story" => (
            "citizen_of_issavi",
            "issavi",
            "oteryn:npc.eshaya",
            250,
            [37003, 37002],
            &["base", "first", "second"],
        ),
        _ => return Err("unknown level story".into()),
    };
    let achievement_key = match prefix {
        "dream-warrior" => "oteryn:achievement/dream_warrior",
        "issavi" => "oteryn:achievement/citizen_of_issavi",
        _ => "oteryn:achievement/cobbled_and_patched",
    };
    let all = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let mut callbacks = vec![];
    for stage in stages {
        let desk = if winter { "-undal" } else { "" };
        let key = format!("oteryn:quest-reward/l11-{prefix}{desk}-{stage}");
        let callback = all
            .iter()
            .find(|c| c.key == key)
            .cloned()
            .ok_or_else(|| format!("missing level programme callback {key}"))?;
        assert_eq!(
            serde_json::to_value(&callback)?["minimum_level"],
            serde_json::json!(level),
            "chosen level threshold"
        );
        assert!(callback.requires_premium);
        callbacks.push(callback);
    }
    if winter {
        let summer_first = "oteryn:quest-reward/l11-dream-warrior-first";
        callbacks.push(all.iter().find(|callback| callback.key == summer_first)
            .cloned().ok_or("missing cross-court exchange")?);
    }
    let find = |stage: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(&format!("-{stage}")))
            .ok_or("programme stage")
    };
    let canonical = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    let mut tracks = BTreeMap::new();
    let mut transitions = vec![];
    let mut parents = BTreeMap::new();
    for callback in &callbacks {
        transitions.push(
            canonical
                .transition(&callback.key)
                .cloned()
                .ok_or("native transition")?,
        );
        for state in &callback.storage {
            tracks.insert(
                state.track.clone(),
                canonical.track(&state.track).cloned().ok_or("own track")?,
            );
        }
        // A reward that also advances another quest commits that part as its own transition.
        for (index, participant) in callback.participants.iter().enumerate() {
            let key = oteryn_gameplay_quests::quest::reward_callbacks::participant_key(
                &callback.key,
                index,
            );
            transitions.push(
                canonical
                    .transition(&key)
                    .cloned()
                    .ok_or("participant transition")?,
            );
            for track in participant.tracks() {
                tracks.insert(
                    track.to_owned(),
                    canonical.track(track).cloned().ok_or("participant track")?,
                );
            }
        }
        for parent in &callback.requires {
            tracks.insert(
                parent.track.clone(),
                canonical
                    .track(&parent.track)
                    .cloned()
                    .ok_or("parent track")?,
            );
            parents.insert(parent.track.clone(), parent.minimum);
        }
    }
    let expected_parents: BTreeMap<String, i64> = match prefix {
        "dream-warrior" => [
            (
                "oteryn:quest-progress/quest/u12_00/the_dream_courts/ward_stones/questline".into(),
                3,
            ),
            (
                format!("oteryn:quest-progress/quest/u12_00/the_dream_courts/main/the_{}_court",
                    if winter { "winter" } else { "summer" }),
                1,
            ),
        ]
        .into(),
        "issavi" => [(
            "oteryn:quest-progress/chosen-source/kilmaresh_quest/s21".into(),
            1,
        )]
        .into(),
        _ => BTreeMap::new(),
    };
    assert_eq!(
        parents, expected_parents,
        "exact separate prerequisite owners"
    );
    owner.quest_catalogue = Some(Arc::new(
        QuestStateCatalogue::new(
            canonical.content_revision(),
            tracks.into_values().collect(),
            transitions,
        )
        .map_err(debug)?,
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
        "Qualified witness",
        owner.owner_now(),
    );
    owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
    let (npc, other_court) = if winter {
        let [undal, vanys] = super::classic_quests_fixtures::install(
            owner, admitted, [npc_key, "oteryn:npc.vanys"],
        ).await?;
        (undal, Some(vanys))
    } else {
        let [npc] = super::classic_quests_fixtures::install(owner, admitted, [npc_key]).await?;
        (npc, None)
    };
    let npc_for = |callback: &RewardCallback| {
        if callback.npc == npc_key { Ok(npc) } else { other_court.ok_or("missing outfit NPC") }
    };
    let first = if prefix == "makeshift" {
        find("start")?
    } else {
        find("base")?
    };
    let before = receipts(h).await?;
    let _ = super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, first, false).await?;
    assert_eq!(
        receipts(h).await?,
        before,
        "no level or prerequisite shortcut"
    );
    // The parent quests own these tracks, so their progress is arranged as saved state.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &parents.into_iter().collect::<Vec<_>>(),
        106,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let (result, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, first, false).await?;
    assert_eq!(
        result,
        NpcIntentDisposition::Rejected,
        "level2 cannot buy the programme with completed prerequisites"
    );
    assert_eq!(receipts(h).await?, before);
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, authority, level).await?;
    let actual_level: i64 =
        sqlx::query_scalar("SELECT level::bigint FROM game_character_progression_state")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        actual_level,
        i64::from(level),
        "exact chosen level boundary earned through native progression"
    );
    let premium = owner.premium_coordinator.take();
    let (result, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, first, false).await?;
    assert_eq!(
        result,
        NpcIntentDisposition::Rejected,
        "minimum level is insufficient without Current Premium"
    );
    assert_eq!(receipts(h).await?, before);
    owner.premium_coordinator = premium;
    let npc_step = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>,
                          admitted: &mut AdmittedSession,
                          callback: &RewardCallback|
           -> TestResult {
        let npc = npc_for(callback)?;
        let before = receipts(h).await?;
        let (result, _, command) =
            super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, true).await?;
        assert_eq!(result, NpcIntentDisposition::Ok);
        assert_eq!(receipts(h).await?, before + 1, "real NPC source transition");
        let replay = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            7,
            oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(
                &oteryn_protocol_oteryn::npc_service::NpcTalkIntent {
                    npc_actor: npc,
                    text: callback.keywords[0].clone(),
                },
            )
            .map_err(debug)?,
        )
        .await?;
        assert_eq!(
            oteryn_protocol_oteryn::npc_service::decode_npc_intent_result(&replay)
                .map_err(debug)?,
            NpcIntentDisposition::Ok
        );
        assert_eq!(receipts(h).await?, before + 1, "literal NPC replay");
        Ok(())
    };
    npc_step(owner, admitted, find("base")?).await?;
    let key = format!("oteryn:outfit.{family}");
    super::qengine_voucher_stories_fixtures::mask(owner, admitted, &key, 0).await?;
    {
        let base_receipts = receipts(h).await?;
        let (result, _, _) =
            super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, find("base")?, false).await?;
        assert_eq!(
            result,
            NpcIntentDisposition::Rejected,
            "already-owned base cannot create a second value-only source"
        );
        if prefix == "dream-warrior" && !winter {
            let result = super::qengine_rewards_fixtures::wire_reward(
                owner, admitted, npc, find("task-base")?, false,
            ).await?;
            assert_eq!(result.0, NpcIntentDisposition::Rejected, "the task dialogue uses the same base entitlement guard");
        }
        assert_eq!(receipts(h).await?, base_receipts);
    }
    let mut ordinal = 800;
    if prefix != "dream-warrior" {
        material(owner, admitted, items[1], 1, &mut ordinal).await?;
        super::qengine_voucher_stories_fixtures::use_native(
            owner,
            admitted,
            items[1],
            UseDisposition::Rejected,
        )
        .await?;
        assert_eq!(
            super::qengine_voucher_stories_fixtures::quantity(h, items[1]).await?,
            1,
            "selected second addon requires the first and retains its token"
        );
    }
    let first = ("first", items[0], if prefix == "dream-warrior" { 5 } else { 1 }, 1);
    let second = ("second", items[1], 1, 2);
    let stages = if winter { [second, first] } else { [first, second] };
    let mut mask = 0;
    for (index, (stage, id, needed, bit)) in stages.into_iter().enumerate()
    {
        let callback = if winter && bit == 1 {
            callbacks.last().ok_or("Vanys first addon")?
        } else {
            find(stage)?
        };
        assert_eq!(
            callback.take,
            vec![ItemAmount {
                fluid_subtype: None,

                item: format!("oteryn:item.tibia.i{id}"),
                count: needed
            }]
        );
        if prefix == "dream-warrior" {
            if needed > 1 {
                material(owner, admitted, id, needed - 1, &mut ordinal).await?;
            }
            let held = super::qengine_voucher_stories_fixtures::quantity(h, id).await?;
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc_for(callback)?, callback, false).await?;
            assert_eq!(
                result,
                NpcIntentDisposition::Rejected,
                "incomplete source recipe"
            );
            assert_eq!(super::qengine_voucher_stories_fixtures::quantity(h, id).await?, held);
            material(owner, admitted, id, 1, &mut ordinal).await?;
            npc_step(owner, admitted, callback).await?;
        } else {
            if super::qengine_voucher_stories_fixtures::quantity(h, id).await? == 0 {
                material(owner, admitted, id, 1, &mut ordinal).await?;
            }
            super::qengine_voucher_stories_fixtures::use_native(
                owner,
                admitted,
                id,
                UseDisposition::Committed,
            )
            .await?;
        }
        assert_eq!(
            super::qengine_voucher_stories_fixtures::quantity(h, id).await?,
            0,
            "exact token cost {index}"
        );
        mask |= bit;
        super::qengine_voucher_stories_fixtures::mask(owner, admitted, &key, mask).await?;
        if prefix == "issavi" {
            let achievements: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements
                 WHERE achievement_key='oteryn:achievement/citizen_of_issavi'",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(achievements, i64::from(mask == 3));
            let completed: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_quest_states
                 WHERE quest_key='oteryn:quest.authored.citizen_of_issavi_outfits_quest'
                   AND completed_character_revision IS NOT NULL)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(completed, mask == 3);
        }
        if prefix == "dream-warrior" {
            let earned: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/dream_warrior'",
            ).fetch_one(&h.pool).await?;
            assert_eq!(earned, i64::from(mask == 3));
        }
        let achievements: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(achievement_key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(achievements, i64::from(mask == 3), "{achievement_key}");
    }
    let grants: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlock_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(grants, 3, "one base and two addons");
    let first = find("first")?;
    let count = if prefix == "dream-warrior" { 5 } else { 1 };
    material(owner, admitted, items[0], count, &mut ordinal).await?;
    if prefix == "dream-warrior" {
        let (result, _, _) =
            super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, first, false).await?;
        assert_eq!(result, NpcIntentDisposition::Rejected);
    } else {
        super::qengine_voucher_stories_fixtures::use_native(
            owner,
            admitted,
            items[0],
            UseDisposition::Rejected,
        )
        .await?;
    }
    assert_eq!(
        super::qengine_voucher_stories_fixtures::quantity(h, items[0]).await?,
        i64::from(count),
        "owned addon retains its input"
    );
    {
        let mut tx = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_character_quest_receipts SELECT (jsonb_populate_record(NULL::game_character_quest_receipts,to_jsonb(r)||jsonb_build_object('cause_ordinal',999996,'original_character_revision',999995,'committed_character_revision',999996,'created_xact_id',pg_current_xact_id()::text))).* FROM game_character_quest_receipts r WHERE r.transition_key LIKE 'oteryn:quest-reward/l11-%-base' LIMIT 1").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_quest_reward_sources SELECT (jsonb_populate_record(NULL::game_quest_reward_sources,to_jsonb(s)||jsonb_build_object('cause_ordinal',999996,'plan',s.plan-'forbids_outfits','created_xact_id',pg_current_xact_id()::text))).* FROM game_quest_reward_sources s WHERE s.transition_key LIKE 'oteryn:quest-reward/l11-%-base' LIMIT 1").execute(&mut *tx).await?;
        let invalid =
            sqlx::query("SET CONSTRAINTS game_quest_reward_value_only_complete IMMEDIATE")
                .execute(&mut *tx)
                .await;
        assert!(
            matches!(invalid,Err(sqlx::Error::Database(ref e)) if e.code().as_deref()==Some("23514") && e.message().contains("lacks one-shot earned predicate")),
            "unpredicated base grant cannot borrow the one-shot source arm: {invalid:?}"
        );
        tx.rollback().await?;
    }
    Ok(())
}

/// Why the owner did not record a consumed Makeshift token: the stored consume rows and the
/// writer's own answer for the base transition.
async fn makeshift_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult<String> {
    use crate::durability::quest_state::{QuestCause, QuestTransitionRequest};
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::reward_callbacks::MAKESHIFT_BASE_USE;

    let rows: Vec<(String, bool, String, String, bool)> = sqlx::query_as(
        "SELECT recipe, consume_source, effects::text, command_id::text,
                game_makeshift_item_quest_proven(character_id, game_session_id, command_id, $1)
         FROM game_item_consume_transform_records
         WHERE recipe LIKE 'oteryn:item-cosmetic.i2765%' ORDER BY occurred_at",
    )
    .bind(MAKESHIFT_BASE_USE)
    .fetch_all(&h.pool)
    .await?;
    let Some(command) = rows.iter().find(|row| row.4) else {
        return Ok(format!("no proven base consume in {rows:?}"));
    };
    let fence = owner.observed_quest_fence(admitted.game_session_id).await;
    let Ok(Some(fence)) = fence else {
        return Ok(format!("no quest fence: {fence:?}"));
    };
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let answer = slot
        .commit_quest_transition_with_admission(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: MAKESHIFT_BASE_USE.into(),
                cause: QuestCause::Use(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(command.3.parse()?).map_err(debug)?,
                )),
            },
            Arc::clone(owner.quest_catalogue.as_ref().ok_or("catalogue")?),
            &owner.premium_coordinator,
        )
        .await;
    Ok(format!("writer answered {answer:?} for {rows:?}"))
}

async fn makeshift(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::qengine_voucher_stories_fixtures::{mask, quantity, use_native};

    const OUTFIT: &str = "oteryn:outfit.makeshift_warrior";
    let achievement = || async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/cobbled_and_patched'",
        ).fetch_one(&h.pool).await?;
        TestResult::Ok(count)
    };
    let mut ordinal = 800;
    for item in [27655, 27656, 27657] {
        material(owner, admitted, item, 1, &mut ordinal).await?;
    }
    let session = admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Warrior", owner.owner_now());
    for addon in [27656, 27657] {
        use_native(owner, admitted, addon, UseDisposition::RequirementNotMet).await?;
        assert_eq!(quantity(h, addon).await?, 1);
        assert_eq!(
            owner.states.chat.drain(session),
            [oteryn_protocol_oteryn::chat::ChatLine::Private {
                speaker_name: "Game".into(),
                text: "You need the outfit for this part.".into(),
            }]
        );
    }
    assert_eq!(quantity(h, 27656).await?, 1);
    assert_eq!(achievement().await?, 0);
    let progress = || async {
        let row = sqlx::query_as::<_, (i64, bool)>(
            "SELECT t.value, s.completed_character_revision IS NOT NULL
             FROM game_character_quest_tracks t
             JOIN game_character_quest_states s USING (character_id, quest_key)
             WHERE t.track_key=$1",
        )
        .bind(oteryn_gameplay_quests::quest::reward_callbacks::MAKESHIFT_QUALIFICATION)
        .fetch_optional(&h.pool)
        .await?;
        TestResult::Ok(row)
    };
    assert_eq!(progress().await?, None);
    for (item, addons, achievements) in [(27655, 0, 0), (27656, 2, 0), (27657, 3, 1)] {
        // Simulate a quest owner unavailable during USE. A later admission
        // refresh must recover the receipt without another USE of the token.
        let catalogue = owner.quest_catalogue.take();
        use_native(owner, admitted, item, UseDisposition::Committed).await?;
        assert_eq!(quantity(h, item).await?, 0);
        assert_eq!(progress().await?, (item != 27655).then_some((2, false)));
        owner.quest_catalogue = catalogue;
        // `true` is the admission refresh: only it (and the retry cadence) reads the
        // Makeshift consume receipts.
        owner
            .refresh_quest_session(admitted.game_session_id, true)
            .await;
        let expected = Some(if addons == 3 { (3, true) } else { (2, false) });
        // A refresh that met a busy holder leaves `retry_at`; the owner cadence then asks again.
        for _ in 0..4 {
            let retry = owner
                .states
                .quest_sessions
                .lock()
                .map_err(|_| "sessions")?
                .get(&admitted.game_session_id)
                .is_some_and(|entry| entry.retry_at.is_some());
            if progress().await? == expected || !retry {
                break;
            }
            owner.root.await_ready().await?;
            owner.recover_quest_session(admitted.game_session_id).await;
        }
        mask(owner, admitted, OUTFIT, addons).await?;
        assert_eq!(achievement().await?, achievements);
        let recovered = progress().await?;
        if recovered != expected {
            let refusal = makeshift_refusal(owner, admitted, h).await?;
            return Err(format!(
                "Makeshift {item}: recovered {recovered:?}, expected {expected:?}; {refusal}"
            )
            .into());
        }
    }
    material(owner, admitted, 27657, 1, &mut ordinal).await?;
    use_native(owner, admitted, 27657, UseDisposition::Committed).await?;
    assert_eq!(quantity(h, 27657).await?, 1);
    assert_eq!(achievement().await?, 1);
    let grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE source_kind='item_action'",
    ).fetch_one(&h.pool).await?;
    assert_eq!(grants, 3);
    assert_eq!(progress().await?, Some((3, true)));
    let quest_receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1")
            .bind(oteryn_gameplay_quests::quest::reward_callbacks::MAKESHIFT_QUEST)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(quest_receipts, 2);
    assert_eq!(receipts(h).await?, 0);
    Ok(())
}

pub(super) async fn cartography_held(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::m39_bone_journey_fixtures::{carried, stage};
    use super::qengine_rewards_fixtures::talk_outcome;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3],
        )
        .ok_or("Cartography NPC capability")?;
    let [rotem] =
        super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.rotem_valos"])
            .await?;
    let track = "oteryn:quest-progress/cartography-101/assignment";
    assert_eq!(stage(h, track).await?, None);
    assert_eq!(carried(h, 22107).await?, 0);
    assert_eq!(receipts(h).await?, 0);
    let command = admitted.continuity.next_command_id;
    let greeting = talk_outcome(owner, admitted, rotem, command, "hi").await?;
    assert_eq!(greeting.disposition, NpcIntentDisposition::Ok);
    assert!(
        greeting
            .conversation
            .is_some_and(|reply| reply.open.is_some())
    );
    let attempt = talk_outcome(owner, admitted, rotem, command + 1, "map").await?;
    assert!(
        !owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    assert_eq!(attempt.disposition, NpcIntentDisposition::Rejected);
    assert!(attempt.conversation.is_some());
    assert!(!attempt.inventory_changed);
    assert_eq!(stage(h, track).await?, None);
    assert_eq!(carried(h, 22107).await?, 0);
    assert_eq!(receipts(h).await?, 0);
    Ok(())
}
