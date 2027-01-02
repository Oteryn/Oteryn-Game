//! Server-owned health, party/PvP marks and NPC identity badges.
use super::npc_icons::{self, Services};
use super::*;
use oteryn_client_runtime::party_skull::PartyIcon;
use oteryn_session::guild_emblem::GuildEmblem;
use oteryn_session::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
#[cfg(any(test, feature = "test-support"))]
use oteryn_session::{EntityDisplayName, NpcServiceIcon};

#[test]
fn npc_badges_distinguish_services() {
    let badges = [
        NpcServiceIcon::Travel,
        NpcServiceIcon::Trade,
        NpcServiceIcon::Hireling,
    ]
    .map(|service| npc_icons::shapes(Services::of(Some(service)), None));
    for (index, badge) in badges.iter().enumerate() {
        assert_eq!(badge.len(), 1);
        assert!(!badges[..index].contains(badge));
    }
}

/// OTClient Creature::setHealthPercent uses strict thresholds, including >3%.
pub fn health_rgb(percent: u8) -> [u8; 3] {
    match percent {
        93.. => [0, 188, 0],
        61..=92 => [80, 161, 80],
        31..=60 => [161, 161, 0],
        9..=30 => [191, 10, 10],
        4..=8 => [145, 15, 15],
        _ => [133, 12, 12],
    }
}

/// The icons from the upper left corner of the bar, in interface pixels.
const SHIELD_AT: [f32; 2] = [15.0, 5.0];
const SKULL_AT: [f32; 2] = [27.0, 5.0];
const EMBLEM_AT: [f32; 2] = [27.0, 16.0];
const SUMMON_AT: [f32; 2] = [39.0, 16.0];

pub(super) struct Options {
    pvp_frame: bool,
    loot_highlight: bool,
    health: bool,
    own_health: bool,
    other_health: bool,
    own_marks: bool,
    other_marks: bool,
    npc: bool,
    floor: i16,
    own: Option<EntityRef>,
    scale: u16,
    age: std::time::Duration,
    icon_cells: Option<HudIconCells>,
    /// The player's own picture of the NPC mark.
    pub(super) npc_cell: Option<u16>,
    /// How far each actor still is from the tile it stepped on.
    pub(super) offsets: std::collections::BTreeMap<EntityRef, [f32; 2]>,
    /// The upper left corner of the bar of each actor, and of the last bar of the player.
    pub(super) bars: std::collections::BTreeMap<EntityRef, [f32; 2]>,
    pub(super) own_bar: [f32; 2],
}
impl Options {
    pub(super) fn new(
        preferences: &crate::play::ReferencePreferences,
        floor: i16,
        own: Option<EntityRef>,
        age: std::time::Duration,
        shared_frontend: bool,
        icon_cells: Option<HudIconCells>,
    ) -> Self {
        Self {
            own_health: preferences.player_hud_enabled && preferences.hud_bars && preferences.hud_health,
            other_health: preferences.other_hud_enabled && preferences.hud_other_health,
            age,
            icon_cells,
            npc_cell: None,
            offsets: std::collections::BTreeMap::new(),
            bars: std::collections::BTreeMap::new(),
            own_bar: [0.; 2],
            pvp_frame: preferences.game_window.pvp_frame,
            loot_highlight: preferences.game_window.loot_highlight,
            health: preferences.creature_bars && !shared_frontend,
            scale: preferences.creature_scale(),
            own_marks: preferences.player_hud_enabled && preferences.hud_marks_own,
            other_marks: preferences.other_hud_enabled && preferences.hud_marks_other,
            npc: preferences.other_hud_enabled && preferences.hud_npc_icons,
            floor,
            own,
        }
    }
}

/// The built-in speech bubble with three dots in it: column, row, width and height of its white
/// parts in dots of two pixels, together as large as the original's 18x18 mark.
const BUBBLE: [[f32; 4]; 10] = [
    [1., 0., 7., 1.],
    [0., 1., 9., 2.],
    [0., 3., 2., 1.],
    [3., 3., 1., 1.],
    [5., 3., 1., 1.],
    [7., 3., 2., 1.],
    [0., 4., 9., 2.],
    [1., 6., 7., 1.],
    [2., 7., 2., 1.],
    [2., 8., 1., 1.],
];

/// The mark of an NPC without a named service: it only talks.
fn npc_mark(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    cell: Option<u16>,
    [x, y]: [f32; 2],
    scale: f32,
) -> Result<(), BatchError> {
    if let Some(cell) = cell.filter(|cell| u32::from(*cell) < atlas.cell_count()) {
        if batch.len() < oteryn_renderer::MAX_BATCH_QUADS {
            batch.push_quad(QuadInstance {
                position: [x, y],
                size: [32.0 * scale; 2],
                uv: atlas.uv_rect(cell)?,
            })?;
        }
        return Ok(());
    }
    let dot = 2.0 * scale;
    for [column, row, width, height] in BUBBLE {
        pixel(
            batch,
            view,
            atlas,
            [x + column * dot, y + row * dot],
            [width * dot, height * dot],
            PresentationColor::White,
        )?;
    }
    Ok(())
}

// The guild emblems are a second server mark list beside the party icons.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    own: TileCoord,
    entities: &[WorldSpatialEntity],
    icons: &[PartyIcon],
    summons: &std::collections::BTreeMap<EntityRef, EntityRef>,
    emblems: &[GuildEmblem],
    options: Options,
) -> Result<Vec<std::ops::Range<usize>>, BatchError> {
    let mut fixed = Vec::new();
    let scale = f32::from(options.scale) / 100.0;
    let icon_cells = options.icon_cells.as_ref();
    for entity in entities {
        let tile = TileCoord::new(entity.position.x, entity.position.y);
        if entity.position.floor != options.floor || !view.contains(tile) {
            continue;
        }
        let start = batch.len();
        let [x, y] = view.tile_to_screen(tile);
        let [dx, dy] = options.offsets.get(&entity.entity).copied().unwrap_or_default();
        let (x, y) = (x + dx, y + dy);
        let bar = options.bars.get(&entity.entity).copied().unwrap_or([x, y]);
        // The icons are right of the bar, in columns from its middle.
        let icon = |[left, top]: [f32; 2]| [bar[0] + left * scale, bar[1] + top * scale];
        let pvp = options.pvp_frame && icons.iter().any(|icon| icon.entity == entity.entity && icon.skull != 0);
        let loot = options.loot_highlight && entity.kind == EntityKind::Corpse;
        if pvp || loot {
            let side = view.tile_px() as f32;
            let color = if pvp { PresentationColor::Red } else { PresentationColor::Yellow };
            for (at, size) in [([x,y], [side,2.0]), ([x,y+side-2.0], [side,2.0]), ([x,y], [2.0,side]), ([x+side-2.0,y], [2.0,side])] {
                pixel(batch, view, atlas, at, size, color)?;
            }
        }
        if options.health && entity.kind != EntityKind::Npc && (if Some(entity.entity) == options.own { options.own_health } else { options.other_health })
            && let EntityDetail::Actor { health_percent, .. } = entity.detail
        {
            let width = (31.0 * scale).round();
            let at = bar;
            pixel_rgb(
                batch,
                view,
                atlas,
                at,
                [width, 4.0 * scale],
                [0; 3],
            )?;
            pixel_rgb(
                batch,
                view,
                atlas,
                [at[0] + scale, at[1] + scale],
                [
                    (width - 2.0 * scale) * f32::from(health_percent.min(100)) / 100.0,
                    2.0 * scale,
                ],
                health_rgb(health_percent).map(|channel| ((u16::from(channel) + 25) / 51) as u8),
            )?;
        }
        if options.other_marks
            && Some(entity.entity) != options.own
            && let Some(marks) = icons.iter().find(|icon| icon.entity == entity.entity)
        {
            icons::draw(batch, view, atlas, icon_cells, icon(SHIELD_AT), marks.shield, false, options.age, scale)?;
            icons::draw(
                batch,
                view,
                atlas,
                icon_cells,
                icon(SKULL_AT),
                marks.skull,
                true,
                options.age,
                scale,
            )?;
        }
        // Tibia's guild emblem hangs below the skull.
        let marks = if Some(entity.entity) == options.own {
            options.own_marks
        } else {
            options.other_marks
        };
        if marks
            && let Some(emblem) = oteryn_client_ui::guild_emblem::emblem_of(emblems, entity.entity)
        {
            icons::draw_emblem(
                batch,
                view,
                atlas,
                icon_cells,
                icon(EMBLEM_AT),
                emblem as u8,
                scale,
            )?;
        }
        if marks && let Some(master) = summons.get(&entity.entity) {
            let color = if Some(*master) == options.own { PresentationColor::LightGreen } else { PresentationColor::Red };
            crate::scene::summon_icon(batch, atlas, icon(SUMMON_AT), rgb(color), scale)?;
        }
        if options.npc && entity.kind == EntityKind::Npc {
            let services = Services::of(entity.display_name.and_then(|name| name.npc_service));
            if services.is_empty() {
                npc_mark(batch, view, atlas, options.npc_cell, icon(SKULL_AT), scale)?;
            }
            // PARTIAL: the server does not name the quests of an NPC yet.
            npc_icons::draw(batch, atlas, services, None, bar, scale)?;
        }
        if options.own.map_or(tile == own, |own| own == entity.entity) {
            fixed.push(start..batch.len());
        }
    }
    let start = batch.len();
    if options.own_marks
        && let Some(own_ref) = options.own
        && let Some(icon) = icons.iter().find(|icon| icon.entity == own_ref)
    {
        let [x, y] = options.own_bar;
        let at = |[left, top]: [f32; 2]| [x + left * scale, y + top * scale];
        icons::draw(batch, view, atlas, icon_cells, at(SHIELD_AT), icon.shield, false, options.age, scale)?;
        icons::draw(
            batch,
            view,
            atlas,
            icon_cells,
            at(SKULL_AT),
            icon.skull,
            true,
            options.age,
            scale,
        )?;
    }
    fixed.push(start..batch.len());
    Ok(fixed)
}

#[cfg(any(test, feature = "test-support"))]
mod health_tests {
    use super::*;

    #[test]
    fn the_marks_hang_right_of_the_bar() -> Result<(), BatchError> {
        let world = crate::map::World::builtin()?;
        let view = TileView::new(TileCoord::new(0, 0), 32, 15, 11)?;
        let preferences = crate::play::ReferencePreferences { creature_bars: false, ..Default::default() };
        let entity = WorldSpatialEntity {
            motion: None,
            entity: EntityRef { identity: [1; 16], generation: 1 },
            position: oteryn_session::ActorPosition { x: 3, y: 3, floor: 0 },
            kind: EntityKind::Creature,
            display_name: None,
            detail: EntityDetail::Actor { direction: oteryn_session::StepDirection::South, appearance_ref: 1, health_percent: 100 },
        };
        let own = EntityRef { identity: [2; 16], generation: 1 };
        let marks = [PartyIcon { entity: entity.entity, shield: 1, skull: 4 }];
        let emblems = [GuildEmblem { entity: entity.entity, emblem: oteryn_session::guild_emblem::Emblem::Ally }];
        let summons = std::collections::BTreeMap::from([(entity.entity, own)]);
        let mut options = Options::new(&preferences, 0, Some(own), std::time::Duration::ZERO, false, None);
        options.bars.insert(entity.entity, [100.0, 60.0]);
        let mut batch = SpriteBatch::new();
        draw(&mut batch, &view, world.atlas(), TileCoord::new(0, 0), &[entity], &marks, &summons, &emblems, options)?;
        // Where the quads of each mark begin, and the column they stay in.
        for (left, top) in [(115.0, 65.0), (127.0, 65.0), (127.0, 76.0), (139.0, 76.0)] {
            assert!(
                batch.instances().iter().any(|quad| {
                    let [x, y] = quad.position;
                    (left..left + 12.0).contains(&x) && (top..top + 2.0).contains(&y)
                }),
                "nothing at {left}, {top}"
            );
        }
        // The head of a summon of the player is green.
        let green = crate::scene::palette_uv(world.atlas(), rgb(PresentationColor::LightGreen));
        assert!(batch.instances().iter().any(|quad| quad.uv == green && quad.position[0] >= 139.0));
        assert!(batch.instances().iter().all(|quad| quad.position[0] >= 115.0));
        Ok(())
    }

    #[test]
    fn an_npc_has_the_players_own_mark_or_the_built_in_bubble() -> Result<(), BatchError> {
        let world = crate::map::World::builtin()?;
        let view = TileView::new(TileCoord::new(0, 0), 32, 15, 11)?;
        let preferences = crate::play::ReferencePreferences::default();
        let entity = WorldSpatialEntity {
            motion: None,
            entity: EntityRef { identity: [1; 16], generation: 1 },
            position: oteryn_session::ActorPosition { x: 3, y: 3, floor: 0 },
            kind: EntityKind::Npc,
            display_name: None,
            detail: EntityDetail::Actor { direction: oteryn_session::StepDirection::South, appearance_ref: 1, health_percent: 100 },
        };
        let absent = world.atlas().cell_count() as u16;
        for (cell, parts) in [(None, BUBBLE.len()), (Some(absent), BUBBLE.len()), (Some(0), 1)] {
            let mut options = Options::new(&preferences, 0, None, std::time::Duration::ZERO, false, None);
            options.npc_cell = cell;
            options.bars.insert(entity.entity, [100.0, 60.0]);
            let mut batch = SpriteBatch::new();
            draw(&mut batch, &view, world.atlas(), TileCoord::new(0, 0), &[entity], &[], &Default::default(), &[], options)?;
            assert_eq!(batch.len(), parts, "{cell:?}");
            if parts == 1 {
                let quad = batch.instances().first().map(|quad| (quad.position, quad.size));
                assert_eq!(quad, Some(([127.0, 65.0], [32.0; 2])));
            }
        }
        Ok(())
    }

    #[test]
    fn an_npc_with_a_service_has_its_icon_in_place_of_the_bubble() -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::map::World::builtin()?;
        let view = TileView::new(TileCoord::new(0, 0), 32, 15, 11)?;
        let preferences = crate::play::ReferencePreferences::default();
        let hidden = crate::play::ReferencePreferences { hud_npc_icons: false, ..Default::default() };
        for service in [NpcServiceIcon::Trade, NpcServiceIcon::Travel, NpcServiceIcon::Hireling] {
            let mut name = EntityDisplayName::new("Norma").map_err(|_| BatchError::InvalidView)?;
            name.npc_service = Some(service);
            let entity = WorldSpatialEntity {
                motion: None,
                entity: EntityRef { identity: [1; 16], generation: 1 },
                position: oteryn_session::ActorPosition { x: 3, y: 3, floor: 0 },
                kind: EntityKind::Npc,
                display_name: Some(name),
                detail: EntityDetail::Actor { direction: oteryn_session::StepDirection::South, appearance_ref: 1, health_percent: 100 },
            };
            let drawn = |preferences: &crate::play::ReferencePreferences| {
                let mut options = Options::new(preferences, 0, None, std::time::Duration::ZERO, false, None);
                // The player's own picture is only for an NPC that talks.
                options.npc_cell = Some(0);
                options.bars.insert(entity.entity, [100.0, 60.0]);
                let mut batch = SpriteBatch::new();
                draw(&mut batch, &view, world.atlas(), TileCoord::new(0, 0), &[entity], &[], &Default::default(), &[], options)?;
                Ok::<_, BatchError>(batch)
            };
            let mut expected = SpriteBatch::new();
            npc_icons::draw(&mut expected, world.atlas(), Services::of(Some(service)), None, [100.0, 60.0], 1.)?;
            assert!(!expected.is_empty());
            assert_eq!(drawn(&preferences)?.instances(), expected.instances(), "{service:?}");
            assert!(drawn(&hidden)?.is_empty());
        }
        Ok(())
    }

    #[test]
    fn creature_health_bar_uses_tibia_thresholds() -> Result<(), BatchError> {
        let world = crate::map::World::builtin()?;
        let view = TileView::new(TileCoord::new(0, 0), 32, 15, 11)?;
        let preferences = crate::play::ReferencePreferences { creature_bars: true, ..Default::default() };
        for (health, rgb) in [(100,[0,4,0]), (93,[0,4,0]), (92,[2,3,2]), (61,[2,3,2]), (60,[3,3,0]), (31,[3,3,0]), (30,[4,0,0]), (9,[4,0,0]), (8,[3,0,0]), (4,[3,0,0]), (3,[3,0,0]), (1,[3,0,0])] {
            let entity = WorldSpatialEntity {
                motion: None,
                entity: EntityRef { identity: [1;16], generation: 1 },
                position: oteryn_session::ActorPosition { x: 1, y: 1, floor: 0 },
                kind: EntityKind::Creature, display_name: None,
                detail: EntityDetail::Actor { direction: oteryn_session::StepDirection::South, appearance_ref: 1, health_percent: health },
            };
            let mut batch = SpriteBatch::new();
            draw(&mut batch, &view, world.atlas(), TileCoord::new(0,0), &[entity], &[], &Default::default(), &[], Options::new(&preferences, 0, None, std::time::Duration::ZERO, false, None))?;
            let mut expected = SpriteBatch::new();
            super::super::pixel_rgb(&mut expected, &view, world.atlas(), [0.0;2], [1.0;2], [0;3])?;
            assert_eq!(batch.instances().first().map(|q| q.uv), expected.instances().first().map(|q| q.uv));
            super::super::pixel_rgb(&mut expected, &view, world.atlas(), [0.0;2], [1.0;2], rgb)?;
            assert_eq!(batch.instances().last().map(|q| q.uv), expected.instances().last().map(|q| q.uv), "health {health}");
        }
        Ok(())
    }
}
