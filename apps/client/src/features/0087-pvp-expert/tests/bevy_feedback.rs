use super::*;
use crate::play::{feature_0086_house_transfer::protocol::refusal_peer, run_session};
use oteryn_session::test_support::wire::{self, attack, pvp_expert as expert};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[test]
fn red_fist_refusal_feedback_reaches_battle_hud() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(refusal_peer::DEADLINE, red_fist_refusal()).await?
                })
        })?
        .join()
        .map_err(|_| "Red Fist refusal thread failed")?
}

async fn red_fist_refusal() -> Result<(), Error> {
    use wire::world_spatial_entities as spatial;

    let initial = expert::ExpertFightModes::default();
    let modes = expert::encode_expert_fight_modes(&initial);
    let combat = attack::encode_actor_combat_state(&attack::ActorCombatState {
        target: None,
        modes: initial.modes,
        in_fight: false,
    })
    .map_err(|error| format!("{error:?}"))?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let own = spatial::WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: spatial::EntityKind::Player,
        entity: spatial::EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position,
        detail: spatial::EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let world =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: own.entity.identity,
            entities: vec![own],
        })
        .map_err(|error| format!("{error:?}"))?;
    let (session, mut peer) = refusal_peer::admit(
        &[
            spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            attack::CAPABILITY_ATTACK_V1,
            expert::CAPABILITY_PVP_EXPERT_V1,
        ],
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &world,
            },
            wire::DomainSnapshot {
                domain_id: attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                revision: 1,
                snapshot_type: attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                payload: &combat,
            },
            wire::DomainSnapshot {
                domain_id: expert::STATE_DOMAIN_EXPERT_FIGHT_MODES,
                revision: 1,
                snapshot_type: 1,
                payload: &modes,
            },
        ],
    )
    .await?;
    let (mut app, commands, outbox) =
        super::super::tests::app().map_err(|error| error.to_string())?;
    let task = tokio::spawn(run_session(session, commands, outbox));
    while link(&app)?.pvp_expert_panel().confirmed != Some(initial)
        || link(&app)?.battle_panel().combat.is_none()
    {
        tokio::task::yield_now().await;
    }
    app.update();
    let control = |app: &mut App, find: fn(Command) -> bool| {
        app.world_mut()
            .query::<(Entity, &HudAction)>()
            .iter(app.world())
            .find_map(|(entity, action)| find(action.command).then_some(entity))
    };
    let toggle = control(&mut app, |command| matches!(command, Command::ToggleExpert))
        .ok_or("expert toggle missing")?;
    let group = app
        .world_mut()
        .query_filtered::<Entity, With<super::super::ExpertControls>>()
        .single(app.world())?;
    assert_eq!(
        app.world()
            .get::<Node>(toggle)
            .ok_or("toggle node")?
            .display,
        Display::Flex
    );
    for expected in [Display::Grid, Display::None, Display::Grid] {
        app.world_mut().trigger(Activate { entity: toggle });
        app.update();
        assert_eq!(
            app.world().get::<Node>(group).ok_or("expert grid")?.display,
            expected
        );
    }
    let red_fist = control(&mut app, |command| matches!(command, Command::Expert(3)))
        .ok_or("Red Fist button missing")?;
    assert!(app.world().get::<InteractionDisabled>(red_fist).is_none());
    app.world_mut().trigger(Activate { entity: red_fist });
    assert!(link(&app)?.pvp_expert_panel().pending);

    let frame = oteryn_session::read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT
    );
    assert_eq!(
        expert::decode_expert_fight_modes(command.payload).map_err(|error| format!("{error:?}"))?,
        expert::ExpertFightModes {
            expert: expert::ExpertMode::RedFist,
            ..initial
        }
    );
    // Open PvP rejects Red Fist for a black-skulled actor with this disposition and no state delta.
    let payload = attack::encode_attack_intent_result(attack::AttackIntentDisposition::Rejected);
    let result = wire::encode_command_result(
        1,
        1,
        command.command_id,
        wire::CommandStatus::Rejected,
        &payload,
    )?;
    oteryn_session::write_frame(&mut peer, &result).await?;
    while link(&app)?.pvp_expert_panel().pending {
        tokio::task::yield_now().await;
    }
    let panel = link(&app)?.pvp_expert_panel();
    assert_eq!(panel.confirmed, Some(initial));
    assert_eq!(panel.feedback, "The server refused the expert mode request");

    app.update();
    let mut feedback = app.world_mut().query_filtered::<&Text, With<Feedback>>();
    assert_eq!(feedback.single(app.world())?.0, panel.feedback);

    task.abort();
    Ok(())
}

fn link(app: &App) -> Result<&crate::play::PlayLink, Error> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}
