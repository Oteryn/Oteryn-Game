//! Local speech drawn over the map as text at the speaker's tile (OTClient's StaticText). The
//! text uses the shell's own `Text2d` on the world camera layer and the HUD font.
use super::{
    game_ui::viewport::WorldViewport,
    owner::HostOwner,
    text_outline::{COPIES, LINE_PX, Outline},
    ui::Skins,
};
use bevy::{
    camera::visibility::RenderLayers,
    prelude::*,
    sprite::{Anchor, Text2dShadow},
    text::{LineHeight, TextBounds, TextLayoutInfo},
    window::PrimaryWindow,
};
use logic::{Mode, Speech, Texts};
use oteryn_client_domain::world::CELL_PX;
use oteryn_client_ui_bevy as source;
use oteryn_renderer::TileCoord;

pub mod logic;

#[derive(Resource, Default)]
pub struct SpeechBubbles {
    pub texts: Texts,
    received: Option<u64>,
    /// How many spells of the view were heard.
    spells: Option<u64>,
    npc_entries: Option<u64>,
    dismissals: u64,
    pub scope: Option<(u64, u64)>,
    pub entities: Vec<Entity>,
}

/// The drawn texts and the black copies behind them.
pub type Drawn<'w, 's> = (
    Query<
        'w,
        's,
        (
            &'static mut Text2d,
            &'static mut TextColor,
            &'static mut Transform,
            &'static TextLayoutInfo,
            Option<&'static Children>,
        ),
        Without<Outline>,
    >,
    Query<'w, 's, &'static mut Text2d, With<Outline>>,
);

/// How a text over the map is laid out; its outline must break the lines at the same words.
fn lettering(skins: &Skins) -> impl Bundle {
    (
        source::font(skins.font.clone(), false),
        LineHeight::Px(LINE_PX),
        TextBounds::new_horizontal(logic::WRAP_WIDTH_PX),
        TextLayout::justify(Justify::Center),
        Anchor::TOP_LEFT,
        RenderLayers::layer(1),
    )
}

pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    (window, viewport): (Query<&Window, With<PrimaryWindow>>, Res<WorldViewport>),
    skins: Option<Res<Skins>>,
    time: Res<Time>,
    mut state: ResMut<SpeechBubbles>,
    (mut drawn, mut outlines): Drawn,
) {
    let state = &mut *state;
    let (Some(play), Some(window), Some(skins)) = (&owner.play, window.single().ok(), skins) else {
        state.texts.clear();
        state.received = None;
        state.spells = None;
        state.npc_entries = None;
        state.scope = None;
        for entity in state.entities.drain(..) {
            commands.entity(entity).despawn();
        }
        return;
    };
    let now = u64::try_from(time.elapsed().as_millis()).unwrap_or(u64::MAX);
    let panel = play.link.chat_panel();
    let scope = (owner.generation(), panel.scope);
    if state.scope != Some(scope) {
        state.texts.clear();
        state.received = None;
        state.spells = None;
        state.npc_entries = None;
        state.scope = Some(scope);
    }
    // Lines already in the log when the map opens are history, not speech.
    if let Some(received) = state.received {
        for line in logic::new_lines(received, panel.received, &panel.lines) {
            if panel.console.communication.visible(line)
                && let Some(speech) = Speech::from_line(line, |speaker| {
                    play.view.is_npc(speaker.identity, speaker.generation.get())
                })
            {
                state.texts.add(&speech, now);
            }
        }
    }
    state.received = Some(panel.received);
    if let Some(heard) = state.spells {
        for spell in play.view.spells_since(heard, &play.link) {
            let at = spell.position;
            let speech = Speech {
                name: spell.name,
                mode: Mode::Spell,
                text: spell.words,
                position: (at.x, at.y, at.floor),
            };
            state.texts.add(&speech, now);
        }
    }
    state.spells = Some(play.view.spells_heard());
    let console = &panel.console;
    if let Some(seen) = state.npc_entries {
        let fresh = usize::try_from(console.npc_entries.wrapping_sub(seen)).unwrap_or(usize::MAX);
        let old = console.npc_log.len().saturating_sub(fresh);
        for speech in console.npc_log[old..].iter().filter_map(Speech::from_npc) {
            state.texts.add(&speech, now);
        }
    }
    state.npc_entries = Some(console.npc_entries);
    let dismissals = play.view.screen_message_controls().2;
    if state.dismissals != dismissals {
        state.texts.clear();
        state.dismissals = dismissals;
    }
    state
        .texts
        .retain_visible(|name| name.is_empty() || panel.console.communication.allows(name));
    // Words that are not shown are still taken, so they do not come up later.
    if let Some((position, text)) = play.link.take_potion_utterance()
        && play.view.preferences().game_window.potion_messages
    {
        state.texts.add(
            &Speech {
                name: String::new(),
                mode: Mode::MonsterSay,
                text,
                position: (position.x, position.y, position.floor),
            },
            now,
        );
    }
    state.texts.expire(now);

    let view = play.view.scene().view();
    let scene_size = view.viewport_px();
    let scene_size = Vec2::new(scene_size.0 as f32, scene_size.1 as f32);
    let size = if viewport.size.x > 0 {
        viewport.size.as_vec2()
    } else {
        Vec2::new(
            window.physical_width() as f32,
            window.physical_height() as f32,
        )
    };
    let offset = ((size - scene_size) * 0.5).floor();
    let scale = window.scale_factor();
    let zoom = f32::from(play.view.preferences().speech_scale) / 100.;
    // Speech of every floor hangs over the map.
    let visible: Vec<_> = state.texts.iter().collect();
    for (index, text) in visible.iter().enumerate() {
        let (x, y) = text.tile(play.view.floor());
        let [dx, dy] = view.tile_to_screen(TileCoord::new(x, y));
        let [cx, cy] = play.view.drawn_camera().unwrap_or([0.; 2]);
        let rgb = logic::colour(text.mode());
        let colour = Color::srgb_u8(rgb[0], rgb[1], rgb[2]);
        let Some(entity) = state.entities.get(index).copied() else {
            state.entities.push(
                commands
                    .spawn((
                        Text2d::new(text.compose()),
                        lettering(&skins),
                        unmeasured(colour),
                        Transform::from_xyz(0., 0., 900.),
                    ))
                    .id(),
            );
            continue;
        };
        let Ok((mut label, mut paint, mut transform, info, copies)) = drawn.get_mut(entity) else {
            continue;
        };
        let composed = text.compose();
        if label.0 != composed {
            for &copy in copies.into_iter().flatten() {
                if let Ok(mut copy) = outlines.get_mut(copy) {
                    copy.0.clone_from(&composed);
                }
            }
            label.0 = composed;
        }
        // The size is the previous frame's layout; the text stays transparent until it exists.
        let measured = info.size / scale * zoom;
        let shown = if measured.x > 0. {
            colour
        } else {
            colour.with_alpha(0.)
        };
        if paint.0 != shown {
            paint.0 = shown;
        }
        if measured.x > 0. && copies.is_none() {
            commands.entity(entity).with_children(|text| {
                for (at, shadow) in COPIES {
                    text.spawn((
                        Outline,
                        Text2d::new(label.0.clone()),
                        lettering(&skins),
                        TextColor(Color::BLACK),
                        Text2dShadow {
                            offset: shadow,
                            color: Color::BLACK,
                        },
                        Transform::from_translation(at.extend(-1.)),
                    ));
                }
            });
        }
        let (left, top) = logic::layout_rect(
            ((dx + cx) / scale, (dy + cy) / scale),
            (measured.x, measured.y),
            (scene_size.x / scale, scene_size.y / scale),
            view.tile_px() as f32 / CELL_PX as f32 / scale,
        );
        // The lines stand in the middle of the wrapping width, not of the longest line.
        let inset = (logic::WRAP_WIDTH_PX * zoom - measured.x) / 2.;
        transform.scale = Vec3::new(zoom, zoom, 1.);
        transform.translation.x = left - inset + (offset.x - size.x / 2.) / scale;
        transform.translation.y = (size.y / 2. - offset.y) / scale - top;
    }
    for entity in state
        .entities
        .drain(visible.len().min(state.entities.len())..)
    {
        commands.entity(entity).despawn();
    }
}

/// A text before its first layout: transparent, but visible to the cameras. Bevy lays out
/// `Text2d` only for a camera that sees a sprite, and the world camera may see no sprite but
/// this text, so a hidden text would never be measured and never shown.
pub fn unmeasured(colour: Color) -> (TextColor, Visibility) {
    (TextColor(colour.with_alpha(0.)), Visibility::Inherited)
}
