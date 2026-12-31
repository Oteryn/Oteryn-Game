//! The regions and marker components that the windows and the shell share.
use bevy::prelude::*;
use oteryn_client_ui::analyser::Tool;
#[derive(Resource)]
pub(in crate::bevy_shell) struct GameRegions {
    pub vitals: Entity,
    pub minimap: Entity,
    pub equipment: Entity,
    pub containers: Entity,
    pub battle: Entity,
    pub skills: Entity,
    pub vip: Entity,
    pub analyzers: Entity,
    pub chat: Entity,
    pub bars: Entity,
    pub world: Entity,
}

/// The centre-column region over the game window that holds the Tibia status bar.
#[derive(Resource, Clone, Copy)]
pub(in crate::bevy_shell) struct StatusBar(pub Entity);

#[derive(Component)]
pub(in crate::bevy_shell) struct GameModal;

/// An ordinary window that takes the whole input for now, such as during a key capture.
#[derive(Component)]
pub(in crate::bevy_shell) struct LocksInput;

#[derive(Component, Clone, Copy)]
pub(in crate::bevy_shell) struct ItemDragSource {
    pub generation: u64,
    pub item: oteryn_session::ItemEntry,
}

#[derive(Component)]
pub(in crate::bevy_shell) struct ItemIcon(pub oteryn_session::ItemEntry);

#[derive(Component)]
pub(in crate::bevy_shell) struct GameRoot;

#[derive(Component)]
pub(in crate::bevy_shell) struct WorldRegion;

#[derive(Component)]
pub(in crate::bevy_shell) struct ToolbarRegion;

/// The sidebar columns and panes the widget chrome docks into.
#[derive(Resource, Clone, Copy)]
pub(in crate::bevy_shell) struct Sidebar {
    /// The optional left sidebar and the optional second right sidebar (hidden by default).
    pub left: Entity,
    pub extra: Entity,
    /// The dockable widget pane of each column, top to bottom, ending in a fill pane.
    pub left_widgets: Entity,
    pub extra_widgets: Entity,
    pub right_widgets: Entity,
    /// The content of the analytics selector widget.
    pub analytics: Entity,
}

/// Tibia Global sidebar width; the sidebar cannot be resized.
pub(in crate::bevy_shell) const SIDEBAR_WIDTH: f32 = 176.;

/// Tibia Global panel pane margins (PanelPane.qml): horizontal 6, vertical 4.
pub(in crate::bevy_shell) const PANEL_MARGIN: [f32; 2] = [6., 4.];

/// The dock of the player trade, which alone owns its children.
#[derive(Component)]
pub(in crate::bevy_shell) struct TradeDock;

/// The 176px sidebar dock of the party list, which alone owns its children.
#[derive(Component)]
pub(in crate::bevy_shell) struct PartyDock;

#[derive(Component)]
#[require(bevy::picking::hover::Hovered)]
pub(in crate::bevy_shell) struct AnalyserSelector(pub Tool);

/// Present once the options window is installed.
#[derive(Resource)]
pub(in crate::bevy_shell) struct OptionsInstalled;

#[derive(Component)]
pub(in crate::bevy_shell) struct LoginDialog;

#[derive(Component)]
pub(in crate::bevy_shell) struct CharacterPicker;
