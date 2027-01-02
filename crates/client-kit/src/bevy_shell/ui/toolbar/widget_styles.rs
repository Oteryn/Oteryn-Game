//! The look of named nodes: the section `look` of `ui.json` maps a node `Name` to sizes, spacing,
//! the arrangement, colours and a font size. It is compiled in and active in every build. A `live-ui` build also
//! reads edits of it, or the developer sheet next to `OTERYN_LIVE_SIDEBAR`, while the client runs.
//!
//! Code that spawns a node takes its look from here with `styled` and the colour functions, so a
//! value exists in that section only. A field that the running game changes (a tracker's height, an
//! opened panel's `display`) must not get a rule: the sheet would compete with that code.
#[cfg(feature = "live-ui")]
use crate::bevy_shell::ui::live_file;
use crate::bevy_shell::{
    gameplay_dialogs::scale::{self, ScaledFont},
    ui::{
        one_file::Section,
        window_layout::{self, FontBase},
    },
};
use bevy::{ecs::query::QueryItem, prelude::*, text::FontSize};
use oteryn_client_ui_bevy::{Frame, FrameFill};
use std::{borrow::Cow, collections::BTreeMap, sync::LazyLock};
mod arrange;
mod length;
#[cfg(test)]
mod tests;
use arrange::{Align, Flow, Hidden, Justify, Order, Overflowing, Position, arrange};
pub use length::Length;

pub(super) const MAX_RULES: usize = 4096;
const MAX_BYTES: usize = 1 << 20;

/// What a rule can change. Sides are top, right, bottom, left; an absent field stays as the code
/// that spawns the node left it.
#[derive(serde::Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "live-ui", derive(serde::Serialize))]
pub struct Style {
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    pub(super) left: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    pub(super) top: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    right: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    bottom: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    pub(super) width: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    pub(super) height: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    min_width: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    max_width: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    min_height: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    max_height: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    padding: Option<[Length; 4]>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    margin: Option<[Length; 4]>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    border: Option<[Length; 4]>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    row_gap: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    column_gap: Option<Length>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    font_size: Option<u16>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    pub(super) text_rgb: Option<[u8; 3]>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    pub(super) background: Option<[u8; 4]>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    border_color: Option<[u8; 4]>,
    /// How the children stand: in a row or a column, or the other way round.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    flow: Option<Flow>,
    /// The place of the children along the flow, and across it.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    justify: Option<Justify>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    align: Option<Align>,
    /// The place of this node across the flow of its parent.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    align_self: Option<Align>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    wrap: Option<bool>,
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    hidden: Option<bool>,
    /// `left`, `top`, `right` and `bottom` count at an absolute place.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    position: Option<Position>,
    /// The share of the free room in the parent.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    grow: Option<f32>,
    /// How much of a lack of room in the parent this node takes; 0 keeps its size.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    shrink: Option<f32>,
    /// The size along the flow of the parent before `grow` and `shrink`.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    basis: Option<Length>,
    /// The place of the lines of children that wrap.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    align_content: Option<Justify>,
    /// What happens to children that are larger than the node.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    overflow: Option<Overflowing>,
    /// The place among the siblings; one without it counts as 0.
    #[cfg_attr(feature = "live-ui", serde(skip_serializing_if = "Option::is_none"))]
    order: Option<i16>,
}
pub type Sheet = BTreeMap<String, Style>;

impl Style {
    fn valid(&self) -> bool {
        let all = |values: &[Option<Length>], low: f32, high: f32| {
            values.iter().flatten().all(|value| value.within(low, high))
        };
        let sides = |sides: Option<[Length; 4]>, low: f32, high: f32| {
            sides.iter().flatten().all(|value| value.within(low, high))
        };
        all(
            &[self.left, self.top, self.right, self.bottom],
            -4096.,
            4096.,
        ) && all(
            &[
                self.min_width,
                self.max_width,
                self.min_height,
                self.max_height,
                self.basis,
            ],
            0.,
            4096.,
        ) && all(&[self.width, self.height], 0., 4096.)
            // An empty window or button is a mistake in the file; a share of 0 is not.
            && [self.width, self.height]
                .into_iter()
                .flatten()
                .all(|size| size.px() != Some(0.))
            && all(&[self.row_gap, self.column_gap], 0., 256.)
            && sides(self.padding, 0., 256.)
            && sides(self.border, 0., 256.)
            && sides(self.margin, -1024., 1024.)
            && self.font_size.is_none_or(|v| (4..=96).contains(&v))
            && [self.grow, self.shrink]
                .into_iter()
                .flatten()
                .all(|v| (0.0..=16.).contains(&v))
    }

    /// Takes the fields that are absent here from `base`.
    #[cfg(any(test, feature = "live-ui"))]
    fn fill(&mut self, base: &Self) {
        macro_rules! absent {
            ($($field:ident),*) => {$(
                self.$field = self.$field.or(base.$field);
            )*};
        }
        absent!(
            left,
            top,
            right,
            bottom,
            width,
            height,
            min_width,
            max_width,
            min_height,
            max_height,
            padding,
            margin,
            border,
            row_gap,
            column_gap,
            font_size,
            text_rgb,
            background,
            border_color,
            flow,
            justify,
            align,
            align_self,
            wrap,
            hidden,
            position,
            grow,
            shrink,
            basis,
            align_content,
            overflow,
            order
        );
    }
}

pub fn read(raw: &str) -> Result<Sheet, String> {
    let sheet: Sheet = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    if raw.len() > MAX_BYTES || sheet.len() > MAX_RULES {
        return Err(format!("more than {MAX_RULES} rules or {MAX_BYTES} bytes"));
    }
    match sheet
        .iter()
        .find(|(name, style)| name.is_empty() || name.len() > 128 || !style.valid())
    {
        Some((name, _)) => Err(format!("{name}: a value or the name is out of range")),
        None => Ok(sheet),
    }
}
pub fn parse(raw: &str) -> Option<Sheet> {
    read(raw).ok()
}

/// The checked-in sheet. A test proves that it is valid.
static DEFAULTS: LazyLock<Sheet> =
    LazyLock::new(|| parse(Section::Look.compiled()).unwrap_or_default());

fn sides([top, right, bottom, left]: [Length; 4]) -> UiRect {
    UiRect {
        top: top.0,
        right: right.0,
        bottom: bottom.0,
        left: left.0,
    }
}
fn rgba([r, g, b, a]: [u8; 4]) -> Color {
    Color::srgba_u8(r, g, b, a)
}
fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

/// Marks a node that got the look of its compiled rule when it was spawned, its colours from the
/// functions below, so the first visit writes nothing over what the game set since.
#[derive(Component, Clone, Copy)]
pub struct Styled;

/// A node whose whole look and arrangement is the rule of its name.
pub fn named(name: impl Into<Cow<'static, str>>) -> (Name, Node, Styled) {
    styled(name, Node::default())
}
/// The name of a node and `node` with the sizes and spacing of that name's rule.
pub fn styled(name: impl Into<Cow<'static, str>>, node: Node) -> (Name, Node, Styled) {
    let name = Name::new(name);
    let node = layout(name.as_str(), node);
    (name, node, Styled)
}
/// The rule of a node whose own name tells it apart from others with the same look.
#[derive(Component, Clone, Copy)]
pub struct Rule(pub &'static str);

/// As [`styled`], for one of several alike nodes that each have a name of their own.
pub fn styled_as(rule: &'static str, node: Node) -> (Rule, Node, Styled) {
    (Rule(rule), layout(rule, node), Styled)
}
/// `node` with the sizes and spacing of the rule for `name`, for a node named elsewhere.
pub fn layout(name: &str, mut node: Node) -> Node {
    if let Some(rule) = DEFAULTS.get(name) {
        let base = node.clone();
        arrange(&mut node, &base, &Style::default(), rule);
        if let Some(width) = rule.width {
            node.width = width.0;
        }
        if let Some(height) = rule.height {
            node.height = height.0;
        }
    }
    node
}
/// The 100% size of the rule for `name`, for a node that follows the zoom of its window.
pub fn scaled(name: &str) -> window_layout::Scaled {
    let rule = DEFAULTS.get(name);
    window_layout::Scaled {
        width: rule.and_then(|rule| rule.width?.px()),
        height: rule.and_then(|rule| rule.height?.px()),
        min_height: None,
    }
}
/// The background of the rule for `name`; without one the node stays clear.
pub fn background(name: &str) -> BackgroundColor {
    BackgroundColor(
        DEFAULTS
            .get(name)
            .and_then(|rule| rule.background)
            .map_or(Color::NONE, rgba),
    )
}
/// The one colour of all four border sides.
pub fn border_color(name: &str) -> BorderColor {
    BorderColor::all(
        DEFAULTS
            .get(name)
            .and_then(|rule| rule.border_color)
            .map_or(Color::NONE, rgba),
    )
}
/// The text colour of the rule for `name`, or the usual one.
pub fn text_color(name: &str) -> TextColor {
    TextColor(
        DEFAULTS
            .get(name)
            .and_then(|rule| rule.text_rgb)
            .map_or(oteryn_client_ui_bevy::TEXT_COLOR, rgb),
    )
}

#[derive(Resource, Default)]
pub struct Current(pub Sheet);
/// Docked frames derive their height from the scroll body each update.
#[derive(Component)]
pub(in crate::bevy_shell) struct DockHeight;
impl Current {
    pub fn height(&self, name: &str) -> Option<f32> {
        self.0.get(name)?.height?.px()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_json(raw: &str) -> Option<Self> {
        parse(raw).map(Self)
    }
    #[cfg(feature = "live-ui")]
    pub fn size(&self, id: &str) -> Option<Vec2> {
        if self.0.is_empty() {
            return None;
        }
        let s = self.0.get(&format!("window.{id}"))?;
        Some(Vec2::new(s.width?.px()?, s.height?.px()?))
    }
}
/// Always install the same validated snapshot, without startup file access.
pub fn install_defaults(app: &mut App) {
    app.insert_resource(Current(DEFAULTS.clone())).add_systems(
        PostUpdate,
        (apply, arrange::keep_hidden, arrange::reorder)
            .chain()
            .after(oteryn_client_ui_bevy::TypographyApplied)
            .before(window_layout::project)
            .before(bevy::ui::UiSystems::Layout),
    );
}

/// An edited sheet over the compiled one: what it leaves out keeps the compiled look.
#[cfg(any(test, feature = "live-ui"))]
pub(super) fn over_defaults(mut sheet: Sheet) -> Sheet {
    for (name, base) in DEFAULTS.iter() {
        sheet.entry(name.clone()).or_default().fill(base);
    }
    sheet
}

#[cfg(feature = "live-ui")]
pub(super) fn install(app: &mut App, source: live_file::Source) {
    live_file::watch(app, "live-widget-styles", source, read);
    app.add_systems(
        PostUpdate,
        receive
            .before(apply)
            .run_if(resource_exists::<live_file::Inbox<Sheet>>),
    );
}
#[cfg(feature = "live-ui")]
fn receive(inbox: Res<live_file::Inbox<Sheet>>, mut style: ResMut<Current>) {
    if let Some(next) = inbox.take().map(over_defaults)
        && style.0 != next
    {
        style.0 = next;
    }
}

/// What a node was before its rule, and the rule that it shows.
#[derive(Component, Clone)]
struct Base {
    node: Node,
    window: Option<window_layout::Scaled>,
    module: Option<scale::Scaled>,
    font: Option<f32>,
    text: Option<Color>,
    background: Option<Color>,
    border: Option<BorderColor>,
    fill: Option<FrameFill>,
    applied: Style,
}
/// A named widget with everything a style can change.
type Widget = (
    Entity,
    (&'static Name, Option<&'static Rule>),
    &'static mut Node,
    (
        Option<&'static mut window_layout::Scaled>,
        Option<&'static mut scale::Scaled>,
    ),
    (
        Option<&'static mut TextFont>,
        Option<&'static mut FontBase>,
        Option<&'static mut ScaledFont>,
    ),
    (
        Option<&'static mut TextColor>,
        Option<&'static mut BackgroundColor>,
        Option<&'static mut BorderColor>,
    ),
    Option<&'static Base>,
    (
        Has<Frame>,
        Option<&'static FrameFill>,
        Has<DockHeight>,
        Has<Styled>,
        Option<&'static Hidden>,
    ),
);

/// Visits every named node when the sheet changed, otherwise only the nodes with a new name.
fn apply(
    mut commands: Commands,
    sheet: Res<Current>,
    named: Query<Entity, (Changed<Name>, With<Node>)>,
    mut widgets: Query<Widget>,
) {
    if sheet.is_changed() {
        for widget in &mut widgets {
            restyle(&mut commands, &sheet.0, widget);
        }
    } else {
        let mut fresh = widgets.iter_many_mut(&named);
        while let Some(Ok(widget)) = fresh.fetch_next() {
            restyle(&mut commands, &sheet.0, widget);
        }
    }
}

/// Only fields whose rule changed are written, so an edit elsewhere in the sheet never undoes
/// what the running game did to this node.
fn restyle(commands: &mut Commands, sheet: &Sheet, widget: QueryItem<'_, '_, Widget>) {
    let (
        entity,
        (name, shared),
        mut node,
        (mut window, mut module),
        (font, zoomed, tagged),
        (text, background, border),
        saved,
        (frame, fill, dock, styled, hidden),
    ) = widget;
    let name = shared.map_or(name.as_str(), |rule| rule.0);
    let rule = sheet.get(name);
    if saved.is_none() && rule.is_none() {
        return;
    }
    let zoomed_size = window.is_some() || module.is_some();
    let mut base = saved.cloned().unwrap_or_else(|| Base {
        node: node.clone(),
        window: window.as_deref().copied(),
        module: module.as_deref().copied(),
        font: tagged
            .as_deref()
            .map(|font| font.size)
            .or_else(|| zoomed.as_deref().map(|font| font.size))
            .or_else(|| match font.as_deref()?.font_size {
                FontSize::Px(size) => Some(size),
                _ => None,
            }),
        text: text.as_deref().map(|v| v.0),
        background: background.as_deref().map(|v| v.0),
        border: border.as_deref().copied(),
        fill: fill.copied(),
        applied: DEFAULTS
            .get(name)
            .filter(|_| styled)
            .map(|rule| Style {
                // A zoomed node keeps its size in another component.
                width: rule
                    .width
                    .filter(|size| !zoomed_size || size.px().is_none()),
                height: rule
                    .height
                    .filter(|size| !zoomed_size || size.px().is_none()),
                // A frame shows the background in its centre piece, which only the sheet sets.
                background: rule.background.filter(|_| !frame),
                font_size: None,
                // These need more than the node that the code spawns.
                hidden: None,
                order: None,
                ..rule.clone()
            })
            .unwrap_or_default(),
    });
    let now = rule.cloned().unwrap_or_default();
    let was = std::mem::replace(&mut base.applied, now.clone());
    if was == now {
        return;
    }
    let mut next = node.clone();
    arrange(&mut next, &base.node, &was, &now);
    arrange::hide(commands, entity, &mut next, hidden, [&was, &now]);
    if was.order != now.order {
        if let Some(order) = now.order {
            commands.entity(entity).try_insert(Order(order));
        } else {
            commands.entity(entity).remove::<Order>();
        }
    }
    // The zoom of a window or module owns the size of a scaled node; it follows its 100% size.
    if was.width != now.width {
        let value = now.width.and_then(Length::px);
        let pixels = now.width.is_none_or(|size| size.px().is_some());
        if let (Some(scaled), Some(Some(original))) = (
            window.as_deref_mut(),
            base.window.map(|scaled| scaled.width),
        ) && pixels
        {
            scaled.width = Some(value.unwrap_or(original));
        } else if let (Some(scaled), Some(original)) = (module.as_deref_mut(), base.module)
            && original.size.x > 0.
            && pixels
        {
            scaled.size.x = value.unwrap_or(original.size.x);
        } else {
            next.width = now.width.map_or(base.node.width, Val::from);
        }
    }
    // The folded tracker intentionally has only a title bar, and a dragged one keeps its height.
    let folded = name == "imbuement_tracker.window" && base.node.height != px(204.);
    if was.height != now.height && !dock && !folded {
        let value = now.height.and_then(Length::px);
        let pixels = now.height.is_none_or(|size| size.px().is_some());
        if let (Some(scaled), Some(Some(original))) = (
            window.as_deref_mut(),
            base.window.map(|scaled| scaled.height),
        ) && pixels
        {
            scaled.height = Some(value.unwrap_or(original));
        } else if let (Some(scaled), Some(original)) = (module.as_deref_mut(), base.module)
            && original.size.y > 0.
            && pixels
        {
            scaled.size.y = value.unwrap_or(original.size.y);
        } else {
            next.height = now.height.map_or(base.node.height, Val::from);
        }
    }
    node.set_if_neq(next);
    if was.font_size != now.font_size
        && let (Some(mut font), Some(original)) = (font, base.font)
    {
        let size = now.font_size.map_or(original, f32::from);
        if let Some(mut tagged) = tagged {
            tagged.size = size;
        } else {
            let mut zoom = 1.;
            if let Some(mut zoomed) = zoomed {
                if let FontSize::Px(shown) = font.font_size {
                    zoom = shown / zoomed.size;
                }
                zoomed.size = size;
            }
            font.font_size = FontSize::Px(size * zoom);
        }
    }
    if was.text_rgb != now.text_rgb
        && let (Some(mut text), Some(original)) = (text, base.text)
    {
        text.0 = now.text_rgb.map_or(original, rgb);
    }
    if was.border_color != now.border_color
        && let (Some(mut border), Some(original)) = (border, base.border)
    {
        *border = now
            .border_color
            .map_or(original, |color| BorderColor::all(rgba(color)));
    }
    if was.background != now.background {
        if let (Some(mut background), Some(original)) = (background, base.background) {
            background.0 = now.background.map_or(original, rgba);
        }
        if frame {
            let next = now
                .background
                .map(|color| FrameFill(rgba(color)))
                .or(base.fill);
            if let Some(value) = next {
                commands.entity(entity).try_insert(value);
            } else {
                commands.entity(entity).remove::<FrameFill>();
            }
        }
    }
    if rule.is_none() {
        commands.entity(entity).remove::<Base>();
    } else {
        commands.entity(entity).try_insert(base);
    }
}
