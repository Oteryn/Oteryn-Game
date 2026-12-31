//! The target frame and the health bar over a creature that the server moves and wounds.
use super::*;
use crate::play::mailbox::lock;
use wire::analyser;

/// How long the square around an attacker stays (the reference client's timed square).
const SQUARE: Duration = Duration::from_millis(1000);

/// The server names who wounded the player.
const WITH_WOUNDS: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    analyser::CAPABILITY_ANALYSER_V1,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    wire::appearance::CAPABILITY_APPEARANCE_V1,
    analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];

fn wounds() -> Setup {
    Setup {
        caps: WITH_WOUNDS,
        ..Setup::default()
    }
}

impl Client {
    /// The server reports a wound dealt to the player by `attacker`; returns once the client
    /// applied it, with the moments before the report and after it.
    async fn wounded_by(&mut self, attacker: &Remote) -> Result<[Instant; 2], Failure> {
        let before = Instant::now();
        let mut hits = analyser::AnalyserPendingQueue::default();
        hits.push_attributed(
            &analyser::AnalyserFact::DamageInput {
                value: std::num::NonZeroU32::MIN,
                element: wire::damage_element::DamageElement::Physical,
                source: analyser::AnalyserDamageSource::Player,
            },
            Some(&attacker.entity.entity),
        )
        .map_err(|error| format!("hit: {error:?}"))?;
        let received = self.link.analyser_panel().received;
        let facts = hits.take_batch().ok_or("hit fact")?;
        self.send_delta(
            analyser::STATE_DOMAIN_ACTOR_ANALYSER,
            analyser::DELTA_TYPE_ANALYSER_FACTS_V1,
            &facts,
        )
        .await?;
        while self.link.analyser_panel().received == received {
            tokio::task::yield_now().await;
        }
        self.poll()?;
        Ok([before, Instant::now()])
    }

    /// How far north west of its tile the outfit of `actor` is drawn, on the screen.
    fn displaced(&self, actor: &Remote) -> [f32; 2] {
        let scale = self.view.scene().view().tile_px() as f32 / 32.;
        let displacement = actor.art.first().map_or([0; 2], |art| art.displacement);
        displacement.map(|by| by as f32 * scale)
    }

    /// Where `actor` is, for each black square drawn around it: 28 source pixels wide, two
    /// inside its picture and two thick.
    fn attack_squares(&self, actor: &Remote) -> Vec<[f32; 2]> {
        let scene = self.view.scene();
        let scale = scene.view().tile_px() as f32 / 32.;
        let [edge, inner] = [2. * scale, 28. * scale];
        let [left, top] = self.displaced(actor);
        let quads = scene.sprites().instances();
        let bar = |at: [f32; 2], size: [f32; 2]| {
            quads.iter().any(|quad| {
                quad.size == size
                    && near(quad.position, at)
                    && texel(scene.atlas(), quad.uv) == [0, 0, 0, 255]
            })
        };
        let mut squares: Vec<[f32; 2]> = Vec::new();
        for quad in quads.iter().filter(|quad| quad.size == [inner, edge]) {
            let [x, y] = quad.position;
            if bar([x, y], [inner, edge])
                && bar([x, y + inner - edge], [inner, edge])
                && bar([x, y], [edge, inner])
                && bar([x + inner - edge, y], [edge, inner])
            {
                squares.push([x - edge + left, y - edge + top]);
            }
        }
        squares
    }

    /// Where the target frame shows that `actor` is.
    pub(super) fn target_frame(&self, actor: &Remote) -> Result<[f32; 2], Failure> {
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let edge = side / 16.;
        let edges = |size: [f32; 2]| -> Vec<[f32; 2]> {
            scene
                .sprites()
                .instances()
                .iter()
                .filter(|quad| quad.size == size)
                .map(|quad| quad.position)
                .collect()
        };
        match (
            edges([side, edge]).as_slice(),
            edges([edge, side]).as_slice(),
        ) {
            ([top, bottom], [left, right])
                if near(*top, *left)
                    && near(*bottom, [top[0], top[1] + side - edge])
                    && near(*right, [left[0] + side - edge, left[1]]) =>
            {
                let displaced = self.displaced(actor);
                Ok([top[0] + displaced[0], top[1] + displaced[1]])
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
        assert!(near(client.target_frame(&rat)?, from));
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
            let frame = client.target_frame(&rat)?;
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
        assert!(near(client.target_frame(&rat)?, to));
        Ok(())
    }
    run(scenario)
}

/// The one atlas pixel that a plain-coloured quad shows.
fn texel(atlas: &AtlasImage, uv: [f32; 4]) -> [u8; 4] {
    let x = (uv[0] * atlas.width() as f32) as usize;
    let y = (uv[1] * atlas.height() as f32) as usize;
    let at = (y * atlas.width() as usize + x) * 4;
    let mut rgba = [0; 4];
    rgba.copy_from_slice(&atlas.rgba()[at..at + 4]);
    rgba
}

#[test]
fn a_square_marks_the_attacker_glides_with_it_and_goes() -> TestResult {
    async fn scenario(mut client: Client, [mut rat, _]: [Remote; 2]) -> TestResult {
        const STEP_MS: u32 = 400;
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
        client.frame(Instant::now())?;
        assert_eq!(client.attack_squares(&rat), Vec::<[f32; 2]>::new());

        // Only the one who hit is marked.
        let [before, after] = client.wounded_by(&rat).await?;
        client.frame(after)?;
        let from = client.tile(&rat);
        let squares = client.attack_squares(&rat);
        assert!(
            matches!(squares.as_slice(), [at] if near(*at, from)),
            "the attacker at {from:?} is marked at {squares:?}"
        );

        // It glides with the attacker, inside the frame of the attack target.
        rat.step(WEST, STEP_MS);
        client.receive(&rat).await?;
        let to = client.tile(&rat);
        for elapsed in [0, 100, 300, STEP_MS] {
            client.frame(after + Duration::from_millis(u64::from(elapsed)))?;
            let part = elapsed as f32 / STEP_MS as f32;
            let at = [from[0] + (to[0] - from[0]) * part, from[1]];
            let squares = client.attack_squares(&rat);
            assert!(
                matches!(squares.as_slice(), [square] if near(*square, at)),
                "{elapsed} ms into the step the square is at {squares:?}, not {at:?}"
            );
            assert!(near(client.target_frame(&rat)?, at));
        }

        client.frame(before + SQUARE - Duration::from_millis(1))?;
        assert_eq!(
            client.attack_squares(&rat).len(),
            1,
            "the square lasts a second"
        );
        client.frame(after + SQUARE)?;
        assert_eq!(client.attack_squares(&rat), Vec::<[f32; 2]>::new());
        assert!(
            near(client.target_frame(&rat)?, to),
            "the target frame stays"
        );
        Ok(())
    }
    run_with(wounds(), scenario)
}

#[test]
fn a_new_hit_restarts_the_attack_square() -> TestResult {
    // The player attacks nobody: the attackers are marked all the same.
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        let [_, first] = client.wounded_by(&rat).await?;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let [second, after] = client.wounded_by(&rat).await?;
        // The first hit alone would be over by now.
        let late = second + SQUARE - Duration::from_millis(1);
        assert!(late > first + SQUARE);
        client.frame(late)?;
        assert_eq!(client.attack_squares(&rat).len(), 1);
        client.frame(after + SQUARE)?;
        assert_eq!(client.attack_squares(&rat), Vec::<[f32; 2]>::new());
        Ok(())
    }
    run_with(wounds(), scenario)
}

#[test]
fn the_attack_animation_option_hides_the_attack_square() -> TestResult {
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        let mut preferences = client.view.preferences().clone();
        preferences.game_window.attack_animation = false;
        client
            .view
            .set_preferences(preferences)
            .map_err(|error| format!("{error:?}"))?;
        let [_, after] = client.wounded_by(&rat).await?;
        client.frame(after)?;
        assert_eq!(client.attack_squares(&rat), Vec::<[f32; 2]>::new());
        Ok(())
    }
    run_with(wounds(), scenario)
}

impl Client {
    /// The colours of the target frame's four edges, once the frame is at `at`.
    fn frame_colours(&self, actor: &Remote, at: [f32; 2]) -> Result<Vec<[u8; 4]>, Failure> {
        let drawn = self.target_frame(actor)?;
        if !near(drawn, at) {
            return Err(format!("the target frame is at {drawn:?}, not {at:?}").into());
        }
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let edge = side / 16.;
        Ok(scene
            .sprites()
            .instances()
            .iter()
            .filter(|quad| [[side, edge], [edge, side]].contains(&quad.size))
            .map(|quad| texel(scene.atlas(), quad.uv))
            .collect())
    }

    fn show_combat_frames(&mut self) -> TestResult {
        let mut preferences = self.view.preferences().clone();
        preferences.game_window.combat_frames = true;
        self.view
            .set_preferences(preferences)
            .map_err(|error| format!("{error:?}").into())
    }
}

/// `uicreaturebutton.lua`: the static square of an attacked creature is `#FF0000`.
#[test]
fn a_red_square_marks_the_creature_the_server_confirms_as_target() -> TestResult {
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        use wire::attack;
        client.show_combat_frames()?;
        client.frame(Instant::now())?;
        assert!(
            client.target_frame(&rat).is_err(),
            "a frame before the attack"
        );
        let target = rat.entity.entity;
        let state = attack::encode_actor_combat_state(&attack::ActorCombatState {
            target: Some(target),
            modes: attack::FightModes::DEFAULT,
            in_fight: true,
        })
        .map_err(|error| format!("combat: {error:?}"))?;
        client
            .send_delta(
                attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
                &state,
            )
            .await?;
        client
            .tick_until(|view| view.combat_target.current == Some(target))
            .await?;
        client.frame(Instant::now())?;
        let red = [0xFF, 0, 0, 0xFF];
        assert_eq!(client.frame_colours(&rat, client.tile(&rat))?, [red; 4]);
        Ok(())
    }
    let setup = Setup {
        caps: super::departures::WITH_COMBAT,
        ..Setup::default()
    };
    run_with(setup, scenario)
}

/// `uicreaturebutton.lua`: the static square of a followed creature is `#00FF00`.
#[test]
fn a_green_square_marks_the_followed_creature() -> TestResult {
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        client.show_combat_frames()?;
        // The server's answer to the follow query.
        lock(&client.link.mailbox).actor_live_state.follow = Some(Ok(Some(rat.entity.entity)));
        client.tick()?;
        client.frame(Instant::now())?;
        let green = [0, 0xFF, 0, 0xFF];
        assert_eq!(client.frame_colours(&rat, client.tile(&rat))?, [green; 4]);
        Ok(())
    }
    run(scenario)
}

/// `Creature::draw`: the squares are drawn before the sprite, so the sprite covers them.
#[test]
fn the_creature_is_painted_over_its_own_squares() -> TestResult {
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        client.show_combat_frames()?;
        lock(&client.link.mailbox).battle.combat = Some(oteryn_session::ActorCombatState {
            target: Some(rat.entity.entity),
            modes: oteryn_session::FightModes::DEFAULT,
            in_fight: true,
        });
        client.tick()?;
        let [_, after] = client.wounded_by(&rat).await?;
        client.frame(after)?;
        assert_eq!(client.attack_squares(&rat).len(), 1);
        let scene = client.view.scene();
        let side = scene.view().tile_px() as f32;
        let quads = scene.sprites().instances();
        let last_edge = quads
            .iter()
            .rposition(|quad| quad.size.contains(&(side / 16.)))
            .ok_or("no square")?;
        let artwork: Vec<_> = rat.art.iter().flat_map(|art| &art.cells).collect();
        let first_cell = quads
            .iter()
            .position(|quad| {
                quad.size == [side; 2] && {
                    let shown = quad_rgba(scene.atlas(), quad.uv);
                    shown.iter().skip(3).step_by(4).any(|alpha| *alpha != 0)
                        && artwork.iter().any(|(_, rgba)| *rgba == shown)
                }
            })
            .ok_or("no rat")?;
        assert!(
            last_edge < first_cell,
            "the square is quad {last_edge}, the rat starts at {first_cell}"
        );
        Ok(())
    }
    run_with(wounds(), scenario)
}

/// `Creature::draw` returns at once for a creature without health.
#[test]
fn a_creature_without_health_is_gone_before_the_server_removes_it() -> TestResult {
    async fn scenario(mut client: Client, [mut rat, _]: [Remote; 2]) -> TestResult {
        client.frame(Instant::now())?;
        assert_eq!(rat.sightings(&client.view)?.len(), 1);
        if let EntityDetail::Actor { health_percent, .. } = &mut rat.entity.detail {
            *health_percent = 0;
        }
        client.receive(&rat).await?;
        client.frame(Instant::now())?;
        assert!(rat.sightings(&client.view)?.is_empty(), "it still stands");
        Ok(())
    }
    run(scenario)
}
