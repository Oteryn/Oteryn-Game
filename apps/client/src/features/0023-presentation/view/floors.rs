//! Received lower-floor effects stay within their terrain painter range.
use super::*;
type FloorVisuals = Vec<(i16, Vec<QuadInstance>, u8)>;
pub(super) fn project(play: &PlayView, frames: &[Option<Vec<crate::map::Draw>>], order: &[usize], now: Instant) -> Result<FloorVisuals, BatchError> {
    let mut result = Vec::new();
    if !play.preferences().show_effects {
        return Ok(result);
    }
    let floors = play.local.world().draw_floors();
    let visibility = play.preferences().game_window;
    for (cue, frame) in order.iter().filter_map(|index| play.visuals.get(*index).zip(frames.get(*index))) {
        if !visibility.visible(&cue.kind) {
            continue;
        }
        let floor = match cue.kind {
            PresentationEventKind::MagicEffect { position, .. } => position.floor,
            PresentationEventKind::Missile { from, to, .. } if from.floor == to.floor => from.floor,
            _ => continue,
        };
        if floor == play.floor || !floors.contains(&floor) { continue; }
        let Some(frame) = frame else { continue; };
        let alpha = cue.effect_alpha(
            play.preferences().effect_opacity,
            play.preferences().boss_area_opacity,
            play.local.world().effects(),
        );
        if alpha == 0 { continue; }
        let shift = i32::from(play.floor) - i32::from(floor);
        let project = |mut at: oteryn_session::ActorPosition| { at.x = at.x.saturating_sub(shift); at.y = at.y.saturating_sub(shift); at };
        let mut batch = SpriteBatch::new();
        match cue.kind {
            PresentationEventKind::MagicEffect { position, .. } => visual::sprites(&mut batch, play.scene.view(), play.scene.atlas(), project(position), frame)?,
            PresentationEventKind::Missile { from,to,.. } => visual::missile(&mut batch, play.scene.view(), play.scene.atlas(), project(from), project(to), now.saturating_duration_since(cue.received).as_secs_f32(), Some(frame))?,
            _ => {}
        }
        if !batch.is_empty() { result.push((floor,batch.instances().to_vec(),alpha)); }
    }
    Ok(result)
}
