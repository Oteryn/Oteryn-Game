use super::*;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::actor_spell::FIND_FIEND_RETRY_BARRIER;
use oteryn_protocol_oteryn::actor_spell_v2 as wire;
use std::sync::Arc;
use tokio::sync::Notify;

pub(super) fn spawn(
    runtime: &mut ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: ExactActorRef,
    case: u8,
) -> TestResult {
    let p = runtime
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    assert!(p.floor < 0);
    let survivor = matches!(case, 120..=122);
    let policy = native
        .policies()
        .policies()
        .iter()
        .find(|policy| {
            policy.forge_difficulty.is_some()
                && (!survivor || policy.definition_key == "oteryn:creature.rat")
        })
        .ok_or("Forge-eligible creature")?;
    runtime
        .install_companion_policies(native.policies().clone())
        .map_err(debug)?;
    runtime
        .begin_activation_spawn_sources(vec![(
            vec![(
                (p.x, p.y, p.floor - 1),
                60_000,
                policy.definition_key.clone(),
                u64::try_from(policy.maximum_health)?,
                false,
            )],
            5_000,
        )])
        .map_err(debug)?;
    runtime.realize_activation_spawn_window(0).map_err(debug)?;
    let selected = u64::try_from(Duration::from_mins(1).as_micros())?;
    runtime
        .drive_spawn_respawns(selected, |_, _| false)
        .map_err(debug)?;
    let nearer = runtime.nearest_fiendish(p, selected).ok_or("live fiend")?;
    assert_eq!(nearer.position.floor, p.floor - 1);
    if survivor {
        let other = native
            .policies()
            .policies()
            .iter()
            .find(|other| {
                other.forge_difficulty.is_some() && other.definition_key != policy.definition_key
            })
            .ok_or("second Forge-eligible species")?;
        // Introduce the second spawn on a later Forge turn so it has a later deadline.
        let replacement = runtime
            .realize_native_qualification_spawn(
                runtime.content_pin().clone(),
                &other.definition_key,
                crate::foundation::MovementLocalPosition { x: p.x + 2, ..p },
            )
            .map_err(debug)?;
        let later = selected + u64::try_from(Duration::from_mins(1).as_micros())?;
        runtime
            .drive_spawn_respawns(later, |_, _| false)
            .map_err(debug)?;
        let remaining = runtime
            .nearest_fiendish(p, nearer.reverts_at)
            .ok_or("surviving fiend")?;
        assert_eq!(remaining.actor, replacement.actor);
    }
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    observer: ExactActorRef,
    case: u8,
) -> TestResult {
    let observer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    owner
        .states
        .chat
        .admit(observer_session, "Fixture Watcher", owner.owner_now());
    let expiry = matches!(case, 119..=122);
    let spoken = matches!(case, 109 | 121 | 127);
    let relocated = matches!(case, 114 | 125);
    let mute_after_timeout = matches!(case, 126..=128);
    let explicit = matches!(case, 111 | 112 | 114 | 117 | 119 | 120 | 123..=126);
    let capabilities: &[u32] = match case {
        111 => &[4, 6, 608],
        112 | 114 | 117 | 119 | 120 | 123..=126 => &[4, 6, 7, 608],
        113 | 116 | 118 => &[4, 6],
        115 => &[4, 6, 7, actor_spell::CAPABILITY_SPELL_AIM_MODE_V1],
        _ => &[4, 6, 7],
    };
    // serve_admitted takes the negotiated selection. Target aim is a Bundle World offer.
    let offered = if case == 115 {
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
    } else {
        owner.offered_capabilities()
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offered, capabilities).ok_or("Find Fiend capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    let spell = (1..=owner.spells.source_len())
        .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
        .find(|i| {
            owner
                .spells
                .indexed(*i)
                .is_some_and(|s| s.name == "Find Fiend")
        })
        .ok_or("Find Fiend index")?;
    let intent = actor_spell::SpellCastIntent {
        spell,
        target: if case == 110 {
            actor_spell::SpellTarget::AttackTarget
        } else {
            actor_spell::SpellTarget::None
        },
        aim_at_target: case == 110,
    };
    let command = if explicit {
        (
            wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
            wire::encode_parameter_spell_cast_intent(&wire::ParameterSpellCastIntent {
                intent,
                parameter: None,
            })
            .map_err(debug)?,
        )
    } else if spoken {
        (
            chat::COMMAND_TYPE_CHAT_INTENT,
            chat::encode_chat_intent(&chat::ChatIntent::Say {
                mode: chat::ChatSpeechMode::Say,
                text: "exiva moe res".into(),
            })
            .map_err(debug)?,
        )
    } else if case == 115 {
        (
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            actor_spell::encode_aimed_spell_cast_intent(&actor_spell::AimedSpellCastIntent {
                intent,
                aim_mode: Some(actor_spell::SpellAimMode::Target),
            })
            .map_err(debug)?,
        )
    } else {
        (
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            actor_spell::encode_spell_cast_intent(&intent),
        )
    };
    let caster = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let muted = matches!(case, 116 | 118);
    let without_feedback = case == 113 || muted;
    if case == 116 {
        owner.states.test_owner_time.store(1_001, std::sync::atomic::Ordering::Relaxed);
        crate::gameplay_transport::actor_spell::tests::gate_player(
            &mut *owner.states.spell_states.lock().await,
            caster,
            session,
            "muted",
        );
    }
    let staff = if case == 118 || mute_after_timeout {
        let signing = super::super::staff_fixtures::Signing::new()?;
        signing.bootstrap(h).await?;
        let fence = current_fence(owner, session).await?.item_fence();
        if case == 118 {
            let issued = commit_staff_mute(owner.root, owner.character, owner.holder, fence, &signing).await?;
            let ends_at = owner
                .root
                .staff_mute_for_session(owner.character, owner.holder, fence)
                .await?
                .ok_or("durable staff sanction")?;
            assert!(ends_at > issued);
            assert!(owner.staff_muted(session).await);
        }
        Some((signing, fence))
    } else {
        None
    };
    let staff_writer = if let (true, Some((signing, _))) = (mute_after_timeout, &staff) {
        let root = h.independent_root()?;
        root.await_ready().await?;
        root.configure_staff(Some(signing.config.clone())).await.map_err(debug)?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        Some((root, seal))
    } else {
        None
    };
    let staff_authority = if let Some((root, seal)) = &staff_writer {
        Some(root.open_character_authority(seal).await.map_err(debug)?)
    } else {
        None
    };
    let mut commands = vec![command.clone()];
    if relocated {
        commands.push(command);
    }
    let starting_mana = if without_feedback || mute_after_timeout || matches!(case, 119 | 124) {
        Some(mana(owner, caster, session).await?)
    } else {
        None
    };
    let cast = exchange(
        owner,
        &mut admitted,
        &commands,
        false,
        !explicit && !without_feedback && !mute_after_timeout,
    );
    let retry_barrier = mute_after_timeout.then(|| Arc::new((Notify::new(), Notify::new())));
    let cast = async {
        match &retry_barrier {
            Some(barrier) => FIND_FIEND_RETRY_BARRIER.scope(Arc::clone(barrier), cast).await,
            None => cast.await,
        }
    };
    let (results, feedback) = if matches!(case, 112 | 114 | 117 | 123..=128) || expiry {
        let mut tx = h.pool.begin().await?;
        let blocker = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *tx)
            .await?;
        let blocked_query = if case == 117 {
            let world = id(42).iter().map(|byte| format!("{byte:02x}")).collect::<String>();
            sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
                .bind(world)
                .execute(&mut *tx)
                .await?;
            "%pg_advisory_xact_lock(45,%"
        } else if case == 120 {
            sqlx::query("LOCK TABLE game_character_bestiary_progress IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *tx)
                .await?;
            "%FROM game_character_bestiary_progress%"
        } else {
            sqlx::query("LOCK TABLE game_spell_parameter_results IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *tx)
                .await?;
            "%FROM game_spell_parameter_results%"
        };
        let observe = async {
            let observed: TestResult = async {
                wait_until_blocked(h, blocker, blocked_query).await?;
                if let (Some((signing, fence)), Some((root, _)), Some(authority), Some(barrier)) =
                    (&staff, &staff_writer, &staff_authority, &retry_barrier)
                {
                    // The first pass must yield its admission lock before the signed
                    // writer starts. Keep the cast parked until the mute is committed.
                    tokio::time::timeout(Duration::from_secs(15), barrier.0.notified()).await?;
                    commit_staff_mute(root, authority, &h.node, *fence, signing).await?;
                } else if case == 123 {
                    // Keep the result relation locked through the first pass's timeout.
                    wait_for_blocked_state(h, blocker, blocked_query, false).await?;
                } else if case == 124 {
                    let mut runtime =
                        tokio::time::timeout(Duration::from_millis(500), owner.runtime.lock())
                            .await?;
                    install_runtime_mute(&mut runtime, caster, session, owner.owner_now())?;
                } else if relocated {
                    let mut runtime =
                        tokio::time::timeout(Duration::from_millis(500), owner.runtime.lock())
                            .await?;
                    let from = runtime.read_actor_position(caster).map_err(debug)?;
                    let mut to = from.position();
                    to.x += 1;
                    runtime
                        .relocate_arena_player(caster, session, from, to)
                        .map_err(debug)?;
                    drop(runtime);
                    if case == 125 {
                        wait_for_blocked_state(h, blocker, blocked_query, false).await?;
                    }
                } else if expiry {
                    let runtime =
                        tokio::time::timeout(Duration::from_millis(500), owner.runtime.lock())
                            .await?;
                    let position = runtime
                        .read_actor_position(caster)
                        .map_err(debug)?
                        .position();
                    let first = runtime
                        .nearest_fiendish(position, owner.owner_now().get())
                        .ok_or("nearest before expiry")?;
                    owner
                        .states
                        .test_owner_time
                        .store(first.reverts_at + 1, std::sync::atomic::Ordering::Relaxed);
                    let next = runtime.nearest_fiendish(position, owner.owner_now().get());
                    assert_eq!(next.is_some(), case != 119);
                } else {
                    let position = tokio::time::timeout(
                        Duration::from_millis(500),
                        owner.observe_actor_position(observer),
                    )
                    .await;
                    if !position.is_ok_and(|position| position.is_some()) {
                        return Err("position observation blocked behind Find Fiend SQL".into());
                    }
                }
                Ok(())
            }
            .await;
            let released = tx.rollback().await;
            if let Some(barrier) = &retry_barrier {
                barrier.1.notify_one();
            }
            released?;
            observed
        };
        let (cast, observed) = tokio::join!(cast, observe);
        observed?;
        cast?
    } else {
        cast.await?
    };
    let (status, payload) = results.first().ok_or("Find Fiend result")?;
    if relocated {
        assert_eq!(*status, CommandStatus::Rejected);
        let relocated = wire::decode_parameter_spell_cast_result(payload).map_err(debug)?;
        assert_eq!(
            relocated.disposition,
            actor_spell::SpellCastDisposition::Rejected
        );
        assert!(relocated.feedback.is_none());
        let (status, payload) = results.get(1).ok_or("Find Fiend result after relocation")?;
        assert_eq!(*status, CommandStatus::Accepted);
        let subsequent = wire::decode_parameter_spell_cast_result(payload).map_err(debug)?;
        assert_eq!(
            subsequent.disposition,
            actor_spell::SpellCastDisposition::Cast
        );
        assert!(subsequent.feedback.is_some());
        return Ok(());
    }
    if case == 119 {
        assert_eq!(*status, CommandStatus::Rejected);
        let result = wire::decode_parameter_spell_cast_result(payload).map_err(debug)?;
        assert_eq!(
            result.disposition,
            actor_spell::SpellCastDisposition::Rejected
        );
        let result = result.feedback.ok_or("no-fiend feedback")?;
        assert_eq!(
            result.text,
            "At the moment there is no fiend with special loot roaming this world."
        );
        assert_eq!(result.effect, wire::PrivateSpellEffect::Poff);
        assert_eq!(Some(mana(owner, caster, session).await?), starting_mana);
        assert!(feedback.is_empty());
        assert!(owner.states.chat.drain(observer_session).is_empty());
        return Ok(());
    }
    if case == 124 || mute_after_timeout {
        assert_eq!(*status, CommandStatus::Rejected);
        if explicit {
            let result = wire::decode_parameter_spell_cast_result(payload).map_err(debug)?;
            assert_eq!(result.disposition, actor_spell::SpellCastDisposition::Rejected);
            assert!(result.feedback.is_none());
        } else if spoken {
            assert_eq!(
                chat::decode_chat_intent_result(payload).map_err(debug)?.disposition,
                chat::ChatDisposition::Rejected
            );
        } else {
            assert_eq!(
                actor_spell::decode_spell_cast_result(payload).map_err(debug)?,
                actor_spell::SpellCastDisposition::Rejected
            );
        }
        assert_eq!(Some(mana(owner, caster, session).await?), starting_mana);
        assert!(feedback.is_empty());
        return Ok(());
    }
    if let Some(starting_mana) = starting_mana {
        assert_eq!(mana(owner, caster, session).await?, starting_mana);
        let (expected_status, expected_disposition) = if muted {
            (CommandStatus::Rejected, actor_spell::SpellCastDisposition::Rejected)
        } else {
            (CommandStatus::Accepted, actor_spell::SpellCastDisposition::NotAvailable)
        };
        assert_eq!(*status, expected_status);
        assert_eq!(actor_spell::decode_spell_cast_result(payload).map_err(debug)?, expected_disposition);
        assert!(feedback.is_empty());
        return Ok(());
    }
    assert_eq!(*status, CommandStatus::Accepted);
    let expected = if expiry {
        "The monster is standing next to you. Be prepared to find a creature of difficulty level \"Unknown\"."
    } else {
        "The monster is below you. Be prepared to find a creature of difficulty level \"Unknown\"."
    };
    if explicit {
        let result = wire::decode_parameter_spell_cast_result(payload).map_err(debug)?;
        assert_eq!(result.disposition, actor_spell::SpellCastDisposition::Cast);
        if matches!(case, 111 | 120 | 123) {
            let feedback = result.feedback.ok_or("private Find Fiend result")?;
            if expiry {
                assert!(feedback.text.starts_with(expected), "{}", feedback.text);
            } else {
                assert_eq!(feedback.text, expected);
            }
            assert_eq!(feedback.effect, wire::PrivateSpellEffect::MagicBlue);
        }
        assert!(feedback.is_empty());
    } else {
        if spoken {
            assert_eq!(
                chat::decode_chat_intent_result(payload)
                    .map_err(debug)?
                    .disposition,
                chat::ChatDisposition::Ok
            );
        } else {
            assert_eq!(
                actor_spell::decode_spell_cast_result(payload).map_err(debug)?,
                actor_spell::SpellCastDisposition::Cast
            );
        }
        assert!(
            feedback
                .iter()
                .any(|line| matches!(line, chat::ChatLine::Private {
            speaker_name, text
        } if speaker_name == "Game" && if expiry { text.starts_with(expected) } else { text == expected })),
            "{feedback:?}"
        );
    }
    assert!(owner.states.chat.drain(observer_session).is_empty());
    Ok(())
}

async fn mana(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    let (runtime, states, _) = owner.lock_spell_cast_owners(false).await;
    let (_, vitals) =
        crate::gameplay_transport::actor_spell::observe_vitals(&runtime, &states, actor, session)
            .ok_or("caster vitals")?;
    Ok(vitals.mana)
}

async fn wait_until_blocked(h: &Harness, blocker: i32, blocked_query: &str) -> TestResult {
    wait_for_blocked_state(h, blocker, blocked_query, true).await
}

async fn wait_for_blocked_state(
    h: &Harness,
    blocker: i32,
    blocked_query: &str,
    expected: bool,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)) AND query LIKE $2)",
            )
            .bind(blocker)
            .bind(blocked_query)
            .fetch_one(&h.pool)
            .await?;
            if blocked == expected {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await??;
    Ok(())
}

pub(in crate::gameplay_transport::postgres_tests) fn install_runtime_mute(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> TestResult {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_entities::{ActorConditionTransition, ConditionSource};
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let values = ConditionValues::gate("muted", 10_000).ok_or("mute condition values")?;
    let definition = ConditionDefinition::new("cond.gate", 1, values).ok_or("mute definition")?;
    let root = GameplayDecisionRoot::from_bytes([5; 32]);
    let transition = ActorConditionTransition::Apply {
        definition: &definition,
        source: ConditionSource {
            actor,
            session: Some(session),
            kind: ConditionSourceKind::SelfUse,
        },
        immunities: &[],
        facts: ApplicationFacts {
            now: now.get(),
            base_speed: 220,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes([6; 16]),
        },
    };
    let plan = runtime
        .prepare_actor_condition(actor, Some(session), transition, now)
        .map_err(debug)?;
    assert!(runtime.commit_actor_condition(&plan, now).map_err(debug)?);
    Ok(())
}

async fn commit_staff_mute(
    root: &crate::durability::DurabilityRoot,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    holder: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    signing: &super::super::staff_fixtures::Signing,
) -> TestResult<u64> {
    use crate::durability::staff::rules::Action;
    use super::super::staff_fixtures::{canonical, hex};
    use crate::durability::{DurabilityError, SqlxFailureClass};
    use oteryn_protocol_oteryn::staff;

    fn clock() -> Option<(u64, u64)> {
        let now = u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok()?;
        Some((now, now))
    }

    let (now, _) = clock().ok_or("staff fixture clock")?;
    let mute = signing.request(
        2,
        &signing.config.newest_activation_sha256,
        120,
        now,
        Action::Mute {
            character_id: hex(fence.character_id.as_bytes()),
            duration_ms: "60000".into(),
        },
    );
    let envelope = signing.sign(&canonical(&mute)?, false)?;
    let retry = crate::gameplay_transport::AdmissionRetryBudget::for_root(&fence.game_session_id, root);
    let result = retry
        .retry_command_guard(async || {
            root.submit_staff(authority, holder, fence, envelope.clone(), false, clock)
                .await
                .map_err(|error| match error {
                    DurabilityError::Database(SqlxFailureClass::RetryableStatement) => {
                        DurabilityError::RootNotReady
                    }
                    error => error,
                })
        })
        .await?
        .ok_or("committed staff mute")?;
    assert_eq!(staff::decode_result(&result)?.disposition, 1);
    Ok(now)
}
