//! What the tab asks the server for, one request at a time: the area lists first, then the
//! tiles of the chosen area, then the exploration and the atlas of all areas.
use super::*;
use bevy::text::EditableText;
use oteryn_client_runtime::cyclopedia_map::geometry::AREA_LIST;

/// The answers after which a choice is taken back, so that it can be made again.
const REFUSED: [&str; 5] = [
    "Atlas unavailable in this scope",
    "Invalid atlas reply",
    "Mismatched atlas reply",
    "Invalid atlas continuation",
    "Invalid atlas selection",
];

pub(super) fn drive(owner: NonSend<HostOwner>, mut state: ResMut<State>) {
    let (Some(_), Some(play)) = (state.view, &owner.play) else {
        return;
    };
    let link = &play.link;
    let state = &mut *state;
    if !state.panel.selected {
        state.notice = "Unavailable in this session";
        return;
    }
    if state.panel.pending {
        state.sent = state.panel.geometry.pending;
        return;
    }
    let mut other = false;
    if let Some(request) = state.sent.take() {
        other = request.area != 0 || request.floor != AREA_LIST;
        state.answered(request);
    } else if state.regions.is_empty()
        && state.panel.geometry.parent == 0
        && !state.panel.geometry.areas.is_empty()
    {
        // The regions came before the window did.
        state.answered(Request {
            area: 0,
            floor: AREA_LIST,
            after: 0,
        });
    } else {
        other = state.panel.geometry.parent != 0;
    }
    // A request from before the window opened kept the regions from being asked for.
    if other && state.regions.is_empty() && !state.regions_again {
        state.regions_again = true;
        state.lists.insert(0, (0, 0));
    }
    let paging = link.cyclopedia_atlas_pump();
    link.cyclopedia_raid_warnings_refresh(false);
    if paging {
        // The next page of the tiles took the one request; everything else waits for its answer.
    } else if let Some(&(parent, after)) = state.lists.first() {
        if link.cyclopedia_atlas_areas(parent, after) {
            state.lists.remove(0);
        }
    } else if state.want_footprint {
        match state.area() {
            Some(area) => {
                if link.cyclopedia_atlas_footprint(area, state.floor) {
                    state.want_footprint = false;
                }
            }
            None => state.want_footprint = false,
        }
    } else if !state.explored && !state.regions.is_empty() && !state.panel.speed_pending {
        link.cyclopedia_map_request(Intent::Query);
        state.explored = true;
        state.explored_at = state.player;
    } else if state.walked_on() && !state.panel.speed_pending && link.quiet_read() {
        link.cyclopedia_map_request(Intent::Query);
        state.explored_at = state.player;
    } else if state.areas {
        let next = match &state.panel.region_atlas {
            None => Some((0, Intent::RegionAtlas)),
            Some(page) => page.next.map(|next| (next, Intent::AtlasNext)),
        };
        // A page that was refused is not asked for again.
        if let Some((cursor, intent)) = next
            && state.atlas != Some(cursor)
            && !state.panel.speed_pending
        {
            state.atlas = Some(cursor);
            link.cyclopedia_map_request(intent);
        }
    }
    state.panel = link.cyclopedia_map_panel();
    if state.panel.pending {
        state.sent = state.panel.geometry.pending;
    }
}

impl State {
    fn answered(&mut self, request: Request) {
        let atlas = &self.panel.geometry;
        let refused = REFUSED
            .into_iter()
            .find(|refused| *refused == atlas.feedback);
        if request.floor == AREA_LIST {
            if refused.is_none() {
                let list = if request.area == 0 {
                    &mut self.regions
                } else if self.region == Some(request.area) {
                    &mut self.subareas
                } else {
                    return;
                };
                if request.after == 0 {
                    list.clear();
                }
                list.extend(atlas.areas.iter().cloned());
                list.sort_by_cached_key(|area| area.name.to_lowercase());
                if let Some(next) = atlas.next_areas.filter(|next| *next > request.after) {
                    self.lists.push((request.area, next));
                }
            } else if request.area != 0 && self.region == Some(request.area) {
                self.region = None;
                self.subarea = None;
                self.want_footprint = false;
            }
        } else if self.area() == Some(request.area) {
            if refused.is_some() {
                if self.subarea.take().is_none() {
                    self.region = None;
                    self.subareas.clear();
                }
                self.want_footprint = false;
                self.centre = false;
            } else if atlas.total == 0 && request.floor == self.floor {
                self.notice = "No mapped footprint on this floor";
                return;
            } else if self.centre
                && let Some([left, top, right, bottom]) = atlas.bounds
            {
                let middle = |from: u16, to: u16| (i32::from(from) + i32::from(to)) / 2;
                let at = (middle(left, right), middle(top, bottom));
                self.centre = false;
                self.look_at(at);
            }
        }
        if let Some(refused) = refused {
            self.notice = refused;
        } else if self.notice == "No mapped footprint on this floor" {
            self.notice = "";
        }
    }
}

/// Donates the gold the player approved with the button, once the typed or pasted digits have
/// reached the amount and the server has answered what was asked before. An amount that changes
/// while the donation waits needs another press.
pub fn donate(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    fields: Query<&EditableText>,
    amounts: Query<&Amount>,
) {
    let (Some(donation), Some(view), Some(play)) = (state.donate, state.view, &owner.play) else {
        return;
    };
    if !guard.allows(view.amount) || owner.input_locked() {
        state.donate = None;
        return;
    }
    let gold = match donation {
        Donation::Approved(gold) => gold,
        Donation::Typed => {
            let Ok(amount) = amounts.get(view.amount) else {
                state.donate = None;
                return;
            };
            let Some(gold) = amount.settled(&fields) else {
                return;
            };
            if !amount.written() {
                state.donate = None;
                state.notice = "Enter donation gold (1-10000000)";
                return;
            }
            state.donate = Some(Donation::Approved(gold));
            gold
        }
    };
    if state.panel.pending || state.panel.speed_pending || state.walked_on() {
        return;
    }
    state.donate = None;
    state.notice = "";
    play.link.cyclopedia_map_edit(0, gold.to_string());
    play.link.cyclopedia_map_request(Intent::Donate);
}
