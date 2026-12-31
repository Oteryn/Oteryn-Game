//! One Premium character earns the Cook reward, then uses market-bought Herald parts.
//! Cook's pinned world and exercise arrange travel and drive the prerequisite, including
//! the premature catapult attempt and a refused repeat of the final mission.
use super::cook_journey_fixtures as cook;
use super::fixture::{Harness, debug, id, run};
use super::qengine_voucher_stories_fixtures::{mask, mint_at, quantity, use_native};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{loader, log};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

const QUEST: &str = "oteryn:quest.authored.draccoon_herald_outfits_quest";
const OUTFIT: &str = "oteryn:outfit.draccoon_herald";
// Fandom Heralds Wings and Heralds Insignia, item-cosmetic-actions-native.json:5301,5278.
const WINGS: u16 = 44754;
const INSIGNIA: u16 = 44753;

#[test]
fn cook_then_both_herald_addons() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "draccoon-herald",
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_appearance(admin, "herald").await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn totals(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes),
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/the_rule_of_raccool')"
    ).bind(QUEST).fetch_one(&h.pool).await?)
}

async fn journey(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let start = cook::START;
    let map = cook::world(generation.native_gameplay().ok_or("native")?)?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    deps.runtime
        .lock()
        .await
        .use_classic_creature_deaths()
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    let quests = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(
            log::loader::load_embedded_quest_log(&quests)?.content,
        )
        .ok_or("Cook journal")?,
    );
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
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
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    // Buy Wings early to prove the base-outfit gate and keep the same item for s3.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("item use capabilities")?;
    let mut ordinal = 1;
    mint_at(&owner, &admitted, WINGS, 1, &mut ordinal, start).await?;
    use_native(
        &owner,
        &mut admitted,
        WINGS,
        UseDisposition::RequirementNotMet,
    )
    .await?;
    assert_eq!(quantity(h, WINGS).await?, 1);
    assert_eq!(totals(h).await?, (0, 0));

    Box::pin(cook::exercise(&mut owner, &mut admitted, h)).await?;
    mask(&owner, &admitted, OUTFIT, 0).await?;
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key='oteryn:quest.authored.20_years_a_cook_quest' AND completes"
    ).fetch_one(&h.pool).await?;
    assert_eq!(completed, 1);
    assert_eq!(totals(h).await?, (0, 0));

    for (item, expected) in [(WINGS, 1), (INSIGNIA, 3)] {
        if item == INSIGNIA {
            mint_at(&owner, &admitted, item, 1, &mut ordinal, start).await?;
        }
        assert_eq!(quantity(h, item).await?, 1);
        use_native(&owner, &mut admitted, item, UseDisposition::Committed).await?;
        assert_eq!(quantity(h, item).await?, 0);
        mask(&owner, &admitted, OUTFIT, expected).await?;
        if item == WINGS {
            assert_eq!(totals(h).await?, (0, 0));
        }
    }
    // Slice boundary. Both parts award The Rule of Raccool, while the quest remains unbound.
    let after_addons = totals(h).await?;
    assert_eq!(
        after_addons,
        (0, 1),
        "the full outfit earns exactly one achievement"
    );
    // A fresh USE on an owned part acknowledges the command but refuses the reward.
    mint_at(&owner, &admitted, INSIGNIA, 1, &mut ordinal, start).await?;
    use_native(&owner, &mut admitted, INSIGNIA, UseDisposition::Committed).await?;
    assert_eq!(quantity(h, INSIGNIA).await?, 1);
    mask(&owner, &admitted, OUTFIT, 3).await?;
    let grants: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlock_receipts ORDER BY unlock_key",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        grants,
        [
            "oteryn:item-grant.outfit.1722-1723.addon1",
            "oteryn:item-grant.outfit.1722-1723.addon2",
            "oteryn:outfit.draccoon_herald/quest-grant/0",
        ]
    );
    assert_eq!(totals(h).await?, after_addons);
    eprintln!("HERALD_POSTGRES mask=3 (completions, achievements)={after_addons:?}");
    Ok(())
}
