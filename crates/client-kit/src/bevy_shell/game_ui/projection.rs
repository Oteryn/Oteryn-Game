//! Projection of retained regions and server-bound item appearances.
use super::*;
use crate::bevy_shell::ui::sheet;

pub fn project(owner: NonSend<HostOwner>, mut roots: Query<&mut Node, With<GameRoot>>) {
    let display = if owner.play.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for mut root in &mut roots {
        if root.display != display {
            root.display = display;
        }
    }
}

/// The visual fields of a server projection without inventory custody.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct ItemArtwork {
    pub key: (u16, u32, u32),
    pub show_count: bool,
}

/// The item whose value the frame of loot shows, on the parent of an [`ItemArtwork`].
#[derive(Clone, Component, Copy, Debug, PartialEq, Eq)]
pub struct ItemWorth(pub u32);

/// The item definition of an [`ItemArtwork`] that gets the frame of its value.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct ItemValue(pub u32);

pub type IconSources<'a> = AnyOf<(&'a ItemIcon, &'a ItemArtwork)>;

#[derive(Component)]
pub struct RenderedItem {
    artwork: ItemArtwork,
    atlas_size: UVec2,
    available: bool,
    loot_border: Option<(u8, Color)>,
    draws: Vec<crate::map::Draw>,
}

pub fn prepare_item_appearances(
    owner: Option<NonSendMut<HostOwner>>,
    icons: Query<&ItemIcon>,
    artwork: Query<&ItemArtwork>,
) {
    if let Some(mut owner) = owner
        && let Some(play) = &mut owner.play
    {
        let items = icons
            .iter()
            .filter_map(|icon| oteryn_client_ui::item_appearance::atlas_key(&icon.0));
        let _ = play
            .view
            .prepare_item_artwork(items.chain(artwork.iter().map(|icon| icon.key)));
    }
}

type DrawnIcons<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        IconSources<'static>,
        &'static mut ImageNode,
        Option<&'static RenderedItem>,
        Option<&'static ChildOf>,
        Option<&'static ItemValue>,
    ),
>;

pub fn item_appearances(
    mut commands: Commands,
    skins: Res<Skins>,
    owner: Option<NonSend<HostOwner>>,
    cache: Option<Res<super::super::scene::SceneCache>>,
    mut icons: DrawnIcons,
    worth: Query<&ItemWorth>,
) {
    let scene = owner
        .as_ref()
        .and_then(|owner| owner.play.as_ref())
        .map(|play| play.view.scene());
    let atlas_image = cache.as_ref().and_then(|cache| cache.atlas_image());
    let loot = owner.as_ref().and_then(|owner| {
        let style = owner.settings.preferences.game_window.loot_style;
        owner
            .play
            .as_ref()
            .filter(|_| style != 0)
            .map(|play| (style, play.link.loot_prices()))
    });
    for (entity, (item, artwork), mut image, previous, parent, valued) in &mut icons {
        let artwork = match (item, artwork) {
            (Some(item), _) => ItemArtwork {
                key: (item.0.appearance_id, item.0.count.get(), item.0.sub_type),
                show_count: true,
            },
            (None, Some(artwork)) => *artwork,
            (None, None) => continue,
        };
        let (appearance_id, count, _) = artwork.key;
        let loot_border = loot.as_ref().and_then(|(style, prices)| {
            let definition = match item {
                Some(item) => item.0.item_definition_ref.get(),
                None => match valued {
                    Some(valued) => valued.0,
                    None => worth.get(parent?.parent()).ok()?.0,
                },
            };
            let value = prices.get(&definition)?;
            let rgb = match value {
                1_000_000.. => [255, 255, 0],
                100_000.. => [192, 0, 255],
                10_000.. => [0, 128, 255],
                1_000.. => [0, 255, 0],
                50.. => [160, 160, 160],
                _ => return None,
            };
            Some((*style, Color::srgb_u8(rgb[0], rgb[1], rgb[2])))
        });
        let draws = scene.and_then(|scene| scene.item_artwork(artwork.key));
        let source = draws.zip(scene).zip(atlas_image);
        let size = scene.map_or(UVec2::ZERO, |scene| {
            UVec2::new(scene.atlas().width(), scene.atlas().height())
        });
        if previous.is_some_and(|previous| {
            previous.artwork == artwork
                && previous.atlas_size == size
                && previous.loot_border == loot_border
                && previous.available == source.is_some()
                && previous.draws.as_slice() == draws.unwrap_or(&[])
        }) {
            continue;
        }
        let next = RenderedItem {
            artwork,
            atlas_size: size,
            available: source.is_some(),
            loot_border,
            draws: draws.unwrap_or(&[]).to_vec(),
        };
        commands.entity(entity).despawn_children();
        image.color = Color::NONE;
        if let Some(((draws, scene), handle)) = source {
            let min = draws.iter().fold([0, 0], |min, draw| {
                [min[0].min(draw.offset[0]), min[1].min(draw.offset[1])]
            });
            let max = draws.iter().fold([32, 32], |max, draw| {
                [
                    max[0].max(draw.offset[0] + 32),
                    max[1].max(draw.offset[1] + 32),
                ]
            });
            // Compose within the icon bounds so multi-cell appearances follow UI zoom.
            let scale = 100. / ((max[0] - min[0]).max(max[1] - min[1]) as f32);
            for (index, draw) in draws.iter().enumerate() {
                let Ok([u0, v0, u1, v1]) = scene.atlas().uv_rect(draw.cell) else {
                    continue;
                };
                let rect = Rect::new(
                    u0 * scene.atlas().width() as f32,
                    v0 * scene.atlas().height() as f32,
                    u1 * scene.atlas().width() as f32,
                    v1 * scene.atlas().height() as f32,
                );
                let node = ImageNode {
                    image: handle.clone(),
                    rect: Some(rect),
                    ..default()
                };
                // Single-cell icons use the root image, with extra cells composed as children.
                if draws.len() == 1 {
                    *image = node;
                } else {
                    let child = commands
                        .spawn((
                            node,
                            sheet::styled(
                                "part.item.cell",
                                Node {
                                    left: percent((draw.offset[0] - min[0]) as f32 * scale),
                                    top: percent((draw.offset[1] - min[1]) as f32 * scale),
                                    width: percent(32. * scale),
                                    height: percent(32. * scale),
                                    ..default()
                                },
                            ),
                            ZIndex(index as i32),
                            Pickable::IGNORE,
                        ))
                        .id();
                    commands.entity(entity).add_child(child);
                }
            }
            commands
                .entity(entity)
                .try_insert(Name::new(format!("Item appearance {appearance_id}")));
        } else {
            let label = commands
                .spawn((
                    source::text("?", source::font(skins.font.clone(), false)),
                    sheet::named("item.unknown"),
                ))
                .id();
            commands
                .entity(entity)
                .try_insert(Name::new(format!("Appearance unavailable, {count} items")))
                .add_child(label);
        }
        if artwork.show_count && count > 1 {
            let label = commands
                .spawn((
                    source::text(count.to_string(), source::font(skins.font.clone(), false)),
                    sheet::named("item.count"),
                    ZIndex(100),
                ))
                .id();
            commands.entity(entity).add_child(label);
        }
        if let Some((style, color)) = loot_border {
            let corners = [(true, true), (false, true), (true, false), (false, false)];
            for &(left, top) in &corners[..if style == 1 { 1 } else { 4 }] {
                let edge = style == 1;
                let size = percent(if edge { 100. } else { 25. });
                let border = UiRect {
                    left: px(if edge || left { 1. } else { 0. }),
                    right: px(if edge || !left { 1. } else { 0. }),
                    top: px(if edge || top { 1. } else { 0. }),
                    bottom: px(if edge || !top { 1. } else { 0. }),
                };
                let decoration = commands
                    .spawn((
                        sheet::styled(
                            "Loot value border",
                            Node {
                                width: size,
                                height: size,
                                border,
                                left: if left { px(0.) } else { Val::Auto },
                                right: if left { Val::Auto } else { px(0.) },
                                top: if top { px(0.) } else { Val::Auto },
                                bottom: if top { Val::Auto } else { px(0.) },
                                ..default()
                            },
                        ),
                        BorderColor::all(color),
                        ZIndex(20),
                        Pickable::IGNORE,
                    ))
                    .id();
                commands.entity(entity).add_child(decoration);
            }
        }
        commands.entity(entity).try_insert(next);
    }
}

pub fn project_regions(
    mut commands: Commands,
    toolbar: Query<Entity, With<ToolbarRegion>>,
    status: Option<Res<StatusBar>>,
    (positions, children): (Query<&ChildOf>, Query<&Children>),
    owner: NonSend<HostOwner>,
    regions: Res<GameRegions>,
    mut nodes: Query<&mut Node>,
) {
    if let Ok(entity) = toolbar.single()
        && let Ok(mut node) = nodes.get_mut(entity)
    {
        let display = if owner.settings.preferences.top_menu_visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if let Some(bar) = status
        && let Ok(parent) = positions.get(bar.0)
        && let Ok(siblings) = children.get(parent.parent())
    {
        // The bottom slot is directly below the action bars, the top one above the map.
        let index = if owner.settings.preferences.status_bar_bottom {
            let mut others = siblings.iter().filter(|entity| *entity != bar.0);
            let count = siblings.len() - 1;
            others
                .position(|entity| entity == regions.bars)
                .map_or(count, |position| position + 1)
        } else {
            0
        };
        if siblings.iter().position(|entity| entity == bar.0) != Some(index) {
            commands
                .entity(parent.parent())
                .insert_children(index, &[bar.0]);
        }
    }
    for (entity, id) in [
        (regions.battle, "battle"),
        (regions.chat, "chat"),
        (regions.equipment, "inventory"),
        (regions.containers, "inventory"),
        (regions.minimap, "minimap"),
        (regions.vip, "vip"),
    ] {
        if let Ok(mut node) = nodes.get_mut(entity) {
            let visible = owner.settings.preferences.panel_visible(id)
                || id == "vip"
                    && owner
                        .play
                        .as_ref()
                        .is_some_and(|play| play.link.vip_is_open());
            let display = if visible {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    // Without a shown child the region would still draw its frame as a line under the minimap.
    let filled = children.get(regions.vitals).is_ok_and(|children| {
        children.iter().any(|child| {
            nodes
                .get(child)
                .is_ok_and(|node| node.display != Display::None)
        })
    });
    if let Ok(mut node) = nodes.get_mut(regions.vitals) {
        let display = if owner.settings.preferences.status_panel_visible && filled {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_item_appearance_builds_one_visible_source_label()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.insert_resource(Skins {
            buttons: source::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        })
        .add_systems(Update, item_appearances);
        let icon = app
            .world_mut()
            .spawn((
                ItemIcon(oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: 7.try_into()?,
                    item_definition_ref: std::num::NonZeroU32::MIN,
                    count: 3.try_into()?,
                    sub_type: 0,
                }),
                ImageNode::default(),
            ))
            .id();
        app.update();
        let icon = app.world().entity(icon);
        assert_eq!(
            icon.get::<ImageNode>().ok_or("icon image")?.color,
            Color::NONE
        );
        assert_eq!(icon.get::<Children>().ok_or("label children")?.len(), 2);
        assert_eq!(
            icon.get::<Name>().ok_or("appearance diagnostic")?.as_str(),
            "Appearance unavailable, 3 items"
        );
        let mut labels = app.world_mut().query::<&Text>();
        let labels: Vec<_> = labels
            .iter(app.world())
            .map(|text| text.0.as_str())
            .collect();
        assert_eq!(labels, ["?", "3"]);
        Ok(())
    }
    #[test]
    fn known_item_appearance_uses_scene_atlas_without_question_mark()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::bevy_shell::{game_ui::viewport::WorldViewport, owner::ActivePlay, scene};
        let item = oteryn_session::ItemEntry {
            appearance_id: 3031,
            handle: 7.try_into()?,
            item_definition_ref: 17.try_into()?,
            count: 3.try_into()?,
            sub_type: 0,
        };
        let mut view =
            crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 0, &[])?;
        view.prime_icon_assets(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        view.prepare_item_icons(std::iter::once(&item))?;
        let gold = view
            .scene()
            .item_icon(&item)
            .and_then(|draws| draws.first())
            .ok_or("real gold sprite")?;
        let atlas = view.scene().atlas();
        let [u0, v0, u1, v1] = atlas.uv_rect(gold.cell)?;
        let expected_rect = Rect::new(
            u0 * atlas.width() as f32,
            v0 * atlas.height() as f32,
            u1 * atlas.width() as f32,
            v1 * atlas.height() as f32,
        );
        let mut owner = HostOwner::new(None)?;
        let (link, _commands, outbox) = crate::play::play_channel();
        // The price of an item goes to the server only for what the character has.
        crate::play::PlayLink::bevy_items_fixture(
            &outbox,
            Some(oteryn_session::CharacterInventory {
                entries: vec![item],
                ..default()
            }),
            None,
            true,
            false,
        );
        owner.play = Some(ActivePlay { view, link });
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<scene::SceneCache>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .init_resource::<Time>()
            .init_resource::<WorldViewport>()
            .insert_resource(Skins {
                buttons: source::ButtonImages {
                    up: default(),
                    down: default(),
                },
                checked: default(),
                unchecked: default(),
                frame: default(),
                inset: default(),
                font: default(),
            })
            .add_systems(
                Update,
                (prepare_item_appearances, scene::project, item_appearances).chain(),
            );
        app.world_mut()
            .spawn((Window::default(), bevy::window::PrimaryWindow));
        let icon = app
            .world_mut()
            .spawn((ItemIcon(item), ImageNode::default()))
            .id();
        app.update();
        let image = app
            .world()
            .entity(icon)
            .get::<ImageNode>()
            .ok_or("icon image")?;
        let atlas = app
            .world()
            .resource::<scene::SceneCache>()
            .atlas_image()
            .ok_or("atlas image")?;
        assert_eq!(&image.image, atlas);
        assert_eq!(image.color, Color::WHITE);
        assert_eq!(image.rect, Some(expected_rect));
        let labels: Vec<_> = app
            .world_mut()
            .query::<&Text>()
            .iter(app.world())
            .map(|text| text.0.as_str())
            .collect();
        assert_eq!(labels, ["3"]);
        {
            let host = app.world().non_send::<HostOwner>();
            assert!(
                host.play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .analyser_item_price_for(oteryn_client_ui::analyser::Tool::Loot, "17", "10000")
            );
        }
        for (style, edges) in [(1, 1), (2, 4), (0, 0)] {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let mut saved = serde_json::to_value(owner.settings.preferences.game_window)?;
            saved["loot_style"] = style.into();
            owner.settings.preferences.game_window = serde_json::from_value(saved)?;
            app.update();
            let count = app
                .world_mut()
                .query::<(&Name, &ChildOf)>()
                .iter(app.world())
                .filter(|(name, parent)| {
                    parent.parent() == icon && name.as_str() == "Loot value border"
                })
                .count();
            assert_eq!(count, edges);
        }
        Ok(())
    }
}
