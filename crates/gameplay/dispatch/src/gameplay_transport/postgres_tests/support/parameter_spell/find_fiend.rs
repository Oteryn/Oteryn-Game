use super::*;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_protocol_oteryn::actor_spell_v2 as wire;

pub(super) fn spawn(
    runtime: &mut ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: ExactActorRef,
) -> TestResult {
    let p = runtime
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    assert!(p.floor < 0);
    let policy = native
        .policies()
        .policies()
        .iter()
        .find(|policy| policy.forge_difficulty.is_some())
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
    let selected = Duration::from_mins(1).as_micros() as u64;
    runtime
        .drive_spawn_respawns(selected, |_, _| false)
        .map_err(debug)?;
    assert_eq!(
        runtime
            .nearest_fiendish(p, selected)
            .ok_or("live fiend")?
            .position
            .floor,
        p.floor - 1
    );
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
    let explicit = matches!(case, 111 | 112 | 114 | 117);
    let capabilities: &[u32] = match case {
        111 => &[4, 6, 608],
        112 | 114 | 117 => &[4, 6, 7, 608],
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
    } else if case == 109 {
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
    let _staff = if case == 118 {
        Some(commit_staff_mute(h, owner, session).await?)
    } else {
        None
    };
    let mut commands = vec![command.clone()];
    if case == 114 {
        commands.push(command);
    }
    let starting_mana = if without_feedback {
        Some(mana(owner, caster, session).await?)
    } else {
        None
    };
    let cast = exchange(
        owner,
        &mut admitted,
        &commands,
        false,
        !explicit && !without_feedback,
    );
    let (results, feedback) = if matches!(case, 112 | 114 | 117) {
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
        } else {
            sqlx::query("LOCK TABLE game_spell_parameter_results IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *tx)
                .await?;
            "%FROM game_spell_parameter_results%"
        };
        let observe = async {
            let observed: TestResult = async {
                wait_until_blocked(h, blocker, blocked_query).await?;
                if case == 114 {
                    let mut runtime =
                        tokio::time::timeout(Duration::from_millis(500), owner.runtime.lock())
                            .await?;
                    let from = runtime.read_actor_position(caster).map_err(debug)?;
                    let mut to = from.position();
                    to.x += 1;
                    runtime
                        .relocate_arena_player(caster, session, from, to)
                        .map_err(debug)?;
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
            tx.rollback().await?;
            observed
        };
        let (cast, observed) = tokio::join!(cast, observe);
        observed?;
        cast?
    } else {
        cast.await?
    };
    let (status, payload) = results.first().ok_or("Find Fiend result")?;
    if case == 114 {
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
    let expected = "The monster is below you. Be prepared to find a creature of difficulty level \"Unknown\".";
    if explicit {
        let result = wire::decode_parameter_spell_cast_result(payload).map_err(debug)?;
        assert_eq!(result.disposition, actor_spell::SpellCastDisposition::Cast);
        if case == 111 {
            let feedback = result.feedback.ok_or("private Find Fiend result")?;
            assert_eq!(feedback.text, expected);
            assert_eq!(feedback.effect, wire::PrivateSpellEffect::MagicBlue);
        }
        assert!(feedback.is_empty());
    } else {
        if case == 109 {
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
        } if speaker_name == "Game" && text == expected)),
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
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)) AND query LIKE $2)",
            )
            .bind(blocker)
            .bind(blocked_query)
            .fetch_one(&h.pool)
            .await?;
            if blocked {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await??;
    Ok(())
}

async fn commit_staff_mute(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult<super::super::staff_fixtures::Signing> {
    use crate::durability::staff::rules::Action;
    use super::super::staff_fixtures::{Signing, canonical, hex};
    use oteryn_protocol_oteryn::staff;

    fn clock() -> Option<(u64, u64)> {
        let now = u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok()?;
        Some((now, now))
    }

    let signing = Signing::new()?;
    signing.bootstrap(h).await?;
    let fence = current_fence(owner, session).await?.item_fence();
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
    let result = owner.root
        .submit_staff(owner.character, owner.holder, fence, signing.sign(&canonical(&mute)?, false)?, false, clock)
        .await?.ok_or("committed staff mute")?;
    assert_eq!(staff::decode_result(&result)?.disposition, 1);
    let ends_at = owner.root
        .staff_mute_for_session(owner.character, owner.holder, fence)
        .await?.ok_or("durable staff sanction")?;
    assert!(ends_at > now);
    assert!(owner.staff_muted(session).await);
    Ok(signing)
}
