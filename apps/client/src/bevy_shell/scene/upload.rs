//! Copies the atlas of the scene into its texture.
//!
//! A new sprite writes only its own cell, straight into the texture of the graphics card. The
//! [`Image`] asset is not reported as changed for that, because Bevy lays every interface node
//! with the image out again and uploads all of it. Only a new size replaces the image.
use super::*;
use bevy::asset::AssetId;
use bevy::render::{
    ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems,
    render_asset::{RenderAssets, prepare_assets},
    render_resource::{Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect},
    renderer::RenderQueue,
    texture::GpuImage,
};
use std::collections::BTreeMap;

/// Changed cells and their pixels, for a texture of one size.
#[derive(Resource, Default)]
pub(super) struct Cells {
    image: Option<AssetId<Image>>,
    size: UVec2,
    cell_px: u32,
    pixels: BTreeMap<u16, Vec<u8>>,
}

impl Cells {
    /// The corner of a cell in the texture.
    fn corner(&self, cell: u16) -> UVec2 {
        let columns = (self.size.x / self.cell_px.max(1)).max(1);
        let cell = u32::from(cell);
        UVec2::new(cell % columns, cell / columns) * self.cell_px
    }

    /// Takes over newer cells. The ones for a texture of another size are of no use any more.
    fn follow(&mut self, newer: &mut Self) {
        if (self.image, self.size) != (newer.image, newer.size) {
            self.image = newer.image;
            self.size = newer.size;
            self.cell_px = newer.cell_px;
            self.pixels.clear();
        }
        self.pixels.append(&mut newer.pixels);
    }
}

/// What the image of the atlas shows, and what the graphics card does not have yet.
#[derive(Default)]
pub(super) struct Upload {
    revision: u64,
    cells: Cells,
}

impl SceneCache {
    /// Brings the image up to date with the atlas of the scene.
    pub(super) fn follow_atlas(&mut self, scene: &crate::scene::Scene, images: &mut Assets<Image>) {
        let atlas = scene.atlas();
        let size = UVec2::new(atlas.width(), atlas.height());
        let revision = scene.atlas_revision();
        let cells = &mut self.upload.cells;
        if self.image.is_none() || cells.size != size {
            let image = Image::new(
                Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                atlas.rgba().to_vec(),
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            );
            let handle = match self.image.take() {
                Some(handle) => {
                    if let Some(mut existing) = images.get_mut(&handle) {
                        *existing = image;
                    }
                    handle
                }
                None => images.add(image),
            };
            *cells = Cells {
                image: Some(handle.id()),
                size,
                cell_px: atlas.cell_px(),
                pixels: BTreeMap::new(),
            };
            self.image = Some(handle);
            self.smooth.invalidate_atlas();
        } else if self.upload.revision != revision {
            // An older revision is the one of another scene.
            let seen = if self.upload.revision < revision {
                self.upload.revision
            } else {
                0
            };
            // The image keeps up without a change event: Bevy reads it again when the graphics
            // device is lost.
            let mut data = self
                .image
                .as_ref()
                .and_then(|handle| images.get_mut_untracked(handle))
                .and_then(|image| image.data.as_mut());
            let side = cells.cell_px as usize;
            let stride = size.x as usize * 4;
            for cell in scene.changed_cells(seen) {
                let [left, top] = cells.corner(cell).to_array().map(|at| at as usize);
                let mut pixels = Vec::with_capacity(side * side * 4);
                for line in top..top + side {
                    let from = line * stride + left * 4;
                    let range = from..from + side * 4;
                    let Some(source) = atlas.rgba().get(range.clone()) else {
                        break;
                    };
                    pixels.extend_from_slice(source);
                    if let Some(target) = data.as_mut().and_then(|data| data.get_mut(range)) {
                        target.copy_from_slice(source);
                    }
                }
                if pixels.len() == side * side * 4 {
                    cells.pixels.insert(cell, pixels);
                }
            }
        }
        self.upload.revision = revision;
    }
}

pub(in crate::bevy_shell) fn install(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render
            .init_resource::<Cells>()
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                Render,
                write
                    .in_set(RenderSystems::PrepareAssets)
                    .after(prepare_assets::<GpuImage>),
            );
    }
}

fn extract(mut main: ResMut<MainWorld>, mut cells: ResMut<Cells>) {
    if let Some(mut cache) = main.get_resource_mut::<SceneCache>() {
        cells.follow(&mut cache.bypass_change_detection().upload.cells);
    }
}

/// The texture of a grown atlas can come some frames later; the cells wait for it.
fn write(mut cells: ResMut<Cells>, images: Res<RenderAssets<GpuImage>>, queue: Res<RenderQueue>) {
    if cells.pixels.is_empty() {
        return;
    }
    let Some(gpu) = cells.image.and_then(|image| images.get(image)) else {
        return;
    };
    let size = gpu.texture_descriptor.size;
    if UVec2::new(size.width, size.height) != cells.size {
        return;
    }
    let side = cells.cell_px;
    for (cell, pixels) in std::mem::take(&mut cells.pixels) {
        let corner = cells.corner(cell);
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &gpu.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: corner.x,
                    y: corner.y,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            &pixels,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: None,
            },
            Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[cfg(test)]
mod tests;
