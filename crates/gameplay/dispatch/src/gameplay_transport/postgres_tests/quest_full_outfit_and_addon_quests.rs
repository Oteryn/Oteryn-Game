//! Independent missions in Crystal 201189f8 lib/core/quests.lua:2124-2441.
//! One Premium character, published NPC positions, purchased materials and elapsed
//! time. No quest state is imported. Order follows the Citizen, Barbarian, Wizard, Mage and
//! Warrior Outfits Quest spoilers, including both visits to each craftsman.
use super::fixture::{Harness, debug, id};
use super::qengine_outfit_stories_fixtures::{quantity, supply};
use super::qengine_rewards_fixtures::wire_reward;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    reward_callbacks::{StateCondition, offered_for},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};
const NAME: &str = "outfit_and_addon_quests";
#[test]
fn independent_addons_on_one_character() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            let h = Harness::create_quest_reward(admin, NAME, true).await?;
            eprintln!("POSTGRES_CASE_STARTED {NAME}");
            let result = play(&h).await;
            h.cleanup().await?;
            result
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn placement(npc: &str) -> TestResult<Position> {
    let record =
        super::npc_placement_fixtures::published(npc)?.ok_or_else(|| format!("missing {npc}"))?;
    let cell = &record["cell"];
    Ok(Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("floor")?)?,
    })
}

async fn play(h: &Harness) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let log = load_embedded_quest_log(&lowered)?.content;
    let callbacks = offered_for(&catalogue)?;
    let mut steps = Vec::new();
    let mut placements = BTreeMap::new();
    for (family, route) in [
        (
            "qb-citizen",
            "backpack-start backpack-materials backpack hat-start hat",
        ),
        (
            "qb-barbarian",
            "bron-start ajax-please ajax-wait bron-person ajax-gelagos bron-spirit bron-task bron-cloth bron-yarn bron-sweat bron-wig ajax-axe-start ajax-ore ajax-crude-iron ajax-fangs ajax-leather ajax-axe",
        ),
        (
            "l2-wizard",
            "start shield mail legs skull flowers-start flowers",
        ),
        (
            "l8-mage-female",
            "belt-start belt hat-start wings cloth fur orchids yarn lizard scales sulphur vampire hat",
        ),
        (
            "qb-warrior",
            "shoulder-start shoulder-bones shoulder-shells shoulder-spirit shoulder-claw shoulder-work shoulder sword-start sword-full-outfit",
        ),
    ] {
        for part in route.split_whitespace() {
            let key = format!("oteryn:quest-reward/{family}-{part}");
            let row = callbacks.iter().find(|c| c.key == key).ok_or(key)?;
            if let std::collections::btree_map::Entry::Vacant(entry) =
                placements.entry(row.npc.as_str())
            {
                entry.insert(placement(&row.npc)?);
            }
            steps.push(row);
        }
    }
    let quest = &steps[0].quest;
    assert!(
        log.active()
            .quests()
            .iter()
            .any(|q| q.key == *quest && q.shown_in_quest_log)
    );
    let positions: Vec<_> = placements.values().copied().collect();
    let patches: Vec<_> = positions
        .iter()
        .map(|p| (p.x - 2, p.y - 2, p.x + 2, p.y + 2, p.floor))
        .collect();
    let first = placements[steps[0].npc.as_str()];
    let start = TilePos {
        x: first.x - 1,
        y: first.y,
        floor: first.floor,
    };
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world =
        super::questpc8_native_slice::world_with_production_items(native, &patches, &[], start)?;
    assert!(world.enterable(start));
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        16,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    owner.premium_coordinator = Some(&premium);
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[3, 4, 6, 11, 15, 16, 18, 25])
            .ok_or("journey capabilities")?;
    admit(&owner, &mut admitted, h, &request).await?;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 50).await?;
    let keys: Vec<_> = placements.keys().copied().collect();
    let actors = super::classic_quests_fixtures::install_npcs(
        &owner,
        &admitted,
        &keys,
        Some(&positions),
        |_| unreachable!(),
    )
    .await?;
    let npcs: BTreeMap<_, _> = keys.into_iter().zip(actors).collect();
    let mut bags = Vec::new();
    let mut occurrence = 1000;
    let mut unlocks = BTreeSet::new();
    let mut achievements = BTreeSet::new();
    let mut previous = None;
    for (i, row) in steps.iter().enumerate() {
        assert_eq!(&row.quest, quest);
        let npc = npcs[row.npc.as_str()];
        let at = placements[row.npc.as_str()];
        if previous.is_some() && previous != Some(at) {
            let near = [
                (at.x, at.y + 1),
                (at.x + 1, at.y),
                (at.x - 1, at.y),
                (at.x, at.y - 1),
            ]
            .into_iter()
            .find(|&(x, y)| {
                world.enterable(TilePos {
                    x,
                    y,
                    floor: at.floor,
                })
            })
            .ok_or("NPC approach")?;
            super::explorer_society_journey_fixtures::relocate(
                &owner,
                &admitted,
                Position {
                    x: near.0,
                    y: near.1,
                    floor: at.floor,
                },
            )
            .await?;
        }
        previous = Some(at);
        let before = super::qengine_rewards_fixtures::counts(h).await?;
        if i == 1 {
            assert_eq!(
                wire_reward(&mut owner, &mut admitted, npc, row, false)
                    .await?
                    .0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(super::qengine_rewards_fixtures::counts(h).await?, before);
        }
        let mut held = Vec::new();
        for item in &row.take {
            supply(&owner, &admitted, h, item, &mut bags, &mut occurrence).await?;
            held.push(quantity(h, &item.item).await?);
        }
        for op in &row.state_ops {
            if let StateCondition::ElapsedAtLeast { seconds } = op.from {
                let stamp = track(h, &op.track).await?;
                assert!(stamp > 0);
                assert_eq!(
                    wire_reward(&mut owner, &mut admitted, npc, row, false)
                        .await?
                        .0,
                    NpcIntentDisposition::Rejected,
                    "early {}",
                    row.key
                );
                assert_eq!(super::qengine_rewards_fixtures::counts(h).await?, before);
                super::classic_quests_fixtures::age_quest_track(h, &op.track, i64::from(seconds))
                    .await?;
                owner
                    .refresh_quest_session(admitted.game_session_id, false)
                    .await;
            }
        }
        let result = wire_reward(&mut owner, &mut admitted, npc, row, true).await?;
        assert_eq!(result.0, NpcIntentDisposition::Ok, "{}", row.key);
        assert_eq!(
            super::qengine_rewards_fixtures::counts(h).await?.0,
            before.0 + 1,
            "{}",
            row.key
        );
        for t in &row.storage {
            assert_eq!(track(h, &t.track).await?, t.set, "{} {}", row.key, t.track);
        }
        for (item, initial) in row.take.iter().zip(held) {
            assert_eq!(
                quantity(h, &item.item).await?,
                initial - i64::from(item.count)
            );
        }
        for reward in row.outfit.iter().chain(&row.outfits) {
            unlocks.insert(reward.grant_key(0));
            unlocks.insert(reward.grant_key(reward.addons));
        }
        if let Some(achievement) = &row.achievement {
            achievements.insert(achievement.clone());
        }
        let actual: Vec<String> = sqlx::query_scalar(
            "SELECT unlock_key FROM game_account_appearance_unlocks ORDER BY unlock_key LIMIT 32",
        )
        .fetch_all(&h.pool)
        .await?;
        assert!(
            actual.iter().eq(unlocks.iter()),
            "{}: {actual:?} vs {unlocks:?}",
            row.key
        );
        let awards: Vec<String> = sqlx::query_scalar(
            "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 32",
        )
        .fetch_all(&h.pool)
        .await?;
        assert!(
            awards.iter().eq(achievements.iter()),
            "{}: {awards:?}",
            row.key
        );
        eprintln!("committed {}", row.key);
    }
    let last = steps.last().ok_or("sword")?;
    let before = super::qengine_rewards_fixtures::counts(h).await?;
    assert_eq!(
        wire_reward(
            &mut owner,
            &mut admitted,
            npcs[last.npc.as_str()],
            last,
            false
        )
        .await?
        .0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(super::qengine_rewards_fixtures::counts(h).await?, before);
    Ok(())
}
async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_one(&h.pool)
            .await?,
    )
}
async fn admit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
) -> TestResult {
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("admitted controller")?;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let (outcome, item_fence, position) =
        Box::pin(owner.initialize_first_entry(request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    admitted.first_entry = outcome;
    admitted.controller = Some(ControllerBinding {
        transport,
        account_id: id(40),
    });
    admitted.item_fence = Some(item_fence.ok_or("current item fence")?);
    admitted.continuity.connection_generation = current.current_connection_generation().get();
    owner.admit_progression_session(admitted).await;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "admitted gameplay fence")?
        .ok_or("admitted gameplay fence")?;
    assert!(owner.track_restored(
        session,
        actor,
        &position.ok_or("first entry position")?,
        fence,
    ));
    owner.admit_quest_session(admitted).await;
    owner.admit_premium(id(40), session);
    assert!(owner.session_premium_gate(session).await.premium_current());
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    Ok(())
}
