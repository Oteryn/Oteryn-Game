//! Hairycles' nine source missions. Premium, a backpack, purchased supplies and
//! travel between sites are prepared. All progress comes from TALK, USE and STEP.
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
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{self, Callback, Offering, Position},
};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::{num::NonZeroU64, path::Path, sync::Arc};

use super::classic_quests_fixtures::{install_positions, talk};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

const NPC: &str = "oteryn:npc.hairycles";
const NAME: &str = "ape_city_source_journey";
const PROPHET: &str = "oteryn:npc.the_blind_prophet";
const TRACK: &str = "oteryn:quest-progress/quest/u7_6/the_ape_city/";

#[test]
fn ape_city_source_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, move || {
        super::fixture::run(async |_| scenario(admin).await)
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

fn placement(npc: &str) -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("quest NPC placement")?;
    let cell = &placement["cell"];
    Ok(Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("NPC x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("NPC y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("NPC floor")?)?,
    })
}

struct Sites {
    contacts: [Position; 2],
    landing: TilePos,
    moss: TilePos,
    parchment: TilePos,
    rows: Vec<&'static Callback>,
}

impl Sites {
    fn load() -> TestResult<Self> {
        // The Prophet stands on the opposite side of a region boundary from his landing.
        let rules: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/dialogues/quest-rules-supplemental/ape-city.json"
        )))?;
        let landing = rules["rules"]
            .as_array()
            .ok_or("Ape City rules")?
            .iter()
            .filter(|rule| rule["npc"] == PROPHET)
            .flat_map(|rule| rule["effects"].as_array().into_iter().flatten())
            .find(|effect| effect["kind"] == "teleport")
            .ok_or("Forbidden Lands landing")?;
        let chests = super::quest_catalogue_chests_fixtures::cases()?;
        let chest = |suffix: &str| -> TestResult<TilePos> {
            let (x, y, floor) = chests
                .iter()
                .find(|c| c.claim.ends_with(suffix))
                .ok_or("Ape City chest")?
                .position;
            Ok(TilePos { x, y, floor })
        };
        Ok(Self {
            contacts: [placement(NPC)?, placement(PROPHET)?],
            landing: tile(serde_json::from_value(landing["position"].clone())?),
            moss: chest(".whisper_moss")?,
            parchment: chest(".old_parchment")?,
            rows: world_callbacks::embedded_callbacks()?
                .iter()
                .filter(|r| r.key.starts_with("oteryn:quest-callback/ape-city-"))
                .collect(),
        })
    }

    fn row(&self, suffix: &str) -> TestResult<&Callback> {
        self.rows
            .iter()
            .copied()
            .find(|r| r.key.ends_with(suffix))
            .ok_or_else(|| format!("missing {suffix}").into())
    }

    fn start(&self) -> TilePos {
        let mut p = tile(self.contacts[0]);
        p.y += 1;
        p
    }
}

fn target(row: &Callback) -> TestResult<(TilePos, u8)> {
    let native = row.selector.native.as_ref().ok_or("native placement")?;
    Ok((tile(native.position), native.ordinal))
}

fn world(
    sites: &Sites,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::bundle;
    use oteryn_world_bundle_compiler::{compile, project, source};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");

    let regions: Vec<_> = sites
        .rows
        .iter()
        .filter_map(|r| r.selector.position)
        .map(tile)
        .chain(sites.contacts.map(tile))
        .chain([sites.moss, sites.parchment, sites.landing])
        .map(|p| (p.x / 256, p.y / 256))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let project = source::project_regions(&root, &regions)?;
    let (registry, palette) = source::registry(&root, &project)?;
    let identity: bundle::Identity = serde_json::from_slice(&std::fs::read(
        root.join("content/world/pins/oteryn.identity.json"),
    )?)?;
    let mut pins = crate::map::BundlePins {
        digest: [0; 32],
        project_format_version: identity.project_format_version.clone(),
        world_schema_version: identity.world_schema_version.clone(),
        content_revision: identity.content_revision.clone(),
        production: false,
    };
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity,
            world: source::world_extent(&root)?,
            build_class: bundle::BuildClass::NonProduction,
            draft_areas: project::draft_areas(&project.index)?,
            families: &project.families,
        },
        &registry,
    )?;
    pins.digest = compiled.digest;
    let base = crate::map::load(&compiled.bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &compiled.bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: sites.start(),
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| crate::map::boot::native_item_definition(Some(native), key),
    )
    .map_err(debug)
}

async fn scenario(admin: String) -> TestResult {
    let sites = Sites::load()?;
    let start = sites.start();
    let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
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
    let native = generation.native_gameplay().ok_or("native item provider")?;
    let world = world(&sites, native)?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        3, // One player, Hairycles and the Blind Prophet.
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, local(start))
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

    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&premium);
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journal")?,
    );
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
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
    owner.admit_premium(id(40), admitted.game_session_id);
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    let available = [1, 2, 3, 4, 6, 11, 12, 13, 15, 16, 18];
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &available)
            .ok_or("journey capabilities")?;
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;

    let [npc, prophet] =
        install_positions(&owner, &admitted, [NPC, PROPHET], sites.contacts).await?;
    let mut journey = Journey {
        h: &h,
        owner: &mut owner,
        admitted: &mut admitted,
        npc,
        command: 10000,
    };
    let result = journey.exercise(&sites, prophet).await;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    result
}

fn local(position: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(position.x),
        y: i32::from(position.y),
        floor: -i16::from(position.floor),
    }
}

struct Journey<'a, 'b, 'c, 'd> {
    h: &'a Harness,
    owner: &'a mut ComposedFreshAdmission<'b, 'c, 'd>,
    admitted: &'a mut AdmittedSession,
    npc: EntityRef,
    command: u64,
}

impl Journey<'_, '_, '_, '_> {
    fn next(&self) -> u64 {
        self.admitted.continuity.next_command_id
    }

    // Traverse between geographically distant encounter sites using the existing fenced
    // movement owner. The local STEP/USE and every quest/inventory mutation are real ingress.

    async fn relocate(&self, destination: TilePos) -> TestResult {
        let map = self.owner.bundle_map().ok_or("journey World")?;
        let mut runtime = self.owner.runtime.lock().await;
        let actor = self.admitted.runtime_actor.ok_or("actor")?;
        let expected = runtime.read_actor_position(actor).map_err(debug)?;
        if expected.position() == local(destination) {
            return Ok(());
        }
        let doors = crate::map::floor::BundleDoors(map.facts.doors());
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &self.owner.movement_cells,
            actor,
            self.admitted.game_session_id,
            expected,
            local(destination),
            false,
            &doors,
        )
        .map_err(debug)?;
        runtime.commit_source_step(proof).map_err(debug)?;
        Ok(())
    }

    async fn approach(&self, destination: TilePos) -> TestResult<StepDirection> {
        for (dx, dy, direction) in [
            (-1, 0, StepDirection::East),
            (0, -1, StepDirection::South),
            (1, 0, StepDirection::West),
            (0, 1, StepDirection::North),
        ] {
            let neighbor = TilePos {
                x: destination.x.checked_add_signed(dx).ok_or("neighbor x")?,
                y: destination.y.checked_add_signed(dy).ok_or("neighbor y")?,
                floor: destination.floor,
            };
            if self.relocate(neighbor).await.is_ok() {
                return Ok(direction);
            }
        }
        Err(format!("no enterable neighbor for {destination:?}").into())
    }

    async fn use_object(
        &mut self,
        (position, ordinal): (TilePos, u8),
        expected: UseDisposition,
    ) -> TestResult {
        self.approach(position).await?;
        let target = object_target(self.owner, position, ordinal)?;
        let command = self.next();
        assert_eq!(
            use_target(self.owner, self.admitted, command, &target).await?,
            expected,
            "{position:?}"
        );
        Ok(())
    }

    async fn use_carried_tool(
        &mut self,
        (position, ordinal): (TilePos, u8),
        command: u64,
        tool_key: &str,
    ) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("Snake Destroyer use clock")?;
        let target = object_target(self.owner, position, ordinal)?;
        let reference = self
            .owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|native| native.item_index())
            .and_then(|items| items.definition_ref("Item", tool_key, "definition-r1"))
            .ok_or("native carried tool")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(NonZeroU64::new(1).ok_or("handle")?),
            use_with: None,
            use_with_map_item: Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(
                target,
            )),
            use_with_position: None,
        })
        .map_err(debug)?;
        let (next, disposition, _) = super::rust_lottery_fixtures::exchange(
            self.owner,
            *self.admitted,
            command,
            &payload,
            Some(reference),
            None,
        )
        .await?;
        *self.admitted = next;
        assert_eq!(disposition, UseDisposition::Committed, "{position:?}");
        Ok(())
    }

    async fn enter(&mut self, target: TilePos, expected: TilePos) -> TestResult {
        let direction = self.approach(target).await?;
        let command = self.next();
        step(self.owner, self.admitted, command, direction).await?;
        let position = self
            .owner
            .runtime
            .lock()
            .await
            .read_actor_position(self.admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position();
        assert_eq!(position, local(expected));
        Ok(())
    }

    async fn track(&self, suffix: &str) -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE((SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),0)"
        ).bind(id(41).as_slice()).bind(format!("{TRACK}{suffix}")).fetch_one(&self.h.pool).await?)
    }

    async fn conversation(&mut self, npc: EntityRef, words: &[&str]) -> TestResult<Vec<String>> {
        let mut last = Vec::new();
        for word in words {
            self.command += 1;
            last = talk(self.owner, self.admitted, npc, self.command, word).await?;
        }
        Ok(last)
    }

    async fn healing(&mut self, unlocked: bool) -> TestResult {
        self.conversation(self.npc, &["hi"]).await?;
        let session = self.admitted.game_session_id;
        let actor = self.admitted.runtime_actor.ok_or("actor")?;
        let owner = &mut *self.owner;
        use crate::domain::condition::{ConditionType, DotElement};
        use oteryn_gameplay_foundation::foundation::condition::{
            ApplicationFacts, ConditionDefinition, DamageSchedule, DamageSegment,
        };
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([91; 32]);
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            crate::gameplay_transport::actor_spell::tests::wound(&mut states, actor, session, 10);
            if unlocked {
                let mut definitions = Vec::new();
                for (key, element) in [
                    ("s10.fire", DotElement::Fire),
                    ("s10.poison", DotElement::Poison),
                ] {
                    definitions.push(
                        ConditionDefinition::new_damage_schedule(
                            key,
                            1,
                            element,
                            DamageSchedule::Fixed {
                                delayed: true,
                                segments: vec![DamageSegment {
                                    count: 100,
                                    interval_ms: 1000,
                                    amount: 1,
                                }],
                            },
                        )
                        .ok_or("condition")?,
                    );
                }
                let facts = ApplicationFacts {
                    now: owner.owner_now().get(),
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                        [92; 16],
                    ),
                };
                let next = states
                    .get(&runtime, actor, session)
                    .ok_or("vitals")?
                    .stage_owned_test_conditions(&definitions, &facts)
                    .ok_or("stage conditions")?;
                assert!(states.commit(&runtime, actor, session, next));
            }
        }

        self.command += 1;
        let first = self.command;
        let cases = if unlocked {
            &[
                (0, 50, true, true),
                (0, 50, true, true),
                (1, 50, false, true),
                (2, 50, false, false),
                (3, 50, false, false),
            ][..]
        } else {
            &[(0, 10, false, false)][..]
        };
        for &(offset, health, fire, poison) in cases {
            self.command = first + offset;
            let answer = super::qengine_rewards_fixtures::talk_outcome(
                self.owner,
                self.admitted,
                self.npc,
                self.command,
                "heal",
            )
            .await?;
            if !unlocked || offset == 3 {
                assert!(
                    answer
                        .conversation
                        .ok_or("healing refusal")?
                        .lines
                        .join(" ")
                        .contains("You look for food and rest.")
                );
            }
            let runtime = self.owner.runtime.lock().await;
            let states = self.owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("vitals")?;
            assert_eq!(state.vitals().health, health, "stage12={unlocked}");
            let has = |kind| {
                state
                    .owned_conditions()
                    .instances()
                    .iter()
                    .any(|instance| instance.definition().condition_type() == kind)
            };
            assert_eq!(has(ConditionType::DamageOverTime(DotElement::Fire)), fire);
            assert_eq!(
                has(ConditionType::DamageOverTime(DotElement::Poison)),
                poison
            );
        }
        Ok(())
    }

    async fn mission(&mut self, sites: &Sites, stage: i64, words: &[&str]) -> TestResult {
        self.relocate(sites.start()).await?;
        let answer = self.conversation(self.npc, words).await?;
        eprintln!("Ape City stage {stage} {answer:?}");
        assert_eq!(
            self.track("questline").await?,
            stage,
            "stage {stage}: {answer:?}"
        );
        Ok(())
    }

    async fn count(&self, item: u32, expected: i64) -> TestResult {
        let carried: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(i.quantity),0)::bigint
             FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
             JOIN game_item_instances i ON i.item_instance_id=c.item
             WHERE i.definition_production_key=$3 AND i.lifecycle=1",
        )
        .bind(id(41).as_slice())
        .bind(id(42).as_slice())
        .bind(format!("oteryn:item.tibia.i{item}"))
        .fetch_one(&self.h.pool)
        .await?;
        assert_eq!(carried, expected, "item {item}");
        Ok(())
    }

    async fn supplies(&self, position: Position, item: u32) -> TestResult {
        super::quest_world_callbacks_fixtures::input_item(
            self.owner,
            self.admitted.item_fence.ok_or("item fence")?,
            &Offering {
                position,
                item: format!("oteryn:item.tibia.i{item}"),
                count: 1,
            },
            90000 + u64::from(item),
            true,
        )
        .await?;
        self.count(item, 1).await
    }

    async fn door(&mut self, name: &str, object: TilePos) -> TestResult {
        let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
        )))?;
        let track = format!("{TRACK}{name}");
        for row in data["bindings"]
            .as_array()
            .ok_or("door bindings")?
            .iter()
            .filter(|row| row["track"] == track)
        {
            let (x, y, z): (u16, u16, i8) = serde_json::from_value(row["position"].clone())?;
            if y == object.y && -z == object.floor && x.abs_diff(object.x) == 1 {
                return self
                    .use_object((TilePos { x, y, floor: -z }, 1), UseDisposition::Committed)
                    .await;
            }
        }
        Err(format!("no {name} beside {object:?}").into())
    }

    async fn chest(&mut self, p: TilePos, item: u32) -> TestResult {
        self.use_object((p, 1), UseDisposition::Committed).await?;
        self.count(item, 1).await
    }

    async fn rewards(&self, quest: &str) -> TestResult {
        assert_eq!(self.track("shaman_outfit").await?, 1);
        let counts: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_quest_states
                     WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
                       AND completed_character_revision IS NOT NULL),
                    (SELECT count(*) FROM game_account_appearance_unlock_receipts
                     WHERE account_id=encode($3,'hex')::uuid
                       AND unlock_key='oteryn:outfit.shaman/quest-grant/0'),
                    (SELECT count(*) FROM game_account_achievements
                     WHERE achievement_key='oteryn:achievement/friend_of_the_apes')",
        )
        .bind(id(41).as_slice())
        .bind(quest)
        .bind(id(40).as_slice())
        .fetch_one(&self.h.pool)
        .await?;
        assert_eq!(counts, (1, 1, 1));
        Ok(())
    }

    async fn shop(&mut self, completed: bool) -> TestResult {
        use oteryn_protocol_oteryn::npc_service::NpcTradeSide;
        use std::num::NonZeroU32;
        self.conversation(self.npc, &["hi"]).await?;
        self.command += 1;
        let outcome = super::qengine_rewards_fixtures::talk_outcome(
            self.owner,
            self.admitted,
            self.npc,
            self.command,
            "trade",
        )
        .await?;
        let window = outcome.window.ok_or("Hairycles trade")?;
        let runtime = self.owner.runtime.lock().await;
        let index = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            self.owner.active_generation,
        )
        .ok_or("items")?;
        let mut offers = Vec::new();
        for offer in window.offers {
            assert_eq!(offer.side, NpcTradeSide::Buy);
            let (key, _) = index
                .definition_at(NonZeroU32::new(offer.item_definition_ref).ok_or("item")?)
                .ok_or("stock")?;
            offers.push((key, offer.unit_price));
        }
        offers.sort_unstable();
        let mut expected = vec![("oteryn:item.tibia.i3587", 2)];
        if completed {
            expected.extend([
                ("oteryn:item.tibia.i5086", 65),
                ("oteryn:item.tibia.i5087", 65),
                ("oteryn:item.tibia.i5088", 65),
            ]);
        }
        assert_eq!(offers, expected);
        Ok(())
    }

    async fn exercise(&mut self, s: &Sites, prophet: EntityRef) -> TestResult {
        use UseDisposition::{Committed, Rejected};
        let accept = &["hi", "mission", "yes"];
        let report = &["hi", "mission"];
        self.relocate(s.start()).await?;
        let premium = self.owner.premium_coordinator.take();
        for word in ["hi", "a mission", "yes", "yes", "bye"] {
            self.command += 1;
            super::qengine_rewards_fixtures::talk_outcome(
                self.owner,
                self.admitted,
                self.npc,
                self.command,
                word,
            )
            .await?;
        }
        assert_eq!(self.track("questline").await?, 0);
        assert_eq!(self.track("dworc_door").await?, 0);
        self.owner.premium_coordinator = premium;
        self.mission(s, 1, &["hi", "mission", "yes", "yes"]).await?;
        self.conversation(self.npc, report).await?;
        self.command += 1;
        let refusal = super::classic_quests_fixtures::talk_expecting(
            self.owner,
            self.admitted,
            self.npc,
            self.command,
            "yes",
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
        )
        .await?;
        assert!(refusal.iter().any(|line| line.contains("whisper moss")));
        assert_eq!(self.track("questline").await?, 1);
        self.door("dworc_door", s.moss).await?;
        self.chest(s.moss, 4827).await?;
        self.mission(s, 2, accept).await?;
        self.count(4827, 0).await?;
        self.mission(s, 3, report).await?;
        self.supplies(s.contacts[0], 4828).await?;
        self.mission(s, 4, accept).await?;
        self.count(4828, 0).await?;
        self.mission(s, 5, &["hi", "mission", "yes", "yes"]).await?;
        self.door("chor_door", s.parchment).await?;
        self.chest(s.parchment, 4831).await?;
        self.mission(s, 6, accept).await?;
        self.count(4831, 0).await?;
        self.mission(s, 7, accept).await?;
        let signs = target(s.row("decipher")?)?.0;
        self.enter(signs, signs).await?;
        assert_eq!(self.track("parchment_decyphering").await?, 1);
        self.mission(s, 8, accept).await?;
        self.mission(s, 9, accept).await?;
        self.supplies(s.contacts[0], 4839).await?;
        self.mission(s, 10, accept).await?;
        self.count(4839, 0).await?;
        self.mission(s, 11, accept).await?;
        self.healing(false).await?;
        let cap = target(s.row("witches-cap")?)?;
        self.door("fibula_door", cap.0).await?;
        self.use_object(cap, Committed).await?;
        self.count(4829, 1).await?;
        self.mission(s, 12, accept).await?;
        self.healing(true).await?;
        self.count(4829, 0).await?;
        self.shop(false).await?;
        self.mission(s, 13, accept).await?;
        self.supplies(s.contacts[0], 3304).await?;
        let crowbar = "oteryn:item.tibia.i3304";
        for (i, row) in s
            .rows
            .iter()
            .filter(|r| r.key.contains("-cask-"))
            .take(3)
            .enumerate()
        {
            let (p, n) = target(row)?;
            self.door("casks_door", p).await?;
            self.relocate(TilePos { x: p.x - 2, ..p }).await?;
            self.use_carried_tool((p, n), self.next(), crowbar).await?;
            assert_eq!(self.track("casks").await?, i64::try_from(i + 1)?);
        }
        self.mission(s, 14, report).await?;
        self.mission(s, 15, accept).await?;
        self.approach(tile(s.contacts[1])).await?;
        self.conversation(prophet, &["hi", "transport", "yes"])
            .await?;
        let passages: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_quest_npc_teleport_receipts")
                .fetch_one(&self.h.pool)
                .await?;
        assert_eq!(passages, 1);
        assert_eq!(
            self.owner
                .runtime
                .lock()
                .await
                .read_actor_position(self.admitted.runtime_actor.ok_or("actor")?)
                .map_err(debug)?
                .position(),
            local(s.landing)
        );
        self.use_object(target(s.row("holy-hair")?)?, Committed)
            .await?;
        self.count(4832, 1).await?;
        self.mission(s, 16, accept).await?;
        self.count(4832, 0).await?;
        self.mission(s, 17, accept).await?;
        self.count(4835, 1).await?;
        let entry = s.row("catacombs-entry")?;
        self.enter(target(entry)?.0, tile(entry.teleport.ok_or("Banuta")?))
            .await?;
        for row in s
            .rows
            .iter()
            .filter(|r| r.selector.appearance == Some(4995))
        {
            let jar = target(row)?;
            self.approach(jar.0).await?;
            self.use_carried_tool(jar, self.next(), crowbar).await?;
        }
        let deep = s.row("catacombs-amphora-gate")?;
        self.enter(target(deep)?.0, tile(deep.teleport.ok_or("lower level")?))
            .await?;
        let wall = s.row("wall-1040")?;
        self.use_object(target(wall)?, Rejected).await?;
        for lever in s.rows.iter().filter(|r| r.selector.action == Some(12129)) {
            self.use_object(target(lever)?, Committed).await?;
        }
        self.use_object(target(wall)?, Committed).await?;
        let passage = tile(wall.passages.first().ok_or("wall")?.position);
        self.enter(passage, passage).await?;
        let statue = target(s.row("destroy-monument")?)?;
        self.approach(statue.0).await?;
        self.use_carried_tool(statue, self.next(), "oteryn:item.tibia.i4835")
            .await?;
        self.count(4835, 0).await?;
        assert_eq!(self.track("snake_destroyer").await?, 1);
        self.mission(s, 18, report).await?;
        self.mission(s, 18, &["hi", "shamanic powers", "yes"])
            .await?;
        self.rewards(&entry.quest).await?;
        let replay = self.conversation(self.npc, &["hi", "shamanic"]).await?;
        assert!(
            replay.iter().any(|line| line.contains("already")),
            "{replay:?}"
        );
        self.rewards(&entry.quest).await?;
        self.shop(true).await?;
        let description = super::quest_world_callbacks_fixtures::native_journal_description(
            self.owner,
            *self.admitted,
            "The Ape City Quest",
            "Hairycles' Missions",
            true,
        )
        .await?;
        assert!(
            description.contains("You successfully destroyed the monument of the snake god."),
            "{description}"
        );
        Ok(())
    }
}
