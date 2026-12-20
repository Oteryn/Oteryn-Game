//! MOUNTTAME PostgreSQL qualification through serve_admitted and the real composed owner.
use crate::bestiary_postgres_harness as postgres_fixture;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, ExactActorRef, GameSessionId, NodeId, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity, UseCommand,
    UseOutcome,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use postgres_fixture::{Harness, TestResult, configured_admin, debug, id, item_fence};
use std::time::Duration;
use tokio::sync::Mutex;

#[path = "mount_taming/construction.rs"]
mod construction;
#[path = "mount_taming/fixture.rs"]
mod fixture;
#[path = "mount_taming/outcomes.rs"]
mod outcomes;
#[path = "mount_taming/pairs.rs"]
mod pairs;
#[path = "mount_taming/wire.rs"]
mod wire;

#[test]
fn mount_taming_postgres_real_dispatch_outcomes_refusals_replay_and_reload() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            postgres_fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(fixture::scenario(admin, Cases::Outcomes))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "mount taming e2e panicked")?
        .map_err(Into::into)
}

struct WireOwner<'a, 'b, 'f, 's> {
    owner: &'a ComposedFreshAdmission<'b, 'f, 's>,
    ledger: bool,
    lost_ack: bool,
}
impl FreshAdmissionAuthority for WireOwner<'_, '_, '_, '_> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.ledger.then_some(&self.owner.states.command_ingress)
    }

    fn is_mount_taming_machine(&self, intent: &UseIntent) -> bool {
        self.owner.is_mount_taming_machine(intent)
    }

    async fn use_soul_war_source_items(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with_map_item.is_some() {
            return self
                .owner
                .use_soul_war_source_items(actor, command, intent, source, target)
                .await;
        }
        Ok(None)
    }

    async fn observe_visible_entities(
        &self,
        actor: ExactActorRef,
    ) -> Option<crate::gameplay_transport::world_spatial::ChannelEntities> {
        self.owner.observe_visible_entities(actor).await
    }
    async fn observe(
        &self,
        actor: ExactActorRef,
    ) -> Option<crate::gameplay_transport::world_spatial::WorldSpatialObservation> {
        self.owner.observe(actor).await
    }
    async fn admit(
        &self,
        _: crate::gameplay_transport::connection::FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, crate::gameplay_transport::connection::AdmissionRefusal> {
        Err(crate::gameplay_transport::connection::AdmissionRefusal::Unavailable)
    }
    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        let bag = self
            .owner
            .root
            .read_character_backpack(self.owner.character, item_fence().ok()?.character_id)
            .await
            .ok()?;
        let runtime = self.owner.runtime.lock().await;
        let index = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            self.owner.active_generation,
        )?;
        crate::gameplay_transport::item_view::inventory_from_backpack(bag.as_ref(), |d| {
            crate::gameplay_transport::item_ref_admission::definition_ref(index, d)
        })
    }
    async fn observe_container(
        &self,
        actor: ExactActorRef,
        fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        target: ItemKey,
    ) -> Option<crate::gameplay_transport::container_view::ContainerObservation> {
        self.owner.observe_container(actor, fence, target).await
    }
    async fn tame_mount(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
        visible: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        let outcome = self
            .owner
            .tame_mount(actor, command, intent, source, item_target, visible)
            .await?;
        if self.lost_ack
            && outcome
                .as_ref()
                .is_some_and(|result| result.disposition == UseDisposition::Committed)
        {
            return std::future::pending().await;
        }
        Ok(outcome)
    }
}

fn cosmetics() -> TestResult<Vec<u8>> {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(&manifest)
        .map_err(debug)?;
    let mut packet: serde_json::Value = serde_json::from_slice(&input.cosmetics.bytes)?;
    // Bind the unchanged production definitions to the harness's historical revision.
    // No cosmetic identity, source look, entitlement or provenance is substituted.
    packet["authoring"]["document"]["content_revision"] = "content-1".into();
    for promotion in packet["authoring"]["promotions"]
        .as_array_mut()
        .ok_or("promotions")?
    {
        if promotion["path"] == "/content_revision" {
            promotion["value"] = "content-1".into();
        }
    }
    Ok(serde_json::to_vec(&packet)?)
}

async fn runtime_role(root: &crate::durability::DurabilityRoot) -> TestResult {
    let mut connection = crate::gameplay_transport::fixture_checkout(root.checkout_ready())?;
    sqlx::query("SET ROLE oteryn_game_runtime")
        .execute(&mut *connection)
        .await?;
    assert!(matches!(
        connection
            .return_to_pool_observed_until(std::time::Instant::now() + Duration::from_secs(5))
            .await,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    ));
    Ok(())
}

fn admitted(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<AdmittedSession> {
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    let offered = [
        OfferedCapability {
            id: 6,
            requires: &[],
        },
        OfferedCapability {
            id: 4,
            requires: &[],
        },
        OfferedCapability {
            id: 14,
            requires: &[4],
        },
        OfferedCapability {
            id: 15,
            requires: &[4],
        },
        OfferedCapability {
            id: oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            requires: &[],
        },
    ];
    Ok(AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(&offered, &[4, 6, 11, 14, 15])
                .ok_or("caps")?,
            ..SessionContinuity::FRESH
        },
        item_fence: Some(item_fence()?),
    })
}

async fn spawn(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    key: &str,
    dx: i32,
) -> TestResult<(
    ExactActorRef,
    oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
)> {
    spawn_with_health(owner, actor, key, dx, Some(100)).await
}

async fn spawn_with_health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    key: &str,
    dx: i32,
    maximum_health: Option<i64>,
) -> TestResult<(
    ExactActorRef,
    oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
)> {
    let mut runtime = owner.runtime.lock().await;
    let from = runtime
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let maximum_health = match maximum_health {
        Some(maximum_health) => maximum_health,
        None => runtime.companion_policy(key).map_err(debug)?.maximum_health,
    };
    let target = runtime
        .admit_source_pinned_lab_creature(
            crate::foundation::MovementLocalPosition {
                x: from.x + dx,
                y: from.y,
                floor: from.floor,
            },
            key,
            maximum_health,
        )
        .map_err(debug)?;
    let visible = runtime.visible_entities();
    let v = visible
        .creatures
        .iter()
        .find(|c| c.actor == target)
        .ok_or("visible")?;
    Ok((
        target,
        oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
            identity: target.placement_identity(),
            generation: v.generation,
        },
    ))
}

async fn quantity(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(100).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

#[derive(Clone, Copy)]
enum Cases {
    Construction,
    Outcomes,
    CreatureRecovery,
    CreatureGrace,
    CreatureReadFailed,
    Items,
    MusicBox,
}

#[test]
fn mount_taming_postgres_construction_hotkeys_use_production_catalogue() -> TestResult {
    assert_eq!(
        crate::content::native_gameplay::mount_taming::rules()
            .iter()
            .filter(|rule| rule.target_item_key.is_some())
            .count(),
        4
    );
    run_pairs(Cases::Construction)?;
    // Ordinary item actions own the Glider recipe, including its atomic success,
    // replay and refusal. The separate S06 case exercises the key and loco.
    super::item_cosmetics_fixtures::run_stock_glider(false, false)?;
    super::item_cosmetics_fixtures::run_stock_glider(false, true)
}

#[test]
fn creature_taming_recovers_after_commit_and_receipt_read_failure_postgres() -> TestResult {
    run_pairs(Cases::CreatureRecovery)
}

#[test]
fn creature_taming_settles_the_reserved_bear_on_grace_expiry_postgres() -> TestResult {
    run_pairs(Cases::CreatureGrace)
}

#[test]
fn creature_taming_sequences_an_initial_receipt_error_postgres() -> TestResult {
    run_pairs(Cases::CreatureReadFailed)
}

#[test]
fn mount_taming_postgres_all_authored_item_pairs() -> TestResult {
    run_pairs(Cases::Items)
}

#[test]
fn mount_taming_postgres_music_box_guaranteed_pairs() -> TestResult {
    run_pairs(Cases::MusicBox)
}

fn run_pairs(cases: Cases) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            postgres_fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(fixture::scenario(admin, cases))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "mount taming e2e panicked")?
        .map_err(Into::into);
    eprintln!(
        "SRVGAP2_TAMING POSTGRES_CASE_COMPLETED duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}
