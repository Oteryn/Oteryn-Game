//! What an observer is shown of a wild monster: its own outfit, and for a while the outfit that
//! its spell gives it.
use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::cosmetics_fixture::cosmetics_test_packet;
use crate::content::{
    ContentActivationController, NativeEntryActivationIssuance, NodeBootQuiescence,
    activate_native_entry_room_with_gameplay,
};
use crate::creature_damage_spell::SpellSource;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{
    CharacterId, CharacterLease, ExactActorRef, GameSessionId, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
use oteryn_protocol_oteryn::appearance::{EntityRef, Look};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

const HUNTER: &str = "oteryn:creature.hunter";
const VAMPIRE: &str = "oteryn:creature.vampire";
const BAT: &str = "oteryn:creature.bat";
/// `vampire.lua`: its first defence shows the outfit of a bat for 5000 ms.
const BAT_OUTFIT: (usize, std::time::Duration) = (0, std::time::Duration::from_secs(5));

/// The outfit that the observer is shown for each of `actors`.
async fn outfits<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    observer: (ExactActorRef, GameSessionId),
    actors: [ExactActorRef; N],
) -> TestResult<Vec<u32>> {
    let entities = actors.map(|actor| EntityRef {
        identity: actor.placement_identity(),
        generation: actor.actor_local_generation(),
    });
    let shown = owner
        .appearance_observation(observer.0, observer.1, entities.to_vec())
        .await
        .ok_or("appearance observation")?;
    entities
        .into_iter()
        .map(|entity| -> TestResult<u32> {
            let binding = shown
                .bindings
                .iter()
                .find(|binding| binding.entity == entity)
                .ok_or("a creature has no look")?;
            match binding.look {
                Look::Outfit { look_type, .. } => Ok(look_type),
                ref look => Err(format!("not an outfit: {look:?}").into()),
            }
        })
        .collect()
}

#[test]
fn wild_monsters_show_their_own_outfits_and_an_outfit_spell_ends_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(128 << 20).spawn(|| {
        run(async |admin| {
            let h = Harness::create_appearance(admin, "monster_outfit_look").await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let mut cosmetics = cosmetics_test_packet();
            cosmetics["authoring"]["document"]["content_revision"] = "content-1".into();
            use crate::content::native_gameplay::*;
            use sha2::Digest;
            let mut supplied = NativeGameplayInput::from_manifest(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json")).map_err(debug)?;
            let bytes = serde_json::to_vec(&cosmetics)?;
            supplied.cosmetics = PinnedGameplayBytes { sha256: sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect(), bytes };
            let bytes = include_bytes!("../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json").to_vec();
            supplied.source_world = Some(PinnedGameplayBytes { sha256: sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect(), bytes });
            supplied.build_training.as_mut().ok_or("build training")?.content_revision = "content-1".into();
            let room = crate::content::qualify_selected_native_gameplay_room(world, &supplied).map_err(debug)?;
            let issuance = NativeEntryActivationIssuance { world_id: world, activation_sequence: 1,
                server_artifact_digest: room.compiled().server_digest(), client_artifact_digest: room.compiled().client_digest(), frame_binding_digest: room.frame_binding().digest() };
            let mut controller = ContentActivationController::new();
            let pin = activate_native_entry_room_with_gameplay(&mut controller, &NodeBootQuiescence::before_channel_runtime(), world, &issuance, &supplied).map_err(debug)?;
            let active = controller.active().ok_or("active")?;
            let native = active.native_gameplay().ok_or("native")?;
            let room = pin.qualified_room().clone();
            let (cp, _, _, _) = pin.into_channel_parts();
            let mut deps = Dependencies::with_content_and_capacity(cp, room.clone(), native.spell_book().clone(), 8)?;
            deps.combat_room = Some(room);
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            let actor = deps.actor;
            let session = deps.admitted.game_session_id;
            let formula = native.training_formula().ok_or("training")?;
            let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
            h.root.commit_character_build(&authority, &h.node, current_fence(&owner, session).await?,
                BuildChangeRequest { occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice, before: DurableBuildState::default(),
                    after: druid.clone(), pruned_stance: None }, formula).await.map_err(debug)?;
            {
                let mut runtime = deps.runtime.lock().await;
                native.install_companion_policies(&mut runtime).map_err(debug)?;
                runtime.initialize_first_entry_position(actor).map_err(debug)?;
                runtime.bind_attacker_lease(actor, session, CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2).map_err(debug)?).map_err(debug)?;
                let mut states = owner.states.spell_states.lock().await;
                assert!(states.initialize(&runtime, actor, session, crate::spell::cast::CharacterCastFacts {
                    level: 50, max_mana: 500, ..crate::gameplay_transport::actor_spell::tests::FACTS
                }, (0, 0), owner.owner_now()).is_some());
                assert!(states.load_owned_build(&runtime, actor, session, &druid));
                states.get_mut(&runtime, actor, session).ok_or("caster")?.enable_owned_training(&druid, formula).map_err(debug)?;
            }
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(deps.room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            h.root.initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?).await.map_err(debug)?;
            let usual = |key: &str| {
                native.policies().policies().iter()
                    .find(|policy| policy.definition_key == key)
                    .and_then(|policy| policy.outfit_appearance())
                    .ok_or_else(|| format!("{key} has no authored outfit"))
            };
            let (hunter_look, vampire_look, bat_look) = (usual(HUNTER)?, usual(VAMPIRE)?, usual(BAT)?);
            assert!(hunter_look != vampire_look && vampire_look != bat_look);
            let (hunter, vampire) = {
                let mut runtime = deps.runtime.lock().await;
                let here = runtime.read_actor_position(actor).map_err(debug)?.position();
                let content = runtime.content_pin().clone();
                let mut wild = |source, key, dx| {
                    runtime.realize_native_qualification_spawn_for_source(source, content.clone(), key,
                        MovementLocalPosition { x: here.x + dx, ..here })
                        .map(|creature| creature.actor).map_err(debug)
                };
                (wild(1, HUNTER, 1)?, wild(2, VAMPIRE, 2)?)
            };
            let observer = (actor, session);
            assert_eq!(outfits(&owner, observer, [hunter, vampire]).await?, [hunter_look, vampire_look]);
            // Crystal hunter.lua: the hunter wears its own colours, and no addon.
            let shown = owner.appearance_observation(actor, session, vec![EntityRef {
                identity: hunter.placement_identity(), generation: hunter.actor_local_generation(),
            }]).await.ok_or("hunter look")?;
            assert!(shown.bindings.iter().any(|binding| binding.look
                == Look::Outfit { look_type: hunter_look, colours: [95, 116, 120, 115], addons: 0 }));
            // The order of the request does not decide who wears what.
            assert_eq!(outfits(&owner, observer, [vampire, hunter]).await?, [vampire_look, hunter_look]);

            let row = native.creature_records(VAMPIRE).next().ok_or("vampire")?;
            let closure = row.attack_definitions.as_ref().ok_or("vampire abilities")?;
            let spell = SpellSource::from_native_appearance_defense(&row.profile.target, BAT_OUTFIT.0,
                &closure.records, &closure.profiles, native.source_digest()).map_err(debug)?;
            {
                let mut runtime = deps.runtime.lock().await;
                let definition = spell.current_appearance_conditions(&runtime, native).map_err(debug)?
                    .pop().ok_or("outfit condition")?;
                runtime.commit_creature_self_condition(vampire, &definition, ApplicationFacts {
                    now: owner.owner_now().get(), base_speed: 1, mana_shield_capacity: 0,
                    target_reentry_protected: false, source_reentry_protected: false, target_is_player: false,
                    decision_root: &GameplayDecisionRoot::from_bytes(native.source_digest()),
                    occurrence: DecisionOccurrenceId::from_bytes([94; 16]),
                }).map_err(debug)?;
            }
            assert_eq!(outfits(&owner, observer, [hunter, vampire]).await?, [hunter_look, bat_look]);
            owner.clock_origin = owner.clock_origin.checked_sub(BAT_OUTFIT.1).ok_or("clock")?;
            assert_eq!(outfits(&owner, observer, [hunter, vampire]).await?, [hunter_look, vampire_look]);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        }).map_err(|error| error.to_string())
    })?.join().map_err(|_| "monster outfit thread panicked")?.map_err(Into::into)
}
