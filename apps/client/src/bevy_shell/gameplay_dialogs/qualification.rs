//! Drives the production native Rotate interaction against the already admitted TLS session.
mod frame;

use super::*;
use crate::play::{GroundItem, PlayView};
use oteryn_client_runtime::world_interaction::{Action, Command};
use oteryn_session::{
    ActorPosition, AppliedDelta, GatedSnapshot, Session, SessionEvent, SessionStream,
    world_map::{MapOrigin, WorldMapViewDelta},
};
use std::{cell::RefCell, time::Duration};
use tokio::time::Instant;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
struct Trace {
    commands: Vec<Exchange>,
    map_events: Vec<(Instant, SessionEvent)>,
}

struct Exchange {
    command: Command,
    command_id: u64,
    next_id: u64,
    before_sequence: u64,
    reply_sequence: u64,
    reply_at: Instant,
    predecessor: Option<GatedSnapshot>,
}

tokio::task_local! {
    static TRACE: RefCell<Trace>;
}

pub(crate) fn record_world_context(
    command: &Command,
    (command_id, before_sequence, predecessor): (u64, u64, Option<GatedSnapshot>),
    (next_id, reply_sequence): (u64, u64),
) {
    let _ = TRACE.try_with(|trace| {
        trace.borrow_mut().commands.push(Exchange {
            command: command.clone(),
            command_id,
            next_id,
            before_sequence,
            reply_sequence,
            reply_at: Instant::now(),
            predecessor,
        });
    });
}

pub(crate) fn record_map_events(events: &[SessionEvent]) {
    let received_at = Instant::now();
    let _ = TRACE.try_with(|trace| {
        trace.borrow_mut().map_events.extend(
            events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        SessionEvent::WorldMap(_) | SessionEvent::WorldMapSnapshot(_)
                    )
                })
                .cloned()
                .map(|event| (received_at, event)),
        );
    });
}

pub struct RotateProof {
    pub command_id: u64,
    pub before_sequence: u64,
    pub reply_sequence: u64,
    pub predecessor: GatedSnapshot,
    pub delta: AppliedDelta<WorldMapViewDelta>,
}

/// Opens the native menu by pointer input and checks feedback and scene output on the same session.
pub async fn rotate_live_chair<S: SessionStream + Send>(
    session: Session<S>,
    actor: ActorPosition,
    target: ActorPosition,
    ordinal: u8,
    expected: &Command,
) -> Result<(Session<S>, RotateProof)> {
    let view = PlayView::new(TileCoord::new(actor.x, actor.y), actor.floor, &[])?
        .with_join_scene(&session)?;
    let session_id = *session.join_snapshot().game_session_id.as_bytes();
    let map = session
        .world_map_snapshot()
        .ok_or("I09 initial map missing")?;
    let stack = &map
        .tiles
        .iter()
        .find(|tile| tile.position == target)
        .ok_or("I09 chair tile missing")?
        .items;
    let textures = ChairTextures::load(target, ordinal, stack)?;
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let (result_tx, result_rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("i09-winit".into())
        .spawn(move || {
            let result = run_native_rotation(view, session_id, target, ordinal, textures, ready_tx);
            let _ = result_tx.send(result.map_err(|error| error.to_string()));
        })?;
    let (commands, outbox) = match ready_rx.await {
        Ok(channels) => channels,
        Err(_) => {
            return Err(result_rx
                .await?
                .err()
                .unwrap_or_else(|| "I09 Winit setup did not return channels".into())
                .into());
        }
    };
    let (session, observed, trace) = TRACE
        .scope(RefCell::new(Trace::default()), async move {
            let (session, observed) = tokio::join!(
                crate::play::qualification_run_session(session, commands, outbox),
                async { result_rx.await?.map_err(Box::<dyn std::error::Error>::from) },
            );
            (session, observed, TRACE.with(|trace| trace.take()))
        })
        .await;
    let [exchange] = trace.commands.as_slice() else {
        observed?;
        return Err("I09 native loop did not dispatch exactly one world-context command".into());
    };
    if &exchange.command != expected || exchange.command_id.checked_add(1) != Some(exchange.next_id)
    {
        return Err(format!(
            "I09 native command mismatch command_id={} sequence={} actual={:?} expected={expected:?}",
            exchange.command_id, exchange.reply_sequence, exchange.command,
        ).into());
    }
    let displayed_at = match observed {
        Ok(at) => at,
        Err(error) => {
            let reply = describe_failed_rotate_reply(exchange.command_id)
                .unwrap_or_else(|diagnostic| format!("typed reply unavailable ({diagnostic})"));
            return Err(format!(
                "{error} [I09 session={:?} command_id={} before_sequence={} {reply}]",
                session.join_snapshot().game_session_id,
                exchange.command_id,
                exchange.before_sequence,
            )
            .into());
        }
    };
    let mut deltas = trace
        .map_events
        .into_iter()
        .filter_map(|(received_at, event)| match event {
            SessionEvent::WorldMapSnapshot(snapshot) => Some(Err(format!(
                "I09 native map replaced at sequence {}",
                snapshot.server_sequence
            ))),
            SessionEvent::WorldMap(delta)
                if delta.server_sequence > exchange.before_sequence
                    && (delta.value.cleared.contains(&target)
                        || delta.value.tiles.iter().any(|tile| tile.position == target)) =>
            {
                Some(Ok((received_at, delta)))
            }
            _ => None,
        });
    let (received_at, delta) = deltas
        .next()
        .ok_or("I09 native session saw no chair update")??;
    require_map_window(exchange.reply_at, received_at)?;
    require_display_window(exchange.reply_at, displayed_at)?;
    eprintln!(
        "I09_PRESENTATION_TIMING command={} reply_sequence={} delta_sequence={} reply_to_map_ms={} map_to_presentation_ms={} reply_to_presentation_ms={}",
        exchange.command_id,
        exchange.reply_sequence,
        delta.server_sequence,
        received_at
            .saturating_duration_since(exchange.reply_at)
            .as_millis(),
        displayed_at
            .saturating_duration_since(received_at)
            .as_millis(),
        displayed_at
            .saturating_duration_since(exchange.reply_at)
            .as_millis(),
    );
    if deltas.next().is_some() {
        return Err("I09 native session saw a second chair update or replacement".into());
    }
    Ok((
        session,
        RotateProof {
            command_id: exchange.command_id,
            before_sequence: exchange.before_sequence,
            reply_sequence: exchange.reply_sequence,
            predecessor: exchange
                .predecessor
                .clone()
                .ok_or("I09 native USE predecessor absent")?,
            delta,
        },
    ))
}

// Read the original command result before the failed journey drops its transcript.
fn describe_failed_rotate_reply(command_id: u64) -> Result<String> {
    use oteryn_protocol_oteryn::{
        FrameLength, MessageType, decode_command_result, decode_wire_envelope,
        refusal_detail::split_refusal_detail, world_object::decode_use_result_with_gate,
    };

    let transcript =
        oteryn_session::take_qualification_transcript().ok_or("missing received frames")?;
    let mut frames = transcript.as_slice();
    while !frames.is_empty() {
        let length = FrameLength::from_prefix(frames.get(..4).ok_or("short frame prefix")?)?;
        let end = 4 + length.get() as usize;
        let frame = decode_wire_envelope(frames.get(4..end).ok_or("short frame body")?)?;
        frames = &frames[end..];
        if frame.message_type() != MessageType::CommandResult {
            continue;
        }
        let reply = decode_command_result(frame.payload())?;
        if reply.command_id != command_id {
            continue;
        }
        let typed = split_refusal_detail(reply.payload)
            .map_err(|error| format!("{error:?}"))
            .and_then(|(payload, detail)| {
                decode_use_result_with_gate(payload)
                    .map(|(disposition, gate)| {
                        format!("disposition={disposition:?} gate={gate:?} detail={detail:?}")
                    })
                    .map_err(|error| format!("{error:?}"))
            });
        return Ok(format!(
            "server_sequence={} status={:?} error_code={} typed={}",
            frame.server_sequence(),
            reply.status,
            reply.error_code,
            typed.unwrap_or_else(|error| format!("unavailable ({error})")),
        ));
    }
    Err("matching command result missing".into())
}

fn run_native_rotation(
    view: PlayView,
    session_id: [u8; 16],
    target: ActorPosition,
    ordinal: u8,
    textures: ChairTextures,
    ready: tokio::sync::oneshot::Sender<(
        tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
        crate::play::Outbox,
    )>,
) -> Result<Instant> {
    let (mut app, commands, outbox) =
        crate::bevy_shell::input::hits::qualification_input(view, Some(frame::add_plugins))?;
    super::install(&mut app);
    let ui_assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/ui-assets");
    super::super::ui::install_font_fallback(&mut app, &ui_assets);
    let skins = super::super::ui::load_skins(
        app.world().resource::<AssetServer>(),
        app.world().contains_resource::<super::super::BuiltInFont>(),
    );
    app.insert_resource(skins);
    super::super::game_ui::install_qualification_projection(&mut app);
    super::super::scene::install_qualification(&mut app);
    frame::install(&mut app)?;
    let mut state = NativeRotation {
        session_id,
        target,
        ordinal,
        textures,
        feedback_seen: false,
        feedback_at: None,
        original_menu: None,
        clicked: false,
        original_ready_at: None,
        opened_at: None,
        hover: None,
        rotate_button: None,
        clicked_at: None,
        started_at: Instant::now(),
    };
    let result = std::sync::Arc::new(std::sync::Mutex::new(None));
    let recorded = result.clone();
    app.init_resource::<NativeTickError>()
        .add_systems(PreUpdate, tick_native_view);
    app.add_systems(Last, move |world: &mut World| {
        let result = match state.advance(world) {
            Ok(None) => return,
            Ok(Some(instant)) => Ok(instant),
            Err(error) => Err(error.to_string()),
        };
        if let Ok(mut saved) = recorded.lock() {
            *saved = Some(result);
        }
        world.write_message(AppExit::Success);
    });
    ready
        .send((commands, outbox))
        .map_err(|_| "I09 session driver exited before window setup")?;
    app.run();
    result
        .lock()
        .map_err(|_| "I09 Winit result lock")?
        .take()
        .ok_or("I09 Winit runner exited without a rotation result")?
        .map_err(Into::into)
}

#[derive(Resource, Default)]
struct NativeTickError(Option<String>);

fn tick_native_view(mut owner: NonSendMut<HostOwner>, mut error: ResMut<NativeTickError>) {
    if let Some(play) = owner.play.as_mut()
        && let Err(failure) = play.view.tick(&play.link)
    {
        error.0 = Some(format!("I09 native play ended: {failure:?}"));
    }
}

struct NativeRotation {
    session_id: [u8; 16],
    target: ActorPosition,
    ordinal: u8,
    textures: ChairTextures,
    feedback_seen: bool,
    feedback_at: Option<Instant>,
    original_menu: Option<Menu>,
    clicked: bool,
    original_ready_at: Option<Instant>,
    opened_at: Option<Instant>,
    hover: Option<(Vec2, Instant)>,
    rotate_button: Option<Entity>,
    clicked_at: Option<Instant>,
    started_at: Instant,
}

impl NativeRotation {
    fn advance(&mut self, world: &mut World) -> Result<Option<Instant>> {
        if let Some(error) = world.resource_mut::<NativeTickError>().0.take() {
            return Err(error.into());
        }
        let Self {
            session_id,
            target,
            ordinal,
            textures,
            feedback_seen,
            feedback_at,
            original_menu,
            clicked,
            original_ready_at,
            opened_at,
            hover,
            rotate_button,
            clicked_at,
            started_at,
        } = self;
        let (session_id, target, ordinal) = (*session_id, *target, *ordinal);
        let tile = TileCoord::new(target.x, target.y);
        if started_at.elapsed() >= Duration::from_secs(45) {
            return Err("I09 Winit runner timed out waiting for a frame".into());
        }
        if clicked_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(5)) && !*feedback_seen {
            return Err("I09 Winit Rotate click did not produce feedback".into());
        }
        let mut rotated = None;
        let mut original = None;
        let ready_to_click = {
            let owner = world.non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("I09 native play missing")?;
            let feedback = play.link.world_context_feedback();
            if *clicked {
                observe_rotate_feedback(feedback_seen, feedback.as_deref())?;
                if *feedback_seen {
                    feedback_at.get_or_insert_with(Instant::now);
                }
            }
            let orientation = displayed_chair(&play.view, tile, ordinal);
            if *clicked {
                if let Some(start) = *feedback_at {
                    require_display_window(start, Instant::now())
                        .map_err(|error| format!("{error} [chair={orientation:?}]"))?;
                }
                if rotate_presented(*feedback_seen, orientation) {
                    rotated = Some(textures.check(&play.view, target, true)?);
                }
                false
            } else if play.link.qualification_scope_ready(session_id) {
                if orientation != Some((2358, 0)) || feedback.is_some() {
                    return Err(format!(
                        "I09 native Rotate pre-state differs: orientation={orientation:?} feedback={feedback:?}"
                    ).into());
                }
                original = Some(textures.check(&play.view, target, false)?);
                true
            } else {
                false
            }
        };
        let mut rendered = None;
        if let Some(index) = rotated
            && super::super::scene::qualification_quad_is_projected(world, index)
            && visible_terminal_feedback(world)
        {
            rendered = frame::observe(world, index, &textures.rotated, &textures.original)?;
        }
        if let Some(displayed_at) = rendered {
            require_display_window(
                feedback_at.ok_or("I09 feedback timestamp missing")?,
                displayed_at,
            )?;
            let frame = world.resource::<bevy::diagnostic::FrameCount>().0;
            let captured_unix_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            println!(
                "I09_WINDOW_ASSERTION presented-chair=2359 source=x11-desktop frame={frame} captured_unix_ms={captured_unix_ms}"
            );
            let owner = world.non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("I09 native play missing")?;
            let menu = original_menu
                .as_ref()
                .ok_or("I09 original native Rotate menu missing")?;
            if play
                .view
                .world_context_choose(&play.link, menu, Action::Use)
                || play.link.world_context_feedback().as_deref() != Some("Target changed")
            {
                return Err("I09 old Rotate menu did not reject the changed target".into());
            }
            println!("I09_MENU_ASSERTION old-rotate-selection=Target-changed no-command-sent");
            return Ok(Some(displayed_at));
        }
        if ready_to_click && opened_at.is_none() && hover.is_none() {
            let start = *original_ready_at.get_or_insert_with(Instant::now);
            if start.elapsed() >= Duration::from_secs(5) {
                let projected = original.is_some_and(|index| {
                    super::super::scene::qualification_quad_is_projected(world, index)
                });
                let diagnostic = if let Some(index) = original {
                    frame::diagnostic(world, index, &textures.original, &textures.rotated)
                        .unwrap_or_else(|error| error.to_string())
                } else {
                    String::from("chair quad unavailable")
                };
                return Err(format!(
                    "I09 original chair never reached the shipped projection (projected={projected}; {diagnostic})"
                ).into());
            }
        }
        if *clicked {
            return Ok(None);
        }
        if let Some(opened) = *opened_at {
            if opened.elapsed() >= Duration::from_secs(5) {
                return Err("I09 Winit right click did not open the Rotate menu".into());
            }
            let menu = {
                let owner = world.non_send::<HostOwner>();
                match owner.dialogs.pending.as_ref() {
                    Some(Request {
                        content:
                            Content::Context {
                                menu: Some(menu), ..
                            },
                        ..
                    }) => Some(menu.as_ref().clone()),
                    _ => None,
                }
            };
            if let Some(menu) = menu
                && let Some(button) = choice_entity(world, "Rotate")
            {
                let point = rotate_button_point(world, button)?;
                if *rotate_button != Some(button) {
                    frame::move_pointer(world, point)?;
                    *rotate_button = Some(button);
                } else if pointer_hits_button(world, button) {
                    frame::press_pointer_button("1")?;
                    *original_menu = Some(menu);
                    *clicked = true;
                    *clicked_at = Some(Instant::now());
                }
            }
            return Ok(None);
        }
        if let Some((point, moved_at)) = *hover {
            use crate::bevy_shell::input::hits::WorldPointerHits;
            use bevy::ecs::system::RunSystemOnce;
            if moved_at.elapsed() >= Duration::from_secs(5) {
                return Err("I09 native pointer did not reach the world hit target".into());
            }
            let region = world
                .resource::<crate::bevy_shell::game_ui::GameRegions>()
                .world;
            let owned = world
                .run_system_once(move |hits: WorldPointerHits| {
                    hits.allows_world_start(region, point)
                })
                .map_err(|error| format!("I09 pointer ownership query failed: {error:?}"))?;
            if owned {
                frame::press_pointer_button("3")?;
                *opened_at = Some(Instant::now());
            }
            return Ok(None);
        }
        if let Some(index) = original
            && super::super::scene::qualification_quad_is_projected(world, index)
            && frame::observe(world, index, &textures.original, &textures.rotated)?.is_some()
        {
            let owner = world.non_send::<HostOwner>();
            let view = &owner.play.as_ref().ok_or("I09 native play missing")?.view;
            let [x, y] = view.scene().view().tile_to_screen(tile);
            let (width, height) = view.scene().view().viewport_px();
            let viewport = *world.resource::<super::super::game_ui::viewport::WorldViewport>();
            let point = viewport.origin.as_vec2()
                + viewport.scene_offset(UVec2::new(width, height))
                + Vec2::new(x + 1., y + 1.);
            let point = point.round();
            frame::move_pointer(world, point)?;
            *hover = Some((point, Instant::now()));
        }
        Ok(None)
    }
}

fn visible_terminal_feedback(world: &mut World) -> bool {
    use bevy::{
        text::TextLayoutInfo,
        ui::{CalculatedClip, UiGlobalTransform},
        window::PrimaryWindow,
    };
    let Ok(window) = world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)
    else {
        return false;
    };
    let bounds = Rect::from_corners(
        Vec2::ZERO,
        Vec2::new(
            window.physical_width() as f32,
            window.physical_height() as f32,
        ),
    );
    world
        .query::<(
            &Text,
            &TextColor,
            &InheritedVisibility,
            &ComputedNode,
            &UiGlobalTransform,
            &TextLayoutInfo,
            Option<&CalculatedClip>,
        )>()
        .iter(world)
        .any(|(text, color, visibility, node, transform, layout, clip)| {
            let rect = Rect::from_center_size(transform.translation, node.size());
            text.0 == "Use: completed"
                && feedback_fits(
                    bounds,
                    rect,
                    clip.is_none_or(|clip| {
                        clip.contains_point(rect.min) && clip.contains_point(rect.max)
                    }),
                    visibility.get(),
                    color.0.alpha(),
                    layout.glyphs.len(),
                )
        })
}

fn feedback_fits(
    bounds: Rect,
    rect: Rect,
    unclipped: bool,
    visible: bool,
    alpha: f32,
    glyphs: usize,
) -> bool {
    visible
        && alpha > 0.
        && glyphs > 0
        && rect.size().cmpgt(Vec2::ZERO).all()
        && bounds.contains(rect.min)
        && bounds.contains(rect.max)
        && unclipped
}

#[cfg(test)]
#[test]
fn i09_rejects_hidden_clipped_and_unlaid_feedback() {
    let bounds = Rect::new(0., 0., 100., 100.);
    let text = Rect::new(4., 4., 60., 20.);
    assert!(feedback_fits(bounds, text, true, true, 1., 10));
    assert!(!feedback_fits(bounds, text, true, false, 1., 10));
    assert!(!feedback_fits(bounds, text, true, true, 0., 10));
    assert!(!feedback_fits(bounds, text, true, true, 1., 0));
    assert!(!feedback_fits(bounds, text, false, true, 1., 10));
}

fn observe_rotate_feedback(seen: &mut bool, feedback: Option<&str>) -> Result {
    match feedback {
        Some("Use: completed") => *seen = true,
        None | Some("Waiting for server") => (),
        Some(feedback) => return Err(format!("I09 native Rotate feedback: {feedback}").into()),
    }
    Ok(())
}

fn rotate_presented(feedback_seen: bool, orientation: Option<(u16, u64)>) -> bool {
    feedback_seen && orientation == Some((2359, 1))
}

fn require_display_window(feedback: Instant, observed: Instant) -> Result {
    let elapsed = observed.saturating_duration_since(feedback);
    if elapsed >= Duration::from_secs(5) {
        return Err(format!(
            "I09 native presentation exceeded five seconds after terminal feedback ({} ms)",
            elapsed.as_millis()
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn i09_late_display_is_rejected_even_when_map_arrives_in_time() -> Result {
    let reply = Instant::now();
    require_map_window(reply, reply + Duration::from_secs(1))?;
    require_display_window(reply, reply + Duration::from_millis(4999))?;
    assert!(require_display_window(reply, reply + Duration::from_secs(5)).is_err());
    Ok(())
}

fn require_map_window(reply: Instant, map_event: Instant) -> Result {
    let elapsed = map_event.saturating_duration_since(reply);
    if elapsed >= Duration::from_secs(5) {
        return Err(format!(
            "I09 native map event arrived {} ms after the USE reply",
            elapsed.as_millis()
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn i09_native_requires_both_feedback_and_projected_orientation() -> Result {
    let mut feedback_seen = false;
    observe_rotate_feedback(&mut feedback_seen, None)?;
    assert!(!rotate_presented(feedback_seen, Some((2359, 1))));
    observe_rotate_feedback(&mut feedback_seen, Some("Waiting for server"))?;
    assert!(!rotate_presented(feedback_seen, Some((2359, 1))));
    assert!(observe_rotate_feedback(&mut feedback_seen, Some("Target changed")).is_err());
    observe_rotate_feedback(&mut feedback_seen, Some("Use: completed"))?;
    assert!(!rotate_presented(feedback_seen, Some((2358, 0))));
    assert!(!rotate_presented(feedback_seen, Some((2359, 0))));
    assert!(rotate_presented(feedback_seen, Some((2359, 1))));
    Ok(())
}

#[cfg(test)]
#[test]
fn i09_map_deadline_is_based_on_received_event() -> Result {
    let reply = Instant::now();
    require_map_window(reply, reply + Duration::from_millis(4999))?;
    assert!(require_map_window(reply, reply + Duration::from_secs(5)).is_err());
    Ok(())
}

fn displayed_chair(view: &PlayView, tile: TileCoord, expected_ordinal: u8) -> Option<(u16, u64)> {
    let GroundItem::Map { item, .. } = view.scene().item_target_at(tile)? else {
        return None;
    };
    let MapOrigin::BaseOrdinal {
        ordinal,
        object_revision,
    } = item.origin
    else {
        return None;
    };
    (ordinal == expected_ordinal).then_some((item.appearance_id, object_revision))
}

struct ChairTextures {
    original: ChairTexture,
    rotated: ChairTexture,
}

struct ChairTexture {
    pixels: Vec<u8>,
    offset: [i32; 2],
}

impl ChairTextures {
    fn load(
        target: ActorPosition,
        ordinal: u8,
        stack: &[oteryn_session::world_map::MapItem],
    ) -> Result<Self> {
        use oteryn_client_assets::{
            AppearanceIndex, AssetStore, Catalog, Placement, SpriteSheets,
            world::{MANIFEST_PATH, MANIFEST_SHA256},
        };
        let root = std::path::PathBuf::from(
            std::env::var_os(crate::map::ASSET_DIR_ENV).ok_or("I09 native assets missing")?,
        );
        let store = AssetStore::open_pinned(
            &root.join("content/assets/files"),
            &root.join(MANIFEST_PATH),
            MANIFEST_SHA256,
        )?;
        let catalog = Catalog::load(&store)?;
        let index = AppearanceIndex::load(&store, &catalog)?;
        let mut sheets = SpriteSheets::new(store, catalog);
        let mut texture = |id| -> Result<ChairTexture> {
            use oteryn_client_simulation::world::{item_height, stack_lifts};
            let mut items = Vec::with_capacity(stack.len());
            for item in stack {
                let selected = matches!(item.origin, MapOrigin::BaseOrdinal { ordinal: actual, .. } if actual == ordinal);
                let mut placement = Placement::at(target.x, target.y, i32::from(target.floor));
                placement.count = item.count;
                placement.sub_type = item.sub_type;
                let appearance = if selected {
                    id
                } else {
                    u32::from(item.appearance_id)
                };
                let entry = index.resolve(&sheets, appearance, placement)?;
                let layer = if entry.ground {
                    0
                } else if entry.ground_border {
                    1
                } else if entry.on_bottom {
                    2
                } else if entry.on_top {
                    4
                } else {
                    3
                };
                items.push((layer, entry, selected));
            }
            items.sort_by_key(|(layer, _, _)| *layer);
            let (lifts, _) = stack_lifts(
                items
                    .iter()
                    .map(|(layer, entry, _)| (*layer, item_height(entry.elevation))),
            );
            let (resolved, lift) = items
                .iter()
                .zip(lifts)
                .find_map(|((_, entry, selected), lift)| selected.then_some((entry, lift)))
                .ok_or("I09 selected stack ordinal missing")?;
            let [cell] = resolved.cells.as_slice() else {
                return Err("I09 expected a single-cell chair appearance".into());
            };
            Ok(ChairTexture {
                pixels: sheets.cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)?,
                offset: [cell.offset_x - lift, cell.offset_y - lift],
            })
        };
        let original = texture(2358)?;
        let rotated = texture(2359)?;
        if original.pixels == rotated.pixels {
            return Err("I09 chair orientation assets are identical".into());
        }
        Ok(Self { original, rotated })
    }

    fn check(&self, view: &PlayView, target: ActorPosition, rotated: bool) -> Result<usize> {
        let scene = view.scene();
        let tile = scene
            .view()
            .tile_to_screen(TileCoord::new(target.x, target.y));
        let (expected, forbidden) = if rotated {
            (&self.rotated, &self.original)
        } else {
            (&self.original, &self.rotated)
        };
        let mut expected_indices = Vec::new();
        let mut forbidden_count = 0;
        for (range, floor) in scene.floor_quad_ranges() {
            if *floor != target.floor {
                continue;
            }
            for index in range.clone() {
                let quad = &scene.sprites().instances()[index];
                let atlas = scene.unlit_atlas();
                let width = atlas.width() as usize;
                let height = atlas.height() as usize;
                let x = (quad.uv[0] * width as f32).round() as usize;
                let y = (quad.uv[1] * height as f32).round() as usize;
                let cell = atlas.cell_px() as usize;
                if x + cell > width || y + cell > height || expected.pixels.len() != cell * cell * 4
                {
                    continue;
                }
                let matches = |texture: &ChairTexture| {
                    (0..cell).all(|row| {
                        let start = ((y + row) * width + x) * 4;
                        atlas.rgba()[start..start + cell * 4]
                            == texture.pixels[row * cell * 4..(row + 1) * cell * 4]
                    })
                };
                if chair_quad_at_placement(
                    quad.position,
                    quad.size,
                    tile,
                    expected.offset,
                    scene.view().tile_px(),
                ) && matches(expected)
                {
                    expected_indices.push(index);
                }
                let overlaps = (quad.position[0] - tile[0]).abs() < quad.size[0]
                    && (quad.position[1] - tile[1]).abs() < quad.size[1];
                forbidden_count += usize::from(overlaps && matches(forbidden));
            }
        }
        if expected_indices.len() != 1 || forbidden_count != 0 {
            return Err(format!(
                "I09 native chair texture mismatch rotated={rotated} expected={} forbidden={forbidden_count}", expected_indices.len()
            ).into());
        }
        Ok(expected_indices[0])
    }
}

fn chair_quad_at_placement(
    position: [f32; 2],
    size: [f32; 2],
    tile: [f32; 2],
    offset: [i32; 2],
    tile_px: u32,
) -> bool {
    let tile_px = tile_px as f32;
    let scale = tile_px / 32.;
    position
        == [
            tile[0] + offset[0] as f32 * scale,
            tile[1] + offset[1] as f32 * scale,
        ]
        && size == [tile_px; 2]
}

#[cfg(test)]
#[test]
fn i09_rejects_overlapping_sprite_displaced_from_placement() {
    assert!(chair_quad_at_placement(
        [52., 79.],
        [32.; 2],
        [56., 80.],
        [-4, -1],
        32
    ));
    assert!(!chair_quad_at_placement(
        [53., 79.],
        [32.; 2],
        [56., 80.],
        [-4, -1],
        32
    ));
}

fn choice_entity(world: &mut World, caption: &str) -> Option<Entity> {
    world
        .query::<(Entity, &Reply, &Children)>()
        .iter(world)
        .find(|(_, _, children)| {
            children.iter().any(|child| {
                world
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == caption)
            })
        })
        .map(|(entity, _, _)| entity)
}

fn rotate_button_point(world: &World, button: Entity) -> Result<Vec2> {
    if !world
        .get::<InheritedVisibility>(button)
        .is_some_and(|visibility| visibility.get())
    {
        return Err("I09 production Rotate button is hidden".into());
    }
    let position = world
        .get::<bevy::ui::UiGlobalTransform>(button)
        .ok_or("Rotate geometry")?
        .translation;
    if world
        .get::<ComputedNode>(button)
        .is_none_or(|node| node.size() == Vec2::ZERO)
    {
        return Err("I09 production Rotate button has no layout".into());
    }
    Ok(position.round())
}

fn pointer_hits_button(world: &World, button: Entity) -> bool {
    use bevy::picking::{hover::HoverMap, pointer::PointerId};

    world
        .resource::<HoverMap>()
        .get(&PointerId::Mouse)
        .is_some_and(|hits| {
            hits.keys().any(|&hit| {
                let mut entity = Some(hit);
                while let Some(current) = entity {
                    if current == button {
                        return true;
                    }
                    entity = world.get::<ChildOf>(current).map(ChildOf::parent);
                }
                false
            })
        })
}

#[cfg(test)]
#[test]
fn i09_hidden_rotate_stops_before_pointer_dispatch() {
    let mut app = App::new();
    let label = app.world_mut().spawn(Text::new("Rotate")).id();
    let button = app
        .world_mut()
        .spawn((
            Reply {
                id: 0,
                choice: Choice::Rotate,
            },
            InheritedVisibility::HIDDEN,
        ))
        .id();
    app.world_mut().entity_mut(button).add_child(label);
    assert!(matches!(
        rotate_button_point(app.world(), button),
        Err(error) if error.to_string() == "I09 production Rotate button is hidden"
    ));
}
