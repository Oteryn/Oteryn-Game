//! Fresh admissions and durable completion checks for unlisted source-chest quests.
use super::fixture::{Harness, debug, id, run};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition, quest_log::QuestLogLines,
};
use crate::map::{boot::BundleWorld, overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::{
    logout::LogoutResult,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::StepDirection,
};
use std::{sync::Arc, time::Duration};

pub(super) const fn cell(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

fn position(at: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

pub(super) struct Route {
    pub name: &'static str,
    pub quest: &'static str,
    pub claim: &'static str,
    pub reward: (&'static str, i64),
    pub bounds: [TilePos; 2],
    pub start: TilePos,
    pub ground_loot: &'static [(&'static str, i64)],
    pub level: Option<u32>,
    pub tools: &'static [(&'static str, i64)],
}

pub(super) struct Journey<'a, 'f, 's> {
    pub h: &'a Harness,
    pub owner: ComposedFreshAdmission<'a, 'f, 's>,
    pub admitted: AdmittedSession,
    pub world: &'a BundleWorld,
    deps: &'a Dependencies,
    route: Route,
    journal_index: Option<usize>,
}

pub(super) fn run_journey(
    route: Route,
    play: impl AsyncFnOnce(&mut Journey<'_, '_, '_>) -> TestResult,
) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, route.name, false, false).await?;
        let version: String = sqlx::query_scalar("SHOW server_version")
            .fetch_one(&h.pool)
            .await?;
        println!(
            "POSTGRES_CASE_STARTED {}_full_journey version={version}",
            route.name
        );
        let result = scenario(&h, route, play).await;
        h.cleanup().await?;
        result
    })
}

async fn scenario(
    h: &Harness,
    route: Route,
    play: impl AsyncFnOnce(&mut Journey<'_, '_, '_>) -> TestResult,
) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let [min, max] = route.bounds;
    let world = super::source_world_crop::compiled_regions(min, max, route.start, native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = position(route.start);
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    let session = deps.admitted.game_session_id;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let quests = log.active().quests();
    let journal_index = quests.iter().position(|quest| quest.key == route.quest);
    assert!(journal_index.is_none_or(|i| !quests[i].shown_in_quest_log));

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 16, 18])
            .ok_or("journey capabilities")?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(deps.actor, session, current.current_character_lease())
        .map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "current fence")?
        .ok_or("admitted character")?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    if route.tools.is_empty() {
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
    } else {
        // These tools are carried entry equipment. The reward is minted only by USE.
        super::item_look_fixtures::seed_main_backpack(h, route.tools).await?;
    }
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    if let Some(level) = route.level {
        use crate::gameplay_transport::spell_character_facts::{
            CastFactsLoad, load_character_cast_facts,
        };
        super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, level)
            .await?;
        let facts = match load_character_cast_facts(&h.root, &authority, fence.character_id).await {
            CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
            CastFactsLoad::Unavailable => return Err("entry-level cast facts unavailable".into()),
        };
        assert_eq!(facts.level, level);
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                deps.actor,
                session,
                facts,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("entry-level vitals")?;
    } else {
        deps.initialize(&owner).await;
    }
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    let mut journey = Journey {
        h,
        owner,
        admitted,
        world: &world,
        deps: &deps,
        route,
        journal_index,
    };
    journey.assert_at(journey.route.start).await?;
    journey.checkpoint(false).await?;
    play(&mut journey).await?;
    println!(
        "POSTGRES_CASE_COMPLETED {}_full_journey",
        journey.route.name
    );
    Ok(())
}

impl<'a, 'f, 's> Journey<'a, 'f, 's> {
    pub async fn assert_at(&self, at: TilePos) -> TestResult {
        let actor = self.admitted.runtime_actor.ok_or("journey actor")?;
        assert_eq!(
            super::full_world_support::position(&self.owner, actor).await?,
            position(at)
        );
        Ok(())
    }

    pub async fn walk(&mut self, steps: &[StepDirection]) -> TestResult {
        for &direction in steps {
            super::annihilator_route_fixtures::step(&mut self.owner, &mut self.admitted, direction)
                .await?;
        }
        Ok(())
    }

    pub fn target(&self, at: TilePos, ordinal: u8) -> TestResult<WorldObjectTarget> {
        let key = crate::map::view::placement_key(at, ordinal).ok_or("source placement")?;
        let mut placement = self.world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        Ok(WorldObjectTarget {
            placement,
            expected_revision: self.world.facts().object_revision(key),
        })
    }

    pub async fn use_at(
        &mut self,
        at: TilePos,
        ordinal: u8,
        expected: UseDisposition,
    ) -> TestResult {
        let target = self.target(at, ordinal)?;
        let result = super::annihilator_route_fixtures::use_target(
            &mut self.owner,
            &mut self.admitted,
            &target,
        )
        .await?;
        assert_eq!(result, expected, "USE at {at:?}");
        Ok(())
    }

    pub fn expect_tools(&mut self, tools: &'static [(&'static str, i64)]) {
        self.route.tools = tools;
    }

    pub async fn checkpoint(&mut self, completed: bool) -> TestResult {
        tokio::time::timeout(Duration::from_secs(2), async {
            let mut poll = tokio::time::interval(Duration::from_millis(10));
            loop {
                let mut queries = self.admitted.continuity.quest_log.queries;
                if queries.admit(tokio::time::Instant::now()) {
                    break;
                }
                poll.tick().await;
            }
        })
        .await?;
        let command = self.admitted.continuity.next_command_id;
        let payload = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
        let reply = super::quest_world_callbacks_fixtures::wire(
            &self.owner,
            &mut self.admitted,
            command,
            COMMAND_TYPE_QUEST_LOG_QUERY,
            payload,
        )
        .await?;
        let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view
        else {
            return Err("quest log list missing".into());
        };
        // The source has no journal line. The character's consumed claim is its completion.
        assert!(
            entries
                .iter()
                .all(|entry| Some(entry.quest_index as usize) != self.journal_index)
        );
        let character = id(41);
        let claims: Vec<String> = sqlx::query_scalar(
            "SELECT claim_production_key FROM game_reward_claims
             WHERE character_id = encode($1,'hex')::uuid ORDER BY claim_production_key",
        )
        .bind(character.as_slice())
        .fetch_all(&self.h.pool)
        .await?;
        let mut expected_items: Vec<_> = self
            .route
            .tools
            .iter()
            .map(|&(key, quantity)| (key.to_owned(), quantity))
            .collect();
        if completed {
            assert_eq!(claims, [self.route.claim]);
            expected_items.push((self.route.reward.0.to_owned(), self.route.reward.1));
            expected_items.extend(
                self.route
                    .ground_loot
                    .iter()
                    .map(|&(key, quantity)| (key.to_owned(), quantity)),
            );
        } else {
            assert!(claims.is_empty());
        }
        expected_items.sort_unstable();
        let inventory: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity::bigint FROM game_item_container_entries e
             JOIN game_item_instances i USING (item_instance_id)
             WHERE e.character_id = encode($1,'hex')::uuid AND i.lifecycle = 1
             ORDER BY i.definition_production_key, i.quantity",
        ).bind(character.as_slice()).fetch_all(&self.h.pool).await?;
        assert_eq!(inventory, expected_items);
        Ok(())
    }

    pub async fn reconnect(&mut self) -> TestResult {
        let old = self.admitted;
        let previous = old.item_fence.ok_or("initial item fence")?;
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(120))
            .ok_or("logout clock")?;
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
            .map_err(|()| "successor fence")?
            .ok_or("successor admission")?;
        assert_eq!(fence.character_id, previous.character_id);
        assert_eq!(
            fence.character_lease_generation,
            previous.character_lease_generation + 1
        );
        let decided = self
            .owner
            .read_admission_position(fence)
            .await
            .map_err(|()| "successor position")?;
        assert!(matches!(decided, AdmissionPosition::Stored(_)));
        let actor = {
            let mut runtime = self.owner.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, session, current.current_character_lease())
                .map_err(debug)?;
            self.owner
                .initialize_admitted_position(&mut runtime, actor, session, &decided)
                .await
                .map_err(debug)?;
            actor
        };
        assert!(self.owner.track_restored(session, actor, &decided, fence));
        self.admitted = AdmittedSession {
            game_session_id: session,
            runtime_actor: Some(actor),
            controller: Some(ControllerBinding {
                transport: current.current_transport().ok_or("successor transport")?,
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
        self.owner
            .admit_progression_session(&mut self.admitted)
            .await;
        self.owner.admit_quest_session(&self.admitted).await;
        self.deps
            .initialize_player(&self.owner, actor, session)
            .await;
        Ok(())
    }
}
