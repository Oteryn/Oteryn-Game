//! Vescu, Erayo and Atrad on the compiled World and embedded outfit content.
use std::sync::Arc;
use std::time::Duration;

use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::input_item;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::{
    character_build::{
        BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
        convert_vocation,
    },
    fresh_admission::FreshAdmissionStore,
    item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority, UseCommand},
    item_ref_admission::NativeItemWeights,
    item_view::ItemKey,
    quest_log::QuestLogLines,
    spell_character_facts::{CastFactsLoad, load_character_cast_facts},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{Offering, Position},
};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::{
    actor_spell::{
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, SpellCastDisposition, SpellCastIntent,
        SpellTarget, decode_spell_cast_result, encode_spell_cast_intent,
    },
    npc_service::NpcIntentDisposition,
    world_object::{
        COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
        decode_use_result, encode_item_use_intent,
    },
    world_spatial::StepDirection,
    world_spatial_entities::EntityRef,
};

const NAME: &str = "assassin_outfits_full_journey";
const BODY: &str = "oteryn:quest-progress/quest/u7_8/assassin_outfits/assassin_base_outfit";
const BEER: Position = Position {
    x: 32572,
    y: 32751,
    floor: -7,
};
const VIAL: u16 = 2874;
const HEADPIECE: &str = "oteryn:quest-progress/quest/u7_8/assassin_outfits/assassin_first_addon";
const KATANA: &str = "oteryn:quest-progress/quest/u7_8/assassin_outfits/assassin_second_addon";
const CONTACTS: [&str; 5] = [
    "oteryn:npc.vescu",
    "oteryn:npc.erayo",
    "oteryn:npc.atrad",
    "oteryn:npc.jack_fate",
    "oteryn:npc.jack_fate_goroma",
];
const VESCU_APPROACH: Position = at(32564, 32651, 7);
const ERAYO_STAIRS: Position = at(32518, 32909, 7);
const ATRAD_APPROACH: Position = at(32074, 32532, 9);
const JACK_APPROACH: Position = at(32285, 32891, 6);
const GOROMA_APPROACH: Position = at(32160, 32559, 6);

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position {
        x,
        y,
        floor: -floor,
    }
}

#[test]
fn assassin_outfits_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        scenario(admin).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn scenario(admin: String) -> TestResult {
    super::reset();
    let h = Harness::create_quest_reward(admin, NAME, true).await?;
    let admission = super::prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let generation = controller.active().ok_or("active content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let (bundle, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))
        .map_err(debug)?
        .npcs;
    drop(bundle);
    let placements: [Position; 5] = CONTACTS
        .iter()
        .map(|key| {
            let record = npcs
                .npcs
                .iter()
                .find(|npc| npc.key == *key)
                .ok_or("compiled NPC placement")?;
            let [entry] = record.placements.as_slice() else {
                return Err(format!("expected one compiled placement for {key}").into());
            };
            Ok(Position {
                x: entry.x,
                y: entry.y,
                floor: entry.floor,
            })
        })
        .collect::<TestResult<Vec<_>>>()?
        .try_into()
        .map_err(|_| "exact compiled placements")?;
    let sectors: Vec<_> = placements
        .iter()
        .chain([&BEER])
        .map(|p| (p.x, p.y))
        .collect();
    let world = super::qc_pinned_world::world_near(native, &sectors)?;
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let content_pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (
            i32::from(BEER.x) - 1,
            i32::from(BEER.y),
            -i16::from(BEER.floor),
        ),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        content_pin,
        pin.qualified_room().clone(),
        native.spell_book().clone(),
        32,
    )?;
    deps.combat_room = Some(
        pin.qualified_room()
            .bundle_view(
                cells.clone(),
                frame,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: i32::from(BEER.x) - 1,
                    y: i32::from(BEER.y),
                    floor: -i16::from(BEER.floor),
                },
            )
            .ok_or("source combat room")?,
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&source)?;
    let journal_index = u32::try_from(
        journal
            .content
            .active()
            .quests()
            .iter()
            .position(|entry| entry.key == "oteryn:quest.outfit_and_addon_quests")
            .ok_or("Outfit and Addon Quests journal")?,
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
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal.content).ok_or("Quest Log bounds")?);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 13, 15, 16])
            .ok_or("quest capabilities")?;
    super::qengine_outfit_stories_fixtures::select_outfit_capabilities(&owner, &mut admitted)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: item(2854),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_premium(id(40), session);
    assert!(owner.session_premium_gate(session).await.premium_current());
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    let formula = native.training_formula().ok_or("Character build formula")?;
    let untrained = DurableBuildState::default();
    let druid = convert_vocation(formula, &untrained, "druid").map_err(debug)?;
    let chosen = h
        .root
        .commit_character_build(
            &authority,
            &h.node,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: untrained,
                after: druid,
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(chosen, BuildCommitOutcome::Committed(_)));
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 50).await?;
    initialize_caster(&owner, &admitted).await?;
    assert!(owner.track_restored(
        session,
        deps.actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ));
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let contacts =
        super::classic_quests_fixtures::install_positions(&owner, &admitted, CONTACTS, placements)
            .await?;
    let result = async {
        open_vescu(&mut owner, &mut admitted, &h, contacts[0]).await?;
        Journey {
            owner: &mut owner,
            admitted: &mut admitted,
            h: &h,
            journal_index,
            input_sequence: 4200,
        }
        .run(contacts)
        .await
    }
    .await;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    result
}

async fn initialize_caster(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let session = admitted.game_session_id;
    let character = super::death_ml_loss_composed_fixtures::current_fence(owner, session)
        .await?
        .character_id;
    let CastFactsLoad::Ready { facts, .. } =
        load_character_cast_facts(owner.root, owner.character, character).await
    else {
        return Err("durable Assassin journey caster facts".into());
    };
    assert_eq!(facts.level, 50);
    let build = owner
        .root
        .read_character_build_state(owner.character, character)
        .await
        .map_err(debug)?;
    let formula = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("Character build formula")?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    states
        .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
        .ok_or("caster initialization")?;
    assert!(states.load_owned_build(&runtime, actor, session, &build));
    states
        .get_mut(&runtime, actor, session)
        .ok_or("caster")?
        .enable_owned_training(&build, formula)
        .map_err(debug)?;
    Ok(())
}

async fn refused_greeting_expires(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    let session = admitted.game_session_id;
    let greeting = super::qengine_rewards_fixtures::talk(
        owner,
        admitted,
        npc,
        admitted.continuity.next_command_id,
        "hi",
    )
    .await?;
    assert_eq!(greeting, NpcIntentDisposition::Ok);
    assert!(owner.states.chat.engaged(session).is_some());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        owner.states.chat.engaged(session).is_none(),
        "failed greeting retained NPC focus"
    );
    Ok(())
}

async fn open_vescu(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    vescu: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let callback = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|r| r.key == "oteryn:quest-reward/l7-assassin-base-start")
        .ok_or("Vescu quest start")?;
    let actor = admitted.runtime_actor.ok_or("Assassin character")?;
    let session = admitted.game_session_id;
    let approach = super::quest_world_callbacks_fixtures::local(VESCU_APPROACH);
    let brewery = MovementLocalPosition {
        x: i32::from(BEER.x) - 1,
        y: i32::from(BEER.y),
        floor: -i16::from(BEER.floor),
    };
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(actor, session, Some(approach), |_| true)
        .map_err(debug)?;
    assert_eq!(
        super::m39_bone_journey_fixtures::stage(h, BODY).await?,
        None
    );
    // Exercise the condition refusal inside the greeting window. The paced wire
    // conversation below crosses the one-second deadline before its fifth word.
    let talk = super::qengine_rewards_fixtures::talk;
    let first = admitted.continuity.next_command_id;
    for (id, word) in (first..).zip(["hi", "sober", "potion", "yes"]) {
        assert_eq!(
            talk(owner, admitted, vescu, id, word).await?,
            NpcIntentDisposition::Ok
        );
    }
    assert_eq!(
        talk(owner, admitted, vescu, first + 4, "yes").await?,
        NpcIntentDisposition::Rejected
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(owner.states.chat.engaged(session).is_none());
    assert_eq!(
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, vescu, &callback, false)
            .await?
            .0,
        NpcIntentDisposition::NoConversation
    );
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(actor, session, Some(brewery), |_| true)
        .map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("beer fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: BEER,
            item: item(VIAL),
            count: 1,
        },
        4100,
        true,
    )
    .await?;
    let map = owner.bundle_map().ok_or("active world")?;
    let tile = map
        .overlay
        .base()
        .tile(BEER.x, BEER.y, BEER.floor)
        .ok_or("beer cask tile")?;
    let ordinal = super::qc_pinned_world::ordinal(tile, 2520, None)?;
    let key = oteryn_world_bundle::bundle::placement_key(BEER.floor, BEER.x, BEER.y, ordinal)
        .ok_or("beer cask placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend(key.to_be_bytes());
    let reference = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", &item(VIAL), "definition-r1"))
        .ok_or("vial item reference")?;
    let vial: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(item(VIAL))
    .fetch_one(&h.pool)
    .await?;
    let filled = owner
        .use_fluid_map(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: 40_000,
                item_fence: Some(fence.item_fence()),
            },
            ItemKey::Instance(*vial.as_bytes()),
            WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            },
        )
        .await
        .ok_or("production cask use owner")?;
    assert_eq!(
        filled.disposition,
        UseDisposition::Committed,
        "fill vial from the beer cask"
    );
    let drink = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_position: None,
        use_with_map_item: None,
    })
    .map_err(debug)?;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        COMMAND_TYPE_USE_INTENT,
        drink,
    )
    .await?;
    assert_eq!(
        decode_use_result(&reply).map_err(debug)?,
        UseDisposition::Committed,
        "drink the beer"
    );
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(actor, session, Some(approach), |_| true)
        .map_err(debug)?;
    assert_eq!(
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, vescu, &callback, false)
            .await?
            .0,
        NpcIntentDisposition::Ok,
        "a committed beer drink satisfies Vescu's drunk gate"
    );
    assert_eq!(
        super::m39_bone_journey_fixtures::stage(h, BODY).await?,
        Some(1)
    );
    Ok(())
}

fn item(id: u16) -> String {
    format!("oteryn:item.tibia.i{id}")
}
struct Journey<'a, 'b, 'f, 's> {
    owner: &'a mut ComposedFreshAdmission<'b, 'f, 's>,
    admitted: &'a mut AdmittedSession,
    h: &'a Harness,
    journal_index: u32,
    input_sequence: u64,
}

impl Journey<'_, '_, '_, '_> {
    async fn run(&mut self, npcs: [EntityRef; 5]) -> TestResult {
        let [vescu, erayo, atrad, jack, goroma] = npcs;
        self.expect_progress(Some(1), None, None).await?;
        self.journal(None).await?;
        let callbacks = reward_callbacks::load()?;
        let callback = |name| self::callback(&callbacks, name);
        for (stage, name) in (2..=8).zip([
            "eyes", "scales", "lizard", "fins", "vampire", "demon", "sweat",
        ]) {
            self.hand_in(vescu, callback(name)?, false).await?;
            self.expect_progress(Some(stage), None, None).await?;
            self.journal(None).await?;
        }
        self.hand_in(vescu, callback("base")?, true).await?;
        self.expect_progress(Some(9), None, None).await?;
        self.appearance(0).await?;
        self.journal(None).await?;

        self.enter_erayos_hut().await?;
        self.command(
            erayo,
            callback("first-start")?,
            NpcIntentDisposition::Rejected,
            false,
        )
        .await?;
        self.expect_progress(Some(9), None, None).await?;
        self.repair_ship(jack, goroma).await?;
        self.enter_erayos_hut_invisible().await?;
        self.hand_in(erayo, callback("first-start")?, false).await?;
        self.expect_progress(Some(9), Some(1), None).await?;
        self.journal(None).await?;
        for (stage, name) in
            (2..=8).zip(["blue", "green", "red", "brown", "yellow", "white", "yarn"])
        {
            self.hand_in(erayo, callback(name)?, stage == 8).await?;
            self.expect_progress(Some(9), Some(stage), None).await?;
            self.journal(None).await?;
        }
        self.appearance(1).await?;

        self.seat(ATRAD_APPROACH).await?;
        refused_greeting_expires(self.owner, self.admitted, atrad).await?;
        self.command(
            atrad,
            callback("second-start")?,
            NpcIntentDisposition::Rejected,
            false,
        )
        .await?;
        self.enter_fire().await?;
        self.hand_in(atrad, callback("second-start")?, false)
            .await?;
        self.expect_progress(Some(9), Some(8), Some(1)).await?;
        self.journal(Some(false)).await?;
        self.hand_in(atrad, callback("second-full-outfit")?, true)
            .await?;
        self.terminal().await?;

        self.reconnect().await?;
        self.terminal().await?;
        self.enter_fire().await?;
        self.command(
            atrad,
            callback("second-full-outfit")?,
            NpcIntentDisposition::Rejected,
            false,
        )
        .await?;
        self.enter_erayos_hut_invisible().await?;
        self.command(
            erayo,
            callback("yarn")?,
            NpcIntentDisposition::Rejected,
            false,
        )
        .await?;
        self.seat(VESCU_APPROACH).await?;
        self.command(
            vescu,
            callback("base")?,
            NpcIntentDisposition::Rejected,
            false,
        )
        .await?;
        self.terminal().await
    }

    async fn repair_ship(&mut self, jack: EntityRef, goroma: EntityRef) -> TestResult {
        use super::qengine_outfit_stories_fixtures::SHATTERED;
        let shipwrecked = format!("{SHATTERED}shipwrecked");
        assert_eq!(
            super::m39_bone_journey_fixtures::stage(self.h, &shipwrecked).await?,
            None
        );
        self.supply(&item(3035), 10, JACK_APPROACH, true).await?;
        let actor = self.admitted.runtime_actor.ok_or("active character")?;
        self.seat(JACK_APPROACH).await?;
        assert!(
            self.owner
                .states
                .newhaven_travel
                .set_jack_fate_test_roll(true)
        );
        self.talk(jack, &["hi", "thais", "yes", "yes"]).await?;
        let cell = super::full_world_support::position(self.owner, actor).await?;
        assert_eq!(cell.floor, 6);
        assert!((cell.x - 32161).abs().max((cell.y - 32558).abs()) <= 3);
        self.seat(GOROMA_APPROACH).await?;
        self.talk(goroma, &["hi", "sail"]).await?;
        assert_eq!(
            super::m39_bone_journey_fixtures::stage(self.h, &shipwrecked).await?,
            Some(1)
        );
        self.supply(&item(5901), 29, GOROMA_APPROACH, true).await?;
        self.pick_up_wood().await?;
        self.talk(goroma, &["hi", "sail"]).await?;
        assert_eq!(
            super::m39_bone_journey_fixtures::stage(self.h, &shipwrecked).await?,
            Some(2)
        );
        let access = format!("{SHATTERED}access_to_goroma");
        assert_eq!(
            super::m39_bone_journey_fixtures::stage(self.h, &access).await?,
            Some(1)
        );
        assert_eq!(
            super::m39_bone_journey_fixtures::carried(self.h, 5901).await?,
            1
        );
        Ok(())
    }

    async fn pick_up_wood(&mut self) -> TestResult {
        use crate::gameplay_transport::{
            connection::UseCommand,
            item_move::{ItemMoveStep, item_move},
            item_view::{ItemKey, ItemViewContinuity, SessionItemView},
            world_map::SessionMapView,
        };
        use oteryn_protocol_oteryn::item_view::{
            ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
            encode_item_move_intent_for,
        };
        let actor = self.admitted.runtime_actor.ok_or("actor")?;
        let session = self.admitted.game_session_id;

        self.supply(&item(5901), 2, GOROMA_APPROACH, false).await?;
        self.owner.states.loop_ground.invalidate();
        let wood: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT item_instance_id FROM game_item_instances
             JOIN game_item_ground_locations USING (item_instance_id)
             WHERE definition_production_key = $1 AND quantity = 2 AND lifecycle = 1
                AND spatial_position = $2",
        )
        .bind(item(5901))
        .bind(
            crate::durability::map_item_mint_audit::map_item_spatial_position(
                GOROMA_APPROACH.x,
                GOROMA_APPROACH.y,
                GOROMA_APPROACH.floor,
            ),
        )
        .fetch_one(&self.h.pool)
        .await?;
        let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
        view.snapshot(
            self.owner
                .observe_character_inventory(actor, session)
                .await
                .ok_or("inventory")?,
            None,
        )
        .map_err(debug)?;
        self.owner
            .observe_world_map(actor, &mut SessionMapView::default(), &mut view)
            .await
            .ok_or("ground view")?
            .map_err(debug)?;
        let selection = ItemMoveSelection {
            equip_drop: false,
            container_tree: false,
            world_interaction: true,
            manual_sort: false,
        };
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: view
                    .table()
                    .handle(&ItemKey::Instance(*wood.as_bytes()))
                    .ok_or("wood handle")?,
                destination: ItemMoveDestination::MainBackpack,
            },
            selection,
        )
        .map_err(debug)?;
        let fence = self
            .owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("current wood fence")?
            .item_fence();
        let command = UseCommand {
            game_session_id: session,
            command_id: 100_000,
            item_fence: Some(fence),
        };
        let moved = item_move(
            self.owner, actor, command, &payload, selection, false, &mut view,
        )
        .await;
        assert!(matches!(
            moved,
            ItemMoveStep::Result(ItemMoveOutcome::Moved, _)
        ));
        Ok(())
    }

    async fn talk(&mut self, npc: EntityRef, words: &[&str]) -> TestResult {
        use oteryn_protocol_oteryn::npc_service;
        self.advance_clock()?;
        let commands = words
            .iter()
            .zip(self.admitted.continuity.next_command_id..)
            .map(|(text, id)| {
                Ok((
                    id,
                    npc_service::COMMAND_TYPE_NPC_TALK_INTENT,
                    npc_service::encode_npc_talk_intent(&npc_service::NpcTalkIntent {
                        npc_actor: npc,
                        text: (*text).into(),
                    })
                    .map_err(debug)?,
                ))
            })
            .collect::<TestResult<Vec<_>>>()?;
        let replies =
            super::questl2_fixture::wire_sequence(self.owner, self.admitted, commands).await?;
        assert_eq!(replies.len(), words.len());
        for (reply, word) in replies.iter().zip(words) {
            assert_eq!(
                npc_service::decode_npc_intent_result(reply).map_err(debug)?,
                NpcIntentDisposition::Ok,
                "{word}"
            );
        }
        Ok(())
    }

    async fn command(
        &mut self,
        npc: EntityRef,
        callback: &RewardCallback,
        expected: NpcIntentDisposition,
        outfit: bool,
    ) -> TestResult {
        let (actual, _, _) = super::qengine_rewards_fixtures::wire_reward(
            self.owner,
            self.admitted,
            npc,
            callback,
            outfit,
        )
        .await?;
        assert_eq!(actual, expected, "{}", callback.key);
        Ok(())
    }

    async fn hand_in(
        &mut self,
        npc: EntityRef,
        callback: &RewardCallback,
        outfit: bool,
    ) -> TestResult {
        for input in &callback.take {
            self.supply(&input.item, input.count, VESCU_APPROACH, true)
                .await?;
        }
        self.command(npc, callback, NpcIntentDisposition::Ok, outfit)
            .await?;
        for input in &callback.take {
            let source_id = input
                .item
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("recipe Item")?;
            assert_eq!(
                super::m39_bone_journey_fixtures::carried(self.h, source_id.parse()?).await?,
                0,
                "{} was consumed",
                input.item
            );
        }
        Ok(())
    }

    async fn supply(
        &mut self,
        key: &str,
        count: u16,
        position: Position,
        carried: bool,
    ) -> TestResult {
        self.input_sequence += 1;
        let fence = self
            .owner
            .current_quest_fence(self.admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("quest item fence")?;
        input_item(
            self.owner,
            fence.item_fence(),
            &Offering {
                position,
                item: key.into(),
                count,
            },
            self.input_sequence,
            carried,
        )
        .await
    }

    async fn expect_progress(
        &self,
        base: Option<i64>,
        first: Option<i64>,
        second: Option<i64>,
    ) -> TestResult {
        for (track, expected) in [(BODY, base), (HEADPIECE, first), (KATANA, second)] {
            assert_eq!(
                super::m39_bone_journey_fixtures::stage(self.h, track).await?,
                expected,
                "{track}"
            );
        }
        Ok(())
    }

    async fn enter_erayos_hut(&mut self) -> TestResult {
        // Clear Vescu's original 60-second Drunk status on the same owner clock.
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(61))
            .ok_or("owner clock")?;
        self.seat(ERAYO_STAIRS).await?;
        super::annihilator_route_fixtures::step(self.owner, self.admitted, StepDirection::West)
            .await?;
        let actor = self.admitted.runtime_actor.ok_or("Erayo visitor")?;
        let position = super::full_world_support::position(self.owner, actor).await?;
        assert_eq!(
            (position.x, position.y, position.floor),
            (32519, 32914, 7),
            "Erayo ejects a visible visitor without a ring"
        );
        self.enter_erayos_hut_invisible().await
    }

    async fn enter_erayos_hut_invisible(&mut self) -> TestResult {
        self.seat(ERAYO_STAIRS).await?;
        let actor = self.admitted.runtime_actor.ok_or("Erayo visitor")?;
        let book = self
            .owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native gameplay")?
            .spell_book();
        let spell = (1..=u32::try_from(book.source_len())?)
            .filter_map(std::num::NonZeroU32::new)
            .find(|index| {
                book.indexed(*index)
                    .is_some_and(|spell| spell.name == "Invisibility")
            })
            .ok_or("Invisibility spell index")?;
        let payload = encode_spell_cast_intent(&SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        });
        let reply = super::quest_world_callbacks_fixtures::wire(
            self.owner,
            self.admitted,
            self.admitted.continuity.next_command_id,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        assert_eq!(
            decode_spell_cast_result(&reply).map_err(debug)?,
            SpellCastDisposition::Cast,
            "Invisibility before visiting Erayo"
        );
        super::annihilator_route_fixtures::step(self.owner, self.admitted, StepDirection::West)
            .await?;
        let position = super::full_world_support::position(self.owner, actor).await?;
        assert_eq!(
            (position.x, position.y, position.floor),
            (32517, 32910, 8),
            "the original stair admits an invisible visitor"
        );
        Ok(())
    }

    async fn enter_fire(&mut self) -> TestResult {
        self.seat(ATRAD_APPROACH).await?;
        super::annihilator_route_fixtures::step(self.owner, self.admitted, StepDirection::East)
            .await?;
        let actor = self.admitted.runtime_actor.ok_or("actor")?;
        let position = super::full_world_support::position(self.owner, actor).await?;
        assert_eq!((position.x, position.y, position.floor), (32075, 32532, 9));
        use oteryn_gameplay_domain::domain::condition::{ConditionType, DotElement};
        let runtime = self.owner.runtime.lock().await;
        let states = self.owner.states.spell_states.lock().await;
        let spell_state = states
            .get(&runtime, actor, self.admitted.game_session_id)
            .ok_or("Atrad visitor")?;
        assert!(
            spell_state
                .owned_conditions()
                .visible_statuses(self.owner.owner_now().get())
                .any(|(kind, _)| kind == ConditionType::DamageOverTime(DotElement::Fire)),
            "the permanent fire field sets Atrad's live condition gate"
        );
        Ok(())
    }

    async fn seat(&self, position: Position) -> TestResult {
        seat(self.owner, self.admitted, position).await
    }

    fn advance_clock(&mut self) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("owner clock")?;
        Ok(())
    }

    async fn journal(&mut self, expected: Option<bool>) -> TestResult {
        use oteryn_protocol_oteryn::quest_log::{self, QuestLogQuery, QuestLogView};
        use oteryn_protocol_oteryn::{
            ClientCommandValue, MessageType, decode_state_delta, decode_wire_envelope,
            encode_client_command,
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let mut window = self.admitted.continuity.quest_log.queries;
                if window.admit(tokio::time::Instant::now()) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        self.advance_clock()?;
        let payload = quest_log::encode_quest_log_query(&QuestLogQuery::Quest {
            quest_index: self.journal_index,
        })
        .map_err(debug)?;
        let frame = encode_client_command(
            self.admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: self.admitted.continuity.next_command_id,
                command_type: quest_log::COMMAND_TYPE_QUEST_LOG_QUERY,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let peer = async {
            client
                .write_all(&u32::try_from(frame.len())?.to_be_bytes())
                .await?;
            client.write_all(&frame).await?;
            client.shutdown().await?;
            let mut output = Vec::new();
            client.read_to_end(&mut output).await?;
            Ok::<_, Box<dyn std::error::Error>>(output)
        };
        let serving = async {
            let end = serve_admitted(&mut server, *self.admitted, self.owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let (end, output) = tokio::join!(serving, peer);
        let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
            return Err(format!("Quest Log connection ended {end:?}").into());
        };
        *self.admitted = next;
        let output = output?;
        let mut reader = output.as_slice();
        while !reader.is_empty() {
            let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut reader).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id != quest_log::STATE_DOMAIN_QUEST_LOG {
                continue;
            }
            if let Some(QuestLogView::Line(line)) = quest_log::decode_quest_log(delta.payload)
                .map_err(debug)?
                .view
            {
                assert_eq!(line.quest_index, self.journal_index);
                let red_death = line
                    .missions
                    .iter()
                    .find(|mission| mission.name == "Assassin Addon: The Red Death");
                assert_eq!(red_death.map(|m| m.done), expected);
                if let Some(mission) = red_death {
                    let expected_text = if mission.done {
                        "You have received the second assassin addon."
                    } else {
                        concat!(
                            "Atrad wants only two items from you for his old katana: ",
                            "a behemoth claw and a nose ring, both at the same time. ",
                            "He also told you about a &quot;horned fox&quot; who wears such as nose ring"
                        )
                    };
                    assert_eq!(mission.text, expected_text);
                }
                return Ok(());
            }
        }
        Err("Outfit and Addon Quests line missing from LOG reply".into())
    }

    async fn appearance(&self, mask: u8) -> TestResult {
        super::qengine_voucher_stories_fixtures::mask(
            self.owner,
            self.admitted,
            "oteryn:outfit.assassin",
            mask,
        )
        .await
    }

    async fn terminal(&mut self) -> TestResult {
        self.expect_progress(Some(9), Some(8), Some(2)).await?;
        self.journal(Some(true)).await?;
        self.appearance(3).await?;
        let unlocks: Vec<(String, i64)> = sqlx::query_as(
            "SELECT u.unlock_key,count(r.unlock_key) FROM game_account_appearance_unlocks u
            LEFT JOIN game_account_appearance_unlock_receipts r USING (account_id,unlock_key)
            WHERE u.account_id=encode($1,'hex')::uuid AND u.unlock_key LIKE 'oteryn:outfit.assassin/%'
            GROUP BY u.unlock_key ORDER BY u.unlock_key"
        ).bind(id(40).as_slice()).fetch_all(&self.h.pool).await?;
        assert_eq!(
            unlocks,
            (0..3)
                .map(|n| (format!("oteryn:outfit.assassin/quest-grant/{n}"), 1))
                .collect::<Vec<_>>()
        );
        let consumed: Vec<String> = sqlx::query_scalar(
            "SELECT transition_key FROM game_quest_reward_sources
            WHERE character_id=encode($1,'hex')::uuid AND transition_key LIKE 'oteryn:quest-reward/l7-assassin-%'
            AND cardinality(grant_keys)>0 ORDER BY transition_key"
        ).bind(id(41).as_slice()).fetch_all(&self.h.pool).await?;
        assert_eq!(
            consumed,
            ["base", "second-full-outfit", "yarn"].map(callback_key)
        );
        let achievement: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE account_id=encode($1,'hex')::uuid AND achievement_key='oteryn:achievement/swift_death'"
        ).bind(id(40).as_slice()).fetch_one(&self.h.pool).await?;
        assert_eq!(achievement, 1);
        Ok(())
    }

    async fn reconnect(&mut self) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(120))
            .ok_or("logout clock")?;
        use crate::gameplay_transport::{
            connection::{ControllerBinding, LogoutReply, SessionContinuity},
            last_position::AdmissionPosition,
        };
        use oteryn_protocol_oteryn::logout::LogoutResult;
        let old = *self.admitted;
        let generation = old
            .item_fence
            .ok_or("original lease")?
            .character_lease_generation;
        assert_eq!(
            self.owner.logout_session(old).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
        let session = super::full_world_support::relogin(self.h).await?;
        assert_ne!(session, old.game_session_id);
        let current = FreshAdmissionStore::from_root(self.h.root.clone())
            .current_session(session)
            .await?;
        let fence = self
            .owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("successor fence")?;
        assert_eq!(fence.character_lease_generation, generation + 1);
        let position = self
            .owner
            .read_admission_position(fence)
            .await
            .map_err(debug)?;
        assert!(matches!(position, AdmissionPosition::Stored(_)));
        let actor = {
            let mut runtime = self.owner.runtime.lock().await;
            let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, session, current.current_character_lease())
                .map_err(debug)?;
            self.owner
                .initialize_admitted_position(&mut runtime, actor, session, &position)
                .await
                .map_err(debug)?;
            actor
        };
        assert!(self.owner.track_restored(session, actor, &position, fence));
        *self.admitted = AdmittedSession {
            game_session_id: session,
            runtime_actor: Some(actor),
            controller: Some(ControllerBinding {
                transport: current.current_transport().ok_or("successor controller")?,
                account_id: id(40),
            }),
            item_fence: Some(fence.item_fence()),
            continuity: SessionContinuity {
                connection_generation: current.current_connection_generation().get(),
                selected_capabilities: old.continuity.selected_capabilities,
                ..SessionContinuity::FRESH
            },
            ..old
        };
        self.owner.admit_premium(id(40), session);
        self.owner.admit_progression_session(self.admitted).await;
        self.owner.admit_quest_session(self.admitted).await;
        initialize_caster(self.owner, self.admitted).await?;
        self.owner
            .states
            .chat
            .admit(session, "Fixture Hero", self.owner.owner_now());
        self.owner.states.chat.set_npc_service(session);
        Ok(())
    }
}

fn callback<'a>(callbacks: &'a [RewardCallback], name: &str) -> TestResult<&'a RewardCallback> {
    let key = callback_key(name);
    callbacks
        .iter()
        .find(|callback| callback.key == key)
        .ok_or_else(|| format!("missing {key}").into())
}

fn callback_key(name: &str) -> String {
    format!("oteryn:quest-reward/l7-assassin-{name}")
}

async fn seat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
) -> TestResult {
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(
            admitted.runtime_actor.ok_or("admitted actor")?,
            admitted.game_session_id,
            Some(super::quest_world_callbacks_fixtures::local(position)),
            |_| true,
        )
        .map_err(debug)?;
    Ok(())
}
