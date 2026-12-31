use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        activity_scope::PanelRead,
        mailbox::{Mailbox, lock},
    },
};
use oteryn_client_runtime::{
    cyclopedia_map::geometry as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::cyclopedia_map::Panel;
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    pub fn cyclopedia_atlas_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.properties.cyclopedia_map.geometry.open = true;
        mailbox.request_panel_read(PanelRead::Atlas, &self.commands, |mailbox, commands| {
            submit(mailbox, commands, 0);
        });
    }
    pub fn cyclopedia_atlas_action(&self, action: usize) {
        submit(&mut lock(&self.mailbox), &self.commands, action);
    }
    /// Asks for the areas under `parent` after the cursor, 0 for the regions.
    #[cfg(bevy_shell)]
    pub fn cyclopedia_atlas_areas(&self, parent: u32, after: u16) -> bool {
        self.cyclopedia_atlas_browse(wire::Request {
            area: parent,
            floor: wire::AREA_LIST,
            after,
        })
    }
    /// Asks for the tiles of an area on a floor; `cyclopedia_atlas_pump` loads the later pages.
    #[cfg(bevy_shell)]
    pub fn cyclopedia_atlas_footprint(&self, area: u32, floor: i8) -> bool {
        self.cyclopedia_atlas_browse(wire::Request {
            area,
            floor,
            after: 0,
        })
    }
    /// False while another answer is on its way; nothing changes then.
    #[cfg(bevy_shell)]
    fn cyclopedia_atlas_browse(&self, request: wire::Request) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
        {
            return false;
        }
        let panel = &mut mailbox.properties.cyclopedia_map;
        if !panel.selected || !panel.geometry.open || panel.pending || panel.speed_pending {
            return false;
        }
        panel.geometry.auto_load = request.floor != wire::AREA_LIST;
        if panel.geometry.auto_load {
            panel.geometry.selected = Some(request.area);
            panel.geometry.floor = request.floor;
            panel.geometry.clear_geometry();
            panel.geometry.auto_load = true;
        }
        send(&mut mailbox, &self.commands, request);
        true
    }

    /// Asks for the next page of tiles; `true` while an answer about the map is awaited.
    pub fn cyclopedia_atlas_pump(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.cyclopedia_map;
        if panel.pending || !panel.geometry.open || !panel.geometry.auto_load {
            return panel.pending;
        }
        let Some(after) = panel.geometry.next_geometry else {
            return false;
        };
        let Some(area) = panel.geometry.selected else {
            return false;
        };
        let floor = panel.geometry.floor;
        send(
            &mut mailbox,
            &self.commands,
            wire::Request { area, floor, after },
        );
        mailbox.properties.cyclopedia_map.pending
    }
    pub fn cyclopedia_atlas_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) -> bool {
        use oteryn_input_actions::{ButtonState, Modifier, Modifiers, NormalizedInputEvent};
        let modifiers = Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift);
        if !events.iter().any(|e| matches!(e, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers: actual, repeat: false } if code.get() == 66 && *actual == modifiers)) { return false; }
        self.cyclopedia_atlas_open();
        true
    }
}
fn send(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>, request: wire::Request) {
    let Ok(payload) = wire::encode_request(request) else {
        mailbox.properties.cyclopedia_map.geometry.feedback = "Invalid atlas selection".into();
        return;
    };
    let kind = if request.after > 0 {
        crate::play::mailbox::logout::ExchangeKind::ReadContinuation
    } else {
        crate::play::mailbox::logout::ExchangeKind::Read
    };
    super::exchange::register(
        mailbox,
        commands,
        FeatureCommand {
            capability: 57,
            kind: 72,
            payload,
        },
        kind,
        false,
        Some(request),
    );
}
pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: usize,
) {
    let panel = &mut mailbox.properties.cyclopedia_map;
    if !panel.selected || panel.pending {
        return;
    }
    if action == 10 {
        super::submit(
            mailbox,
            commands,
            oteryn_client_ui::cyclopedia_map::Intent::Query,
        );
        return;
    }
    if action == 11 {
        return;
    }
    if action == 8 || action == 9 {
        if action == 8 {
            panel.geometry.hide_geometry = !panel.geometry.hide_geometry;
        } else {
            panel.hide_pois = !panel.hide_pois;
        }
        panel.geometry.revision = panel.geometry.revision.wrapping_add(1);
        return;
    }
    let request = match action {
        0 | 4 => wire::Request {
            area: 0,
            floor: wire::AREA_LIST,
            after: 0,
        },
        1 | 2 => {
            let a = &mut panel.geometry;
            if a.areas.is_empty() {
                return;
            }
            let i = a
                .areas
                .iter()
                .position(|area| Some(area.id) == a.selected)
                .unwrap_or(0);
            let i = if action == 1 {
                (i + a.areas.len() - 1) % a.areas.len()
            } else {
                (i + 1) % a.areas.len()
            };
            a.selected = Some(a.areas[i].id);
            a.clear_geometry();
            return;
        }
        3 => {
            let Some(area) = panel.geometry.area() else {
                return;
            };
            if area.parent != 0 {
                panel.geometry.feedback = "This is already a subarea".into();
                return;
            }
            wire::Request {
                area: area.id,
                floor: wire::AREA_LIST,
                after: 0,
            }
        }
        5..=7 => {
            let Some(area) = panel.geometry.selected else {
                panel.geometry.feedback = "Choose an area first".into();
                return;
            };
            if action == 6 {
                panel.geometry.floor = if panel.geometry.floor == 0 {
                    15
                } else {
                    panel.geometry.floor - 1
                };
            }
            if action == 7 {
                panel.geometry.floor = if panel.geometry.floor == 15 {
                    0
                } else {
                    panel.geometry.floor + 1
                };
            }
            panel.geometry.clear_geometry();
            panel.geometry.auto_load = true;
            wire::Request {
                area,
                floor: panel.geometry.floor,
                after: 0,
            }
        }
        12 => {
            let Some(after) = panel.geometry.next_areas else {
                panel.geometry.feedback = "End of area list".into();
                return;
            };
            wire::Request {
                area: panel.geometry.parent,
                floor: wire::AREA_LIST,
                after,
            }
        }
        13 => wire::Request {
            area: panel.geometry.parent,
            floor: wire::AREA_LIST,
            after: panel.geometry.after.saturating_sub(wire::AREA_PAGE as u16),
        },
        _ => return,
    };
    if request.floor == wire::AREA_LIST {
        panel.geometry.auto_load = false;
    }
    send(mailbox, commands, request);
}
pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) -> bool {
    if command.kind != 72 || command.payload.first() != Some(&255) {
        return panel.geometry.pending.is_some();
    }
    let Ok(request) = wire::decode_request(&command.payload) else {
        return true;
    };
    if !panel.pending || panel.geometry.pending != Some(request) {
        return true;
    }
    panel.pending = false;
    panel.geometry.pending = None;
    if !crate::play::feature_0115_mail::protocol::accepted(result) {
        panel.geometry.auto_load = false;
        panel.geometry.feedback = "Atlas unavailable in this scope".into();
        return true;
    }
    let Ok(reply) = wire::decode_reply(&result.payload) else {
        panel.geometry.auto_load = false;
        panel.geometry.feedback = "Invalid atlas reply".into();
        return true;
    };
    let a = &mut panel.geometry;
    match reply {
        wire::Reply::Areas(page)
            if request.floor == wire::AREA_LIST
                && page.parent == request.area
                && page.after == request.after =>
        {
            a.clear_geometry();
            a.parent = page.parent;
            a.after = page.after;
            a.next_areas = page.next;
            a.selected = page.areas.first().map(|area| area.id);
            a.areas = page.areas;
            a.feedback = if a.areas.is_empty() {
                "No mapped areas in this group"
            } else {
                "Choose an area, then Load map"
            }
            .into();
        }
        wire::Reply::Geometry(page)
            if request.floor != wire::AREA_LIST
                && page.area == request.area
                && page.floor == request.floor
                && page.page == request.after =>
        {
            let offset = usize::from(page.page) * wire::RUN_PAGE;
            if a.runs.len() != offset
                || (offset > 0 && (a.total != page.total || a.bounds != Some(page.bounds)))
                || a.runs
                    .last()
                    .zip(page.runs.first())
                    .is_some_and(|(old, new)| {
                        old.y > new.y || (old.y == new.y && old.end > new.begin)
                    })
            {
                a.auto_load = false;
                a.feedback = "Invalid atlas continuation".into();
                return true;
            }
            a.bounds = (page.total > 0).then_some(page.bounds);
            a.total = page.total;
            a.runs.extend(page.runs);
            a.next_geometry = page.next;
            a.auto_load = page.next.is_some();
            a.feedback = if a.total == 0 {
                "No mapped footprint on this floor"
            } else if a.auto_load {
                "Loading area geometry"
            } else {
                "Area geometry loaded"
            }
            .into();
        }
        _ => {
            a.auto_load = false;
            a.feedback = "Mismatched atlas reply".into();
        }
    }
    a.revision = a.revision.wrapping_add(1);
    true
}
