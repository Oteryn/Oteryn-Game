//! The target frame and the health bar over a creature that the server moves and wounds.
use super::*;
use crate::play::mailbox::lock;

impl Client {
    /// The top left corner of the drawn target frame.
    pub(super) fn target_frame(&self) -> Result<[f32; 2], Failure> {
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let edges = |size: [f32; 2]| -> Vec<[f32; 2]> {
            scene
                .sprites()
                .instances()
                .iter()
                .filter(|quad| quad.size == size)
                .map(|quad| quad.position)
                .collect()
        };
        match (edges([side, 2.]).as_slice(), edges([2., side]).as_slice()) {
            ([top, bottom], [left, right])
                if near(*top, *left)
                    && near(*bottom, [top[0], top[1] + side - 2.])
                    && near(*right, [left[0] + side - 2., left[1]]) =>
            {
                Ok(*top)
            }
            other => Err(format!("the target frame is drawn as {other:?}").into()),
        }
    }

    /// The place and the health shown by the only bar over another actor.
    pub(super) fn health_bar(&self) -> Result<([f32; 2], u8), Failure> {
        let bars = self.view.creature_health_bars();
        let others: Vec<_> = bars.iter().filter(|bar| !bar.own).collect();
        match others.as_slice() {
            [bar] => Ok((bar.at, bar.health)),
            other => Err(format!("{} health bars over other actors", other.len()).into()),
        }
    }
}

#[test]
fn target_frame_and_health_bar_follow_a_gliding_creature() -> TestResult {
    async fn scenario(mut client: Client, [mut rat, _]: [Remote; 2]) -> TestResult {
        const STEP_MS: u32 = 400;
        // The frame around the opponent is an option.
        let mut preferences = client.view.preferences().clone();
        preferences.game_window.combat_frames = true;
        client
            .view
            .set_preferences(preferences)
            .map_err(|error| format!("{error:?}"))?;
        lock(&client.link.mailbox).battle.combat = Some(oteryn_session::ActorCombatState {
            target: Some(rat.entity.entity),
            modes: oteryn_session::FightModes::DEFAULT,
            in_fight: true,
        });
        client
            .view
            .tick(&client.link)
            .map_err(|end| format!("{end:?}"))?;
        let start = Instant::now();
        client.frame(start)?;
        let from = client.tile(&rat);
        assert!(near(client.target_frame()?, from));
        let (bar, health) = client.health_bar()?;
        assert_eq!(health, 100);
        let above = [bar[0] - from[0], bar[1] - from[1]];

        rat.step(WEST, STEP_MS);
        client.receive(&rat).await?;
        let to = client.tile(&rat);
        assert!(near(
            to,
            [
                from[0] - client.view.scene().view().tile_px() as f32,
                from[1]
            ]
        ));
        for elapsed in [0, 100, 200, 300, STEP_MS] {
            client.frame(start + Duration::from_millis(u64::from(elapsed)))?;
            let part = elapsed as f32 / STEP_MS as f32;
            let at = [from[0] + (to[0] - from[0]) * part, from[1]];
            let frame = client.target_frame()?;
            assert!(
                near(frame, at),
                "{elapsed} ms into the step the target frame is at {frame:?}, not {at:?}"
            );
            let (bar, health) = client.health_bar()?;
            assert!(
                near(bar, [at[0] + above[0], at[1] + above[1]]),
                "{elapsed} ms into the step the health bar is at {bar:?} over {at:?}"
            );
            assert_eq!(health, 100);
        }

        // The server reports a wound: the bar shrinks where the creature stands.
        if let EntityDetail::Actor { health_percent, .. } = &mut rat.entity.detail {
            *health_percent = 40;
        }
        client.receive(&rat).await?;
        let (bar, health) = client.health_bar()?;
        assert_eq!(health, 40);
        assert!(near(bar, [to[0] + above[0], to[1] + above[1]]));
        assert!(near(client.target_frame()?, to));
        Ok(())
    }
    run(scenario)
}
