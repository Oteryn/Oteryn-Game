//! Resolve the projected appearance against the current generation and pinned sprite assets.
use super::*;
use crate::play::feature_0150_house_podium::view::preview_assets::Assets as ArtworkAssets;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_tasks::{IoTaskPool, Task, futures::check_ready};
use oteryn_client_runtime::market::market_details::Artwork;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU16,
    path::PathBuf,
};

#[derive(Component)]
pub(super) struct Icon(pub Artwork);

type Batch = (Option<ArtworkAssets>, Vec<(NonZeroU16, Option<Image>)>);

#[derive(Resource)]
struct Library {
    root: Option<PathBuf>,
    artwork: Option<ArtworkAssets>,
    images: BTreeMap<NonZeroU16, Option<Handle<Image>>>,
    task: Option<Task<Batch>>,
}

pub(super) fn install(app: &mut App) {
    install_with_root(
        app,
        std::env::var_os(crate::map::ASSET_DIR_ENV).map(PathBuf::from),
    );
}

pub(super) fn install_with_root(app: &mut App, root: Option<PathBuf>) {
    app.insert_resource(Library {
        root,
        artwork: None,
        images: BTreeMap::new(),
        task: None,
    })
    .init_resource::<Assets<Image>>()
    .add_systems(Update, project_icons.after(super::project));
}

pub(super) fn catalogue_row(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    panel: &MarketPanel,
    index: usize,
    ware: &Ware,
) {
    let action = Kind::Item(index);
    if panel.details.presentation_selected {
        let row = widgets::row(commands, parent);
        if let Some(artwork) = &ware.appearance {
            spawn(commands, row, artwork);
        }
        // The Market catalogue admits only default-tier wares.
        let caption = format!("{} · Tier 0", ware.name);
        widgets::button(commands, skin, row, key, action, &caption, 110.);
    } else {
        widgets::button(commands, skin, parent, key, action, &ware.name, 140.);
    }
}

pub(super) fn spawn(commands: &mut Commands, parent: Entity, artwork: &Artwork) {
    let icon = commands
        .spawn((
            Icon(artwork.clone()),
            ImageNode {
                color: Color::NONE,
                ..default()
            },
            Pickable::IGNORE,
            Node {
                width: px(32.),
                height: px(32.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(icon);
}

fn project_icons(
    owner: NonSend<HostOwner>,
    mut library: ResMut<Library>,
    mut images: ResMut<Assets<Image>>,
    mut icons: Query<(&Icon, &mut ImageNode)>,
) {
    if let Some((artwork, batch)) = library.task.as_mut().and_then(check_ready) {
        library.task = None;
        library.artwork = artwork;
        for (id, image) in batch {
            library
                .images
                .insert(id, image.map(|image| images.add(image)));
        }
    }
    let generation = owner
        .play
        .as_ref()
        .and_then(|play| play.link.market_artwork_generation());
    let mut visible = BTreeSet::new();
    let mut missing = BTreeSet::new();
    for (Icon(artwork), mut image) in &mut icons {
        let id = artwork.object_appearance_id;
        if generation != Some(artwork.catalogue_digest) {
            image.color = Color::NONE;
            continue;
        }
        visible.insert(id);
        match library.images.get(&id) {
            Some(Some(handle)) => {
                if image.image != *handle || image.color != Color::WHITE {
                    *image = ImageNode::new(handle.clone());
                }
            }
            Some(None) => image.color = Color::NONE,
            None => {
                missing.insert(id);
            }
        }
    }
    library.images.retain(|id, _| visible.contains(id));
    let Some(root) = library
        .root
        .as_ref()
        .filter(|_| library.task.is_none() && !missing.is_empty())
        .cloned()
    else {
        return;
    };
    let artwork = library.artwork.take();
    library.task = Some(
        IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(1).build())
            .spawn(async move {
                let mut artwork = artwork.or_else(|| ArtworkAssets::load(&root).ok());
                let batch = missing
                    .into_iter()
                    .map(|id| {
                        let image = artwork.as_mut().and_then(|assets| render(assets, id));
                        (id, image)
                    })
                    .collect();
                (artwork, batch)
            }),
    );
}

fn render(assets: &mut ArtworkAssets, id: NonZeroU16) -> Option<Image> {
    let mut frames = assets
        .render(
            oteryn_client_runtime::cui3::house_podium::preview::Artwork {
                object: true,
                direction: 2,
                looks: [u32::from(id.get()); 2],
            },
        )
        .ok()?;
    Some(Image::new(
        Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        frames.pop()?,
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    ))
}
