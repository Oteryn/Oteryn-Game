use super::super::{
    m39_bone_journey_fixtures::{carried, stage},
    m39_tomes_journey_fixtures::clock,
    qengine_rewards_fixtures::talk,
};
use super::*;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::reward_claim_mint::{RewardClaimMintContent, RewardClaimMintRequest};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
use crate::gameplay_transport::npc_command::reward_callbacks::dice;
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::Ok as Accepted, world_spatial_entities::EntityRef,
};
async fn fluids(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    subtype: u8,
    occurrence: u64,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let facts = |id| {
        generation_item_facts(
            native,
            &TypedDefinitionRef {
                family: "Item".into(),
                production_key: format!("oteryn:item.tibia.i{id}"),
                revision_ref: "definition-r1".into(),
            },
        )
        .map_err(debug)
    };
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?
        .item_fence();
    let request = RewardClaimMintRequest {
        cooldown_hours: None,
        backpack_outputs: false,
        root_charges_remaining: None,
        root_fluid_subtype: None,
        command: CommandRef::new(
            admitted.game_session_id,
            CommandId::new(9000 + u64::from(subtype) + 100 * occurrence).map_err(debug)?,
        ),
        claim: TypedDefinitionRef {
            family: "RewardClaim".into(),
            production_key: format!("fixture:reward.alliance-bucket-{subtype}-{occurrence}"),
            revision_ref: "definition-r1".into(),
        },
        source_placement: format!("fixture:placement.alliance-bucket-{subtype}-{occurrence}"),
        item: facts(2853)?,
        quantity: 1,
        contents: (0..1)
            .map(|_| {
                Ok(RewardClaimMintContent {
                    charges_remaining: None,
                    item: facts(2873)?,
                    quantity: 1,
                    fluid_subtype: Some(subtype),
                    key_number: None,
                    text: None,
                })
            })
            .collect::<TestResult<Vec<_>>>()?,
        additional_items: Vec::new(),
        root_text: None,
        backpack: facts(2854)?,
        content_revision: format!(
            "sha256:{}",
            native
                .source_digest()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
        achievement: None,
        quest_transition: None,
        key_number: None,
    };
    let weights = NativeItemWeights(native);
    let mut frozen = h
        .root
        .freeze_reward_claim_mint_weighted(authority, &h.node, fence, request, &weights)
        .await
        .map_err(debug)?;
    h.root
        .commit_reward_claim_mint_weighted_noticed(
            authority,
            &h.node,
            fence,
            &mut frozen,
            None,
            &weights,
        )
        .await
        .map_err(debug)?;
    Ok(())
}

async fn balance(h: &Harness) -> TestResult<(i64, i64)> {
    let xp =
        sqlx::query_scalar("SELECT total_experience::bigint FROM game_character_progression_state")
            .fetch_one(&h.pool)
            .await?;
    Ok((xp, carried(h, 3035).await? * 100 + carried(h, 3031).await?))
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    npc: EntityRef,
) -> TestResult {
    const TASK: &str = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/daily_task";
    const LAST: &str = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/last_task";
    let mut choices: Vec<_> = quest::reward_callbacks::load()?
        .into_iter()
        .filter(|r| r.random_assignment && r.npc == "oteryn:npc.curos")
        .collect();
    choices.sort_unstable_by_key(|c| c.key.clone());
    clock::start(h).await?;
    for (task, name, xp, gp) in [
        (1_i64, "milk", 800, 650),
        (2, "steak", 1800, 2250),
        (3, "grave", 1100, 1000),
        (4, "flute", 1400, 750),
    ] {
        let id = 50000 + u64::try_from(task)? * 1000;
        for (n, text) in [(id, "hi"), (id + 1, "mission")] {
            assert_eq!(talk(owner, a, npc, n, text).await?, Accepted);
        }
        let index = choices
            .iter()
            .position(|r| r.key.ends_with(&format!("-{name}-start")))
            .ok_or("assignment")?;
        let count = u64::try_from(choices.len())?;
        let yes = (id + 2..id + 500)
            .find(|&n| dice::assignment(a.game_session_id, n, count) == Some(index))
            .ok_or("assignment draw")?;
        assert_eq!(talk(owner, a, npc, yes, "yes").await?, Accepted);
        assert_eq!(stage(h, TASK).await?, Some(task));
        let before = balance(h).await?;
        for (j, text) in ["hi", "task", "yes"].into_iter().enumerate() {
            talk(owner, a, npc, id + 500 + u64::try_from(j)?, text).await?;
        }
        assert_eq!(stage(h, TASK).await?, Some(task));
        assert_eq!(balance(h).await?, before);
        match task {
            1 => fluids(owner, a, h, authority, 9, 1).await?,
            2 => super::uneasy_route::supply(owner, a, "oteryn:item.tibia.i10219", 9812).await?,
            3 => {
                visit(owner, a, 33138, 31276, 7).await?;
                super::super::questpc8_authored_programmes_fixtures::step(
                    owner,
                    a,
                    a.continuity.next_command_id,
                    oteryn_protocol_oteryn::world_spatial::StepDirection::East,
                )
                .await?;
                assert_eq!(stage(h, TASK).await?, Some(5));
                visit(owner, a, 33155, 31298, 3).await?;
            }
            4 => {
                super::uneasy_route::supply(owner, a, "oteryn:item.tibia.i2948", 9813).await?;
                // Foul Spirits requires standing on the blood spot (2696),
                // one tile north of the impassable dry solstice tree (9996).
                visit(owner, a, 33298, 31387, 7).await?;
                play(owner, a).await?;
                assert_eq!(stage(h, TASK).await?, Some(6));
                assert_eq!(carried(h, 2948).await?, 1);
                visit(owner, a, 33155, 31298, 3).await?;
            }
            _ => return Err("unhandled assignment".into()),
        }
        // A repeated report is a duplicate wire command. Calling the NPC owner
        // directly would evaluate the dialogue again after the topic has closed.
        {
            use oteryn_protocol_oteryn::npc_service as wire;
            let words: &[&str] = if task <= 2 {
                &["hi", "task", "yes"]
            } else {
                &["hi", "task"]
            };
            let _clock = owner.freeze_owner_clock_for_test();
            let clock = &owner.states.test_owner_time;
            super::super::admitted_wire_fixtures::drive(owner, a, async |peer| {
                for (i, text) in words.iter().enumerate() {
                    clock.fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
                    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
                        npc_actor: npc,
                        text: (*text).into(),
                    })
                    .map_err(debug)?;
                    let command = peer.next;
                    let kind = wire::COMMAND_TYPE_NPC_TALK_INTENT;
                    let result = peer.send(command, kind, &payload).await?;
                    assert_eq!(wire::decode_npc_intent_result(&result), Ok(Accepted));
                    if i + 1 == words.len() {
                        assert_eq!(peer.send(command, kind, &payload).await?, result);
                        assert_eq!(peer.next, command + 1);
                    }
                }
                Ok(())
            })
            .await?;
            // Keep the following direct talks ahead of the last wire frame.
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(
                    2 * u64::try_from(words.len())?,
                ))
                .ok_or("report clock")?;
        }
        assert_eq!(stage(h, TASK).await?, Some(0));
        let saved = stage(h, LAST).await?.ok_or("missing cooldown")?;
        let counter = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/tasks_completed";
        assert_eq!(stage(h, counter).await?, Some(task));
        let after = (before.0 + xp, before.1 + gp);
        assert_eq!(
            balance(h).await?,
            after,
            "report and replay pay exactly once"
        );
        if task == 2 {
            assert_eq!(carried(h, 10219).await?, 0);
        }
        if task == 1 {
            assert_eq!(carried(h, 2873).await?, 0);
            let grants:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/the_milkman'").fetch_one(&h.pool).await?;
            assert_eq!(grants, 1);
        }
        let now = h.root.advance_test_quest_clock(71999)?;
        clock::project(h, now).await?;
        for (j, text) in ["hi", "mission", "yes"].into_iter().enumerate() {
            talk(owner, a, npc, id + 700 + u64::try_from(j)?, text).await?;
        }
        assert_eq!(stage(h, TASK).await?, Some(0));
        assert_eq!(stage(h, LAST).await?, Some(saved));
        let now = h.root.advance_test_quest_clock(1)?;
        clock::project(h, now).await?;
    }
    Ok(())
}

async fn visit(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    x: u16,
    y: u16,
    z: i8,
) -> TestResult {
    super::super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        a,
        crate::map::overlay::TilePos { x, y, floor: -z },
    )
    .await
}
async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};
    use std::num::NonZeroU64;
    let source = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", "oteryn:item.tibia.i2948", "definition-r1"))
        .ok_or("flute definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, outcome, _) = super::super::item_craft_fixtures::exchange(
        owner,
        *a,
        a.continuity.next_command_id,
        &payload,
        Some(source),
    )
    .await?;
    *a = next;
    assert_eq!(outcome, UseDisposition::Committed);
    Ok(())
}
