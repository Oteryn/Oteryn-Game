use super::run_session;
use crate::{
    input::StepDir,
    play::{PlayView, play_channel, tests::tests_audit::wire_admission},
};
use oteryn_client_ui::personal_map_marks::{PersonalMapMark, PersonalMapMarks};
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{read_frame, write_frame};
use std::time::Duration;

pub(super) type Error = Box<dyn std::error::Error + Send + Sync>;

pub(super) fn scenario(
    test: impl Future<Output = Result<(), Error>> + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async { tokio::time::timeout(Duration::from_secs(15), test).await? })
        })?
        .join()
        .map_err(|_| "wire scenario panicked")?
}

pub(super) fn tick(view: &mut PlayView, link: &crate::play::PlayLink) -> Result<(), Error> {
    view.tick(link).map_err(|error| format!("{error:?}").into())
}

/// Waits for `wire` while the game goes on: a read waits until the view has taken the answer of
/// the player's step.
async fn playing<T, E: Into<Error>>(
    view: &mut PlayView,
    link: &crate::play::PlayLink,
    wire: impl Future<Output = Result<T, E>>,
) -> Result<T, Error> {
    let mut wire = std::pin::pin!(wire);
    loop {
        tick(view, link)?;
        tokio::select! {
            read = &mut wire => return read.map_err(Into::into),
            () = tokio::time::sleep(Duration::from_millis(20)) => {}
        }
    }
}

#[test]
fn manual_blocked_step_refreshes_projected_marks_before_idle_deadline() -> Result<(), Error> {
    scenario(manual_step_marks(ManualInput::Arrow))
}

#[test]
fn repeated_arrow_key_refreshes_projected_marks_before_idle_deadline() -> Result<(), Error> {
    scenario(manual_step_marks(ManualInput::Held))
}

#[test]
fn touch_press_and_release_refresh_projected_marks_once() -> Result<(), Error> {
    scenario(manual_step_marks(ManualInput::Touch))
}

enum ManualInput {
    Arrow,
    Held,
    Touch,
}

async fn manual_step_marks(input: ManualInput) -> Result<(), Error> {
    use crate::play::{TouchPhase, feature_0233_touch_controls::state::Layout};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (session, mut peer) = wire_admission(1, &[3, 4, 6, 18, 451], None).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    let frame = read_frame(&mut peer).await?;
    let initial = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(initial.command_type, 741);
    let marks = PersonalMapMarks::default()
        .encode()
        .ok_or("initial marks")?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            41,
            initial.command_id,
            wire::CommandStatus::Accepted,
            &marks,
        )?,
    )
    .await?;
    let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
    tick(&mut view, &link)?;
    let layout = Layout::new(view.scene().view());
    let touch = [layout.center[0], layout.center[1] - 40.0 * layout.scale];
    match input {
        ManualInput::Arrow => view.arrow(StepDir::North),
        ManualInput::Held => {
            let direction = crate::input::arrow_step(
                &[NormalizedInputEvent::Key {
                    code: KeyCode::ARROW_UP,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::default(),
                    repeat: true,
                }],
                false,
            )
            .ok_or("held arrow did not route")?;
            view.arrow(direction);
        }
        ManualInput::Touch => view.touch_input(&link, 1, TouchPhase::Started, touch)?,
    }
    tick(&mut view, &link)?;
    if matches!(input, ManualInput::Touch) {
        view.touch_input(&link, 1, TouchPhase::Ended, touch)?;
    }
    let frame = read_frame(&mut peer).await?;
    let step = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(step.command_type, 1);
    let blocked =
        wire::world_spatial::encode_step_result(wire::world_spatial::StepDisposition::Blocked);
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            42,
            step.command_id,
            wire::CommandStatus::Accepted,
            &blocked,
        )?,
    )
    .await?;
    let next = tokio::time::timeout(
        Duration::from_secs(3),
        playing(&mut view, &link, read_frame(&mut peer)),
    )
    .await;
    assert!(
        next.is_ok(),
        "manual step must issue a 741 before the five-second idle poll"
    );
    let frame = next??;
    let refresh = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(refresh.command_type, 741);
    let marks = PersonalMapMarks(vec![PersonalMapMark {
        key: "manual".into(),
        x: 101,
        y: 200,
        floor: 7,
        text: "Manual refresh".into(),
    }]);
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            43,
            refresh.command_id,
            wire::CommandStatus::Accepted,
            &marks.encode().ok_or("new marks")?,
        )?,
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            tick(&mut view, &link)?;
            if crate::play::feature_local_minimap::state::lock(&view.minimap).quest_marks == marks {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok::<(), Error>(())
    })
    .await??;
    drop(link);
    task.await?;
    Ok(())
}

#[cfg(bevy_shell)]
pub(super) async fn container_wire(
    caps: &[u32],
) -> Result<
    (
        crate::play::PlayLink,
        tokio::io::DuplexStream,
        tokio::task::JoinHandle<()>,
    ),
    Error,
> {
    use oteryn_session::{
        ItemEntry, ItemHandle,
        container_tree::{ContainerView, ContainerViews},
    };
    use std::{num::NonZeroU32, time::Duration};
    let (session, mut peer) = wire_admission(1, caps, None).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    let views = ContainerViews {
        views: vec![
            ContainerView {
                view_id: 0,
                container_handle: ItemHandle::MIN,
                parent_handle: None,
                capacity: 10,
                entries: (3..=5)
                    .filter_map(ItemHandle::new)
                    .map(|handle| ItemEntry {
                        handle,
                        item_definition_ref: NonZeroU32::MIN,
                        appearance_id: 0,
                        count: NonZeroU32::MIN,
                        sub_type: 0,
                    })
                    .collect(),
                browse: None,
            },
            ContainerView {
                view_id: 1,
                container_handle: ItemHandle::MAX,
                parent_handle: None,
                capacity: 10,
                entries: Vec::new(),
                browse: None,
            },
        ],
    };
    let body = wire::container_tree::encode_container_views(&views)
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 41, 14, 1, 2, 1, &body)?,
    )
    .await?;
    while link
        .container_panel()
        .views
        .as_ref()
        .is_none_or(|views| views.views.len() != 2)
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok((link, peer, task))
}

#[test]
fn paced_retry_and_burst_share_one_marks_read() -> Result<(), Error> {
    use wire::world_spatial::{StepDisposition, StepResult, encode_step_result_paced};
    scenario(async {
        let (link, mut peer, task, mut view) = marks_session(&[3, 4, 6, 13, 18, 451]).await?;
        let mut seq = 42;
        view.arrow(StepDir::North);
        tick(&mut view, &link)?;
        let command = read_type(&mut peer, 1).await?;
        let early = encode_step_result_paced(
            StepResult {
                disposition: StepDisposition::TooEarly,
                step_wait_ms: 100,
            },
            true,
        )
        .map_err(oteryn_session::SessionError::WorldSpatial)?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, seq, command, wire::CommandStatus::Rejected, &early)?,
        )
        .await?;
        let command = read_type(&mut peer, 1).await?;
        seq += 1;
        let blocked = wire::world_spatial::encode_step_result(StepDisposition::Blocked);
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, seq, command, wire::CommandStatus::Accepted, &blocked)?,
        )
        .await?;
        for _ in 0..2 {
            while view.in_flight {
                tick(&mut view, &link)?;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // OTClient lets no step go for 250 ms after a refused one.
            view.steps.unlock();
            view.arrow(StepDir::North);
            tick(&mut view, &link)?;
            let command = read_type(&mut peer, 1).await?;
            seq += 1;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    seq,
                    command,
                    wire::CommandStatus::Accepted,
                    &blocked,
                )?,
            )
            .await?;
        }
        let frame = tokio::time::timeout(
            Duration::from_secs(3),
            playing(&mut view, &link, read_frame(&mut peer)),
        )
        .await;
        assert!(
            frame.is_ok(),
            "a paced retry and manual burst must produce a coalesced marks read"
        );
        let frame = frame??;
        let refresh = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(refresh.command_type, 741);
        let refresh = refresh.command_id;
        let empty = PersonalMapMarks::default().encode().ok_or("empty marks")?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                seq + 1,
                refresh,
                wire::CommandStatus::Accepted,
                &empty,
            )?,
        )
        .await?;
        assert!(
            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                .await
                .is_err(),
            "the burst produced another marks read"
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn manual_step_settling_at_idle_deadline_sends_one_read() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task, mut view) = marks_session(&[3, 4, 6, 18, 451]).await?;
        let initial = tokio::time::Instant::now();
        tokio::time::sleep_until(initial + Duration::from_millis(4200)).await;
        view.arrow(StepDir::North);
        tick(&mut view, &link)?;
        let step = read_type(&mut peer, 1).await?;
        tokio::time::sleep_until(initial + Duration::from_millis(5100)).await;
        let blocked =
            wire::world_spatial::encode_step_result(wire::world_spatial::StepDisposition::Blocked);
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 42, step, wire::CommandStatus::Accepted, &blocked)?,
        )
        .await?;
        let read = tokio::time::timeout(
            Duration::from_secs(1),
            playing(&mut view, &link, read_type(&mut peer, 741)),
        )
        .await;
        assert!(
            read.is_ok(),
            "coincident manual demand and idle deadline must issue a marks read"
        );
        let read = read??;
        let marks = PersonalMapMarks::default().encode().ok_or("empty marks")?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 43, read, wire::CommandStatus::Accepted, &marks)?,
        )
        .await?;
        assert!(
            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                .await
                .is_err(),
            "coincident input and timer must send exactly one read"
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn due_idle_marks_wait_for_respawn_and_acknowledgement() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task, mut view) = marks_session(&[3, 4, 6, 18, 451]).await?;
        let vitals = |health| {
            wire::actor_spell::encode_actor_vitals(&wire::actor_spell::ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            })
            .map_err(oteryn_session::SessionError::ActorSpell)
        };
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 42, 3, 0, 1, 1, &vitals(0)?)?,
        )
        .await?;
        while !crate::play::mailbox::lock(&link.mailbox).world_input_blocked() {
            tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            tokio::time::timeout(Duration::from_secs(6), read_frame(&mut peer))
                .await
                .is_err(),
            "the idle deadline must hold while dead"
        );
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 43, 3, 1, 2, 1, &vitals(150)?)?,
        )
        .await?;
        loop {
            tick(&mut view, &link)?;
            if view.acknowledge_death(&link) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let frame = tokio::time::timeout(Duration::from_secs(1), read_frame(&mut peer)).await;
        assert!(
            frame.is_ok(),
            "the due idle marks read must run on the first safe turn after respawn"
        );
        assert_eq!(
            wire::decode_wire_envelope(&frame??)?
                .client_command(1)?
                .command_type,
            741
        );
        drop(peer);
        task.await?;
        Ok(())
    })
}

#[test]
fn respawn_acknowledgement_demands_marks_before_the_idle_deadline() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task, mut view) = marks_session(&[3, 4, 6, 18, 451]).await?;
        let vitals = |health| {
            wire::actor_spell::encode_actor_vitals(&wire::actor_spell::ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            })
            .map_err(oteryn_session::SessionError::ActorSpell)
        };
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 42, 3, 0, 1, 1, &vitals(0)?)?,
        )
        .await?;
        while !crate::play::mailbox::lock(&link.mailbox).world_input_blocked() {
            tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                .await
                .is_err(),
            "the marks read must wait while dead"
        );
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 43, 3, 1, 2, 1, &vitals(150)?)?,
        )
        .await?;
        loop {
            tick(&mut view, &link)?;
            if view.acknowledge_death(&link) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let request = tokio::time::timeout(Duration::from_secs(1), read_type(&mut peer, 741)).await;
        assert!(
            request.is_ok(),
            "respawn must demand marks before the five-second idle deadline"
        );
        request??;
        drop(peer);
        task.await?;
        Ok(())
    })
}

pub(super) async fn marks_session(
    caps: &[u32],
) -> Result<
    (
        crate::play::PlayLink,
        tokio::io::DuplexStream,
        tokio::task::JoinHandle<()>,
        PlayView,
    ),
    Error,
> {
    let (session, mut peer) = wire_admission(1, caps, None).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    let command = read_type(&mut peer, 741).await?;
    let marks = PersonalMapMarks::default()
        .encode()
        .ok_or("initial marks")?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, 41, command, wire::CommandStatus::Accepted, &marks)?,
    )
    .await?;
    let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
    tick(&mut view, &link)?;
    Ok((link, peer, task, view))
}

async fn read_type(peer: &mut tokio::io::DuplexStream, kind: u32) -> Result<u64, Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, kind);
    Ok(command.command_id)
}
