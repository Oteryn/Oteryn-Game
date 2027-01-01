//! Inspect visible items through capability 39. Only confirmed values are drawn.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::timed_item::{TimedDisposition, TimedItemResult};
use oteryn_session::ItemHandle;
use std::{collections::BTreeMap, time::Duration};

#[derive(Component)]
pub struct EquipmentCell;
/// The labels of `uiitem.cpp`: the time in the bottom left corner and the charges in the top
/// left one, so that neither covers the stack count in the bottom right one.
#[derive(Component, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Expiry {
    Time,
    Charges,
}
struct Sample {
    item: ItemEntry,
    location: Location,
    requested: Duration,
    reply: Option<(Duration, TimedItemResult)>,
}
#[derive(Default)]
pub struct Samples {
    generation: Option<u64>,
    checked: BTreeMap<ItemHandle, Sample>,
    last: Option<Duration>,
}
fn label(reply: TimedItemResult, unused: bool, part: Expiry) -> Option<String> {
    if reply.retired
        || reply.disposition != TimedDisposition::Ok
        || (reply.revision == 0 && !unused)
    {
        return None;
    }
    // Nothing for a value of 0.
    if part == Expiry::Charges {
        return reply.charges.filter(|n| *n > 0).map(|n| n.to_string());
    }
    let seconds = reply.remaining_ms.map_or(0, |ms| ms.div_ceil(1000));
    (seconds > 0).then(|| {
        if seconds >= 3600 {
            format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60)
        } else if seconds >= 60 {
            format!("{}m{:02}", seconds / 60, seconds % 60)
        } else {
            format!("{seconds}s")
        }
    })
}
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    clock: Res<Time<Real>>,
    skins: Res<Skins>,
    slots: Query<(Entity, &Slot, Has<EquipmentCell>)>,
    mut labels: Query<(&ChildOf, Entity, &Expiry, &mut Text)>,
    mut samples: Local<Samples>,
) {
    let Some(play) = &owner.play else {
        *samples = Samples::default();
        return;
    };
    let prefs = &owner.settings.preferences;
    if samples.generation != Some(owner.generation()) {
        *samples = Samples {
            generation: Some(owner.generation()),
            ..default()
        };
    }
    let now = clock.elapsed();
    if let Some((handle, result)) = play.link.take_slot_expiry()
        && let Some(entry) = samples.checked.get_mut(&handle)
    {
        entry.reply = result.map(|reply| (now, reply));
    }
    if !prefs.expiry_inventory
        && !prefs.expiry_containers
        && samples.checked.is_empty()
        && labels.is_empty()
    {
        return;
    }
    let mut visible = BTreeMap::new();
    let mut handles = BTreeMap::new();
    for (entity, slot, equipped) in &slots {
        let enabled = if equipped {
            prefs.expiry_inventory
        } else {
            prefs.expiry_containers
        };
        if enabled
            && slot.generation == owner.generation()
            && let Some(item) = slot.item
        {
            for part in [Expiry::Time, Expiry::Charges] {
                visible.insert((entity, part), item.handle);
            }
            handles.insert(item.handle, (item, slot.location));
        }
    }
    samples
        .checked
        .retain(|handle, sample| handles.get(handle) == Some(&(sample.item, sample.location)));
    if samples
        .last
        .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(1))
        && let Some((handle, (item, location))) = handles
            .into_iter()
            .filter(|(h, _)| {
                samples.checked.get(h).is_none_or(|sample| {
                    now.saturating_sub(sample.requested) >= Duration::from_secs(60)
                })
            })
            .min_by_key(|(h, _)| samples.checked.get(h).map(|v| v.requested))
        && play.link.quiet_read()
        && play.link.inspect_slot_expiry(handle)
    {
        samples
            .checked
            .entry(handle)
            .and_modify(|sample| sample.requested = now)
            .or_insert(Sample {
                item,
                location,
                requested: now,
                reply: None,
            });
        samples.last = Some(now);
    }
    let text_for = |h: &ItemHandle, part: Expiry| {
        samples.checked.get(h).and_then(|sample| {
            let (observed, mut reply) = sample.reply?;
            if matches!(sample.location, Location::Equipment(_)) {
                // The server advances equipped timers only.
                let elapsed =
                    u64::try_from(now.saturating_sub(observed).as_millis()).unwrap_or(u64::MAX);
                reply.remaining_ms = reply.remaining_ms.map(|ms| ms.saturating_sub(elapsed));
            }
            label(reply, prefs.expiry_unused, part)
        })
    };
    for (parent, entity, part, mut text) in &mut labels {
        if let Some(value) = visible
            .remove(&(parent.parent(), *part))
            .and_then(|handle| text_for(&handle, *part))
        {
            if text.0 != value {
                text.0 = value;
            }
        } else {
            commands.entity(entity).try_despawn();
        }
    }
    for ((slot, part), handle) in visible {
        if let Some(value) = text_for(&handle, part) {
            let (top, bottom) = if part == Expiry::Charges {
                (px(1.), Val::Auto)
            } else {
                (Val::Auto, px(0.))
            };
            commands.spawn((
                part,
                oteryn_client_ui_bevy::text(
                    value,
                    bevy::text::TextFont {
                        font_size: bevy::text::FontSize::Px(9.),
                        ..oteryn_client_ui_bevy::font(skins.font.clone(), false)
                    },
                ),
                sheet::styled(
                    "inventory.slot.expiry",
                    Node {
                        position_type: PositionType::Absolute,
                        top,
                        bottom,
                        ..default()
                    },
                ),
                ChildOf(slot),
            ));
        }
    }
}
