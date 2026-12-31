//! Speech frames of a live session, as text over the tile they were said on.
use super::*;
use crate::bevy_shell::{
    click_harness::{TestResult, scenario},
    game_ui::live_client_tests::Server,
    owner::HostOwner,
};
use bevy::{prelude::*, text::TextLayoutInfo};
use oteryn_session::test_support::wire::{DomainSnapshot, chat, presentation};
use std::time::{Duration, Instant};

#[path = "batch22_joined.rs"]
mod batch22_joined;

mod batch21_expiry;

/// Runs frames until exactly one text is over the map with this wording.
fn bubble(app: &mut App, wording: &str) -> TestResult<Entity> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        let world = app.world_mut();
        let texts: Vec<_> = world
            .query_filtered::<(Entity, &Text2d), Without<crate::bevy_shell::text_outline::Outline>>(
            )
            .iter(world)
            .map(|(entity, text)| (entity, text.0.clone()))
            .collect();
        if let [(entity, text)] = texts.as_slice()
            && text == wording
        {
            return Ok(*entity);
        }
        if Instant::now() >= end {
            return Err(format!("{wording:?} is not over the map, only {texts:?}").into());
        }
        std::thread::yield_now();
    }
}

/// The middle of the text's lower edge and the top of a name on `tile`, in scene pixels.
fn places(app: &mut App, entity: Entity, size: Vec2, tile: [i32; 2]) -> TestResult<[Vec2; 2]> {
    let world = app.world_mut();
    let (screen, scale) = {
        let window = world.query::<&Window>().single(world)?;
        (
            Vec2::new(
                window.physical_width() as f32,
                window.physical_height() as f32,
            ),
            window.scale_factor(),
        )
    };
    let owner = world.non_send::<HostOwner>();
    let view = owner.play.as_ref().ok_or("play")?.view.scene().view();
    let (width, height) = view.viewport_px();
    let margin = ((screen - Vec2::new(width as f32, height as f32)) / 2.).floor();
    let at = world
        .get::<Transform>(entity)
        .ok_or("transform")?
        .translation;
    // The scene is centred in the window; the world camera looks at the window's centre, y up.
    let corner = Vec2::new(at.x * scale + screen.x / 2., screen.y / 2. - at.y * scale) - margin;
    Ok([
        (corner + Vec2::new(WRAP_WIDTH_PX / 2., size.y) * scale) / scale,
        (Vec2::from(view.tile_to_screen(oteryn_renderer::TileCoord::new(tile[0], tile[1])))
            + Vec2::new(8., -10.) * view.tile_px() as f32 / 32.)
            / scale
            - Vec2::Y * 9.,
    ])
}

/// Header and colour by mode, bottom centre over the name of the speaker.
#[test]
fn each_speech_frame_is_over_its_speaker_in_the_wording_and_colour_of_its_mode() -> TestResult {
    scenario(|| {
        let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
        let (play, mut server) = Server::admit(
            // A monster's speech comes with the ambient sounds; without them it ends the session.
            &[
                6,
                chat::CAPABILITY_CHAT_V1,
                presentation::CAPABILITY_AMBIENT_SOUND_V1,
            ],
            &[
                DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &rooms,
                },
                DomainSnapshot {
                    domain_id: presentation::STATE_DOMAIN_AMBIENT_SOUND,
                    revision: 0,
                    snapshot_type: 1,
                    payload: &[],
                },
            ],
        )?;
        let (mut app, _) = bubble_app()?;
        app.world_mut().non_send_mut::<HostOwner>().play = Some(play);
        let end = Instant::now() + Duration::from_secs(5);
        while !app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .is_some_and(|play| play.link.chat_panel().selected)
        {
            if Instant::now() >= end {
                return Err("the chat did not open".into());
            }
            std::thread::yield_now();
        }
        // Speech is what arrives after the map opened.
        app.update();

        let yellow = Color::srgb_u8(240, 240, 0);
        let orange = Color::srgb_u8(254, 101, 0);
        let cases = [
            (
                "Ally",
                ChatSpeechMode::Say,
                "hello",
                "Ally says:\nhello",
                yellow,
                [101, 100],
            ),
            (
                "Ally",
                ChatSpeechMode::Whisper,
                "psst",
                "Ally whispers:\npsst",
                yellow,
                [99, 101],
            ),
            (
                "Ally",
                ChatSpeechMode::Yell,
                "HELP",
                "Ally yells:\nHELP",
                yellow,
                [103, 98],
            ),
            (
                "Rat",
                ChatSpeechMode::MonsterSay,
                "Meep!",
                "Meep!",
                orange,
                [98, 99],
            ),
        ];
        for (base, (name, mode, text, wording, colour, tile)) in (0_u64..).zip(cases) {
            let line = chat::encode_chat_line(&ChatLine::Local {
                speaker: ChatSpeaker {
                    identity: [2; 16],
                    generation: NonZeroU64::MIN,
                },
                speaker_name: name.into(),
                mode,
                text: text.into(),
                position: ActorPosition {
                    x: tile[0],
                    y: tile[1],
                    floor: 7,
                },
            })
            .map_err(|error| format!("{error:?}"))?;
            server.push(
                chat::STATE_DOMAIN_CHAT,
                base,
                chat::DELTA_TYPE_CHAT_LINE_V1,
                &line,
            )?;
            let entity = bubble(&mut app, wording)?;
            // A measured layout, without loading the font asset.
            let size = Vec2::new(80., 20.);
            app.world_mut()
                .entity_mut(entity)
                .insert(TextLayoutInfo { size, ..default() });
            app.update();
            assert_eq!(
                app.world().get::<TextColor>(entity).map(|paint| paint.0),
                Some(colour)
            );
            let [foot, name] = places(&mut app, entity, size, tile)?;
            assert!(
                foot.distance(name) < 0.01,
                "{wording:?} ends at {foot} over the name at {name}"
            );
            // It has gone before the next one is said.
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(Duration::from_secs(6));
            app.update();
            assert!(app.world().get_entity(entity).is_err());
        }
        Ok(())
    })
}
