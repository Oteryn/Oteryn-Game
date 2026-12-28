//! Flower Month. Seeds are tradeable, so take the bought-seeds route.
//! The garden is an optional hunting ground, not a prerequisite for Rosemarie.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id, run};
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::local;
use super::{Dependencies, FirstEntryOutcome, TestResult, prepare_current_session};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world_change::daily::DailyWorldChanges;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

// Crystal 201189f8 data-global/npc/rosemarie.lua and Fandom Rosemarie/Transcripts.
const SEEDS: u32 = 647;
const PRICE: i64 = 5;
const BOUGHT: i64 = 3 * PRICE - 1;

// The donor gives 306 (empty), but describes a planted pot (316).
async fn assert_inventory(h: &Harness, trades: i64) -> TestResult {
    let pots: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/items/watering-pots.json"
    )))?;
    assert_eq!(carried(h, SEEDS).await?, BOUGHT - PRICE * trades);
    for (kind, count) in [("empty_pot", 0), ("seed_pot", trades)] {
        let id = u32::try_from(pots[kind].as_u64().ok_or("missing pot id")?)?;
        assert_eq!(carried(h, id).await?, count, "{kind}");
    }
    Ok(())
}

fn june_visitor() -> TestResult<(&'static str, Position)> {
    let day = |month| DailyWorldChanges::roll(1, month, 1, |_| u64::MAX);
    let june = day(6);
    assert!(june.flower_month);
    let (key, (x, y, z)) = june
        .npcs()
        .find(|(key, _)| *key == "oteryn:npc.rosemarie")
        .ok_or("missing June visitor")?;
    for month in [5, 7] {
        let outside = day(month);
        assert!(!outside.flower_month);
        assert!(!outside.npcs().any(|(npc, _)| npc == key));
    }
    Ok((key, Position { x, y, floor: -z }))
}

#[test]
fn june_rosemarie_seed_exchange_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "flower-month";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "flower_month", true, false).await?;
                let result = visit(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Use the native NPC admission path from quest_integrity_journey_fixtures.
// No quest state, level or Premium entitlement is prepared.
async fn visit(h: &Harness) -> TestResult {
    let (key, position) = june_visitor()?;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut at = local(position);
    at.x -= 1;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, at)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("missing session")?;
    admitted.item_fence = Some(fence.item_fence());
    let [npc] = install_positions(&owner, &admitted, [key], [position]).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[(&format!("oteryn:item.tibia.i{SEEDS}"), BOUGHT)],
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    assert_inventory(h, 0).await?;
    let greeting = talk(&mut owner, &admitted, npc, 601, "hi").await?;
    assert_eq!(greeting, ["Greetings and nature's blessing, traveller!"]);
    // Two purchases and four spare seeds exercise the exact refusal boundary.
    let mut trades = 0;
    for (id, word, expected) in [
        (602, "yes", None),
        (603, "offer", Some("I exchange")),
        (604, "seeds", Some("For every 5 seeds")),
        (
            605,
            "no",
            Some("Perhaps you are interested when you have more seeds."),
        ),
        (606, "yes", None),
        (607, "seed", Some("For every 5 seeds")),
        (608, "yes", Some("Here, I planted")),
        (609, "yes", None),
        (610, "seeds", Some("For every 5 seeds")),
        (611, "yes", Some("Here, I planted")),
        (612, "seeds", Some("For every 5 seeds")),
        (613, "yes", Some("You don't have enough seeds.")),
        (614, "yes", None),
    ] {
        let reply = talk_outcome(&mut owner, &mut admitted, npc, id, word).await?;
        let disposition = if id == 613 {
            NpcIntentDisposition::Rejected
        } else {
            NpcIntentDisposition::Ok
        };
        assert_eq!(reply.disposition, disposition, "{id} {word}");
        if let Some(text) = expected {
            let lines = reply.conversation.ok_or("missing Rosemarie reply")?.lines;
            assert!(
                lines.iter().any(|line| line.contains(text)),
                "{id} {lines:?}"
            );
            if matches!(word, "seed" | "seeds") {
                assert_eq!(lines.len(), 2);
                assert_eq!(
                    lines[1],
                    "Do you have any seeds that you would like to exchange?"
                );
            }
        } else {
            assert!(reply.conversation.is_none(), "unexpected reply at {id}");
        }
        let bought = matches!(id, 608 | 611);
        assert_eq!(reply.inventory_changed, bought, "{id}");
        trades += i64::from(bought);
        assert_inventory(h, trades).await?;
    }
    Ok(())
}
