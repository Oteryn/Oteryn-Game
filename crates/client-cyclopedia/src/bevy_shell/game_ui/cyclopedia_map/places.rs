//! The NPCs and the houses on the map. The server sends no list of NPCs, so these are the ones the
//! player has met in this session. The houses come from the lists of the towns, one at a time.
use super::{
    super::feature_dialogs::houses::{HouseWindow, rows::TOWNS},
    *,
};
use std::collections::BTreeMap;

type Place = (String, (i32, i32, i8));

#[derive(Resource, Default)]
pub struct Places {
    generation: u64,
    npcs: BTreeMap<[u8; 16], Place>,
    houses: BTreeMap<String, Place>,
    /// The towns that have been asked for, and whether the last one is on its way.
    towns: usize,
    asked: bool,
}
impl Places {
    /// What stands in the part of a floor, with the mark it belongs to.
    pub(super) fn within(
        &self,
        marks: u32,
        [left, top, right, bottom]: [i32; 4],
        floor: i8,
    ) -> Vec<((i32, i32), u8, &str)> {
        let npcs = self.npcs.values().map(|place| (NPC, place));
        let houses = self.houses.values().map(|place| (HOUSE, place));
        npcs.chain(houses)
            .filter(|(mark, (_, (x, y, z)))| {
                marks & (1u32 << mark) != 0
                    && *z == floor
                    && (left..=right).contains(x)
                    && (top..=bottom).contains(y)
            })
            .map(|(mark, (name, (x, y, _)))| ((*x, *y), mark, name.as_str()))
            .collect()
    }
}

/// Keeps the last place of every NPC the player has seen.
pub(super) fn meet(owner: NonSend<HostOwner>, mut places: ResMut<Places>) {
    let generation = owner.generation();
    if places.generation != generation {
        *places = Places {
            generation,
            ..Places::default()
        };
    }
    let Some(play) = &owner.play else {
        return;
    };
    for (identity, name, at) in play.view.npcs() {
        let known = places.npcs.get(&identity);
        if known.is_none_or(|(old, place)| old != name || *place != at) {
            places.npcs.insert(identity, (name.to_owned(), at));
        }
    }
}

/// Asks for the houses of the next town while the map shows houses. The Houses tab uses the same
/// list, so nothing is asked for while it has something to do.
pub(super) fn settle(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    window: Option<Res<HouseWindow>>,
    mut places: ResMut<Places>,
) {
    let Some(play) = &owner.play else {
        return;
    };
    let wanted = state.view.is_some() && state.marks & (1 << HOUSE) != 0;
    let idle = window.is_none_or(|window| !window.busy());
    if !idle && places.asked {
        // The tab may replace the list before it was read: the town is asked for again.
        places.asked = false;
        places.towns = places.towns.saturating_sub(1);
    }
    if !wanted || !idle || places.towns >= TOWNS.len() && !places.asked {
        return;
    }
    let link = &play.link;
    link.house_browse_all(false);
    let panel = link.house_panel();
    if !panel.model.selected || panel.model.pending.is_some() || panel.model.collecting {
        return;
    }
    if places.asked {
        places.asked = false;
        for row in &panel.model.page.rows {
            if let Some((x, y, floor)) = row.entrance
                && !row.name.is_empty()
            {
                let at = (i32::from(x), i32::from(y), floor);
                places
                    .houses
                    .insert(row.house.clone(), (row.name.clone(), at));
            }
        }
        return;
    }
    let Some((_, town)) = TOWNS.get(places.towns) else {
        return;
    };
    if play.view.gameplay_input_blocked(link) || !link.quiet_read() {
        return;
    }
    let mut fields = panel.fields.clone();
    fields[1] = format!("oteryn:content.area.city.{town}");
    fields[2].clear();
    link.house_submit(
        panel.activity_revision,
        &panel.model,
        &panel.fields,
        fields,
        0,
    );
    places.towns += 1;
    if link.house_panel().model.pending.is_some() {
        link.house_browse_all(true);
        places.asked = true;
    }
}
