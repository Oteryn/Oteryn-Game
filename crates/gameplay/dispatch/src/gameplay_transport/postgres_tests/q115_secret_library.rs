//! Secret Library levers use the production World callbacks and native damage owner.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, MovementLocalPosition, OwnerDamageCommand,
};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;

#[test]
fn secret_library_ghulosh_bookstand_holds_the_first_threshold_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("ghulosh", Check::Threshold(75))
}

#[test]
fn secret_library_gorzindel_bookstand_requires_the_knowledge_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("gorzindel", Check::Threshold(100))
}

/// Crystal boss_lever.lua:266-272: the lever that lets the party in writes twenty hours.
#[test]
fn secret_library_lever_writes_the_boss_cooldown_once_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("lokathmor", Check::Charged)
}

#[test]
fn secret_library_lever_refuses_a_waiting_player_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("mazzinor", Check::Waiting)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    /// The least health, in percent, that one blow may leave the boss.
    Threshold(i64),
    Charged,
    Waiting,
    Finale,
}

#[test]
fn secret_library_ordered_breaches_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("finale", Check::Finale)
}

fn scenario(name: &'static str, check: Check) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("secret_library_phases", move || {
        run(async move |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "secret_library_phases", false, false)
                    .await?;
            // Keep the independent native source registered for genuine peer bootstrap.
            let _source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            let fresh = prepare_current_session(&h).await?;
            let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
                .into_iter()
                .find(|c| c.key == format!("oteryn:quest-callback/secret-library/{name}"))
                .ok_or("production Library callback")?;
            let trigger = callback.selector.position.ok_or("lever position")?;
            let encounter = callback.effects.encounter.as_ref().ok_or("room")?;
            let origin = if check == Check::Finale {
                encounter
                    .players
                    .iter()
                    .find(|p| p.from.y == trigger.y && p.from.x == trigger.x + 1)
                    .ok_or("lever pad")?
                    .from
            } else {
                encounter.players.first().ok_or("staging tile")?.from
            };
            let start_floor = u8::try_from(-origin.floor)?;
            let low = encounter.room_min;
            let high = encounter.room_max;
            let arena: Vec<_> = (low.x..=high.x)
                .flat_map(|x| {
                    (low.y..=high.y).map(move |y| Position {
                        x,
                        y,
                        floor: low.floor,
                    })
                })
                .collect();
            let world = super::quest_world_callbacks_fixtures::world_with_cells(
                &callback, trigger, &arena,
            )?;
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let native = generation.native_gameplay().ok_or("native profiles")?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let frame = world.frame_binding_digest(deps.admitted.world_id);
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(origin.x),
                        y: i32::from(origin.y),
                        floor: -i16::from(origin.floor),
                    },
                )
                .ok_or("bundle room")?;
            let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (origin.x.into(), origin.y.into(), start_floor.into()),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                256,
                pin,
            )
            .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: i32::from(origin.x),
                        y: i32::from(origin.y),
                        floor: -i16::from(origin.floor),
                    },
                )
                .map_err(debug)?;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            ));
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("fence")?;
            admitted.item_fence = Some(fence.item_fence());
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
            // Bind native progression at root revision one, before starter or build writes.
            // The generic historical seed carries incompatible policy/evidence revisions.
            Box::pin(
                super::srx3_activity_source_fixture::prepare_player_with_operation(
                    &h,
                    &owner,
                    &mut admitted,
                    250,
                    "monk",
                    fresh.operation(),
                ),
            )
            .await?;
            assert!(
                owner
                    .progression_binding(admitted.game_session_id)
                    .is_some()
            );
            h.root
                .grant_starter_items(
                    &authority,
                    &h.node,
                    &admitted.item_fence.ok_or("native starter fence")?,
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &crate::durability::starter_grant::StarterTemplate {
                        definition: crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: "oteryn:item.tibia.i2854".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        ..crate::durability::starter_grant::StarterTemplate::main()
                    },
                )
                .await
                .map_err(debug)?;

            owner.admit_quest_session(&admitted).await;
            owner
                .states
                .chat
                .admit(admitted.game_session_id, "Reader", owner.owner_now());
            let mut tracks = vec![(
                "oteryn:quest-progress/quest/u11_80/the_secret_library/library/monument_open"
                    .to_owned(),
                1,
            )];
            if check == Check::Finale {
                super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted)
                    .await?;
                for boss in ["ghulosh", "gorzindel", "lokathmor", "mazzinor"] {
                    tracks.push((format!("oteryn:quest-progress/quest/u11_80/the_secret_library/library/{boss}_defeated"),1));
                }
            }
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                &h, &owner, &admitted, &tracks, 0xc1,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            assert!(
                owner
                    .refresh_source_party_presence(deps.actor, admitted.game_session_id)
                    .await
            );

            let key =
                oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 1)
                    .ok_or("bookstand key")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let boss_key = format!("oteryn:boss.{name}");
            if check == Check::Waiting {
                sqlx::query(
                    "INSERT INTO game_character_boss_cooldowns
                         (character_id,boss_key,available_at,admission,reset_epoch)
                     VALUES(encode($1,'hex')::uuid,$2,
                         floor(extract(epoch FROM clock_timestamp())*1000)::bigint+7500000,
                         encode($3,'hex')::uuid,0)",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(&boss_key)
                .bind(id(0x5d).as_slice())
                .execute(&h.pool)
                .await?;
            }
            let used = use_lever(&owner, &admitted, &placement, 0, 1).await;
            if check == Check::Finale {
                assert_eq!(used, UseDisposition::Committed);
                assert_ne!(
                    use_lever(&owner, &admitted, &placement, 0, 2).await,
                    UseDisposition::Committed
                );
                super::r4_secret_library_finale_fixtures::breaches(&owner, &admitted, &h).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let cooldowns: Vec<(String, i64)> = sqlx::query_as(
                "SELECT boss_key,
                        ceil(available_at-extract(epoch FROM clock_timestamp())*1000)::bigint
                   FROM game_character_boss_cooldowns
                  WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_all(&h.pool)
            .await?;
            let [(stored, left_ms)] = cooldowns.as_slice() else {
                return Err(format!("{} cooldown rows", cooldowns.len()).into());
            };
            assert_eq!(*stored, boss_key);
            if check == Check::Waiting {
                assert_eq!(used, UseDisposition::Rejected);
                assert!((7_300_000..=7_500_000).contains(left_ms), "{left_ms}");
                let words = owner.states.chat.drain(admitted.game_session_id);
                assert!(
                    words.iter().any(|line| matches!(
                        line,
                        oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. }
                            if text.starts_with("You have to wait 2 hours, ")
                                && text.ends_with(" to face Mazzinor again!")
                    )),
                    "the refused player reads how long to wait"
                );
                let runtime = owner.runtime.lock().await;
                assert_eq!(
                    runtime
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position()
                        .x,
                    i32::from(origin.x)
                );
                drop(runtime);
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            assert_eq!(used, UseDisposition::Committed);
            assert!((71_000_000..=72_000_000).contains(left_ms), "{left_ms}");
            let boss = &encounter.monsters.first().ok_or("room boss")?.creature;
            let mut runtime = owner.runtime.lock().await;
            let target: ExactActorRef = runtime
                .positioned_melee_census()
                .map_err(debug)?
                .into_iter()
                .find(|(actor, _, _)| {
                    runtime.matches_live_creature_identity(*actor, boss.as_bytes())
                })
                .ok_or("native room boss")?
                .0;
            let Check::Threshold(health_percent) = check else {
                // The charged party is in the room with the boss.
                drop(runtime);
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            };
            let health = runtime.companion_snapshot(target).map_err(debug)?.health;
            let damage = runtime
                .borrow_exact_actor_commit()
                .commit_damage(
                    target,
                    OwnerDamageCommand {
                        target: boss.as_bytes(),
                        occurrence: b"library-phase",
                        binding: b"library-phase\0first-attempt",
                        damage: health,
                    },
                )
                .map_err(debug)?;
            assert_eq!(damage.health_after, (health * health_percent / 100).max(1));
            drop(runtime);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn use_lever(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &crate::gameplay_transport::connection::AdmittedSession,
    placement: &[u8],
    revision: u64,
    command: u64,
) -> UseDisposition {
    let Some(actor) = admitted.runtime_actor else {
        return UseDisposition::Rejected;
    };
    owner
        .use_object(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command,
                item_fence: admitted.item_fence,
            },
            WorldObjectTarget {
                placement: placement.to_vec(),
                expected_revision: revision,
            },
        )
        .await
        .disposition
}
