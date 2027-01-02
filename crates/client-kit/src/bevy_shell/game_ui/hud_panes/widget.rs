//! What each dockable widget is called, how high it starts and where its switch is kept.
use super::{BORDER, HEADER, Widget, containers};

impl Widget {
    pub const ALL: [Self; 25] = [
        Self::BattleList,
        Self::Containers,
        Self::Skills,
        Self::Vip,
        Self::AnalyticsSelector,
        Self::Container(0),
        Self::Container(1),
        Self::Container(2),
        Self::Container(3),
        Self::Container(4),
        Self::Container(5),
        Self::Container(6),
        Self::Container(7),
        Self::Container(8),
        Self::Container(9),
        Self::Container(10),
        Self::Container(11),
        Self::Container(12),
        Self::Container(13),
        Self::Container(14),
        Self::Container(15),
        Self::Container(containers::CORPSE),
        Self::BattleExtra(1),
        Self::BattleExtra(2),
        Self::BattleExtra(3),
    ];
    pub fn title(self) -> &'static str {
        match self {
            Self::BattleList | Self::BattleExtra(_) => "Battle List",
            Self::Containers => "Containers",
            Self::Skills => "Skills",
            Self::Vip => "VIP",
            Self::AnalyticsSelector => "Analytics Selector",
            Self::Container(_) => "Container",
        }
    }
    /// The initial content height of the QML widget; `None` sizes to the content.
    pub(in crate::bevy_shell::game_ui) fn content_height(self) -> Option<f32> {
        match self {
            Self::BattleList | Self::BattleExtra(_) => Some(75.),
            Self::Skills | Self::Vip => Some(200.),
            Self::AnalyticsSelector => Some(super::super::otui::SELECTOR_H - HEADER - BORDER),
            Self::Containers | Self::Container(_) => None,
        }
    }
    /// Tibia sidebars.json opens battleList, container, skills and vip; analysers stay closed.
    pub(super) fn open_by_default(self) -> bool {
        !matches!(self, Self::AnalyticsSelector)
    }
    /// The settings panel id that also decides whether the widget is shown.
    pub fn panel(self) -> Option<&'static str> {
        match self {
            Self::BattleList => Some("battle"),
            Self::Vip => Some("vip"),
            Self::Containers => Some("inventory"),
            Self::Skills | Self::AnalyticsSelector | Self::Container(_) | Self::BattleExtra(_) => {
                None
            }
        }
    }
}
