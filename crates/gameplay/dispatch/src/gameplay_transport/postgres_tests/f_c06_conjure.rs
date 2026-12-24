use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::seed_main_backpack;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{ChannelContentPin, CharacterLease};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::{AdmissionRefusal, FreshAdmissionAuthority};
use crate::spell::{Vocation, cast::CharacterCastFacts};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use std::{num::NonZeroU32, sync::atomic::Ordering};

#[path = "client_e2e/c06.rs"]
mod c06;

const BLANK: &str = "oteryn:item.tibia.i3147";
const HEALING_RUNE: &str = "oteryn:item.tibia.i3152";
const SUDDEN_DEATH: &str = "oteryn:item.tibia.i3155";

#[derive(Clone, Copy, Debug)]
enum Case {
    ClientMint,
    Mint,
    LocalObjectsLock,
    Heal,
    HealLevel,
    HealMagic,
    HealVocation,
    HealCooldown,
    Attack,
    Level,
    Mana,
    Soul,
    Vocation,
    Premium,
    WireAttack,
    WireHeal,
    WireMint,
    BlackSkullConjure,
    BlackSkullProtectedConjure,
    ProtectedConjure,
    AggressiveConjure,
    FailedSkullRead,
    LostHeal,
    LostMint,
}

impl Case {
    fn facts(self) -> CharacterCastFacts {
        CharacterCastFacts {
            vocation: if matches!(self, Self::HealVocation) {
                Vocation::None
            } else {
                Vocation::Druid
            },
            level: if matches!(self, Self::Level | Self::HealLevel) {
                14
            } else {
                50
            },
            magic_level: if self.rune().is_some() && !matches!(self, Self::HealMagic) {
                18
            } else {
                0
            },
            max_mana: if matches!(self, Self::Mana) {
                119
            } else {
                2000
            },
            max_soul: if matches!(self, Self::Soul) { 1 } else { 100 },
            ..crate::gameplay_transport::actor_spell::tests::FACTS
        }
    }

    fn rune(self) -> Option<(&'static str, i64)> {
        match self {
            Self::Heal
            | Self::HealLevel
            | Self::HealMagic
            | Self::HealVocation
            | Self::HealCooldown
            | Self::WireHeal
            | Self::LostHeal => Some((HEALING_RUNE, 1)),
            Self::Attack | Self::WireAttack => Some((SUDDEN_DEATH, 3)),
            _ => None,
        }
    }

    fn lost_reply(self) -> bool {
        matches!(self, Self::LostHeal | Self::LostMint)
    }

    fn refusal(self) -> Option<(u32, SpellCastDisposition)> {
        use SpellCastDisposition::{LevelTooLow, NotAvailable, NotEnoughMana, NotEnoughSoul};
        match self {
            Self::ClientMint
            | Self::Mint
            | Self::LocalObjectsLock
            | Self::Heal
            | Self::HealLevel
            | Self::HealMagic
            | Self::HealVocation
            | Self::HealCooldown
            | Self::Attack
            | Self::WireAttack
            | Self::WireHeal
            | Self::WireMint
            | Self::BlackSkullConjure
            | Self::BlackSkullProtectedConjure
            | Self::ProtectedConjure
            | Self::FailedSkullRead
            | Self::AggressiveConjure
            | Self::LostMint
            | Self::LostHeal => None,
            Self::Level => Some((3152, LevelTooLow)),
            Self::Mana => Some((3152, NotEnoughMana)),
            Self::Soul => Some((3152, NotEnoughSoul)),
            Self::Vocation => Some((3155, NotAvailable)),
            Self::Premium => Some((3158, NotAvailable)),
        }
    }
}

#[test]
fn world_item_cast_runtime_wait_leaves_the_durability_holder_ready() -> TestResult {
    run_cases("world_item_cast_runtime_wait", &[Case::LocalObjectsLock])
}

#[test]
fn intense_healing_conjure_pays_once_and_reports_support_cooldown() -> TestResult {
    run_cases(
        "intense_healing_conjure_pays_once_and_reports_support_cooldown",
        &[Case::Mint],
    )
}

#[test]
fn conjure_denies_ineligible_casters_without_spending_or_minting() -> TestResult {
    run_cases(
        "conjure_denies_ineligible_casters_without_spending_or_minting",
        &[
            Case::Level,
            Case::Mana,
            Case::Soul,
            Case::Vocation,
            Case::Premium,
        ],
    )
}

#[test]
fn healing_rune_restores_health_once_and_fences_the_old_controller() -> TestResult {
    run_cases(
        "healing_rune_restores_health_once_and_fences_the_old_controller",
        &[Case::Heal],
    )
}

#[test]
fn healing_rune_denies_level_magic_vocation_and_cooldown_without_spending() -> TestResult {
    run_cases(
        "healing_rune_denies_level_magic_vocation_and_cooldown_without_spending",
        &[
            Case::HealLevel,
            Case::HealMagic,
            Case::HealVocation,
            Case::HealCooldown,
        ],
    )
}

#[test]
fn sudden_death_hits_the_selected_creature_and_debits_one_charge() -> TestResult {
    run_cases(
        "sudden_death_hits_the_selected_creature_and_debits_one_charge",
        &[Case::Attack],
    )
}

#[test]
fn framed_rune_and_conjure_intents_update_live_state_and_postgres_before_reply() -> TestResult {
    run_cases(
        "framed_rune_and_conjure_intents_update_live_state_and_postgres_before_reply",
        &[Case::WireAttack, Case::WireHeal, Case::WireMint],
    )
}

#[test]
fn replacement_transport_replays_lost_healing_and_conjure_replies_without_respending() -> TestResult
{
    run_cases(
        "replacement_transport_replays_lost_healing_and_conjure_replies_without_respending",
        &[Case::LostHeal, Case::LostMint],
    )
}

#[test]
fn indexed_conjure_reports_negotiated_protection_zone_without_payment() -> TestResult {
    run_cases(
        "indexed_conjure_reports_negotiated_protection_zone_without_payment",
        &[Case::ProtectedConjure],
    )
}

#[test]
fn aggressive_conjure_outside_protection_zone_pays_and_mints() -> TestResult {
    run_cases(
        "aggressive_conjure_outside_protection_zone_pays_and_mints",
        &[Case::AggressiveConjure],
    )
}

pub(super) fn client_case(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_cases(name, &[Case::ClientMint])
}

#[test]
fn conjure_retries_the_same_occurrence_after_a_failed_skull_read() -> TestResult {
    run_cases(
        "conjure_retries_the_same_occurrence_after_a_failed_skull_read",
        &[Case::FailedSkullRead],
    )
}

#[test]
fn black_skull_refuses_indexed_aggressive_conjures_without_payment() -> TestResult {
    run_cases(
        "black_skull_refuses_indexed_aggressive_conjures_without_payment",
        &[Case::BlackSkullConjure, Case::BlackSkullProtectedConjure],
    )
}

fn run_cases(name: &'static str, cases: &'static [Case]) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
                let (controller, pin) = production_generation_with_source(
                    world,
                    "content-1",
                    Some(include_bytes!(
                        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                    )),
                )?;
                for &case in cases {
                    scenario(admin.clone(), world, &controller, &pin, case).await?;
                }
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "C06 conjure test thread panicked")??;
    Ok(())
}

async fn scenario(
    admin: String,
    world: crate::foundation::WorldId,
    controller: &crate::content::ContentActivationController,
    pin: &crate::content::NativeEntryContentPin,
    case: Case,
) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "f_c06_conjure", true, false).await?;
    super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| run_fixture(h, world, controller, pin, case).await).await
}

async fn run_fixture(h: &Harness, world: crate::foundation::WorldId, controller: &crate::content::ContentActivationController, pin: &crate::content::NativeEntryContentPin, case: Case) -> TestResult {
    if case.facts().level == 14 {
        let mut transaction = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *transaction)
            .await?;
        let changed = sqlx::query(
            "UPDATE game_character_progression_state SET level=14 WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(&mut *transaction)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
        transaction.commit().await?;
    }
    let recovery_source = if case.lost_reply() {
        let recovery = super::house_transfer_fixtures::RecoverySource::start(h).await?;
        super::house_transfer_fixtures::prepare_owned_session(h).await?;
        Some(recovery)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room();
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        if matches!(case, Case::ProtectedConjure | Case::BlackSkullProtectedConjure) { (12, 14, -7) } else { (2, 11, -7) },
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin.clone(),
        room.clone(),
        native.spell_book().clone(),
        4,
    )?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        if case.rune().is_some() {
            let key = "oteryn:creature.rat";
            let mut policy = native
                .policies()
                .policies()
                .iter()
                .find(|policy| policy.definition_key == key)
                .ok_or("rat policy")?
                .as_ref()
                .clone();
            policy.forge_difficulty = None;
            policy.maximum_health = 500;
            // Keep the target alive and isolate Crystal's base death-damage formula.
            policy.mitigation = Some(crate::content::creature_policy::CreatureExactRatio {
                numerator: 0,
                denominator: 1,
            });
            policy
                .resistances
                .retain(|resistance| resistance.damage_type != "death");
            let policies =
                crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                    native.source_digest(),
                    vec![policy],
                )
                .map_err(debug)?;
            runtime
                .install_companion_policies(policies)
                .map_err(debug)?;
            runtime
                .realize_native_qualification_spawn(
                    channel_pin.clone(),
                    key,
                    super::rune_use_bridge_fixtures::VICTIM,
                )
                .map_err(debug)?;
            if matches!(case, Case::Attack) {
                let tile = super::rune_use_bridge_fixtures::VICTIM;
                let selected = runtime
                    .realize_native_qualification_spawn_for_source(
                        1,
                        channel_pin.clone(),
                        key,
                        crate::foundation::MovementLocalPosition {
                            y: tile.y + 1,
                            ..tile
                        },
                    )
                    .map_err(debug)?
                    .actor;
                let start = runtime.read_actor_position(selected).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(start, tile)
                    .map_err(debug)?;
                assert_eq!(
                    runtime.current_top_actor_on_cell(tile).map_err(debug)?,
                    Some(selected)
                );
                // The pinned map has a projectile-blocking tile at (3, 10, -7)
                // between two open, non-protection tiles within rune range.
                runtime
                    .realize_native_qualification_spawn_for_source(
                        2,
                        channel_pin,
                        key,
                        crate::foundation::MovementLocalPosition {
                            x: 4,
                            y: 9,
                            floor: -7,
                        },
                    )
                    .map_err(debug)?;
            }
        }
    }
    let mut owner = deps.owner(h, &authority);
    if let Some(recovery) = &recovery_source {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    super::quest_world_callbacks_fixtures::scenario::install_rooms(&mut owner, room, true);
    let formula = native.training_formula().ok_or("training formula")?;
    let default_build = DurableBuildState::default();
    let build = if matches!(case, Case::HealVocation) {
        default_build
    } else {
        let build = convert_vocation(formula, &default_build, "druid").map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: default_build,
                    after: build.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        build
    };
    let build = if case.facts().magic_level == 18 {
        let trained =
            DurableBuildState::new(build.vocation(), (18, 0), build.skills()).map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                    cause: BuildCause::Training,
                    before: build,
                    after: trained.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        trained
    } else {
        build
    };
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                actor,
                session,
                case.facts(),
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        let caster = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        caster
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
    let carried = case.rune().unwrap_or((BLANK, 2));
    seed_main_backpack(h, &[carried]).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let find = |result| -> TestResult<SpellCastIntent> {
        let spell = (1..=u32::try_from(native.spell_book().source_len())?)
                .filter_map(NonZeroU32::new).find(|index| {
                    native.spell_book().source_indexed(*index).is_some_and(|(spell, enabled)| {
                        enabled && matches!(spell.execution, crate::spell::Execution::Conjure { result: id, .. } if id == result)
                    })
                }).ok_or("conjure source index")?;
        Ok(SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        })
    };
    let aggressive_conjure = |name: &str| -> TestResult<SpellCastIntent> {
        let book = native.spell_book();
        let spell = (1..=u32::try_from(book.source_len())?)
            .filter_map(NonZeroU32::new)
            .find(|index| {
                book.source_indexed(*index).is_some_and(|(spell, enabled)| {
                    enabled && spell.name == name && spell.aggressive
                        && matches!(spell.execution, crate::spell::Execution::Conjure { .. })
                })
            })
            .ok_or_else(|| format!("missing indexed aggressive Conjure profile {name}"))?;
        Ok(SpellCastIntent { spell, target: SpellTarget::None, aim_at_target: false })
    };
    let intent = find(3152)?;
    assert!(
        AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await,
        "source-map initialization before conjure"
    );
    if matches!(case, Case::LocalObjectsLock) {
        use crate::gameplay_transport::actor_spell::native_combat_cast::check_cast_owner_lock_wait;
        let guard = owner.door.lock().await;
        let response = check_cast_owner_lock_wait(
            owner.root,
            guard,
            owner.cast_spell_completion(actor, session, 1, intent),
        ).await?;
        assert_eq!(response.ok_or("conjure response")?.disposition, SpellCastDisposition::Cast);
        return Ok(());
    }
    if matches!(case, Case::FailedSkullRead) {
        let intent = aggressive_conjure("Lightest Magic Missile")?;
        let before = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("caster vitals")?;
        // Hide the relation only in this isolated database to abort the skull
        // statement without racing a timeout or cancelling a different query.
        sqlx::query("ALTER TABLE game_character_pvp_state RENAME TO unavailable_pvp_state")
            .execute(&h.pool)
            .await?;
        let failed = owner.cast_spell_completion(actor, session, 1, intent).await;
        sqlx::query("ALTER TABLE unavailable_pvp_state RENAME TO game_character_pvp_state")
            .execute(&h.pool)
            .await?;
        assert!(
            failed.is_none(),
            "failed skull read settled the cast: {failed:?}"
        );
        assert_eq!(receipt_count(h).await?, 0);
        assert_eq!(quantity(h, BLANK).await?, 2);

        let completed = AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_unavailable(async || {
                owner
                    .cast_spell_completion(actor, session, 1, intent)
                    .await
                    .ok_or(AdmissionRefusal::Unavailable)
            })
            .await
            .map_err(debug)?;
        assert_eq!(completed.disposition, SpellCastDisposition::Cast);
        let after = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("paid caster vitals")?;
        assert_eq!(after.1.mana, before.1.mana - 5);
        assert_eq!(quantity(h, BLANK).await?, 1);
        assert_eq!(quantity(h, "oteryn:item.tibia.i3174").await?, 10);
        assert_eq!(receipt_count(h).await?, 1);
        return Ok(());
    }
    let black_skull = matches!(case, Case::BlackSkullConjure | Case::BlackSkullProtectedConjure);
    if black_skull {
        sqlx::query(
            "INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 day')",
        )
        .bind(id(41).as_slice())
        .bind(id(42).as_slice())
        .execute(&h.pool)
        .await?;
    }
    if black_skull || matches!(case, Case::ProtectedConjure | Case::AggressiveConjure) {
        use oteryn_protocol_oteryn::{
            CommandStatus, actor_spell as wire, presentation::CAPABILITY_PRESENTATION_V1,
        };

        let mut admitted = deps.admitted;
        let (current, _) = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session).await?;
        admitted.item_fence = Some(crate::gameplay_transport::item_fence_of(current).ok_or("current controller")?);
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        let offered = crate::gameplay_transport::native_cue_offer::offered(owner.offered_capabilities(), true);
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                &offered, &[4, 6, CAPABILITY_PRESENTATION_V1],
            ).ok_or("conjure presentation capability")?;

        // The funded druid carries the reagent for Lightest Magic Missile.
        let before = owner.observe_vitals(actor, session).await.ok_or("vitals before protected conjure")?;
        let protected = matches!(case, Case::ProtectedConjure | Case::BlackSkullProtectedConjure);
        let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&owner);
        let cast_at = owner.owner_now().get();
        clock.set(cast_at);
        assert_eq!(owner.logout_in_fight(actor, session, Some(protected)).await, None);
        let names: &[&str] = if protected || black_skull {
            &["Blank Rune", "Lightest Magic Missile"]
        } else {
            &["Lightest Magic Missile"]
        };
        let commands = names.iter().map(|name| {
            Ok((
                wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                wire::encode_spell_cast_intent(&aggressive_conjure(name)?),
            ))
        }).collect::<TestResult<Vec<_>>>()?;
        let (replies, _) = super::parameter_spell_fixtures::exchange(
            &owner, &mut admitted, &commands, false, false,
        ).await?;
        let decoded = replies.iter().map(|(status, payload)| {
            Ok::<_, Box<dyn std::error::Error>>((*status, wire::decode_spell_cast_result_with_detail(payload).map_err(debug)?))
        }).collect::<TestResult<Vec<_>>>()?;
        if protected || black_skull {
            let detail = (protected && !black_skull).then_some(wire::SpellCastRefusalDetail::ProtectionZone);
            assert_eq!(decoded, [(CommandStatus::Rejected, (SpellCastDisposition::Rejected, detail)); 2]);
            assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
            assert_eq!(quantity(h, BLANK).await?, 2);
            assert_eq!(quantity(h, "oteryn:item.tibia.i3174").await?, 0);
            assert_eq!(receipt_count(h).await?, 0);
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert!(states.get(&runtime, actor, session).ok_or("caster")?.source_cooldown_deadlines().is_empty());
        } else {
            assert_eq!(decoded, [(CommandStatus::Accepted, (SpellCastDisposition::Cast, None))]);
            let after = owner.observe_vitals(actor, session).await.ok_or("paid conjure vitals")?;
            assert_eq!((after.1.mana, after.1.soul), (before.1.mana - 5, before.1.soul));
            assert_eq!(quantity(h, BLANK).await?, 1);
            assert_eq!(quantity(h, "oteryn:item.tibia.i3174").await?, 10);
            assert_eq!(receipt_count(h).await?, 1);
            let in_fight_ms = oteryn_gameplay_combat_rules::attack::AttackConstants::checked_in()
                .ok_or("attack constants")?.in_fight_ms;
            assert_eq!(owner.logout_in_fight(actor, session, Some(false)).await, Some(u32::try_from(in_fight_ms)?));
            clock.set(cast_at + in_fight_ms * 1000);
            assert_eq!(owner.logout_in_fight(actor, session, Some(false)).await, None);
        }
        return Ok(());
    }
    if matches!(case, Case::ClientMint) {
        use crate::gameplay_transport::capabilities::SelectedCapabilities;
        use crate::gameplay_transport::connection::FirstEntryOutcome;
        use oteryn_protocol_oteryn::{
            item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        };

        let mut admitted = deps.admitted;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        admitted.item_fence = Some(
            crate::gameplay_transport::item_fence_of(current).ok_or("current controller")?,
        );
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[CAPABILITY_ITEM_VIEW_MOVE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
        )
        .ok_or("conjure inventory capabilities")?;
        let index = native.item_index().ok_or("item index")?;
        let definition = |key| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("rune definition")
        };
        let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&owner);
        clock.set(owner.owner_now().get());
        c06::exercise(
            &owner,
            admitted,
            intent.spell,
            definition(BLANK)?,
            definition(HEALING_RUNE)?,
        )
        .await?;
        assert_eq!(quantity(h, BLANK).await?, 1);
        assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
        assert_eq!(receipt_count(h).await?, 1);
        return Ok(());
    }
    if case.lost_reply() || matches!(case, Case::WireAttack | Case::WireHeal | Case::WireMint) {
        verify_framed_cast(h, &owner, deps.admitted, &intent, case).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    if case.rune().is_some() {
        verify_rune_use(h, &owner, actor, session, case).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    // A pending response keeps the original command outstanding. The direct test
    // owner must resubmit that command to obtain its terminal result.
    let cast = async |command, intent| {
        AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_unavailable(async || {
                owner
                    .cast_spell_completion(actor, session, command, intent)
                    .await
                    .ok_or(AdmissionRefusal::Unavailable)
            })
            .await
            .ok()
    };
    let before = owner.observe_vitals(actor, session).await.ok_or("vitals")?;
    if let Some((result, expected)) = case.refusal() {
        let refusal = cast(1, find(result)?)
            .await
            .ok_or("terminal conjure refusal")?;
        assert_eq!(refusal.disposition, expected, "{case:?}");
        // Owner authorization normalizes the fixture's soul maximum to 100.
        // It advances the revision without changing current soul or other resources.
        let revision = before.0 + u64::from(matches!(case, Case::Soul));
        assert_eq!(
            owner.observe_vitals(actor, session).await,
            Some((revision, before.1))
        );
        assert_eq!(quantity(h, BLANK).await?, 2);
        assert_eq!(quantity(h, HEALING_RUNE).await?, 0);
        assert_eq!(quantity(h, SUDDEN_DEATH).await?, 0);
        assert_eq!(quantity(h, "oteryn:item.tibia.i3158").await?, 0);
        assert_eq!(receipt_count(h).await?, 0);
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    let clock = &owner.states.test_owner_time;
    let cast_started = owner.owner_now().get().max(1);
    clock.store(cast_started + 1, Ordering::Relaxed);
    let original = cast(1, intent).await.ok_or("conjure slot completion")?;
    assert_eq!(original.disposition, SpellCastDisposition::Cast);
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid vitals")?;
    assert_eq!(original.vitals, Some(after));

    let deadlines = {
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .get(&runtime, actor, session)
            .ok_or("caster")?
            .source_cooldown_deadlines()
    };

    // https://tibia.fandom.com/wiki/Intense_Healing_Rune (spell attributes).
    assert_eq!(after.1.mana, before.1.mana - 120);
    assert_eq!(after.1.soul, before.1.soul - 2);
    let [(group, group_ready), (spell, spell_ready)] = deadlines.as_slice() else {
        return Err(
            format!("expected the individual and support cooldowns, got {deadlines:?}").into(),
        );
    };
    assert_eq!(group, "group:support");
    assert!(spell.starts_with("spell:"));
    assert_eq!(group_ready, spell_ready);
    let deadline = cast_started + 2_000_000;
    assert_eq!(*group_ready, deadline);
    assert_eq!(quantity(h, BLANK).await?, 1);
    assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
    assert_eq!(receipt_count(h).await?, 1);

    let repeat = cast(1, intent).await.ok_or("duplicate slot completion")?;
    assert_eq!(repeat.disposition, SpellCastDisposition::Cast);
    clock.store(deadline, Ordering::Relaxed);
    let support = cast(2, find(3198)?)
        .await
        .ok_or("support cooldown completion")?;
    assert_eq!(support.disposition, SpellCastDisposition::CoolingDown);
    assert_eq!(owner.observe_vitals(actor, session).await, Some(after));
    assert_eq!(quantity(h, BLANK).await?, 1);
    assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
    assert_eq!(quantity(h, "oteryn:item.tibia.i3198").await?, 0);
    assert_eq!(receipt_count(h).await?, 1);
    clock.store(deadline + 1, Ordering::Relaxed);
    let next = cast(3, find(3198)?)
        .await
        .ok_or("cast at cooldown deadline")?;
    assert_eq!(next.disposition, SpellCastDisposition::Cast);
    let paid = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("second paid vitals")?;
    assert_eq!(next.vitals, Some(paid));
    // https://tibia.fandom.com/wiki/Heavy_Magic_Missile (spell attributes).
    assert_eq!(
        (paid.1.mana, paid.1.soul),
        (after.1.mana - 350, after.1.soul - 2)
    );
    assert_eq!(quantity(h, BLANK).await?, 0);
    assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
    assert_eq!(quantity(h, "oteryn:item.tibia.i3198").await?, 10);
    assert_eq!(receipt_count(h).await?, 2);
    drop(owner);
    drop(authority);
    drop(seal);
    Ok(())
}

async fn verify_rune_use(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    case: Case,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_fence_of;
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

    let (player, wrong_target, rat, attack_targets) = {
        let runtime = owner.runtime.lock().await;
        let visible = runtime.visible_entities();
        let player = visible
            .players
            .into_iter()
            .find(|player| player.actor == actor)
            .ok_or("visible self target")?;
        let rat = visible.creatures.first().ok_or("visible wild target")?;
        let attack_targets = visible.creatures.get(1..).ok_or("target list")?;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        if !matches!(case, Case::Attack) {
            state.set_health_for_test(1);
        }
        if matches!(case, Case::HealCooldown) {
            let now = owner.owner_now().get().max(1);
            owner.states.test_owner_time.store(now, Ordering::Relaxed);
            state.cooldowns.groups.insert(
                "healing".into(),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now + 1_000_000),
            );
        }
        (
            EntityRef {
                identity: actor.placement_identity(),
                generation: player.generation,
            },
            EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            },
            rat.actor,
            attack_targets.to_vec(),
        )
    };
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    let fence = item_fence_of(current).ok_or("active item fence")?;
    let mut command = UseCommand {
        game_session_id: session,
        command_id: 1,
        item_fence: Some(fence),
    };
    let intent = UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    };
    let use_rune = async |command, target| {
        AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_unavailable(async || {
                owner
                    .use_rune(
                        actor,
                        command,
                        UseIntent {
                            use_with: Some(target),
                            ..intent.clone()
                        },
                        Some(ItemKey::Instance(id(71))),
                        true,
                        false,
                    )
                    .await
                    .ok_or(AdmissionRefusal::Unavailable)
            })
            .await
            .map_err(debug)
    };
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("wounded vitals")?;
    if matches!(case, Case::Attack) {
        let [victim, behind_wall] = attack_targets.as_slice() else {
            return Err("stacked and obstructed attack targets".into());
        };
        let blocked = EntityRef {
            identity: behind_wall.actor.placement_identity(),
            generation: behind_wall.generation,
        };
        assert_eq!(
            use_rune(command, blocked).await?.disposition,
            UseDisposition::TargetIllegal
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(behind_wall.actor),
            Some(500)
        );
        assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
        assert_eq!(
            (quantity(h, SUDDEN_DEATH).await?, receipt_count(h).await?),
            (3, 0)
        );
        command.command_id = 2;
        let target = EntityRef {
            identity: victim.actor.placement_identity(),
            generation: victim.generation,
        };
        let use_under_held_lane = async || {
            let lane = super::held_spell_lane_fixtures::HeldSpellLane::take(owner).await?;
            let used = lane
                .past_deadline(owner.use_rune(
                    actor,
                    command,
                    UseIntent {
                        use_with: Some(target),
                        ..intent.clone()
                    },
                    Some(ItemKey::Instance(id(71))),
                    true,
                    false,
                ))
                .await?;
            lane.release().await?;
            TestResult::Ok(used)
        };
        // A rune which never reached its writer is answered and spends nothing. Without an
        // answer the command stayed unknown and the player was disconnected.
        assert_eq!(
            use_under_held_lane().await?.map(|used| used.disposition),
            Some(UseDisposition::Rejected)
        );
        assert_eq!(
            (quantity(h, SUDDEN_DEATH).await?, receipt_count(h).await?),
            (3, 0)
        );
        assert_eq!(
            use_rune(command, target).await?.disposition,
            UseDisposition::Committed
        );
        let (target_health, decoy_health) = {
            let runtime = owner.runtime.lock().await;
            (
                runtime.live_creature_health(victim.actor),
                runtime.live_creature_health(rat),
            )
        };
        let damage = 500 - target_health.ok_or("live Sudden Death target")?;
        // Crystal 201189f8 data/scripts/runes/sudden_death.lua:6-11,24-33.
        // Base power 150, level 50 and magic level 18 give 121..=189 death damage.
        assert_eq!(
            i64::try_from(damage)?,
            reference_damage(owner, actor, session, command.command_id, 121, 189)?
        );
        assert_eq!(
            decoy_health,
            Some(500),
            "the other creature on the tile was untouched"
        );
        // The paid rune is never refused: its result is still owed to this command.
        assert!(use_under_held_lane().await?.is_none());
        assert_eq!(
            (quantity(h, SUDDEN_DEATH).await?, receipt_count(h).await?),
            (2, 1)
        );
        assert_eq!(
            use_rune(command, target).await?.disposition,
            UseDisposition::Committed
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim.actor),
            target_health
        );
        assert_eq!(
            (quantity(h, SUDDEN_DEATH).await?, receipt_count(h).await?),
            (2, 1)
        );
        return Ok(());
    }
    let access_refusal = match case {
        Case::HealLevel | Case::HealMagic | Case::HealVocation => {
            Some(UseDisposition::RequirementNotMet)
        }
        Case::HealCooldown => Some(UseDisposition::Exhausted),
        _ => None,
    };
    if let Some(refusal) = access_refusal {
        assert_eq!(
            use_rune(command, player).await?.disposition,
            refusal,
            "{case:?}"
        );
        assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
        assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
        assert_eq!(receipt_count(h).await?, 0);
        return Ok(());
    }
    let target = player;
    let rat_health = owner
        .runtime
        .lock()
        .await
        .live_creature_health(rat)
        .ok_or("rat health")?;
    // Crystal 201189f8 data/scripts/runes/intense_healing_rune.lua:17-42.
    assert_eq!(
        use_rune(command, wrong_target).await?.disposition,
        UseDisposition::TargetIllegal
    );
    assert_eq!(
        owner.runtime.lock().await.live_creature_health(rat),
        Some(rat_health)
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
    assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
    assert_eq!(receipt_count(h).await?, 0);

    command.command_id = 2;
    assert_eq!(
        use_rune(command, target).await?.disposition,
        UseDisposition::Committed
    );
    let healed = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("healed vitals")?;
    // Crystal 201189f8 data/scripts/runes/intense_healing_rune.lua:8-11,51-56.
    // Level 50 and magic level 18 give truncated bounds 87 and 147 without overheal.
    assert_eq!(
        i64::from(healed.1.health - before.1.health),
        reference_draw(owner, actor, session, command.command_id, 0, (87, 147))?,
    );
    assert_eq!(
        (healed.1.mana, healed.1.soul),
        (before.1.mana, before.1.soul)
    );
    assert_eq!(quantity(h, HEALING_RUNE).await?, 0);
    assert_eq!(receipt_count(h).await?, 1);

    assert_eq!(
        use_rune(command, target).await?.disposition,
        UseDisposition::Committed
    );
    command.command_id = 3;
    assert_eq!(
        use_rune(command, target).await?.disposition,
        UseDisposition::StaleState
    );
    command.command_id = 2;
    super::set_receipt_replay_generation(&h.pool, fence, fence.connection_generation.get() + 1)
        .await?;
    assert_eq!(
        use_rune(command, target).await?.disposition,
        UseDisposition::Rejected
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(healed));
    assert_eq!(quantity(h, HEALING_RUNE).await?, 0);
    assert_eq!(receipt_count(h).await?, 1);
    Ok(())
}

async fn verify_framed_cast(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    conjure: &SpellCastIntent,
    case: Case,
) -> TestResult {
    use super::item_look_fixtures::read_frame;
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::capabilities::{
        RUNE_USE_OFFERED, SelectedCapabilities, test_command,
    };
    use crate::gameplay_transport::connection::{
        ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
    };
    use crate::gameplay_transport::item_fence_of;
    use oteryn_protocol_oteryn::{
        CommandStatus,
        actor_spell::{
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, decode_spell_cast_result,
            encode_spell_cast_intent,
        },
        decode_command_result, decode_snapshot_chunk,
        item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory},
        world_object::{
            COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
            encode_item_use_intent,
        },
        world_spatial_entities::EntityRef,
    };
    use tokio::io::AsyncWriteExt;

    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("admitted caster")?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = Some(item_fence_of(current).ok_or("current controller")?);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(RUNE_USE_OFFERED, &[4, 6, 15, 22])
            .ok_or("native rune selection")?;

    let victim = {
        let runtime = owner.runtime.lock().await;
        let visible = runtime.visible_entities();
        match case {
            Case::WireAttack => Some(*visible.creatures.first().ok_or("SD target")?),
            Case::WireHeal | Case::LostHeal => {
                let mut states = owner.states.spell_states.lock().await;
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .set_health_for_test(1);
                Some(
                    *visible
                        .players
                        .iter()
                        .find(|entry| entry.actor == actor)
                        .ok_or("own player")?,
                )
            }
            Case::WireMint | Case::LostMint => None,
            _ => return Err("expected framed case".into()),
        }
    };
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("initial vitals")?;
    let first = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let exchange = async move {
        let mut source = None;
        let snapshot_sequence = loop {
            let frame = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&frame).map_err(debug)?;
            if frame.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(frame.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory(domain.payload).map_err(debug)?;
                        let [item] = inventory.entries.as_slice() else {
                            return Err("expected only the cast source in the backpack".into());
                        };
                        source = Some(item.handle);
                    }
                }
            }
            if frame.message_type() == MessageType::SnapshotCommit {
                break frame.server_sequence();
            }
        };
        let (kind, payload) = match victim {
            Some(victim) => (
                COMMAND_TYPE_USE_INTENT,
                encode_item_use_intent(&UseIntent {
                    target: UseTarget::Item(source.ok_or("carried source handle")?),
                    use_with: Some(EntityRef {
                        identity: victim.actor.placement_identity(),
                        generation: victim.generation,
                    }),
                    use_with_map_item: None,
                    use_with_position: None,
                })
                .map_err(debug)?,
            ),
            None => (
                COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                encode_spell_cast_intent(conjure),
            ),
        };
        let count = if matches!(case, Case::WireHeal) { 2 } else { 1 };
        // Queue both distinct intents before either result. Only one can consume the last charge.
        for id in first..first + count {
            let frame = test_command(id, kind, &payload);
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
        }
        for id in first..first + count {
            loop {
                let raw = read_frame(&mut client).await?;
                let frame = decode_wire_envelope(&raw).map_err(debug)?;
                assert_ne!(frame.message_type(), MessageType::ProtocolError);
                if frame.message_type() != MessageType::CommandResult {
                    continue;
                }
                let result = decode_command_result(frame.payload()).map_err(debug)?;
                assert_eq!(
                    (result.command_id, result.status),
                    (id, CommandStatus::Accepted)
                );
                if case.lost_reply() {
                    // The socket wrote the reply, but the client resumes from the
                    // snapshot cursor without applying that terminal result.
                    break;
                }
                if matches!(case, Case::WireMint) {
                    assert_eq!(
                        decode_spell_cast_result(result.payload).map_err(debug)?,
                        SpellCastDisposition::Cast
                    );
                    assert_eq!(quantity(h, BLANK).await?, 1);
                    assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
                } else {
                    assert_eq!(
                        decode_use_result(result.payload).map_err(debug)?,
                        if id == first {
                            UseDisposition::Committed
                        } else {
                            UseDisposition::StaleState
                        }
                    );
                    let (key, remaining) = if matches!(case, Case::WireAttack) {
                        (SUDDEN_DEATH, 2)
                    } else {
                        (HEALING_RUNE, 0)
                    };
                    assert_eq!(quantity(h, key).await?, remaining);
                }
                assert_eq!(receipt_count(h).await?, 1);
                break;
            }
        }
        Ok::<_, Box<dyn std::error::Error>>((kind, payload, snapshot_sequence))
    };
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, exchange)
    })
    .await?;
    let (kind, payload, snapshot_sequence) = result?;
    let ConnectionEnd::AdmittedThenDisconnected(disconnected) = end else {
        return Err(format!("framed cast connection ended with {end:?}").into());
    };
    if case.lost_reply() {
        verify_replacement(
            owner,
            disconnected,
            first,
            kind,
            &payload,
            snapshot_sequence,
        )
        .await?;
    }
    assert_eq!(receipt_count(h).await?, 1);
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("post-cast vitals")?;
    match case {
        Case::WireAttack => {
            let target = victim.ok_or("attack target")?;
            let health = owner
                .runtime
                .lock()
                .await
                .live_creature_health(target.actor)
                .ok_or("remaining target health")?;
            // Crystal 201189f8 data/scripts/runes/sudden_death.lua:6-11,24-33.
            assert_eq!(
                500 - i64::try_from(health)?,
                reference_damage(owner, actor, session, first, 121, 189)?
            );
            assert_eq!(quantity(h, SUDDEN_DEATH).await?, 2);
            assert_eq!(after.1, before.1);
        }
        Case::WireHeal | Case::LostHeal => {
            // Crystal 201189f8 data/scripts/runes/intense_healing_rune.lua:8-11,51-56.
            assert_eq!(
                i64::from(after.1.health - before.1.health),
                reference_draw(owner, actor, session, first, 0, (87, 147))?,
            );
            assert_eq!((after.1.mana, after.1.soul), (before.1.mana, before.1.soul));
            assert_eq!(quantity(h, HEALING_RUNE).await?, 0);
        }
        Case::WireMint | Case::LostMint => {
            assert_eq!(
                (after.1.mana, after.1.soul),
                (before.1.mana - 120, before.1.soul - 2)
            );
            assert_eq!(quantity(h, BLANK).await?, 1);
            assert_eq!(quantity(h, HEALING_RUNE).await?, 1);
        }
        _ => return Err("expected framed case".into()),
    }
    Ok(())
}

async fn verify_replacement(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    lost: crate::gameplay_transport::connection::AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
    snapshot_sequence: u64,
) -> TestResult {
    use crate::foundation::AuthenticatedTransportRefV1;
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, IDLE_LIVENESS, ResumeAttempt, serve_admitted,
    };
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType,
        actor_spell::{COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, decode_spell_cast_result},
        decode_command_result, decode_snapshot_chunk, decode_wire_envelope, encode_client_command,
        item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory},
        world_object::{UseDisposition, decode_use_result},
    };
    use std::time::Duration;

    let session = lost.game_session_id;
    let actor = lost.runtime_actor.ok_or("lost actor")?;
    let settled = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("settled effect")?;
    assert_eq!(lost.continuity.next_command_id, id + 1);
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(81)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[81; 16]).map_err(debug)?,
            last_applied_server_sequence: snapshot_sequence,
            supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    let generation = lost.continuity.connection_generation + 1;
    assert_eq!(resumed.continuity.connection_generation, generation);
    assert_eq!(resumed.runtime_actor, Some(actor));
    assert_eq!(resumed.continuity.next_command_id, id + 1);
    assert!(!owner.reconnect_controller_current(lost).await);
    assert!(owner.reconnect_controller_current(resumed).await);
    assert!(!owner.command_controller_current(lost).await);
    assert!(owner.command_controller_current(resumed).await);

    let expected_inventory = if kind == COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT {
        let index = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.item_index())
            .ok_or("qualification item index")?;
        let definition = |key| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("item definition reference")
        };
        // Backpack entries are read newest first.
        vec![(definition(HEALING_RUNE)?, 1), (definition(BLANK)?, 1)]
    } else {
        vec![]
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await };
    let consume = async move {
        let mut inventory = None;
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw).map_err(debug)?;
            assert_ne!(frame.message_type(), MessageType::ProtocolError);
            if frame.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(frame.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        inventory =
                            Some(decode_character_inventory(domain.payload).map_err(debug)?);
                    }
                }
            }
            if frame.message_type() == MessageType::SnapshotCommit {
                assert_eq!(frame.connection_generation(), generation);
                break;
            }
        }
        let inventory = inventory.ok_or("resumed inventory snapshot")?;
        assert!(inventory.main_backpack.is_some());
        assert_eq!(
            inventory
                .entries
                .into_iter()
                .map(|item| (item.item_definition_ref, item.count.get()))
                .collect::<Vec<_>>(),
            expected_inventory,
        );
        let duplicate = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: id,
                command_type: kind,
                payload,
            },
        )?;
        write_frame(&mut client, &duplicate).await?;
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw).map_err(debug)?;
            assert_ne!(frame.message_type(), MessageType::ProtocolError);
            if frame.message_type() != MessageType::CommandResult {
                continue;
            }
            let reply = decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(frame.connection_generation(), generation);
            assert_eq!(
                (reply.command_id, reply.status),
                (id, CommandStatus::DuplicateReplay)
            );
            if kind == COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT {
                assert_eq!(
                    decode_spell_cast_result(reply.payload).map_err(debug)?,
                    SpellCastDisposition::Cast
                );
            } else {
                assert_eq!(
                    decode_use_result(reply.payload).map_err(debug)?,
                    UseDisposition::Committed
                );
            }
            break;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, reply) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, consume)
    })
    .await?;
    reply?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(settled));
    Ok(())
}

// Use the cast's deterministic sample with the independent Crystal formula bounds.
fn reference_draw(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    command: u64,
    ordinal: u64,
    (minimum, maximum): (i64, i64),
) -> TestResult<i64> {
    use crate::gameplay_transport::actor_spell::native_combat_cast::cast_occurrence_bytes;
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };

    let digest = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("active native gameplay")?
        .source_digest();
    let stream = GameplayDecisionRoot::from_bytes(digest);
    let occurrence =
        DecisionOccurrenceId::from_bytes(cast_occurrence_bytes(actor, session, command));
    let sample =
        deterministic_decision_u64(&stream, occurrence, "spell.cast.draw", ordinal)
            .map_err(debug)?;
    Ok(crate::spell::uniform_draw(sample, minimum, maximum))
}

/// A damage cast draws its magnitude first and its critical roll second. The caster wears no
/// offence, so only the intrinsic 5% chance of 10% extra damage applies; which casts reach it
/// follows the content digest.
fn reference_damage(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    command: u64,
    minimum: i64,
    maximum: i64,
) -> TestResult<i64> {
    let raw = reference_draw(owner, actor, session, command, 0, (minimum, maximum))?;
    let roll = reference_draw(owner, actor, session, command, 1, (1, 10_000))?;
    Ok(i64::from(
        oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence::default()
            .critical(u32::try_from(raw)?, u64::try_from(roll)?),
    ))
}

async fn receipt_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1 AND e.character_id=encode($2,'hex')::uuid")
        .bind(key).bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}
