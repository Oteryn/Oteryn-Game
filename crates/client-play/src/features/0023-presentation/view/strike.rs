//! Short world-space sweep attached exclusively to a server-confirmed impact.
use super::*;
use oteryn_session::{ActorPosition, EntityRef, PresentationSource, PresentationValueKind};
use std::time::Duration;

fn selected(
    current: Option<EntityRef>,
    cleared: Option<(EntityRef, std::time::Instant)>,
    target: EntityRef,
    now: std::time::Instant,
) -> bool {
    if let Some(active) = current {
        return active == target;
    }
    cleared.is_some_and(|(previous, at)| {
        previous == target
            && now
                .checked_duration_since(at)
                .is_some_and(|elapsed| elapsed <= Duration::from_millis(250))
    })
}

// The removal update may arrive before the killing blow. The server still
// identifies the selected target and impact tile. Reject a conflicting live tile.
fn compatible_tile(live: Option<ActorPosition>, impact: ActorPosition) -> bool {
    live.is_none_or(|position| position == impact)
}

pub(super) fn confirmed(
    play: &PlayView,
    event: PresentationEventKind,
    batch: &[PresentationEventKind],
    now: std::time::Instant,
) -> Option<[f32; 2]> {
    let PresentationEventKind::ValueText {
        kind: PresentationValueKind::DamageDealt,
        attacker: Some(attacker),
        target,
        position,
        ..
    } = event
    else {
        return None;
    };
    if play.scene.own_identity() != Some(attacker.identity)
        || !selected(play.combat_target.current, play.combat_target.cleared, target, now)
        || play.floor != position.floor
        || !compatible_tile(
            play.entities
                .iter()
                .find(|e| e.entity == target)
                .map(|e| e.position),
            position,
        )
    {
        return None;
    }
    let own = play
        .appearances
        .iter()
        .find(|e| e.entity.entity == attacker)?
        .entity
        .position;
    axis(own, attacker, target, event, batch)
}

fn axis(
    own: ActorPosition,
    actor: EntityRef,
    active: EntityRef,
    event: PresentationEventKind,
    batch: &[PresentationEventKind],
) -> Option<[f32; 2]> {
    use PresentationEventKind::*;
    let ValueText {
        kind: PresentationValueKind::DamageDealt,
        attacker: Some(attacker),
        target,
        position,
        primary,
        secondary: None,
        perfect_shot: false,
    } = event
    else {
        return None;
    };
    if primary.value == 0
        || primary.color != PresentationColor::Red
        || attacker != actor
        || actor == target
        || target != active
        || own.floor != position.floor
        || own.x.abs_diff(position.x).max(own.y.abs_diff(position.y)) != 1
        || batch.iter().any(|e| match *e {
            SpellWords { caster, .. } => caster == actor,
            Missile {
                source: PresentationSource::Own,
                to,
                ..
            } => to == position,
            MagicEffect {
                source: PresentationSource::Own,
                position: at,
                ..
            } => at == position,
            _ => false,
        })
    {
        return None;
    }
    let dx = (position.x - own.x) as f32;
    let dy = (position.y - own.y) as f32;
    let length = dx.hypot(dy);
    Some([dx / length, dy / length])
}

pub(super) fn draw(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    tile: TileCoord,
    [dx, dy]: [f32; 2],
    age: Duration,
    opacity: u8,
) -> Result<(), BatchError> {
    const LIFE: Duration = Duration::from_millis(205);
    if age >= LIFE {
        return Ok(());
    }
    let t = age.as_secs_f32() / LIFE.as_secs_f32();
    let side = view.tile_px() as f32;
    let [x, y] = view.tile_to_screen(tile);
    let first = batch.len();
    let mut dot = |along: f32, across: f32, r: f32, color| {
        let size = (side * r).max(1.);
        let left = x + side * (0.5 + along * dx - across * dy) - size * 0.5;
        let top = y + side * (0.5 + along * dy + across * dx) - size * 0.5;
        pixel(batch, view, atlas, [left, top], [size, size], color)
    };
    // Sweep from the attacker-facing edge through the target. Taper both ends.
    for i in 0..19 {
        let trail = i as f32 / 18.;
        let u = t * 1.95 - 0.64 * trail;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let across = (u - 0.5) * 0.87;
        let along = -0.04 - 1.6 * across * across;
        let width = (1. - trail) * 0.062 + 0.026;
        dot(
            along,
            across,
            width,
            if trail > 0.56 {
                PresentationColor::SkyBlue
            } else {
                PresentationColor::White
            },
        )?;
    }
    if t >= 0.24 {
        let p = (t - 0.24) / 0.76;
        for (a, b) in [
            (0.48, 0.12),
            (0.23, -0.36),
            (-0.2, 0.29),
            (-0.36, -0.18),
            (0.26, 0.38),
        ] {
            dot(a * p, b * p, 0.082 * (1. - p), PresentationColor::Yellow)?;
        }
    }
    let alpha = (f32::from(opacity.min(100)) * ((1. - t) * 2.).min(1.)).round() as u8;
    if batch.len() > first {
        batch.lighting.set_opacity(first..batch.len(), alpha)?;
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    #[test]
    fn removing_target_before_damage_preserves_the_final_swing() {
        let impact = ActorPosition {
            x: 11,
            y: 10,
            floor: 7,
        };
        assert!(compatible_tile(None, impact));
        assert!(compatible_tile(Some(impact), impact));
        assert!(!compatible_tile(
            Some(ActorPosition { x: 12, ..impact }),
            impact
        ));
    }

    #[test]
    fn only_confirmed_adjacent_local_damage() {
        let own = ActorPosition {
            x: 10,
            y: 11,
            floor: 7,
        };
        let position = ActorPosition { x: 11, ..own };
        let actor = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let target = EntityRef {
            identity: [2; 16],
            generation: 1,
        };
        let hit = |kind, attacker, perfect_shot| PresentationEventKind::ValueText {
            kind,
            position,
            target,
            attacker,
            primary: PresentationValue {
                value: 10,
                color: PresentationColor::Red,
            },
            secondary: None,
            perfect_shot,
        };
        let now = std::time::Instant::now();
        let cleared = Some((target, now));
        assert!(super::selected(
            None,
            cleared,
            target,
            now + Duration::from_millis(100)
        ));
        assert!(!super::selected(
            None,
            cleared,
            target,
            now + Duration::from_millis(251)
        ));
        assert!(!super::selected(Some(actor), cleared, target, now));
        assert!(!super::selected(None, cleared, actor, now));
        let damage = PresentationValueKind::DamageDealt;
        let event = hit(damage, Some(actor), false);
        assert_eq!(axis(own, actor, target, event, &[]), Some([1., 0.]));
        for invalid in [
            hit(PresentationValueKind::Healed, Some(actor), false),
            hit(damage, None, false),
            hit(damage, Some(target), false),
            hit(damage, Some(actor), true),
        ] {
            assert_eq!(axis(own, actor, target, invalid, &[]), None);
        }
        for other in [
            ActorPosition { x: 9, ..own },
            ActorPosition { floor: 8, ..own },
            position,
        ] {
            assert_eq!(axis(other, actor, target, event, &[]), None);
        }
        for cue in [
            PresentationEventKind::SpellWords {
                position: own,
                caster: actor,
                spell: 1,
            },
            PresentationEventKind::Missile {
                from: own,
                to: position,
                missile_id: 1,
                source: PresentationSource::Own,
            },
        ] {
            assert_eq!(axis(own, actor, target, event, &[cue]), None);
        }
    }
}
