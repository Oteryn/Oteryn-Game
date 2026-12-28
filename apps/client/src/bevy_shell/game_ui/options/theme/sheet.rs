//! The colours of `resources/ui-theme.json`: every role of every interface theme.
use crate::play::InterfaceTheme;
use bevy::prelude::*;
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};

/// A fill, a gradient or both.
const FACE: u8 = 1;
/// One plain colour that code mixes or swaps, so a gradient cannot replace it.
const FILL: u8 = 2;
const BORDER: u8 = 4;
/// The colour of a text or the tint of an icon.
const TEXT: u8 = 8;
const SHADOW: u8 = 16;
const TWO_SHADOWS: u8 = 32;

macro_rules! roles {
    ($($role:ident: $($part:ident)+,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub(in crate::bevy_shell) enum Role { $($role),* }
        impl Role {
            const ALL: &'static [Self] = &[$(Self::$role),*];
            fn parts(self) -> u8 {
                match self { $(Self::$role => [$($part),+].iter().sum(),)* }
            }
        }
    };
}
roles! {
    Header: FILL BORDER,
    Panel: FILL BORDER,
    Inset: FILL BORDER,
    Button: FILL BORDER,
    Selected: FILL BORDER,
    Primary: FILL BORDER,
    Text: TEXT,
    Muted: TEXT,
    Accent: TEXT,
    OnPrimary: TEXT,
    TextShadow: SHADOW,
    LoginBackdrop: FACE,
    LoginSceneShade: FACE,
    LoginLogoShadow: TEXT,
    LoginCard: FACE BORDER SHADOW,
    LoginCardTitle: FACE TEXT,
    LoginBody: TEXT,
    LoginNote: TEXT,
    LoginNoteMuted: TEXT,
    LoginFieldLabel: TEXT,
    LoginRule: BORDER,
    LoginButton: FACE BORDER TEXT SHADOW,
    LoginPrimary: FACE BORDER TEXT SHADOW,
    LoginPrimaryIcon: TEXT,
    LoginPrimaryGlow: SHADOW,
    LoginLink: FACE BORDER TEXT,
    LoginLinkRule: FACE,
    LoginSceneButton: FACE BORDER TEXT SHADOW,
    LoginShieldSecond: TEXT,
    QuickScrim: FACE,
    QuickButton: TEXT,
    QuickSelected: FACE BORDER TEXT SHADOW,
    QuickApply: FACE BORDER TEXT SHADOW,
    HelpScrim: FACE,
    HelpCard: FACE BORDER TEXT,
    HelpTitle: TEXT,
    HelpButton: FILL BORDER TEXT,
    HelpRow: FILL BORDER TEXT,
    HelpHover: FILL,
    HelpPressed: FILL,
    HelpChevron: BORDER,
    NewsScrim: FACE,
    NewsPanel: FACE BORDER TEXT,
    NewsPage: FACE BORDER TEXT,
    NewsHint: FACE BORDER TEXT,
    NewsButton: FILL BORDER TEXT,
    NewsButtonHover: FILL BORDER,
    NewsButtonSelected: FILL BORDER,
    NewsButtonPressed: FILL,
    NewsClose: FILL BORDER TEXT,
    NewsCloseHover: FILL BORDER,
    NewsClosePressed: FILL,
    LauncherShade: FACE,
    LauncherCard: FACE BORDER TEXT,
    LauncherTitle: TEXT,
    LauncherPrimary: FACE BORDER TEXT,
    LauncherButton: FACE BORDER TEXT,
    Mast: FACE BORDER TEXT,
    MastBrand: TEXT,
    MastFooter: FACE,
    MastKey: BORDER,
    MastStep: FACE BORDER TEXT,
    MastStepCurrent: FACE BORDER TEXT,
    SelectionScrim: FACE,
    SelectionWall: FACE,
    SelectionBoard: BORDER,
    SelectionWash: FACE,
    SelectionPanel: FACE BORDER TWO_SHADOWS,
    SelectionHeading: FACE BORDER,
    SelectionFooter: FACE BORDER,
    SelectionList: FACE BORDER,
    SelectionText: TEXT,
    SelectionMuted: TEXT,
    SelectionRow: FACE BORDER,
    SelectionRowSelected: FACE BORDER,
    SelectionRowDisabled: FACE BORDER TEXT,
    SelectionRowVeil: FACE,
    SelectionHover: FILL,
    SelectionPressed: FILL,
    SelectionButton: FACE BORDER TEXT,
    SelectionButtonPrimary: FACE BORDER TEXT,
    SelectionButtonDisabled: FACE BORDER TEXT,
    SelectionLink: FACE BORDER TEXT,
    RealmAccent: TEXT,
    RealmColumns: FACE BORDER,
    RealmShield: TEXT,
    RealmShieldSecond: TEXT,
    RealmLoad: FACE BORDER,
    RealmLoadNormal: FACE,
    RealmLoadHigh: FACE,
    RealmLoadFull: FACE,
    CharacterAccent: TEXT,
    CharacterPortrait: BORDER,
    CharacterFooter: FACE BORDER,
    WelcomeShade: FACE,
    WelcomeAccent: TEXT,
    WelcomeText: TEXT,
}

/// `[red, green, blue]` or `[red, green, blue, alpha]`, each from 0 to 255.
#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(try_from = "Vec<f32>")]
pub(super) struct Rgba(pub(super) Color);
impl TryFrom<Vec<f32>> for Rgba {
    type Error = String;
    fn try_from(channels: Vec<f32>) -> Result<Self, String> {
        if !channels.iter().all(|v| (0. ..=255.).contains(v)) {
            return Err("a colour channel is outside 0 to 255".into());
        }
        let (r, g, b, a) = match channels[..] {
            [r, g, b] => (r, g, b, 255.),
            [r, g, b, a] => (r, g, b, a),
            _ => return Err("a colour needs three or four channels".into()),
        };
        Ok(Self(Color::srgba(r / 255., g / 255., b / 255., a / 255.)))
    }
}

#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Side {
    Top,
    Right,
    Bottom,
}
#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Stop {
    at: f32,
    color: Rgba,
}
#[derive(serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Ramp {
    to: Side,
    stops: Vec<Stop>,
}

#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Style {
    pub(super) fill: Option<Rgba>,
    gradient: Option<Ramp>,
    border: Option<Rgba>,
    /// The bottom and right edges of a bevelled border.
    border_low: Option<Rgba>,
    pub(super) text: Option<Rgba>,
    pub(super) shadow: Vec<Rgba>,
}
impl Style {
    fn fits(&self, role: Role) -> bool {
        let parts = role.parts();
        let has = |part| parts & part != 0;
        let face = if has(FACE) {
            self.fill.is_some() || self.gradient.is_some()
        } else {
            self.fill.is_some() == has(FILL) && self.gradient.is_none()
        };
        let shadows = if has(TWO_SHADOWS) {
            2
        } else {
            usize::from(has(SHADOW))
        };
        face && self.border.is_some() == has(BORDER)
            && (self.border_low.is_none() || has(BORDER))
            && self.text.is_some() == has(TEXT)
            && self.shadow.len() == shadows
            && self.gradient.as_ref().is_none_or(|ramp| {
                (2..=8).contains(&ramp.stops.len())
                    && ramp.stops.iter().all(|s| (0. ..=100.).contains(&s.at))
            })
    }
    pub(super) fn fill(&self) -> Color {
        self.fill.map_or(Color::NONE, |c| c.0)
    }
    pub(super) fn text(&self) -> Color {
        self.text.map_or(Color::NONE, |c| c.0)
    }
    /// The top and left edges.
    pub(super) fn edge(&self) -> Color {
        self.border.map_or(Color::NONE, |c| c.0)
    }
    pub(super) fn shadow(&self) -> Color {
        self.shadow.first().map_or(Color::NONE, |c| c.0)
    }
    pub(super) fn border(&self) -> BorderColor {
        let high = self.edge();
        let low = self.border_low.map_or(high, |c| c.0);
        BorderColor {
            top: high,
            left: high,
            bottom: low,
            right: low,
        }
    }
    pub(super) fn gradient(&self) -> Option<BackgroundGradient> {
        self.gradient.as_ref().map(|ramp| {
            let stops = ramp
                .stops
                .iter()
                .map(|s| ColorStop::new(s.color.0, percent(s.at)))
                .collect();
            BackgroundGradient::from(match ramp.to {
                Side::Top => LinearGradient::to_top(stops),
                Side::Right => LinearGradient::to_right(stops),
                Side::Bottom => LinearGradient::to_bottom(stops),
            })
        })
    }
}
impl Role {
    pub(super) fn has_face(self) -> bool {
        self.parts() & (FACE | FILL) != 0
    }
    pub(super) fn has_border(self) -> bool {
        self.parts() & BORDER != 0
    }
}

type Styles = BTreeMap<Role, Style>;
#[derive(serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub(in crate::bevy_shell) struct Sheet {
    oteryn: Styles,
    soft: Styles,
    classic: Styles,
}
impl Sheet {
    pub(super) fn parse(raw: &str) -> Result<Self, String> {
        let sheet: Self = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        for (name, styles) in [
            ("oteryn", &sheet.oteryn),
            ("soft", &sheet.soft),
            ("classic", &sheet.classic),
        ] {
            for role in Role::ALL {
                match styles.get(role) {
                    None => return Err(format!("theme {name} has no role {role:?}")),
                    Some(style) if !style.fits(*role) => {
                        return Err(format!("theme {name} has wrong parts for role {role:?}"));
                    }
                    Some(_) => {}
                }
            }
        }
        Ok(sheet)
    }
    pub(super) fn style(&self, theme: InterfaceTheme, role: Role) -> &Style {
        static EMPTY: LazyLock<Style> = LazyLock::new(Style::default);
        match theme {
            InterfaceTheme::Oteryn => &self.oteryn,
            InterfaceTheme::Soft => &self.soft,
            InterfaceTheme::Classic => &self.classic,
        }
        .get(&role)
        .unwrap_or(&EMPTY)
    }
}

pub(super) const EMBEDDED: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/resources/ui-theme.json"
));
/// `every_theme_has_every_role` proves that the embedded file parses.
pub(super) fn embedded() -> &'static Arc<Sheet> {
    static SHEET: LazyLock<Arc<Sheet>> =
        LazyLock::new(|| Arc::new(Sheet::parse(EMBEDDED).unwrap_or_default()));
    &SHEET
}

#[cfg(test)]
mod tests;
