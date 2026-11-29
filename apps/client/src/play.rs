//! Play view after admission: map, overlays, vitals and movement.
//!
//! The view projects server-owned positions, overlays and live map tiles.

#[path = "tutorial_overlay.rs"]
mod tutorial_overlay;

use crate::input::StepDir;
#[cfg(test)]
use crate::map::World;
use crate::scene::Scene;
use feature_local_reference_preferences::settings::LocalPlayState;
use input::Input;
#[cfg(test)]
use oteryn_renderer::BatchError;
use oteryn_renderer::TileCoord;
#[cfg(test)]
use oteryn_session::WorldObjectOverlayEntry;
use oteryn_session::{SessionEvent, WorldSpatialEntity};
use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU32;

/// Actual step replies observed by this view, never inferred from input or position.
#[cfg(bevy_shell)]
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(crate) struct StepReceipt {
    reply_count: u64,
    command_id: u64,
    result_server_sequence: u64,
    accepted: bool,
    moved: bool,
}

#[derive(Debug, Clone)]
pub struct PlayView {
    #[cfg(bevy_shell)]
    last_step: Option<StepReceipt>,
    shared_frontend: bool,
    game_notifications: feature_local_game_notifications::state::State,
    touch: feature_0233_touch_controls::state::State,
    ui_sounds: Vec<UiSound>,
    creature_drag: feature_0082_creature_push::state::CreatureDrag,
    world_context_feedback: Option<String>,
    death: feature_local_death_respawn::protocol::DeathState,
    target_walk_feedback: Option<&'static str>,
    served_channel: Option<oteryn_client_runtime::channel_list::ServedChannel>,
    world_weather: Option<oteryn_session::world_weather::WorldWeather>,
    world_clock: Option<oteryn_session::world_clock::WorldClock>,
    resource_hud: resource_hud::ViewState,
    party_icon_epoch: std::time::Instant,
    party_summons: std::sync::Arc<
        std::collections::BTreeMap<oteryn_session::EntityRef, oteryn_session::EntityRef>,
    >,
    party_summons_refresh: Option<std::time::Instant>,
    party_icons_refresh: Option<std::time::Instant>,
    party_icons: Vec<oteryn_client_runtime::party_skull::PartyIcon>,
    guild_emblems: Vec<oteryn_session::guild_emblem::GuildEmblem>,
    vitals: Option<oteryn_session::ActorVitals>,
    battle_instinct: Option<oteryn_client_ui::battle_instinct_status::BattleInstinctStatus>,
    battle_instinct_refresh: Option<std::time::Instant>,
    sounds: Vec<SoundCue>,
    visuals: Vec<VisualCue>,
    combat_target: Option<oteryn_session::EntityRef>,
    /// When the own character last took a hit from an attacker while attacking (N006).
    hit_flash: Option<std::time::Instant>,
    spell_words: std::collections::BTreeMap<u32, String>,
    pub(crate) tutorial_overlay: tutorial_overlay::Overlay,
    own: TileCoord,
    /// The direction of the latest step sent; the player is drawn facing it.
    facing: StepDir,
    floor: i16,
    /// Every decodable overlay entry with its floor; the current floor selects what is drawn.
    markers: BTreeMap<Vec<u8>, (TileCoord, i16)>,
    local: LocalPlayState,
    live_map: bool,
    minimap: feature_local_minimap::state::SharedMinimap,
    _minimap_editor_owner: std::sync::Arc<feature_local_minimap::state::EditorOwner>,
    /// Added to a session position to reach the map position drawn there.
    anchor: TileCoord,
    /// The session floor the map is anchored to; on any other floor no map is drawn.
    map_floor: Option<i16>,
    scene: Scene,
    /// A step sent to the session task whose outcome has not arrived.
    in_flight: bool,
    /// Own walk glide and held arrows.
    walk: Option<(oteryn_client_simulation::walk::Glide, std::time::Instant)>,
    prewalk: Option<(oteryn_session::ActorPosition, TileCoord)>,
    chord: oteryn_client_ui::diagonal_movement::ArrowChord,
    /// Arrow, hotkey and click input not yet sent, in the order it was given.
    inputs: VecDeque<Input>,
    cursor_spell: Option<NonZeroU32>,
    /// The other entities the server reports as visible.
    entities: Vec<WorldSpatialEntity>,
    appearances: Vec<oteryn_session::VisibleAppearance>,
    ground_items: Vec<crate::input::Targetable>,
    /// The last combat line the server's answer produced, shown until the next one.
    combat_line: Option<&'static str>,
    action_line: Option<&'static str>,
    /// The last refused logout's line, shown until the next combat line or logout answer.
    logout_line: Option<String>,
    /// Recent server messages in their validated delivery order, owned by this connection.
    server_messages: VecDeque<oteryn_session::AppliedDelta<oteryn_session::ServerMessage>>,
    message_namespace: u64,
}

mod construction;

mod activity_scope;
#[cfg(test)]
pub(crate) mod capture_test_support;
mod end;
#[path = "features/0233-touch-controls/mod.rs"]
mod feature_0233_touch_controls;
mod hud_layout;
mod input;
mod mailbox;
mod refusal_details;
mod resource_hud;
pub use hud_layout::{HudAction, HudDock, HudLayout, HudPane, HudPanel};
#[cfg(bevy_shell)]
pub(crate) use resource_hud::GROUPS as SKILLS_GROUPS;
mod session_initialize;
mod session_loop;
mod session_stepper;
mod stepper;
mod tick;
pub use feature_0233_touch_controls::promoted::is_touch_promoted;
pub use feature_0233_touch_controls::state::Phase as TouchPhase;
pub use resource_hud::ResourceHudOptions;
mod window_controls;
mod wire_frame;
pub use window_controls::window_icon;

include!(concat!(env!("OUT_DIR"), "/play_features.rs"));

mod preferences;
pub use preferences::*;

pub use feature_0004_item_view_move::state::GroundItem;
pub use feature_0017_attack::view::GuildFilter;
#[cfg(bevy_shell)]
pub(crate) use feature_0017_attack::view::health as battle_row_health;
#[cfg(bevy_shell)]
pub(crate) use feature_local_minimap::input::MinimapSaves;
pub use feature_local_minimap::view::{
    MinimapBinding, MinimapMark, MinimapMemory, MinimapNavigation,
};

pub use feature_0023_presentation::state::*;

pub use end::{PlayEnd, public_class};
use feature_0013_paced_movement::protocol::step_direction;
pub use feature_0021_logout::protocol::logout_refusal_text;
pub use feature_0031_tutorial_notices::protocol::run_session;
pub use feature_0092_zones_nologout::state::ServerMessageInbox;
pub use feature_0115_mail::view::form::{FeatureForm, FormView};
#[cfg(bevy_shell)]
pub(crate) use feature_0148_wheel_allocation::input::gem_presentation::Action as GemControl;
#[cfg(bevy_shell)]
pub use feature_0148_wheel_allocation::input::shared::WheelControl;
pub use feature_0450_server_modal::protocol::ServerModalPanel;
pub use mailbox::{Outbox, PlayEvent, PlayLink, Pushed, play_channel};
pub use session_loop::Stepper;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "screenshots_live_tests.rs"]
mod screenshots_live_tests;

#[cfg(all(test, bevy_shell))]
pub(crate) fn audit_step_reply(outbox: &Outbox, outcome: oteryn_session::StepOutcome) {
    outbox.stepped(outcome);
}

// Shared routing for the feature-form windows, in native shell priority order.
#[cfg(any(test, bevy_shell))]
pub(crate) fn route_feature_forms(
    link: &PlayLink,
    events: &[oteryn_input_actions::NormalizedInputEvent],
) -> bool {
    link.achievement_notices_input(events)
        || link.achievements_input(events)
        || link.cast_control_input(events)
        || link.cast_chat_input(events)
        || (oteryn_client_ui::boss_encounter::cooldowns_key(events)
            && link.boss_encounter_input(events))
        || link.animus_input(events)
        || link.arena_input(events)
        || link.exiva_input(events)
        || link.party_effects_input(events)
        || link.guild_input(events)
        || link.boss_difficulty_input(events)
        || link.boss_rewards_input(events)
        || link.chat_party_room_input(events)
        || link.cyclopedia_tracker_input(events)
        || link.world_event_input(events)
        || link.daily_boost_input(events)
        || link.mail_input(events)
        || link.house_podium_input(events)
        || link.house_rotation_input(events)
        || link.house_furniture_input(events)
        || link.training_input(events)
        || link.guild_bank_input(events)
        || link.timed_item_input(events)
        || link.premium_overview_input(events)
        || link.character_info_input(events)
        || link.raid_schedule_input(events)
        || link.guild_war_input(events)
        || link.guildhall_input(events)
        || link.house_move_out_input(events)
        || link.house_transfer_input(events)
        || link.hireling_input(events)
        || link.hotkey_equip_input(events)
        || link.potion_durations_input(events)
}

#[cfg(all(test, bevy_shell))]
#[derive(Debug)]
enum I17cPublication {
    Inventory(Option<oteryn_session::CharacterInventory>),
    Containers(Option<oteryn_session::container_tree::ContainerViews>),
}

#[cfg(all(test, bevy_shell))]
impl PlayLink {
    fn take_i17c_publications(&self) -> Vec<I17cPublication> {
        std::mem::take(&mut mailbox::lock(&self.mailbox).i17c_publications)
    }
}
