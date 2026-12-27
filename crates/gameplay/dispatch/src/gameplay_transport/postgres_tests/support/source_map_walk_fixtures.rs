//! One admitted player on a real region of the World source, with the whole quest catalogue.
//!
//! A case names the box of tiles that it needs. Every USE and STEP goes through the ordinary
//! wire; only the walk between far tiles is shortened with [`Walk::stand`].
#![allow(
    dead_code,
    reason = "each PostgreSQL shard mounts only a part of the cases that walk here"
)]
use super::fixture::{Harness, debug, id};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::{num::NonZeroU64, sync::Arc};

pub(super) const fn tile(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

/// The tiles that a case loads, and where its player enters. All lie in one map region.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub(super) from: TilePos,
    pub(super) to: TilePos,
    pub(super) start: TilePos,
}

pub(super) type Case =
    for<'x> fn(
        &'x mut Walk<'_, '_, '_, '_>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'x>>;

pub(super) struct Walk<'a, 'b, 'c, 'd> {
    pub(super) h: &'a Harness,
    pub(super) owner: &'a mut ComposedFreshAdmission<'b, 'c, 'd>,
    pub(super) admitted: &'a mut AdmittedSession,
    given: u64,
}

fn local(at: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

/// Runs the case, or nothing where the lane has no PostgreSQL.
pub(super) fn walk(name: &'static str, place: Place, case: Case) -> TestResult {
    run_walk(name, place, case, false)
}

pub(super) fn walk_premium(name: &'static str, place: Place, case: Case) -> TestResult {
    run_walk(name, place, case, true)
}

fn run_walk(name: &'static str, place: Place, case: Case, premium: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        super::fixture::run(async |admin| scenario(admin, place, case, premium).await)
    })
}

async fn scenario(admin: String, place: Place, case: Case, premium: bool) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "source_map_walk", false, false).await?;
    let fresh = prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, content_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("native generation")?;
    let native = generation.native_gameplay().ok_or("native items")?;
    let world =
        super::source_world_crop::compiled_region(place.from, place.to, place.start, native)?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let start = local(place.start);
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        // The player, a spare one, and the creatures that a case places.
        8,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.admitted.runtime_actor = Some(deps.actor);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    let coordinator = if premium {
        Some(super::qengine_endgame_stories_fixtures::current_premium(&h).await?)
    } else {
        None
    };
    let mut owner = deps.owner(&h, &authority);
    if let Some(coordinator) = &coordinator {
        owner.premium_coordinator = Some(coordinator);
        owner.admit_premium(id(40), admitted.game_session_id);
    }
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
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
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Walker", owner.owner_now());
    let result = case(&mut Walk {
        h: &h,
        owner: &mut owner,
        admitted: &mut admitted,
        given: 700,
    })
    .await;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    result
}

impl Walk<'_, '_, '_, '_> {
    fn next(&self) -> u64 {
        self.admitted.continuity.next_command_id
    }

    pub(super) fn pass(&mut self, seconds: u64) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(seconds))
            .ok_or("clock")?;
        Ok(())
    }

    /// Moves the player without a walk, through the fenced movement owner.
    pub(super) async fn stand(&self, at: TilePos) -> TestResult {
        let map = self.owner.bundle_map().ok_or("map")?;
        let mut runtime = self.owner.runtime.lock().await;
        let actor = self.admitted.runtime_actor.ok_or("actor")?;
        let expected = runtime.read_actor_position(actor).map_err(debug)?;
        if expected.position() == local(at) {
            return Ok(());
        }
        let doors = crate::map::floor::BundleDoors(map.facts.doors());
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &self.owner.movement_cells,
            actor,
            self.admitted.game_session_id,
            expected,
            local(at),
            false,
            &doors,
        )
        .map_err(debug)?;
        runtime.commit_source_step(proof).map_err(debug)?;
        Ok(())
    }

    pub(super) async fn is_at(&self, at: TilePos) -> TestResult<bool> {
        let actor = self.admitted.runtime_actor.ok_or("actor")?;
        let runtime = self.owner.runtime.lock().await;
        Ok(runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position()
            == local(at))
    }

    pub(super) async fn step(&mut self, direction: StepDirection) -> TestResult {
        let command = self.next();
        step(self.owner, self.admitted, command, direction).await
    }

    pub(super) async fn use_object(
        &mut self,
        at: TilePos,
        ordinal: u8,
    ) -> TestResult<UseDisposition> {
        let target = object_target(self.owner, at, ordinal)?;
        let command = self.next();
        use_target(self.owner, self.admitted, command, &target).await
    }

    /// Puts one item into the player's backpack.
    pub(super) async fn give(&mut self, item: &str, at: TilePos) -> TestResult {
        let fence = self
            .owner
            .current_quest_fence(self.admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        self.given += 1;
        super::quest_world_callbacks_fixtures::input_item(
            self.owner,
            fence.item_fence(),
            &Offering {
                position: Position {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
                item: item.into(),
                count: 1,
            },
            self.given,
            true,
        )
        .await
    }

    /// The carried item, chosen from the inventory, used on an object of the map.
    pub(super) async fn use_tool(
        &mut self,
        item: &str,
        at: TilePos,
        ordinal: u8,
    ) -> TestResult<UseDisposition> {
        Ok(self.use_tool_command(item, at, ordinal).await?.0)
    }

    pub(super) async fn use_tool_command(
        &mut self,
        item: &str,
        at: TilePos,
        ordinal: u8,
    ) -> TestResult<(UseDisposition, Vec<u8>)> {
        self.pass(2)?;
        let reference = self
            .owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .and_then(|native| native.item_index())
            .and_then(|items| items.definition_ref("Item", item, "definition-r1"))
            .ok_or("carried tool")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(
                self.owner, at, ordinal,
            )?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let (next, result, actual) = super::rust_lottery_fixtures::exchange_latest_source(
            self.owner,
            *self.admitted,
            self.next(),
            &payload,
            Some(reference),
        )
        .await?;
        *self.admitted = next;
        Ok((result, actual))
    }

    /// The appearance that the object of the map file shows now.
    pub(super) fn shows(&self, at: TilePos, ordinal: u8) -> Option<u16> {
        let map = self.owner.bundle_map()?;
        let base = map.overlay.base().tile(at.x, at.y, at.floor)?;
        let (id, _) = base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(ordinal))?;
        Some(map.facts.base_entry(at, ordinal, *id)?.appearance_id)
    }

    pub(super) async fn track(&self, key: &str) -> TestResult<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
        )
        .bind(id(41).as_slice())
        .bind(key)
        .fetch_optional(&self.h.pool)
        .await?)
    }

    /// What the player did before the case begins. One call for each case.
    pub(super) async fn remember(&self, tracks: &[(&str, i64)]) -> TestResult {
        let tracks: Vec<(String, i64)> = tracks
            .iter()
            .map(|(track, value)| ((*track).to_owned(), *value))
            .collect();
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            self.h,
            self.owner,
            self.admitted,
            &tracks,
            199,
        )
        .await?;
        // A row for the rest is chosen by the copy that the session keeps.
        self.owner
            .refresh_quest_session(self.admitted.game_session_id, false)
            .await;
        Ok(())
    }

    /// The private lines that the player got since the last call.
    pub(super) fn lines(&self) -> Vec<String> {
        self.owner
            .states
            .chat
            .drain(self.admitted.game_session_id)
            .into_iter()
            .filter_map(|line| match line {
                oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }
}
