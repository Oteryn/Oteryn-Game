//! Six Rubies Quest/Spoiler. Prepare a level 50 druid (magic 3), a rope and a bought Destroy Field
//! rune at the Ancient Temple. The two dragons are hazards, not kill counters.
use super::TestResult;
use super::classic_quest_native_fixtures::{p, walk_to};
use super::fixture::debug;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::quest_catalogue_chests_fixtures::cases_including;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::{
    actor_spell::SpellTargetPosition,
    world_object::{
        CAPABILITY_FIELD_RUNES_V1, CAPABILITY_RUNE_USE_V1, UseDisposition, UseIntent, UseTarget,
        encode_item_use_intent,
    },
    world_spatial::{
        CAPABILITY_DIAGONAL_MOVEMENT_V1,
        StepDirection::{East, North, South},
    },
};
use std::{sync::LazyLock, time::Instant};

const START: TilePos = cell(32356, 32171, -7);
const CLAIM: &str = "oteryn:reward-claim.kv.sixrubies";
const RUNE: &str = "oteryn:item.tibia.i3148";
const RUBY: &str = "oteryn:item.tibia.i3030";

#[test]
fn ancient_temple_to_ruby_hole() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "six_rubies",
        256 << 20,
        || {
            static QUESTS: LazyLock<serde_json::Result<serde_json::Value>> = LazyLock::new(|| {
                serde_json::from_str(include_str!(
                    "../../../../../../content/quests/definitions/quests-00000-00099.json"
                ))
            });
            let definitions = QUESTS.as_ref().map_err(debug)?;
            let quest = definitions["records"]
                .as_array()
                .ok_or("quest records")?
                .iter()
                .map(|r| &r["definition"])
                .find(|q| q["display_name"] == "Six Rubies Quest")
                .ok_or("Six Rubies")?;
            assert_eq!(
                quest["requirements"],
                serde_json::json!({"min_level":0,"premium":false})
            );
            assert_eq!(quest["claims"][0]["key"], CLAIM);
            run_journey(
                Route {
                    name: "six_rubies",
                    quest: quest["identity"]["key"].as_str().ok_or("quest key")?,
                    claim: CLAIM,
                    reward: (RUBY, 6),
                    bounds: [cell(32346, 32170, -12), cell(32371, 32265, -7)],
                    start: START,
                    ground_loot: &[],
                    level: Some(50),
                    tools: &[("oteryn:item.tibia.i3003", 1), (RUNE, 3)],
                },
                play,
            )
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED six_rubies duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(j: &mut Journey<'_, '_, '_>) -> TestResult {
    prepare_caster(j).await?;
    j.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        j.owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            15,
            16,
            18,
            CAPABILITY_RUNE_USE_V1,
            30,
            CAPABILITY_FIELD_RUNES_V1,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    assert!(
        j.admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_FIELD_RUNES_V1)
    );
    // Crystal 201189f8 data-global/startup/tables/chest.lua:1798-1804.
    let mut cases = cases_including(|key| key == CLAIM)?
        .into_iter()
        .filter(|c| c.claim == CLAIM);
    let chest = cases.next().ok_or("small hole")?;
    assert!(cases.next().is_none() && chest.servable);
    assert_eq!((chest.unique, chest.appearance), (6156, 387));
    assert_eq!((chest.root.as_str(), chest.quantity), (RUBY, 6));
    let (x, y, floor) = chest.position;
    let hole = cell(x, y, floor);
    j.walk(&[North]).await?;
    j.assert_at(cell(32356, 32171, -8)).await?;
    j.walk(&[South, South]).await?;
    j.assert_at(cell(32356, 32174, -9)).await?;
    for (dx, dy) in [(32356, 32182), (32346, 32191)] {
        walk_to(&mut j.owner, &mut j.admitted, p(dx, dy - 1, 9), 0).await?;
        j.use_at(cell(dx, dy, -9), 1, UseDisposition::Committed)
            .await?;
        j.walk(&[South, South]).await?;
        j.assert_at(cell(dx, dy + 1, -9)).await?;
    }
    // East hole into the orc caves, then the stairs to the fire corridor.
    walk_to(&mut j.owner, &mut j.admitted, p(32371, 32242, 10), 0).await?;
    j.assert_at(cell(32371, 32242, -10)).await?;
    walk_to(&mut j.owner, &mut j.admitted, p(32356, 32250, 11), 0).await?;
    j.assert_at(cell(32356, 32250, -11)).await?;
    walk_to(&mut j.owner, &mut j.admitted, p(32361, 32264, 11), 0).await?;
    j.walk(&[South]).await?;
    j.assert_at(cell(32361, 32265, -12)).await?;
    // A wire USE auto-walks. Check the owner's reach requirement before approaching.
    let target = j.target(hole, 0)?;
    super::annihilator_route_fixtures::refuse_distant_use(&mut j.owner, &j.admitted, &target)
        .await?;
    j.checkpoint(false).await?;
    // Walk between the fire fields from the rope spot to the east side.
    j.walk(&[
        East, East, North, East, East, East, North, East, North, East, East, East,
    ])
    .await?;
    j.assert_at(cell(x - 1, y, floor)).await?;
    let tile = j.world.base().tile(x, y, floor).ok_or("hole tile")?;
    assert_eq!(tile.appearance(0), Some(chest.appearance));
    assert_eq!(tile.appearance(1), Some(2123));
    // A client that knows the lower ordinal still cannot reach through the fire.
    j.use_at(hole, 0, UseDisposition::NothingToUse).await?;
    j.checkpoint(false).await?;
    destroy_field(j, hole).await?;
    j.checkpoint(false).await?;
    j.use_at(hole, 0, UseDisposition::Committed).await?;
    j.checkpoint(true).await?;
    j.reconnect().await?;
    j.assert_at(cell(x - 1, y, floor)).await?;
    j.use_at(hole, 0, UseDisposition::NothingToUse).await?;
    j.checkpoint(true).await
}

async fn destroy_field(j: &mut Journey<'_, '_, '_>, hole: TilePos) -> TestResult {
    // The chest harness normally has no combat room and only the v1 spells.
    // Use the same activation frame, source cells and start as its channel pin.
    let native = j
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("active gameplay")?;
    j.owner.spells = native.spell_book();
    assert!(j.owner.spells.rune(3148).is_some());
    let (_, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        j.admitted.world_id,
        "content-1",
    )?;
    let room = pin
        .qualified_room()
        .bundle_view(
            j.owner.movement_cells().clone(),
            pin.frame_binding().digest(),
            j.world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: START.x.into(),
                y: START.y.into(),
                floor: -i16::from(START.floor),
            },
        )
        .ok_or("temple combat room")?;
    j.owner.rooms = crate::gameplay_transport::SeamRooms::owned(std::sync::Arc::new(room), false);
    let rune = native
        .item_index()
        .and_then(|i| i.definition_ref("Item", RUNE, "definition-r1"))
        .ok_or("Destroy Field")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: Some(SpellTargetPosition {
            x: hole.x.into(),
            y: hole.y.into(),
            floor: -i16::from(hole.floor),
        }),
    })
    .map_err(debug)?;
    let command = j.admitted.continuity.next_command_id;
    for id in [command, command] {
        let (admitted, result, _) =
            super::item_craft_fixtures::exchange(&j.owner, j.admitted, id, &payload, Some(rune))
                .await?;
        j.admitted = admitted;
        assert_eq!(result, UseDisposition::Committed);
        assert_eq!(
            super::qengine_voucher_stories_fixtures::quantity(j.h, 3148).await?,
            2
        );
    }
    j.owner.clock_origin -= std::time::Duration::from_secs(3);
    let (admitted, result, _) = super::item_craft_fixtures::exchange(
        &j.owner,
        j.admitted,
        j.admitted.continuity.next_command_id,
        &payload,
        Some(rune),
    )
    .await?;
    j.admitted = admitted;
    assert_eq!(result, UseDisposition::TargetIllegal);
    assert_eq!(
        super::qengine_voucher_stories_fixtures::quantity(j.h, 3148).await?,
        2
    );
    Ok(())
}

// Crystal destroy_field_rune.lua requires level 17 and magic level 3.
// Load the prepared character before the first step, including movement vitals.
async fn prepare_caster(j: &mut Journey<'_, '_, '_>) -> TestResult {
    use super::death_ml_loss_composed_fixtures::current_fence;
    use super::fixture::id;
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use crate::gameplay_transport::spell_character_facts::{
        CastFactsLoad, load_character_cast_facts,
    };
    let owner = &j.owner;
    let formula = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.training_formula())
        .ok_or("training formula")?;
    let session = j.admitted.game_session_id;
    let initial = DurableBuildState::default();
    let druid = convert_vocation(formula, &initial, "druid").map_err(debug)?;
    let trained =
        DurableBuildState::new(druid.vocation(), (3, 0), druid.skills()).map_err(debug)?;
    for (seed, cause, before, after) in [
        (90, BuildCause::VocationChoice, initial, druid.clone()),
        (91, BuildCause::Training, druid, trained),
    ] {
        owner
            .root
            .commit_character_build(
                owner.character,
                owner.holder,
                current_fence(owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(seed)).map_err(debug)?,
                    cause,
                    before,
                    after,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
    }
    let actor = j.admitted.runtime_actor.ok_or("caster")?;
    let character = j.admitted.item_fence.ok_or("caster fence")?.character_id;
    let CastFactsLoad::Ready { facts, .. } =
        load_character_cast_facts(owner.root, owner.character, character).await
    else {
        return Err("druid cast facts".into());
    };
    assert_eq!((facts.level, facts.magic_level), (50, 3));
    let build = owner
        .root
        .read_character_build_state(owner.character, character)
        .await
        .map_err(debug)?;
    let mut state = crate::spell::cast::PlayerSpellState::new(facts, 0, 0).ok_or("druid state")?;
    state.make_playable(owner.owner_now()).map_err(debug)?;
    state.load_owned_build(&build).map_err(debug)?;
    state
        .enable_owned_training(&build, formula)
        .map_err(debug)?;
    let runtime = owner.runtime.lock().await;
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .replace_owned_player_state_test_fixture(
                &runtime,
                actor,
                j.admitted.game_session_id,
                state
            )
    );
    Ok(())
}
