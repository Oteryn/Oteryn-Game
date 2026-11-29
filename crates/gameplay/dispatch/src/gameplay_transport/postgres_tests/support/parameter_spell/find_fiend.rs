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
    let explicit = matches!(case, 111 | 112);
    let capabilities: &[u32] = if explicit {
        &[4, 6, 7, 608]
    } else {
        &[4, 6, 7]
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
            .ok_or("Find Fiend capabilities")?;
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
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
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
    } else {
        (
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            actor_spell::encode_spell_cast_intent(&intent),
        )
    };
    let commands = [command];
    let cast = exchange(owner, &mut admitted, &commands, false, !explicit);
    let (results, feedback) = if case == 112 {
        let mut tx = h.pool.begin().await?;
        let blocker = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("LOCK TABLE game_spell_parameter_results IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let observe = async {
            let observed = observe_while_blocked(h, owner, observer, blocker).await;
            tx.rollback().await?;
            observed
        };
        let (cast, observed) = tokio::join!(cast, observe);
        assert!(
            observed?,
            "position observation blocked behind the Find Fiend SQL read"
        );
        cast?
    } else {
        cast.await?
    };
    let (status, payload) = results.first().ok_or("Find Fiend result")?;
    assert_eq!(*status, CommandStatus::Accepted);
    let expected = "The monster is below you.";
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

async fn observe_while_blocked(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    blocker: i32,
) -> TestResult<bool> {
    let observed = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)) AND query LIKE '%FROM game_spell_parameter_results%')",
            )
            .bind(blocker)
            .fetch_one(&h.pool)
            .await?;
            if blocked {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok::<_, sqlx::Error>(
            tokio::time::timeout(Duration::from_millis(500), owner.observe_actor_position(observer))
                .await
                .is_ok_and(|position| position.is_some()),
        )
    }).await;
    Ok(observed??)
}
