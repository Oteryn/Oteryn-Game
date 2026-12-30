use crate::bestiary_postgres_harness as postgres_fixture;

use super::super::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity,
};
use super::*;
use crate::foundation::{ChannelId, ChannelRuntimeV1, CommandStatus, NodeId, WorldId};
use postgres_fixture::{Harness, TestResult, configured_admin, debug, id, item_fence};
use tokio::sync::Mutex;

mod from_memory_tests;
mod item_use_view_refresh_tests;
pub(in crate::gameplay_transport) mod wire_dispatch;

tokio::task_local! {
    static POTION_CONTAINER_READS: std::cell::Cell<usize>;
}

pub(crate) fn run_potion_bag_read_budget_regression(admin: String) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            postgres_fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(
                    POTION_CONTAINER_READS.scope(std::cell::Cell::new(0), async {
                        scenario(admin, None, false, None, false, None, None).await
                    }),
                )
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "potion container read test panicked")?
        .map_err(Into::into)
}

// The transport fixture already has an independently fenced active session; it has no
// fresh-admission claim receipt. Supply its snapshot directly from the real item reader,
// and forward equipment/container observations and USE to the production owner.
pub(in crate::gameplay_transport) struct WireOwner<'a, 'b, 'f, 's>(
    pub(in crate::gameplay_transport) &'a ComposedFreshAdmission<'b, 'f, 's>,
);

impl FreshAdmissionAuthority for WireOwner<'_, '_, '_, '_> {
    fn item_move_holder_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        Some(self.0.root)
    }
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.0.states.command_ingress)
    }

    async fn replay_or_fence(
        &self,
        admitted: AdmittedSession,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Result<
        Option<crate::durability::command_replay::CommandReceipt>,
        crate::durability::DurabilityError,
    > {
        self.0.replay_or_fence(admitted, command).await
    }

    async fn admit(
        &self,
        _: super::super::connection::FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, super::super::connection::AdmissionRefusal> {
        Err(super::super::connection::AdmissionRefusal::Unavailable)
    }
    async fn observe(
        &self,
        actor: ExactActorRef,
    ) -> Option<super::super::world_spatial::WorldSpatialObservation> {
        self.0.observe(actor).await
    }
    async fn use_receipt_read_failure_is_terminal(&self, definition: NonZeroU32) -> bool {
        self.0
            .use_receipt_read_failure_is_terminal(definition)
            .await
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<super::super::item_view::InventoryItems> {
        let bag = self
            .0
            .root
            .read_character_backpack(self.0.character, item_fence().ok()?.character_id)
            .await
            .ok()?;
        let runtime = self.0.runtime.lock().await;
        let index =
            super::super::item_ref_admission::pinned_index(&runtime, self.0.active_generation)?;
        super::super::item_view::inventory_from_backpack(bag.as_ref(), |definition| {
            super::super::item_ref_admission::definition_ref(index, definition)
        })
    }
    async fn is_projected_non_container(&self, definition: std::num::NonZeroU32) -> bool {
        self.0.is_projected_non_container(definition).await
    }

    async fn observe_container(
        &self,
        actor: ExactActorRef,
        fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        target: ItemKey,
    ) -> Option<super::super::container_view::ContainerObservation> {
        if target == ItemKey::Instance(id(110)) {
            let _ = POTION_CONTAINER_READS.try_with(|reads| reads.set(reads.get() + 1));
        }
        self.0.observe_container(actor, fence, target).await
    }
    async fn observe_character_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<
        Vec<(
            oteryn_protocol_oteryn::item_view::EquipmentSlot,
            super::super::item_view::ViewItem,
        )>,
    > {
        // Capability 12 snapshots need both custody halves from the real readers.
        self.0.observe_character_equipment(actor, session).await
    }
    async fn observe_world_map(
        &self,
        actor: ExactActorRef,
        view: &mut super::super::world_map::SessionMapView,
        items: &mut super::super::item_view::SessionItemView,
    ) -> Option<
        Result<Option<super::super::world_map::MapUpdate>, super::super::world_map::MapViewError>,
    > {
        self.0.observe_world_map(actor, view, items).await
    }
    async fn use_imbuement_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        self.0
            .use_imbuement_item(actor, command, intent, source, target)
            .await
    }
    async fn use_consume_transform(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.0
            .use_consume_transform(actor, command, intent, source, target)
            .await
    }
    async fn use_item_completion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        self.0.use_item_completion(actor, command, item).await
    }
    async fn item_use_pending(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0.item_use_pending(actor, session).await
    }
    async fn use_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: from_memory::CarriedUse,
    ) -> Option<UseOutcome> {
        self.0.use_from_memory(actor, command, source).await
    }
    async fn move_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: super::super::item_move::LoopMove,
    ) -> Option<super::super::item_move::LoopMoveResult> {
        self.0.move_from_memory(actor, command, request).await
    }
    async fn equip_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: super::super::item_move::EquipmentMove,
    ) -> Option<super::super::item_move::LoopMoveResult> {
        self.0.equip_from_memory(actor, command, request).await
    }
    async fn loot_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        corpse: super::super::item_view::ItemKey,
        entry: super::super::item_view::ItemKey,
    ) -> Option<super::super::item_move::LoopMoveResult> {
        self.0.loot_from_memory(actor, command, corpse, entry).await
    }
    async fn moved_from_memory(&self, actor: ExactActorRef, command: UseCommand) -> bool {
        self.0.moved_from_memory(actor, command).await
    }
    async fn before_stored_items(&self, admitted: AdmittedSession) -> from_memory::StoredItems {
        self.0.before_stored_items(admitted).await
    }
    async fn remembered_inventory(
        &self,
        game_session_id: GameSessionId,
        view: &super::super::item_view::SessionItemView,
    ) -> from_memory::Remembered<super::super::item_view::InventoryItems> {
        self.0.remembered_inventory(game_session_id, view).await
    }
    async fn use_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> UseOutcome {
        self.0.use_item(actor, command, item).await
    }
    async fn use_item_by_definition(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        definition: NonZeroU32,
    ) -> UseOutcome {
        self.0
            .use_item_by_definition(actor, command, definition)
            .await
    }
}

#[test]
fn nested_food_hotkey_and_potion_handle_commit_through_wire_dispatch_on_postgres() -> TestResult {
    run_scenario(None)
}

#[test]
fn beer_poison_and_water_apply_donor_conditions_through_real_use_handler() -> TestResult {
    run_scenario_items(None, false, false, true)
}

#[derive(Clone, Copy)]
enum DrinkCase {
    Conditions,
    LivePoison,
    DawnportPoison,
    FromMemory,
    LateDrink,
    LateWealthDuplex,
    ReceiptKey { drink: bool },
    LostReceipt { drink: bool },
}

#[test]
fn food_and_potions_are_answered_from_memory_and_saved_behind_the_game() -> TestResult {
    run_scenario_items_with_drink_conditions(None, false, false, Some(DrinkCase::FromMemory))
}

#[test]
fn drink_poison_ticks_live() -> TestResult {
    run_scenario_items_with_drink_conditions(None, false, false, Some(DrinkCase::LivePoison))
}

#[test]
fn dawnport_drink_poison_respects_the_health_floor() -> TestResult {
    run_scenario_items_with_drink_conditions(None, false, false, Some(DrinkCase::DawnportPoison))
}

#[test]
fn drink_reports_committed_when_its_commit_ack_exceeds_the_deadline() -> TestResult {
    run_scenario_items_with_drink_conditions(None, false, false, Some(DrinkCase::LateDrink))
}

#[test]
fn wealth_duplex_reports_committed_when_its_commit_ack_exceeds_the_deadline() -> TestResult {
    run_scenario_items_with_drink_conditions(None, false, false, Some(DrinkCase::LateWealthDuplex))
}

#[test]
fn drink_receipt_guards_the_original_wire_and_fence() -> TestResult {
    run_scenario_items_with_drink_conditions(
        None,
        false,
        false,
        Some(DrinkCase::ReceiptKey { drink: true }),
    )
}

#[test]
fn wealth_duplex_receipt_guards_the_original_wire_and_fence() -> TestResult {
    run_scenario_items_with_drink_conditions(
        None,
        false,
        false,
        Some(DrinkCase::ReceiptKey { drink: false }),
    )
}

#[test]
fn fluid_ack_and_receipt_loss_preserves_the_original_use() -> TestResult {
    run_scenario_items_with_drink_conditions(
        None,
        false,
        false,
        Some(DrinkCase::LostReceipt { drink: true }),
    )
}

#[test]
fn wealth_ack_and_receipt_loss_preserves_the_original_use() -> TestResult {
    run_scenario_items_with_drink_conditions(
        None,
        false,
        false,
        Some(DrinkCase::LostReceipt { drink: false }),
    )
}

fn run_scenario(case: Option<item_use_view_refresh_tests::Case>) -> TestResult {
    run_scenario_items(case, false, false, false)
}

pub(crate) fn run_matching_crystal_consumables() -> TestResult {
    run_scenario_items(None, true, false, false)
}

fn run_scenario_items(
    case: Option<item_use_view_refresh_tests::Case>,
    crystal: bool,
    appearances: bool,
    drink_conditions: bool,
) -> TestResult {
    run_scenario_items_with_drink_conditions(
        case,
        crystal,
        appearances,
        drink_conditions.then_some(DrinkCase::Conditions),
    )
}

fn run_scenario_items_with_drink_conditions(
    case: Option<item_use_view_refresh_tests::Case>,
    crystal: bool,
    appearances: bool,
    drink_case: Option<DrinkCase>,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            postgres_fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(scenario(
                    admin,
                    case,
                    crystal,
                    None,
                    appearances,
                    None,
                    drink_case,
                ))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "item use e2e panicked")?
        .map_err(Into::into)
}

async fn scenario(
    admin: String,
    case: Option<item_use_view_refresh_tests::Case>,
    crystal: bool,
    current_potion: Option<u32>,
    appearances: bool,
    food_override: Option<(u32, i32)>,
    drink_case: Option<DrinkCase>,
) -> TestResult {
    use item_use_view_refresh_tests::Case;
    let tag = match case {
        None if crystal => "crystal_use_wire",
        None => match drink_case {
            Some(DrinkCase::Conditions) => "drink_conditions",
            Some(DrinkCase::LivePoison) => "fluid_poison_live",
            Some(DrinkCase::FromMemory) => "use_from_memory",
            Some(DrinkCase::DawnportPoison) => "fluid_poison_dawnport",
            Some(DrinkCase::LateDrink) => "fluid_late_ack",
            Some(DrinkCase::LateWealthDuplex) => "wealth_late_ack",
            Some(DrinkCase::ReceiptKey { drink: true }) => "fluid_receipt_key",
            Some(DrinkCase::ReceiptKey { drink: false }) => "wealth_receipt_key",
            Some(DrinkCase::LostReceipt { drink: true }) => "fluid_lost_receipt",
            Some(DrinkCase::LostReceipt { drink: false }) => "wealth_lost_receipt",
            None => "bags_use_wire",
        },
        Some(Case::LastCharge) => "bags_use_last",
        Some(Case::PotionFlask) => "bags_use_flask",
        Some(Case::ClosedBag) => "bags_use_closed",
        Some(Case::WithoutContainerCapability) => "bags_use_no_views",
    };
    // This case reads the current session as the live game does, so it needs a real admission.
    let admitted_session = matches!(drink_case, Some(DrinkCase::FromMemory));
    let harness = Harness::create_with_admission_seed(admin, tag, false, !admitted_session).await?;
    let fence = if admitted_session {
        crate::gameplay_transport::monk_save::postgres_tests::admitted_item_fence(
            &harness.root,
            &harness.pool,
            &harness.node,
        )
        .await?
    } else {
        item_fence()?
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let session = GameSessionId::decode(&id(50)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().expect("active generation");
    let native = active.native_gameplay().expect("native content");
    let index = native.item_index().expect("item index");
    let room = pin.qualified_room().clone();
    let override_key = food_override.map(|(id, _)| format!("oteryn:item.tibia.i{id}"));
    let food_key = if let Some(key) = &override_key {
        key.as_str()
    } else if crystal {
        "oteryn:item.tibia.i3578"
    } else {
        "oteryn:item.tibia.i3577"
    };
    let current_potion_key = current_potion.map(|id| format!("oteryn:item.tibia.i{id}"));
    let potion_key = if let Some(key) = &current_potion_key {
        key.as_str()
    } else if crystal {
        "oteryn:item.tibia.i268"
    } else {
        "oteryn:item.tibia.i266"
    };
    let bag_key = "oteryn:item.tibia.i2854";
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key, quantity) in [
        (70, bag_key, 1_i64),
        (80, bag_key, 1),
        (90, bag_key, 1),
        (100, food_key, 3),
        (110, potion_key, 2),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,$5,1,encode($6,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(index.revision(key).expect("production revision"))
            .bind(quantity).bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(82).as_slice()).execute(&mut *tx).await?;
    for (seed, parent, ordinal) in [(90, 80, 1_i64), (100, 90, 1), (110, 90, 2)] {
        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($5,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(parent).as_slice()).bind(ordinal).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let channel_pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (0, 0, 0),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        channel_pin,
    )
    .map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        fence.runtime_scope,
        fence.scope_ownership_generation,
        door_content,
    );
    let door = crate::world_runtime::bind_native_entry_door(
        room.door(),
        &door_fence,
        fence.runtime_scope,
        fence.scope_ownership_generation,
    )
    .map_err(debug)?;
    let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
        "platform-test".into(), ("127.0.0.1".into(), 1), "source.test".into(), "source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?,
    ).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let door = Mutex::new(door);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &harness.root,
        character: &authority,
        holder: &harness.node,
        evidence: &evidence,
        world_id: world,
        channel_id: channel,
        // Gameplay-only fixture: it never admits through this owner, so the ADMIT0 binding
        // declares nothing and only has to be a valid Channel boot binding.
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[],
            crate::foundation::RuntimeScopeRefV1::channel(world, channel),
            1,
            "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
        )
        .expect("an empty declared set binds"),
        runtime: &runtime,
        room: &room,
        door: &door,
        spells: &spells,
        achievements: &achievements,
        imported_charms: &charms,
    }
    .build();
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
    // In the past, so the owner clock already stands well after the swing clock's origin.
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .expect("a monotonic clock older than a minute");
    {
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        level: if current_potion.is_some() { 200 } else { 8 },
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
    }
    use oteryn_protocol_oteryn::world_object::{
        UseIntent, UseTarget, encode_item_use_intent, encode_use_item_intent,
    };
    let food_index = index
        .definition_ref(
            "Item",
            food_key,
            index.revision(food_key).expect("food revision"),
        )
        .expect("food index");
    let selected = super::super::capabilities::SelectedCapabilities::select(
        &[
            super::super::capabilities::OfferedCapability {
                id: 4,
                requires: &[],
            },
            super::super::capabilities::OfferedCapability {
                id: 14,
                requires: &[4],
            },
            super::super::capabilities::OfferedCapability {
                id: 15,
                requires: &[4],
            },
            super::super::capabilities::OfferedCapability {
                id: 499,
                requires: &[4],
            },
            super::super::capabilities::OfferedCapability {
                id: 593,
                requires: &[15],
            },
        ],
        if matches!(case, Some(Case::WithoutContainerCapability)) {
            &[4, 15]
        } else if appearances {
            &[4, 14, 15, 499]
        } else if crystal {
            &[4, 14, 15, 593]
        } else {
            &[4, 14, 15]
        },
    )
    .expect("selected capabilities");
    let admitted = AdmittedSession {
        game_session_id: session,
        world_id: world,
        channel_id: channel,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        item_fence: Some(fence),
    };
    if let Some(
        test @ (DrinkCase::LivePoison
        | DrinkCase::FromMemory
        | DrinkCase::LateDrink
        | DrinkCase::LateWealthDuplex
        | DrinkCase::ReceiptKey { .. }
        | DrinkCase::LostReceipt { .. }),
    ) = drink_case
    {
        let result = if matches!(test, DrinkCase::LivePoison) {
            let command = UseCommand {
                command_id: 1,
                item_fence: admitted.item_fence,
                game_session_id: session,
            };
            verify_live_poison(&owner, &harness, actor, command, index).await
        } else if matches!(test, DrinkCase::FromMemory) {
            from_memory_tests::verify(&owner, &harness, admitted, [food_key, potion_key], index)
                .await
        } else {
            verify_late_consumable(&owner, &harness, admitted, index, test).await
        };
        drop(owner);
        drop(authority);
        drop(seal);
        let cleanup = harness.cleanup().await;
        result?;
        return cleanup;
    }
    if let Some(case) = case {
        item_use_view_refresh_tests::run(&owner, &harness, admitted, case).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }
    // Fresh domain 9 allocates main=1, outer=2. Opening outer allocates inner=3;
    // opening inner (display order, newest first) allocates potion=4 and food=5.
    let payloads = [
        encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(food_index),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?,
        encode_use_item_intent(std::num::NonZeroU64::new(2).expect("outer handle")),
        encode_use_item_intent(std::num::NonZeroU64::new(3).expect("inner handle")),
        encode_use_item_intent(std::num::NonZeroU64::new(4).expect("potion handle")),
    ];
    let output = wire_dispatch::exchange(&owner, admitted, &payloads).await?;
    let potion_read_budget = POTION_CONTAINER_READS.try_with(std::cell::Cell::get).ok();
    if let Some(reads) = potion_read_budget {
        assert_eq!(
            reads, 0,
            "the first potion USE must bypass container observation"
        );
    }
    let results = wire_results(&output)?;
    assert_eq!(
        results,
        [
            (1, UseDisposition::Committed),
            (2, UseDisposition::Committed),
            (3, UseDisposition::Committed),
            (4, UseDisposition::Committed)
        ]
        .map(|(command, disposition)| (
            command,
            CommandStatus::Accepted,
            if command == 4 && crystal {
                // Hard-code the receipt bytes to detect a missing server field.
                vec![0x08, 1, 0x18, 1]
            } else {
                oteryn_protocol_oteryn::world_object::encode_use_result(disposition)
                    .expect("result")
            }
        ))
    );
    assert_eq!(harness.count("game_item_use_records").await?, 2);
    if let Some((_, seconds)) = food_override {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .read_owned_player_state_test_snapshot(&runtime, actor, session)
            .ok_or("player state")?;
        let food = state
            .conditions
            .get(oteryn_gameplay_domain::domain::condition::ConflictKey::FoodRegeneration)
            .ok_or("food regeneration")?;
        assert_eq!(
            food.remaining_duration_ms(food.started_at()),
            Some(seconds * 1000)
        );
    }
    for seed in [100, 110] {
        let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id = encode($1,'hex')::uuid")
            .bind(id(seed).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(quantity, if seed == 100 { 2 } else { 1 });
    }
    // A replay through the real owner shares the settled gate and never burns again.
    let outcome = owner
        .use_item(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: 4,
                item_fence: Some(fence),
            },
            ItemKey::Instance(id(110)),
        )
        .await;
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    assert_eq!(harness.count("game_item_use_records").await?, 2);
    if current_potion.is_some() {
        let empty: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i284' AND quantity=1 AND lifecycle=1")
            .fetch_one(&harness.pool).await?;
        assert_eq!(
            empty, 1,
            "current mana variants return the donor's large empty flask exactly once"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }
    if potion_read_budget.is_some() {
        let remaining: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(110).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(remaining, 1, "replay must keep the first potion debit");
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }
    // Equipped food is served first, without touching the closed bag. A reserved
    // equipment match is skipped, then a reserved nested source is skipped as well.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,2,1,encode($5,'hex')::uuid)")
        .bind(id(120).as_slice()).bind(id(42).as_slice()).bind(food_key).bind(index.revision(food_key).expect("food revision")).bind(id(121).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,1,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(120).as_slice()).bind(id(42).as_slice()).bind(id(122).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let command = |command_id| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence),
    };
    // The first serving must be digested, or a second long one exceeds the food cap.
    let serving_seconds = food_override
        .map(|(_, seconds)| u64::try_from(seconds))
        .transpose()?
        .unwrap_or_default();
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(serving_seconds))
        .expect("clock");
    assert_eq!(
        owner
            .use_item_by_definition(actor, command(5), food_index)
            .await
            .disposition,
        UseDisposition::Committed
    );
    assert_eq!(harness.count("game_item_use_records").await?, 3);
    for (seed, left) in [(100, 2_i64), (120, 1)] {
        let quantity: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_item_instances WHERE item_instance_id = encode($1,'hex')::uuid",
        )
        .bind(id(seed).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(quantity, left, "food {seed}");
    }
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .item_uses
            .gate(&runtime, actor, session)
            .expect("gate")
            .unspendable
            .push(id(120));
    }
    // Let both servings expire before the independent reserved-item test.
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(120 + 2 * serving_seconds))
        .expect("clock");
    assert_eq!(
        owner
            .use_item_by_definition(actor, command(6), food_index)
            .await
            .disposition,
        UseDisposition::Committed
    );
    assert_eq!(harness.count("game_item_use_records").await?, 4);
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .item_uses
            .gate(&runtime, actor, session)
            .expect("gate")
            .unspendable
            .push(id(100));
    }
    assert_eq!(
        owner
            .use_item_by_definition(actor, command(7), food_index)
            .await
            .disposition,
        UseDisposition::NothingToUse
    );
    assert_eq!(harness.count("game_item_use_records").await?, 4);
    match drink_case {
        Some(DrinkCase::Conditions) => {
            test_drink_conditions(&mut owner, &harness, actor, command, index).await?;
        }
        Some(DrinkCase::DawnportPoison) => {
            verify_dawnport_poison(&owner, &harness, actor, command, index).await?;
        }
        Some(
            DrinkCase::LivePoison
            | DrinkCase::LateDrink
            | DrinkCase::LateWealthDuplex
            | DrinkCase::ReceiptKey { .. }
            | DrinkCase::LostReceipt { .. }
            | DrinkCase::FromMemory,
        ) => {
            unreachable!("these cases use the fresh actor fixture")
        }
        None => drink_from_a_vial(&mut owner, &harness, actor, command, index).await?,
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

fn wire_results(output: &[u8]) -> TestResult<Vec<(u64, CommandStatus, Vec<u8>)>> {
    let mut cursor = 0;
    let mut results = Vec::new();
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let frame =
            crate::foundation::decode_wire_envelope(&output[cursor + 4..cursor + 4 + length])?;
        if frame.message_type() == crate::foundation::MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
            results.push((result.command_id, result.status, result.payload.to_vec()));
        }
        cursor += 4 + length;
    }
    Ok(results)
}

async fn seed_consumable(
    harness: &Harness,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    seed: u8,
    key: &str,
    subtype: Option<i16>,
) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
        .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(index.revision(key).expect("vial revision")).bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
        .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(i64::from(seed)).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
    if let Some(subtype) = subtype {
        sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid)")
        .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(subtype).bind(id(seed + 3).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn verify_late_consumable(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: AdmittedSession,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    case: DrinkCase,
) -> TestResult {
    let (drink, replay, lose_receipt) = match case {
        DrinkCase::LostReceipt { drink } => (drink, true, true),
        DrinkCase::ReceiptKey { drink } => (drink, false, false),
        _ => (matches!(case, DrinkCase::LateDrink), true, false),
    };
    let (key, subtype, table) = if drink {
        (
            "oteryn:item.tibia.i2874",
            Some(3),
            "game_item_fluid_transitions",
        )
    } else {
        (
            crate::durability::item_use::concoction::WEALTH_DUPLEX_KEY,
            None,
            "game_character_concoction_effects",
        )
    };
    seed_consumable(harness, index, 140, key, subtype).await?;
    let actor = admitted.runtime_actor.ok_or("wire actor")?;
    let command = UseCommand {
        command_id: 1,
        item_fence: admitted.item_fence,
        game_session_id: admitted.game_session_id,
    };
    use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};
    let definition = index
        .definition_ref("Item", key, index.revision(key).ok_or("item revision")?)
        .ok_or("wire definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let payload = if replay {
        payload
    } else {
        let (&tag, rest) = payload.split_first().ok_or("USE tag")?;
        [&[tag | 0x80, 0], rest].concat()
    };
    STALL_NEXT_CONSUMABLE_ACK.set(true);
    let cases = [(1, &payload), (1, &payload)];
    FAIL_NEXT_CONSUMABLE_LOOKUP.set(lose_receipt);
    let (mut retained, output) = wire_dispatch::exchange_retained(
        owner,
        admitted,
        cases
            .into_iter()
            .take(if replay && !lose_receipt { 2 } else { 1 }),
    )
    .await?;
    let mut results = wire_results(&output)?;
    if lose_receipt {
        assert!(
            results.is_empty(),
            "an unresolved issued USE has no terminal result"
        );
        let ingress = &owner.states.command_ingress;
        let (original, wire, _) = ingress
            .pending_use_receipt(command.game_session_id, command.item_fence)
            .flatten()
            .ok_or("retain the original writes")?;
        assert_eq!(original.command_id().get(), 1);
        assert_eq!(wire, payload);
        owner
            .recover_pending_use_receipt(&retained)
            .await
            .ok_or("recover exact receipt")?;
        ingress
            .recover_trade_continuity(&mut retained)
            .ok_or("restore continuity")?;
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            owner.finish_resumed_drink(&runtime, &mut states, actor, command.game_session_id);
        }
        let output = wire_dispatch::exchange_commands(owner, retained, [(1, &payload)]).await?;
        results = wire_results(&output)?;
    }
    assert_eq!(
        harness.count(table).await?,
        1,
        "the original transaction committed"
    );
    let committed =
        oteryn_protocol_oteryn::world_object::encode_use_result(UseDisposition::Committed)
            .map_err(debug)?;
    let expected = if lose_receipt {
        vec![(1, CommandStatus::DuplicateReplay, committed)]
    } else if replay {
        vec![
            (1, CommandStatus::Accepted, committed.clone()),
            (1, CommandStatus::DuplicateReplay, committed),
        ]
    } else {
        vec![(1, CommandStatus::Accepted, committed)]
    };
    assert_eq!(
        results, expected,
        "the production ledger must replay the proven result"
    );
    if !replay {
        verify_consumable_receipt_key(owner, harness, admitted, 1, &payload, table).await?;
    }
    assert_eq!(harness.count(table).await?, 1);
    if drink {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, command.game_session_id)
            .ok_or("player state")?;
        assert!(state.owned_conditions().has_status(
            crate::domain::condition::StatusKind::Drunk,
            owner.owner_now().get()
        ));
    }
    Ok(())
}

async fn verify_live_poison(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    command: UseCommand,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    use crate::domain::condition::{ConflictKey, DotElement};
    use oteryn_gameplay_foundation::foundation::condition::TickFacts;
    use oteryn_simulation_determinism::SemanticTimeMicros;

    let session = command.game_session_id;
    let vial = "oteryn:item.tibia.i2874";
    seed_consumable(harness, index, 140, vial, Some(6)).await?;
    let health = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("player state")?;
        let missing = state.vitals().max_health - state.vitals().health;
        let _ = state;
        states.apply_health_gain(&runtime, actor, session, missing.into());
        states
            .get(&runtime, actor, session)
            .ok_or("player state")?
            .vitals()
            .health
    };
    assert!(health > 10);
    assert_eq!(
        owner
            .use_item(actor, command, ItemKey::Instance(id(140)))
            .await
            .disposition,
        UseDisposition::Committed
    );
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let poison = states
        .get(&runtime, actor, session)
        .ok_or("player state")?
        .owned_conditions()
        .get(ConflictKey::Element(DotElement::Poison))
        .ok_or("poison")?;
    let first_at =
        SemanticTimeMicros::from_micros((poison.started_at() + 4_000_000).div_ceil(1_000) * 1_000);
    let facts = TickFacts::default();
    let before = states.get(&runtime, actor, session).ok_or("player state")?;
    let preview = crate::spell::actor_conditions::stage_source_owner_cycle(
        before,
        first_at,
        Some(facts),
        None,
    )
    .map_err(debug)?
    .ok_or("first poison occurrence is due")?;
    assert!(preview.combat_ticks.iter().any(|tick| {
        matches!(
            tick.kind,
            oteryn_gameplay_foundation::foundation::condition::TickKind::Damage {
                element: DotElement::Poison,
                amount: 5,
                refused: false,
            }
        )
    }));
    let tick = states
        .tick_current_creature_field_damage(&mut runtime, actor, session, first_at, facts, None)
        .flatten()
        .ok_or("the live periodic owner refused the due poison occurrence")?;
    assert_eq!(tick.1.health, health - 5);
    assert_eq!(
        states
            .get(&runtime, actor, session)
            .ok_or("player state")?
            .vitals()
            .health,
        health - 5,
        "the live periodic owner applies the first poison tick"
    );
    Ok(())
}

async fn verify_dawnport_poison(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    command: impl Fn(u64) -> UseCommand,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    use crate::domain::condition::{ConflictKey, DotElement};
    let vial = "oteryn:item.tibia.i2874";
    for (seed, number, health) in [(140, 30, 10), (144, 31, 17)] {
        seed_consumable(harness, index, seed, vial, Some(6)).await?;
        let command = command(number);
        let session = command.game_session_id;
        if number == 30 {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_home_towns(character_id,town_id) VALUES(encode($1,'hex')::uuid,2)")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("player state")?;
            let present = state.vitals().health;
            if present > health {
                let (next, _) = state
                    .after_creature_damage(present - health)
                    .ok_or("fixture health damage")?;
                assert!(states.commit(&runtime, actor, session, next));
            } else {
                states.apply_health_gain(&runtime, actor, session, u64::from(health - present));
            }
        }
        assert_eq!(
            owner
                .use_item(actor, command, ItemKey::Instance(id(seed)))
                .await
                .disposition,
            UseDisposition::Committed
        );
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, session)
            .ok_or("player state after Dawnport drink")?;
        let schedule = state
            .owned_conditions()
            .get(ConflictKey::Element(DotElement::Poison))
            .and_then(|c| c.definition().source_damage_schedule());
        if health == 10 {
            assert!(
                schedule.is_none(),
                "drinking at the Dawnport floor applies no poison"
            );
        } else {
            assert!(
                matches!(
                    schedule,
                    Some(DamageSchedule::Decreasing {
                        minimum: 7,
                        maximum: 7,
                        initial: Some(2),
                        interval_ms: 4_000,
                        delayed: true,
                    })
                ),
                "Dawnport poison at 17 HP can drain at most 7 HP"
            );
        }
    }
    Ok(())
}

/// I10a: a carried vial of mana fluid (Crystal `fluids.lua`, sub-type 7) is drunk through the
/// real use path: the container stays, its fluid is gone, and an empty vial is `NothingToUse`.
async fn drink_from_a_vial(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    command: impl Fn(u64) -> UseCommand,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    let vial = "oteryn:item.tibia.i2874";
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
        .bind(id(130).as_slice()).bind(id(42).as_slice()).bind(vial).bind(index.revision(vial).expect("vial revision")).bind(id(131).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,encode($5,'hex')::uuid)")
        .bind(id(130).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(132).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,7,encode($3,'hex')::uuid)")
        .bind(id(130).as_slice()).bind(id(42).as_slice()).bind(id(133).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let drink = |command_id| owner.use_item(actor, command(command_id), ItemKey::Instance(id(130)));
    let session = command(8).game_session_id;
    let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1);
    owner.states.chat.admit(session, "Drinker", now);
    assert_eq!(drink(8).await.disposition, UseDisposition::Committed);
    let said = owner.states.chat.drain(session);
    assert!(
        matches!(
            said.as_slice(),
            [oteryn_protocol_oteryn::chat::ChatLine::Local { text, .. }] if text == "Gulp."
        ),
        "a vial of oil: {said:?}"
    );
    assert_eq!(harness.count("game_item_fluid_states").await?, 0);
    assert_eq!(harness.count("game_item_fluid_transitions").await?, 1);
    let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1")
        .bind(id(130).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(quantity, 1);
    // A replay of the drink returns its result; the empty vial has nothing to drink.
    assert_eq!(drink(8).await.disposition, UseDisposition::Committed);
    assert_eq!(drink(9).await.disposition, UseDisposition::NothingToUse);
    assert!(owner.states.chat.drain(session).is_empty());
    assert_eq!(harness.count("game_item_fluid_transitions").await?, 1);
    // A second vial of life fluid (`fluids.lua` sub-type 10) pours into the empty one in one
    // command; the emptied one then fills back from it (`fluids.lua:39-48`).
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
        .bind(id(134).as_slice()).bind(id(42).as_slice()).bind(vial).bind(index.revision(vial).expect("vial revision")).bind(id(135).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,3,encode($5,'hex')::uuid)")
        .bind(id(134).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(136).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,10,encode($3,'hex')::uuid)")
        .bind(id(134).as_slice()).bind(id(42).as_slice()).bind(id(137).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let fluid_of = async |seed: u8| -> TestResult<Option<i16>> {
        Ok(sqlx::query_scalar("SELECT fluid_subtype FROM game_item_fluid_states WHERE item_instance_id = encode($1,'hex')::uuid")
            .bind(id(seed).as_slice()).fetch_optional(&harness.pool).await?)
    };
    // Advance from the serving-specific clock so the pours get a fresh rate window.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .expect("clock");
    let owner = &*owner;
    let pour = |command_id, source, target| {
        owner.pour_fluid(
            actor,
            command(command_id),
            ItemKey::Instance(id(source)),
            ItemKey::Instance(id(target)),
        )
    };
    let poured = pour(10, 134, 130).await.map(|outcome| outcome.disposition);
    assert_eq!(poured, Some(UseDisposition::Committed));
    assert_eq!(
        (fluid_of(130).await?, fluid_of(134).await?),
        (Some(10), None)
    );
    // GAP-SV2/I10 re-verification: a full destination must never be overwritten
    // or spill the source. Empty-source filling below remains a separate action.
    // Owner-accepted difference: Crystal 201189f fluids.lua:70-81 spills it.
    let full_vessel_started = std::time::Instant::now();
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,encode($3,'hex')::uuid)")
        .bind(id(134).as_slice()).bind(id(42).as_slice()).bind(id(137).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let transitions = harness.count("game_item_fluid_transitions").await?;
    for (command, source, target) in [(20, 134, 130), (21, 130, 134)] {
        assert_eq!(
            pour(command, source, target)
                .await
                .map(|outcome| outcome.disposition),
            Some(UseDisposition::Rejected)
        );
        assert_eq!(
            (fluid_of(130).await?, fluid_of(134).await?),
            (Some(10), Some(1))
        );
        assert_eq!(
            harness.count("game_item_fluid_transitions").await?,
            transitions
        );
    }
    eprintln!(
        "GAP-SV2/I10 PostgreSQL: two full-vessel refusals preserved both fluids and transition history in {:?}",
        full_vessel_started.elapsed()
    );
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_item_fluid_states WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(134).as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let filled = pour(11, 134, 130).await.map(|outcome| outcome.disposition);
    assert_eq!(filled, Some(UseDisposition::Committed));
    assert_eq!(
        (fluid_of(130).await?, fluid_of(134).await?),
        (None, Some(10))
    );
    assert_eq!(harness.count("game_item_fluid_transitions").await?, 5);
    // The backpack is no fluid container, so another owner may take that use.
    assert!(pour(12, 134, 70).await.is_none());
    Ok(())
}

async fn test_drink_conditions(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    command: impl Fn(u64) -> UseCommand,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    let vial = "oteryn:item.tibia.i2874";
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(1))
        .ok_or("drink clock")?;
    // Crystal fluids.lua: beer installs the donor's 60-second drunk condition, poison installs
    // its delayed 5/50..120/4000 condition, and water installs neither.
    for (seed, subtype, command_id) in [(140_u8, 1_i16, 30_u64), (144, 3, 31), (148, 6, 32)] {
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(vial).bind(index.revision(vial).expect("vial revision")).bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(i64::from(seed)).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(subtype).bind(id(seed + 3).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        assert_eq!(
            owner
                .use_item(actor, command(command_id), ItemKey::Instance(id(seed)))
                .await
                .disposition,
            UseDisposition::Committed
        );
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .read_owned_player_state_test_snapshot(
                &runtime,
                actor,
                command(command_id).game_session_id,
            )
            .ok_or("player state after fluid drink")?;
        let conditions = state.owned_conditions();
        match subtype {
            3 => {
                let drunk = conditions
                    .get(crate::domain::condition::ConflictKey::Status(
                        crate::domain::condition::StatusKind::Drunk,
                    ))
                    .ok_or("beer drunk condition")?;
                assert_eq!(
                    drunk.remaining_duration_ms(drunk.started_at()),
                    Some(60_000)
                );
            }
            6 => {
                let poison = conditions
                    .get(crate::domain::condition::ConflictKey::Element(
                        crate::domain::condition::DotElement::Poison,
                    ))
                    .ok_or("fluid poison condition")?;
                use oteryn_gameplay_foundation::foundation::condition::{
                    DamageSchedule, TickFacts, TickKind,
                };
                assert!((50..=120).contains(&poison.remaining_total()));
                assert_eq!(
                    poison.definition().source_damage_schedule(),
                    Some(&DamageSchedule::Decreasing {
                        delayed: true,
                        minimum: 50,
                        maximum: 120,
                        initial: Some(5),
                        interval_ms: 4_000,
                    })
                );
                let first_tick = poison.started_at() + 4_000_000;
                let mut schedule = conditions.clone();
                // The food fixture has overdue regeneration which uses the shared tick budget.
                schedule.dispel_key(crate::domain::condition::ConflictKey::FoodRegeneration);
                assert!(
                    !schedule
                        .take_due(first_tick - 1, TickFacts::default())
                        .iter()
                        .any(|tick| matches!(tick.kind, TickKind::Damage { .. }))
                );
                assert!(
                    schedule
                        .take_due(first_tick, TickFacts::default())
                        .iter()
                        .any(|tick| tick.kind
                            == TickKind::Damage {
                                element: crate::domain::condition::DotElement::Poison,
                                amount: 5,
                                refused: false,
                            })
                );
            }
            1 => {
                assert!(
                    conditions
                        .get(crate::domain::condition::ConflictKey::Status(
                            crate::domain::condition::StatusKind::Drunk,
                        ))
                        .is_none(),
                    "water does not make the actor drunk"
                );
                assert!(
                    conditions
                        .get(crate::domain::condition::ConflictKey::Element(
                            crate::domain::condition::DotElement::Poison,
                        ))
                        .is_none(),
                    "water does not poison the actor"
                );
            }
            _ => return Err("unexpected fluid fixture".into()),
        }
    }
    eprintln!("POSTGRES_CASE_COMPLETED fluid conditions for water, beer and poison");
    Ok(())
}

#[test]
fn srx1_current_mana_potion_variants_wire_replay_postgres() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            postgres_fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(async {
                    for item in [53162, 53163, 53164] {
                        let started = std::time::Instant::now();
                        scenario(admin.clone(), None, true, Some(item), false, None, None).await?;
                        eprintln!(
                            "SRX1_PG current_potion={item} wire/replay/flask elapsed={:?}",
                            started.elapsed()
                        );
                    }
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "current potion test panicked")?
        .map_err(Into::into)
}

pub(crate) fn run_crystal_ordinary_food_wire(admin: String, id: u32, seconds: i32) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            postgres_fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(scenario(
                    admin,
                    None,
                    true,
                    None,
                    false,
                    Some((id, seconds)),
                    None,
                ))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Crystal food dispatch panicked")?
        .map_err(Into::into)
}

async fn verify_consumable_receipt_key(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    table: &str,
) -> TestResult {
    use crate::durability::command_replay::CommandReceipt;
    use oteryn_protocol_oteryn::{ClientCommandView, world_object::COMMAND_TYPE_USE_INTENT};

    let command = ClientCommandView {
        command_id,
        command_type: COMMAND_TYPE_USE_INTENT,
        payload,
    };
    assert!(
        matches!(
            owner.replay_or_fence(admitted, command).await?,
            Some(CommandReceipt::Committed)
        ),
        "the original command must replay through the production authority"
    );
    let mut stale = admitted;
    stale
        .item_fence
        .as_mut()
        .ok_or("item fence")?
        .character_lease_generation += 1;
    assert!(matches!(
        owner.replay_or_fence(stale, command).await?,
        Some(CommandReceipt::Stale)
    ));
    let intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
        admitted.continuity.selected_capabilities.as_slice(),
        payload,
    )
    .map_err(debug)?;
    let changed_wire =
        oteryn_protocol_oteryn::world_object::encode_item_use_intent(&intent).map_err(debug)?;
    assert_ne!(payload, changed_wire);
    assert!(matches!(
        owner
            .replay_or_fence(
                admitted,
                ClientCommandView {
                    payload: &changed_wire,
                    ..command
                }
            )
            .await?,
        Some(CommandReceipt::Stale)
    ));
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let clear_fence = match table {
        "game_item_fluid_transitions" => {
            "UPDATE game_item_fluid_transitions SET original_fence=NULL"
        }
        "game_character_concoction_effects" => {
            "UPDATE game_character_concoction_effects SET original_fence=NULL"
        }
        _ => return Err("unexpected consumable receipt table".into()),
    };
    assert_eq!(
        sqlx::query(clear_fence)
            .execute(&mut *tx)
            .await?
            .rows_affected(),
        1
    );
    tx.commit().await?;
    assert!(
        matches!(
            owner.replay_or_fence(admitted, command).await?,
            Some(CommandReceipt::Stale)
        ),
        "a NULL original fence is a duplicate guard"
    );
    Ok(())
}
