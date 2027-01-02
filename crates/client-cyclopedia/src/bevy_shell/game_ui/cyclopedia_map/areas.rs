//! The area under the pointer: its name, and its choice with a click while every area shows.
use super::{super::parts::HoverText, *};

/// An area on the map: the region, and the subarea with its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Found {
    region: Option<u32>,
    subarea: u32,
    name: String,
}

impl State {
    /// The area a tile of the shown floor belongs to, as far as its tiles are known.
    pub(super) fn area_at(&self, (x, y): (i32, i32)) -> Option<Found> {
        let on = |begin: u16, end: u16, row: u16| {
            i32::from(row) == y && (i32::from(begin)..i32::from(end)).contains(&x)
        };
        if let Some(page) = self.panel.region_atlas.as_ref().filter(|_| self.areas) {
            let run = page
                .runs
                .iter()
                .find(|run| run.floor == self.floor && on(run.x, run.end, run.y));
            let of = |id: u32| page.areas.iter().find(|area| area.id == id);
            if let Some(area) = run.and_then(|run| of(run.area)) {
                let region = of(area.parent);
                return Some(Found {
                    region: region.map(|region| region.id),
                    subarea: area.id,
                    name: region.map_or_else(
                        || area.name.clone(),
                        |region| format!("{} - {}", region.name, area.name),
                    ),
                });
            }
        }
        let atlas = &self.panel.geometry;
        let run = atlas.runs.iter().find(|run| {
            self.area().is_some()
                && atlas.selected == self.area()
                && atlas.floor == self.floor
                && on(run.begin, run.end, run.y)
        })?;
        let area = self.subareas.iter().find(|area| area.id == run.subarea)?;
        Some(Found {
            region: self.region,
            subarea: area.id,
            name: area.name.clone(),
        })
    }
    /// Chooses an area on the map, which stays where it is.
    pub(super) fn pick(&mut self, found: &Found) {
        let Some(region) = found.region else {
            return;
        };
        if self.region != Some(region) {
            self.region = Some(region);
            self.subareas.clear();
            self.lists.retain(|(parent, _)| *parent == 0);
            self.lists.push((region, 0));
        }
        self.subarea = Some(found.subarea);
        self.choose();
        self.centre = false;
    }
}

/// What the name was looked up for: the tile, the floor and how much of the areas is known.
type Asked = Option<(Entity, (i32, i32), i8, bool, [usize; 3], Option<u32>)>;

/// Names the area under the pointer.
pub(super) fn hover(
    state: Res<State>,
    maps: Query<&RelativeCursorPosition>,
    mut hints: Query<&mut HoverText>,
    mut asked: Local<Asked>,
) {
    let Some(view) = state.view else {
        *asked = None;
        return;
    };
    let Some(at) = maps.get(view.map).ok().and_then(|map| map.normalized) else {
        return;
    };
    let tile = state
        .sight()
        .tile((at + Vec2::splat(0.5)) * state.size.as_vec2());
    let known = [
        state
            .panel
            .region_atlas
            .as_ref()
            .map_or(0, |page| page.runs.len()),
        state.panel.geometry.runs.len(),
        state.subareas.len(),
    ];
    let now = Some((
        view.map,
        tile,
        state.floor,
        state.areas,
        known,
        state.area(),
    ));
    if *asked == now {
        return;
    }
    *asked = now;
    let name = state
        .area_at(tile)
        .map_or_else(String::new, |area| area.name);
    if let Ok(mut hint) = hints.get_mut(view.map)
        && hint.0 != name
    {
        hint.0 = name;
    }
}
