//! The typing sign of another player, from the server's frames to the drawn dots.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::{
    ChatSpeaker,
    player_typing::{self, TypingUpdate},
    test_support::wire::{DomainSnapshot, chat, entity_names},
};
use std::num::NonZeroU64;

/// "Ally", one tile east of the player.
const ALLY: [u8; 16] = [2, 2, 2, 2, 2, 2, 0x70, 2, 0x80, 2, 2, 2, 2, 2, 2, 2];
const ALLY_GENERATION: u64 = 7;
const ALLY_TILE: TileCoord = TileCoord::new(101, 100);

/// The size of each dot and its upper left corner in scene pixels, from left to right.
fn dots(app: &mut App) -> Result<Vec<(Vec2, Vec2)>, Box<dyn std::error::Error>> {
    let viewport = app.world().resource::<WorldViewport>().size.as_vec2();
    let world = app.world_mut();
    let scale = world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)?
        .scale_factor();
    let play = world.non_send::<HostOwner>().play.as_ref().ok_or("play")?;
    let (width, height) = play.view.scene().view().viewport_px();
    let margin = ((viewport - Vec2::new(width as f32, height as f32)) * 0.5).floor();
    let mut dots: Vec<_> = world
        .query_filtered::<(&Sprite, &Transform), With<super::super::typing::TypingDot>>()
        .iter(world)
        .map(|(sprite, transform)| {
            let size = sprite.custom_size.unwrap_or_default() * scale;
            let centre = transform.translation.truncate() * scale * Vec2::new(1., -1.);
            (size, centre + viewport / 2. - margin - size / 2.)
        })
        .collect();
    dots.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    Ok(dots)
}

fn say_typing(live: &mut Live, revision: u64, typing: bool) -> TestResult {
    let update = player_typing::encode_update(TypingUpdate {
        speaker: ChatSpeaker {
            identity: ALLY,
            generation: NonZeroU64::new(ALLY_GENERATION).ok_or("generation")?,
        },
        typing,
    });
    live.server.push(
        chat::STATE_DOMAIN_CHAT,
        revision,
        player_typing::DELTA_TYPE_PLAYER_TYPING_V1,
        &update,
    )
}

#[test]
fn three_dots_are_beside_the_name_of_a_player_who_types_until_he_stops() -> TestResult {
    scenario(|| {
        let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
        let mut live = Live::new(
            SIZES[0],
            &[
                6,
                chat::CAPABILITY_CHAT_V1,
                player_typing::CAPABILITY_PLAYER_TYPING_V1,
                entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
            ],
            &[DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision: 0,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &rooms,
            }],
        )?;
        assert!(dots(&mut live.client.app)?.is_empty(), "before he types");

        // The map of a player does not show it unless the client is set up to.
        live.client
            .app
            .insert_resource(super::super::typing::DrawTyping(true));
        say_typing(&mut live, 0, true)?;
        live.client.wait("the three dots", |app| {
            dots(app).is_ok_and(|dots| dots.len() == 3)
        })?;
        let drawn = dots(&mut live.client.app)?;
        let view = Live::play(&live.client.app)
            .ok_or("play")?
            .view
            .scene()
            .view();
        let side = view.tile_px() as f32;
        let tile = Vec2::from(view.tile_to_screen(ALLY_TILE));
        // The name is over the middle of the tile, so the dots start behind half of it.
        let half_name = "Ally".len() as f32 * 8. / 2.;
        for (column, (size, corner)) in [0., 3., 6.].into_iter().zip(&drawn) {
            assert_eq!(*size, Vec2::splat(2.));
            let wanted = tile.x + side / 2. + half_name + 2. + column;
            assert!(
                (corner.x - wanted).abs() < 0.01,
                "a dot at {corner}, not at x = {wanted}"
            );
            assert!(
                corner.y + size.y <= tile.y && corner.y > tile.y - side,
                "a dot at {corner} for the player on {tile}"
            );
        }

        say_typing(&mut live, 1, false)?;
        live.client
            .wait("no dots", |app| dots(app).is_ok_and(|dots| dots.is_empty()))?;
        assert!(Live::play(&live.client.app).is_some(), "the session ended");
        Ok(())
    })
}
