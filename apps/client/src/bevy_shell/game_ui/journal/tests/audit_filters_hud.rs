use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::Stepper,
};
use oteryn_client_runtime::{
    cyclopedia_character::{GeneralStats, TabExtension, TabView},
    raw_feature::FeatureCommand,
};
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::time::Duration;
use tokio::sync::oneshot;

struct HudPeer {
    ready: Option<oneshot::Sender<()>>,
    response: Option<oneshot::Receiver<GatedCommandResult>>,
}

impl Stepper for HudPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 199 | 487)
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> std::result::Result<GatedCommandResult, SessionError> {
        assert_eq!((command.capability, command.kind), (199, 388));
        assert_eq!(command.payload, [1, 0, 0, 1]);
        self.response
            .take()
            .ok_or(SessionError::SessionUnusable)?
            .await
            .map_err(|_| SessionError::SessionUnusable)
    }

    async fn serve(&mut self, _duration: Duration) -> std::result::Result<(), SessionError> {
        if let Some(ready) = self.ready.take() {
            let _ = ready.send(());
        }
        tokio::task::yield_now().await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> std::result::Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: CombatCommand,
    ) -> std::result::Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> std::result::Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

#[test]
fn spell_list_reopened_after_newer_hud_stats_success_has_no_stale_refusal() -> Result {
    run_hud_test(|| {
        check_hud_refresh(JournalReply::BeforeHover)?;
        check_hud_refresh(JournalReply::AfterHover)
    })
}

#[test]
fn spell_list_reopened_my_vocation_waiting_clears_after_hud_success() -> Result {
    run_hud_test(|| check_hud_refresh(JournalReply::AfterReclick))
}

fn run_hud_test(check: fn() -> Result) -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || check().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "HUD statistics test panicked")??;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JournalReply {
    BeforeHover,
    AfterHover,
    AfterReclick,
}

fn check_hud_refresh(timing: JournalReply) -> Result {
    let (app, commands, outbox) =
        crate::bevy_shell::game_ui::hud::tests::unstarted_app(false, None)?;
    let (mut app, commands, outbox, original_id) = start_vocation_lookup_in(app, commands, outbox)?;
    activate_spell_control(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    if timing == JournalReply::BeforeHover {
        refuse_statistics(&outbox, original_id);
    }
    let (ready, started) = oneshot::channel();
    let (send, response) = oneshot::channel();
    let peer = HudPeer {
        ready: Some(ready),
        response: Some(response),
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(async {
            let task = tokio::spawn(crate::play::run_session(peer, commands, outbox.clone()));
            tokio::time::timeout(Duration::from_secs(5), started).await??;
            hover_skills_summary(&mut app)?;
            assert!(journal_play_link(&app)?.own_hud_vocation().1);
            if timing == JournalReply::AfterHover {
                refuse_statistics(&outbox, original_id);
                assert!(
                    !journal_play_link(&app)?
                        .cyclopedia_character_panel()
                        .pending
                );
            }
            open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
            app.update();
            app.update();
            if timing == JournalReply::AfterReclick {
                activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
                app.update();
                assert!(
                    journal_status_is(&mut app, "Waiting for the server")
                        || journal_status_is(&mut app, WAITING_FOR_VOCATION)
                );
                refuse_statistics(&outbox, original_id);
            }
            let refusal_while_pending = journal_status_is(&mut app, STATS_REFUSAL);
            send.send(GatedCommandResult {
                command_id: 3,
                server_sequence: 3,
                ..result(
                    TabView::GeneralStats(GeneralStats::default())
                        .encode_extended(&TabExtension {
                            vocation_id: Some(7),
                            deaths: None,
                        })
                        .map_err(|_| "general stats")?,
                )
            })
            .map_err(|_| "HUD query ended before the reply")?;
            tokio::time::timeout(Duration::from_secs(5), async {
                while journal_play_link(&app)?.own_hud_vocation() != (Some(7), false) {
                    tokio::task::yield_now().await;
                }
                Ok::<(), &'static str>(())
            })
            .await??;
            task.abort();
            assert!(task.await.is_err_and(|error| error.is_cancelled()));
            app.update();
            assert!(
                app.world_mut()
                    .query_filtered::<&Text, With<Status>>()
                    .iter(app.world())
                    .next()
                    .is_some()
            );
            assert!(
                !journal_status_is(&mut app, STATS_REFUSAL),
                "The newer HUD statistics success must clear the old Journal refusal"
            );
            assert!(
                !journal_status_is(&mut app, "Waiting for the server")
                    && !journal_status_is(&mut app, WAITING_FOR_VOCATION),
                "The HUD confirmed the vocation but the Journal still displays a waiting message"
            );
            assert_eq!(
                journal_play_link(&app)?
                    .cyclopedia_character_panel()
                    .own_vocation_id,
                Some(7)
            );
            assert!(
                !refusal_while_pending,
                "The newer HUD request must clear the refusal when queued"
            );
            Ok(())
        })
}

fn hover_skills_summary(app: &mut App) -> Result {
    let world = app.world_mut();
    world
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .tooltips_enabled = true;
    let summary = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "Skills base").then_some(entity))
        .ok_or("Skills summary")?;
    world
        .entity_mut(summary)
        .insert(bevy::picking::hover::Hovered(true));
    app.update();
    Ok(())
}
