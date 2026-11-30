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
    let explicit = matches!(case, 111 | 112 | 114);
    let capabilities: &[u32] = match case {
        111 => &[4, 6, 608],
        112 | 114 => &[4, 6, 7, 608],
        113 => &[4, 6],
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
    let mut commands = vec![command.clone()];
    if case == 114 {
        commands.push(command);
    }
    let starting_mana = if case == 113 {
        Some(mana(owner, caster, session).await?)
    } else {
        None
    };
    let cast = exchange(
        owner,
        &mut admitted,
        &commands,
        false,
        !explicit && case != 113,
    );
    let (results, feedback) = if matches!(case, 112 | 114) {
        let mut tx = h.pool.begin().await?;
        let blocker = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("LOCK TABLE game_spell_parameter_results IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let observe = async {
            let observed: TestResult = async {
                wait_until_blocked(h, blocker).await?;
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
                    assert!(
                        position.is_ok_and(|position| position.is_some()),
                        "position observation blocked behind the Find Fiend SQL read"
                    );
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
    assert_eq!(*status, CommandStatus::Accepted);
    if let Some(starting_mana) = starting_mana {
        assert_eq!(mana(owner, caster, session).await?, starting_mana);
        assert_eq!(
            actor_spell::decode_spell_cast_result(payload).map_err(debug)?,
            actor_spell::SpellCastDisposition::NotAvailable
        );
        assert!(feedback.is_empty());
        return Ok(());
    }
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
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let (_, vitals) =
        crate::gameplay_transport::actor_spell::observe_vitals(&runtime, &states, actor, session)
            .ok_or("caster vitals")?;
    Ok(vitals.mana)
}

async fn wait_until_blocked(h: &Harness, blocker: i32) -> TestResult {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)) AND query LIKE '%FROM game_spell_parameter_results%')",
            )
            .bind(blocker)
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
