//! The size and the place of the named parts of a window, and texts that stay in their parts.
use super::Live;
use crate::bevy_shell::click_harness::{Client, TestResult, options_page::named};
use bevy::{prelude::*, text::TextLayoutInfo, ui::UiGlobalTransform};

pub(in crate::bevy_shell) use crate::bevy_shell::click_harness::SCREENS;

/// How far to the right the glyphs of a text go. Its size counts the space after a wrapped line.
pub(in crate::bevy_shell) fn drawn_width(text: &TextLayoutInfo) -> f32 {
    text.glyphs
        .iter()
        .map(|glyph| glyph.position.x + glyph.atlas_info.rect.width() / 2.)
        .fold(0., f32::max)
}

impl Client {
    /// Where the named part stands once it stops moving.
    pub fn part(&mut self, name: &str) -> TestResult<Rect> {
        Ok(self.shown(name, |app| named(app, name))?.1)
    }

    /// Fails unless the named part has this size, give or take the rounding to pixels.
    pub fn measures(&mut self, name: &str, width: f32, height: f32) -> TestResult<Rect> {
        let part = self.part(name)?;
        let wanted = Vec2::new(width, height);
        if (part.size() - wanted).abs().max_element() > 1. {
            return Err(format!("{name} is {}, not {wanted}", part.size()).into());
        }
        Ok(part)
    }

    /// Fails when a text of the named part is wider than its own place or its parent's.
    pub fn texts_fit(&mut self, root: &str) -> TestResult {
        let app = &mut self.app;
        let mut open = vec![named(app, root).ok_or_else(|| root.to_owned())?];
        let world = app.world();
        let place = |entity: Entity| {
            let node = world.get::<ComputedNode>(entity)?;
            let centre = world.get::<UiGlobalTransform>(entity)?.translation;
            Some(Rect::from_center_size(centre, node.size()))
        };
        while let Some(parent) = open.pop() {
            for child in world.get::<Children>(parent).into_iter().flatten() {
                open.push(*child);
                let (Some(text), Some(drawn)) = (
                    world.get::<Text>(*child),
                    world.get::<TextLayoutInfo>(*child),
                ) else {
                    continue;
                };
                let (Some(own), Some(outer)) = (place(*child), place(parent)) else {
                    continue;
                };
                // A hidden text has no size.
                let fits = own.width() == 0.
                    || (drawn_width(drawn) <= own.width() + 1.
                        && own.min.x >= outer.min.x - 1.
                        && own.max.x <= outer.max.x + 1.);
                if !fits {
                    return Err(format!("{root}: {:?} at {own:?} in {outer:?}", text.0).into());
                }
            }
        }
        Ok(())
    }
}

impl Live {
    pub fn part(&mut self, name: &str) -> TestResult<Rect> {
        self.client.part(name)
    }

    pub fn measures(&mut self, name: &str, width: f32, height: f32) -> TestResult<Rect> {
        self.client.measures(name, width, height)
    }

    pub fn texts_fit(&mut self, root: &str) -> TestResult {
        self.client.texts_fit(root)
    }
}
