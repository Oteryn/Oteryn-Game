//! Existing product input owners, shared with headless caller tests.
#[path = "controls/classic.rs"]
mod classic;
#[path = "controls/container.rs"]
mod container;
use super::{
    owner::HostOwner,
    ui::{Control, toolbar::open_toolbar},
};
use crate::{input::MouseActions, play::MouseScheme, spell::SpellHotkeys};
use oteryn_input_actions::{InputError, Modifier, NormalizedInputEvent, RepeatPolicy};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerTool {
    BrowseField,
    Depot,
    Search,
    Sort,
}
impl ContainerTool {
    pub fn title(self) -> &'static str {
        match self {
            Self::BrowseField => "Browse Field",
            Self::Depot => "Depot",
            Self::Search => "Depot Search",
            Self::Sort => "Container Sort",
        }
    }
}
#[derive(Clone, Copy)]
pub struct ContainerToolRequest {
    pub generation: u64,
    pub tool: ContainerTool,
    pub position: Option<(i32, i32, i16)>,
    pub view: Option<(u8, oteryn_session::ItemHandle)>,
}
pub struct Controls {
    pub highscores_generation: Option<u64>,
    mouse: MouseActions,
    plain: classic::PlainClicks,
    spells: SpellHotkeys,
    satellite: bool,
    container_tool: Option<ContainerToolRequest>,
    house: Option<u64>,
    /// Requests to windows whose own system holds their state, with the session they are for.
    windows: std::cell::RefCell<Vec<(u64, WindowRequest)>>,
}
/// What a key or a toolbar button asks of a window that keeps its own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRequest {
    ToggleExpertPvp,
    /// Close the window of this toolbar entry, as its Escape key does.
    Close(&'static str),
}
/// The keys of the panels the control buttons open, by the button.
fn panel_key(events: &[NormalizedInputEvent]) -> Option<Control> {
    if oteryn_client_ui::battle::toggle_key(events) {
        Some(Control::Panel("battle"))
    } else if oteryn_client_ui::boss_encounter::open_key(events) {
        Some(Control::Panel("bosstiary"))
    } else if oteryn_client_ui::party_skull::open_key(events) {
        Some(Control::UnjustifiedPoints)
    } else if oteryn_client_ui::spell_action_bar::open_key(events) {
        Some(Control::Shortcut("bars"))
    } else if oteryn_client_ui::vip_presence::open_key(events) {
        Some(Control::Panel("vip"))
    } else {
        None
    }
}
impl Controls {
    pub fn new() -> Result<Self, InputError> {
        Ok(Self {
            highscores_generation: None,
            mouse: MouseActions::new()?,
            plain: Default::default(),
            // The preference input lets the repeats of a held bar key through at their own pace.
            spells: SpellHotkeys::with_repeat_policy(RepeatPolicy::Allow)?,
            satellite: false,
            container_tool: None,
            house: None,
            windows: Default::default(),
        })
    }
    fn container(
        &mut self,
        link: &crate::play::PlayLink,
        events: &[NormalizedInputEvent],
        generation: u64,
    ) -> bool {
        let tool = if link.browse_field_input(events) {
            ContainerTool::BrowseField
        } else if link.depot_input(events) {
            ContainerTool::Depot
        } else if link.depot_search_input(events) {
            ContainerTool::Search
        } else if link.container_sort_input(events) {
            ContainerTool::Sort
        } else {
            return false;
        };
        // The Depot already has its own retained window (game_ui::depot) over `depot_panel().open`.
        if tool != ContainerTool::Depot {
            self.container_tool = Some(ContainerToolRequest {
                generation,
                tool,
                position: None,
                view: None,
            });
        }
        true
    }
    // Team Finder opens through the discovery panel and its retained Bevy window.
    fn discovery(link: &crate::play::PlayLink, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::purchase_history::open_key(events) {
            link.store_open_history();
            true
        } else {
            link.discovery_input(events)
        }
    }
}
impl HostOwner {
    /// The mouse left the world or another owner took it. Mouse gestures end; held keys stay,
    /// unless the keyboard is lost too (window unfocused or a modal in front).
    pub fn lose_pointer(&mut self, keyboard_lost: bool) {
        let reset = [NormalizedInputEvent::DeviceLost];
        if keyboard_lost || self.input_locked() {
            self.route_input(&reset, true);
            return;
        }
        let _ = self.controls.mouse.route(&reset);
        self.controls.plain = Default::default();
        // A release over a panel is not routed: end the held mouse atoms of the chords too.
        let chat = self
            .play
            .as_ref()
            .is_some_and(|p| p.link.preference_chat_open());
        let lost = [NormalizedInputEvent::CaptureChanged { captured: false }];
        let routed = self.settings.control_events(&lost, chat);
        let _ = self.controls.spells.route(&routed);
        if let Some(play) = &mut self.play {
            let _ = play.view.world_pointer_input(&play.link, &reset);
            play.view.clear_bar_pointer(&play.link);
        }
    }

    pub fn route_input(&mut self, events: &[NormalizedInputEvent], blocked: bool) {
        let chat = self
            .play
            .as_ref()
            .is_some_and(|p| p.link.preference_chat_open());
        // The blocked route below keeps the loss of the window's focus from the play view.
        let unfocused = NormalizedInputEvent::FocusChanged { focused: false };
        if events.contains(&unfocused)
            && let Some(play) = &mut self.play
        {
            play.view.cursor_spell_input(&[unfocused]);
        }
        // Every reset reaches every stateful router, including releases suppressed by a modal.
        let reset = [NormalizedInputEvent::DeviceLost];
        let events = if blocked || self.input_locked() {
            &reset[..]
        } else {
            events
        };
        let controls = self.settings.control_events(events, chat);
        if let Some(play) = &mut self.play {
            play.view.observe_arrow_releases(&controls);
        }
        // A native keyboard event is routed on its own. The minimap handles Alt+arrows
        // from Bevy keyboard input, including when autowalk is active.
        if self.settings.preferences.panel_visible("minimap")
            && self.settings.preferences.rotation_modifier != "ALT"
            && matches!(
                controls.as_slice(),
                [NormalizedInputEvent::Key { code, modifiers, .. }]
                    if matches!(code.get(), 79..=82)
                        && *modifiers == oteryn_input_actions::Modifiers::one(
                            oteryn_input_actions::Modifier::Alt,
                        )
                        && !self.settings.preferences.chosen_chord(*code, *modifiers, chat)
            )
        {
            return;
        }
        let (routed, open) = self.settings.input_in_context(&controls, chat);
        if let Some(play) = &mut self.play {
            // A key that the player bound to a direction goes up as that direction's key.
            let released: Vec<_> = routed
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        NormalizedInputEvent::Key {
                            state: oteryn_input_actions::ButtonState::Released,
                            ..
                        }
                    )
                })
                .cloned()
                .collect();
            play.view.observe_arrow_releases(&released);
        }
        let mut clicks = self.controls.mouse.route(&routed);
        let released = self.controls.plain.route(&routed);
        let spells = self.controls.spells.route(&routed);
        let custom = self.settings.take_custom_actions();
        if open {
            self.open_graphics();
            return;
        }
        if blocked || self.input_locked() {
            if let Some(play) = &mut self.play {
                let _ = play.view.world_pointer_input(&play.link, &reset);
                play.view.clear_bar_pointer(&play.link);
            }
            return;
        }
        if crate::bulletin::open_key(&routed) {
            self.login.bulletin.visible = true;
            return;
        }
        let generation = self.generation();
        let Some(play) = &mut self.play else {
            return;
        };
        if play.view.tutorial_input(&routed).unwrap_or(true)
            || play.view.notification_input(&routed)
            || play.link.use_with_cancel_input(&routed)
            || play.view.cursor_spell_cancel_input(&routed)
            || play.link.chat_input(&routed)
            || play.link.chat_public_input(&routed)
        {
            return;
        }
        play.view.observe_creature_pointer(&routed);
        play.view.observe_bar_pointer(&play.link);
        // A default key that the player gave away or that has no action says nothing to the
        // handlers below, but the item hotkeys name the function keys themselves.
        let unused = routed.is_empty() && custom.is_empty();
        let mut hotkey_options = false;
        for action in custom {
            match &action {
                crate::play::CustomAction::Utility {
                    action: crate::play::UtilityAction::ShowOptionsHotkeys,
                } => hotkey_options = true,
                // Diagnostics never take a chord from the player's typing.
                crate::play::CustomAction::Utility {
                    action: crate::play::UtilityAction::ToggleDiagnosticsOverlay,
                } if chat => {}
                crate::play::CustomAction::Utility { action } => {
                    self.settings.run_utility(&play.link, *action);
                }
                _ => {
                    play.link.custom_hotkey_action(&play.view, &action);
                }
            }
        }
        if hotkey_options {
            self.show_hotkey_options();
            return;
        }
        // The default key a changed one stands for can belong to another slot by now, so only a
        // key pressed as it is counts here.
        let pressed: Vec<_> = routed
            .iter()
            .filter(|event| controls.contains(event))
            .cloned()
            .collect();
        let own_keys = if unused { &controls } else { &pressed };
        let item_keys: Vec<_> = own_keys
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    NormalizedInputEvent::Key { code, modifiers, .. }
                        if (58..=69).contains(&code.get())
                            && *modifiers == oteryn_input_actions::Modifiers::NONE
                )
            })
            .cloned()
            .collect();
        if play.link.custom_hotkeys_input(&pressed)
            || play.view.target_move_input(&play.link, &routed)
        {
            return;
        }
        if play.view.audio_input(&routed) {
            if let Err(error) = self.settings.capture(&mut play.view) {
                self.report_failure(error.to_string());
            }
            return;
        }
        if super::input::satellite_key(&routed) {
            self.controls.satellite = true;
            return;
        }
        // Ctrl+Z stays native undo while an editor owns focus (the blocked path above).
        if routed.iter().any(|event| matches!(event,
            NormalizedInputEvent::Key { code, state: oteryn_input_actions::ButtonState::Pressed,
                modifiers, repeat: false }
            if code.get() == 29 && *modifiers == oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control)))
        {
            play.link.bug_report_open();
            return;
        }
        // The exact Battle Instinct chord also matches Browse Field's broader modifier check.
        if play.link.condition_status_input(&routed)
            || play.link.rest_status_input(&routed)
            || play.link.battle_instinct_status_input(&routed)
            || play.link.skill_progress_input(&routed)
            || play.link.mechanics_status_input(&routed)
        {
            return;
        }
        if play.link.analyser_input(&routed)
            || play.link.mount_input(&routed)
            || play.link.appearance_input(&routed)
            || play.link.charm_progression_input(&routed)
            || play.link.cyclopedia_character_input(&routed)
            || play.link.item_catalogue_input(&routed)
            || play.link.daily_reward_input(&routed)
            || play.link.depot_input(&routed)
            || play.link.quest_input(&routed)
            || play.link.spell_catalog_input(&routed)
            || play.link.stash_input(&routed)
            || play.link.notices_input(&routed)
            || play.link.npc_dialogue_input(&routed, &play.view)
            || Controls::discovery(&play.link, &routed)
            || self.controls.container(&play.link, &routed, generation)
            || play.link.player_trade_input(&routed)
            || play.link.item_forge_input(&routed)
            || play.link.vip_input(&routed)
            || play.link.wheel_input(&routed)
        {
            return;
        }
        // Windows the shared frontend presents with the generic form window
        // (game_ui::feature_forms), in the order the native shell routed them.
        if play.link.achievement_notices_input(&routed)
            || play.link.achievements_input(&routed)
            || play.link.cast_control_input(&routed)
            || play.link.cast_chat_input(&routed)
            || (oteryn_client_ui::boss_encounter::cooldowns_key(&routed)
                && play.link.boss_encounter_input(&routed))
            || play.link.animus_input(&routed)
            || play.link.arena_input(&routed)
            || play.link.exiva_input(&routed)
            || play.link.party_effects_input(&routed)
            || play.link.guild_input(&routed)
            || play.link.boss_difficulty_input(&routed)
            || play.link.boss_rewards_input(&routed)
            || play.link.chat_party_room_input(&routed)
            || play.link.cyclopedia_tracker_input(&routed)
            || play.link.world_event_input(&routed)
            || play.link.daily_boost_input(&routed)
            || play.link.mail_input(&routed)
            || play.link.house_podium_input(&routed)
            || play.link.house_rotation_input(&routed)
            || play.link.house_furniture_input(&routed)
            || play.link.training_input(&routed)
            || play.link.guild_bank_input(&routed)
            || play.link.timed_item_input(&routed)
            || play.link.character_info_input(&routed)
            || play.link.raid_schedule_input(&routed)
            || play.link.guild_war_input(&routed)
            || play.link.guildhall_input(&routed)
            || play.link.house_move_out_input(&routed)
            || play.link.house_transfer_input(&routed)
            || play.link.hireling_input(&routed)
            || play.link.hotkey_equip_input(&item_keys)
            || (oteryn_client_ui::hotkey_equip::open_key(&routed)
                && play.link.hotkey_equip_input(&routed))
            || play.link.potion_durations_input(&routed)
        {
            return;
        }
        if play.link.prey_input(&routed) || play.view.container_input(&play.link, &routed) {
            return;
        }
        if oteryn_client_ui::cyclopedia_map::open_key(&routed) {
            play.link.cyclopedia_atlas_open();
            return;
        }
        if oteryn_client_ui::task_board::soulseals_key(&routed) {
            play.link.open_soulseals();
            return;
        }
        if oteryn_client_ui::pvp_expert::open_key(&routed) {
            self.request_window(WindowRequest::ToggleExpertPvp);
            return;
        }
        if oteryn_client_ui::loyalty_skills::open_key(&routed) {
            // The loyalty bonus is a part of the skills widget.
            self.settings
                .run_utility(&play.link, crate::play::UtilityAction::ToggleSkillsWidget);
            return;
        }
        if let Some(control) = panel_key(&routed) {
            // The presence key opens the VIP list and leaves an open one alone.
            let shown = matches!(control, Control::Panel("vip"))
                && (self.settings.preferences.panel_visible("vip") || play.link.vip_is_open());
            if !shown {
                open_toolbar(self, control);
            }
            return;
        }
        if oteryn_client_ui::highscores::open_key(&routed) {
            self.controls.highscores_generation = Some(generation);
            play.link.highscores_open();
            return;
        }
        if play.link.imbue_input(&routed) {
            return;
        }
        if oteryn_client_ui::market::coin_open_key(&routed) {
            if !play.view.gameplay_input_blocked(&play.link) {
                play.link.coin_market_open_bound();
            }
            return;
        }
        if oteryn_client_ui::market::open_key(&routed) {
            play.link.market_set_open(true);
            return;
        }
        if oteryn_client_ui::player_report::open_key(&routed) {
            play.link.rule_violation_open("");
            return;
        }
        if oteryn_client_ui::party::open_key(&routed) {
            play.link.open_party();
            return;
        }
        if oteryn_client_ui::task_board::open_key(&routed) {
            play.link
                .task_board_set_open(!play.link.task_board_panel().open);
            return;
        }
        if play.link.weapon_proficiency_input(&routed) {
            return;
        }
        if crate::input::store_key(&routed) {
            play.link.store_toggle_open();
            return;
        }
        if play.view.minimap_input(&routed) {
            return;
        }
        play.view.aim_spell_input(&play.link, &routed);
        play.view.walk_input(&play.link, &routed);
        for spell in spells {
            play.view.cast_now(&play.link, spell);
        }
        if crate::input::logout_key(&routed) {
            // Without the player's own option the key does not ask. A stalled logout opens the
            // dialog, which offers the local disconnect.
            if self.settings.preferences.miscellaneous.confirm_logout
                || play
                    .link
                    .stalled_logout(std::time::Instant::now())
                    .is_some()
            {
                self.request_logout_confirmation();
            } else {
                play.view.logout(&play.link);
            }
            return;
        }
        let scheme = self.settings.preferences.controls.scheme;
        let classic = scheme == MouseScheme::Classic;
        // A gesture that pushed a creature, or a click that the screen in front took.
        let pushed = play
            .view
            .world_pointer_input(&play.link, &routed)
            .unwrap_or(true);
        if classic && self.controls.plain.both() {
            // The release of the primary button must not push.
            play.view.cancel_creature_drag();
        }
        play.view.observe_bar_pointer(&play.link);
        let mut context = None;
        let aiming = play.view.aiming(&play.link);
        clicks.retain(|click| {
            let plain = click.shortcut.is_none() && !click.open;
            if plain {
                self.controls.plain.press(click.secondary, aiming);
            }
            !plain
        });
        // The button can go down and up in one batch.
        let at_once = self
            .controls
            .plain
            .route(classic::PlainClicks::after_press(&routed));
        let released = released.or(at_once);
        let look = classic && released.as_ref().is_some_and(|release| release.both);
        let talk = classic || self.settings.preferences.controls.talk_on_right_click;
        clicks.extend(released.map(|release| release.click));
        for click in clicks {
            play.view.drop_replaced_walks(&play.link);
            if (click.secondary || look) && play.view.secondary_click_cancels_targeting(&play.link)
            {
                continue;
            }
            let Some(mut tile) = play.view.click_tile(click.x, click.y) else {
                continue;
            };
            // Classic looks with both buttons together, whichever goes up first.
            if look {
                play.view.modifier_click(tile, &play.link, Modifier::Shift);
                continue;
            }
            if click.open {
                play.view.open_click(tile, &play.link);
                continue;
            }
            // Classic uses Ctrl with either button for the menu, and so does the smart left
            // click on anything but a container. Keep Ctrl+secondary available when a loot
            // preference takes over the unmodified secondary click.
            if click.shortcut == Some(Modifier::Control)
                && (classic
                    || scheme == MouseScheme::LeftSmart && !play.view.container_at(tile)
                    || click.secondary && play.view.secondary_click_reserved_for_loot())
            {
                if !play.view.gameplay_input_blocked(&play.link) {
                    context = Some(tile);
                    break;
                }
                continue;
            }
            let plain = click.shortcut.is_none();
            if plain && pushed && !click.secondary {
                continue;
            }
            let direct = matches!(
                (scheme, click.secondary),
                (MouseScheme::Classic, true) | (MouseScheme::LeftSmart, false)
            );
            let pressed = (plain && direct && !aiming)
                .then(|| play.view.pressed_creature())
                .flatten();
            if let Some(standing) = pressed.and_then(|target| play.view.creature_tile(target)) {
                tile = standing;
            }
            if plain && click.secondary && talk && play.view.greet_click(tile, &play.link) {
                continue;
            }
            if play
                .view
                .loot_click(&play.link, tile, click.secondary, click.shortcut, scheme)
            {
                continue;
            }
            if let Some(modifier) = click.shortcut {
                if modifier == Modifier::Control && scheme == MouseScheme::LeftSmart {
                    play.view.open_click(tile, &play.link);
                } else {
                    play.view.modifier_click(tile, &play.link, modifier);
                }
                continue;
            }
            if click.secondary && play.view.gameplay_secondary_click(&play.link) {
                continue;
            }
            if let Some(target) = pressed
                && play.view.click_pressed_creature(target, tile, &play.link)
            {
                continue;
            }
            if direct && play.view.direct_click(tile, &play.link, scheme) {
                continue;
            }
            if click.secondary {
                context = Some(tile);
                break;
            }
            if scheme == MouseScheme::Regular
                && !aiming
                && !play.view.gameplay_input_blocked(&play.link)
                && play.view.npc_click(tile, &play.link)
            {
                continue;
            }
            if let Err(error) = play.view.primary_click(tile, &play.link) {
                let message = format!("Scene input failed: {error}");
                play.link.local_persistence_notice(message.clone());
                self.status = message;
            }
        }
        if let Some(tile) = context {
            self.pointer_context_closed();
            self.request_world_context(tile);
        }
    }

    pub(super) fn request_window(&self, request: WindowRequest) {
        self.controls
            .windows
            .borrow_mut()
            .push((self.generation(), request));
    }
    /// Whether this session asked for it; the request is spent, an older session's too.
    pub fn take_window_request(&self, request: WindowRequest) -> bool {
        let mut asked = false;
        self.controls
            .windows
            .borrow_mut()
            .retain(|(generation, waiting)| {
                let taken = *waiting == request;
                asked |= taken && *generation == self.generation();
                !taken
            });
        asked
    }
    pub(super) fn request_toolbar_map(&mut self) {
        self.controls.satellite = true;
    }
    pub fn request_toolbar_house(&mut self) {
        self.controls.house = Some(self.generation());
    }
    pub fn take_house_request(&mut self) -> bool {
        self.controls.house.take() == Some(self.generation())
    }

    /// True once per Ctrl+Alt+Z that reached the world unblocked and unfocused.
    pub fn take_satellite_request(&mut self) -> bool {
        std::mem::take(&mut self.controls.satellite)
    }

    /// A shared popup may consume the OS release; clear its retained pointer state.
    pub(super) fn pointer_context_closed(&mut self) {
        self.controls.mouse.context_closed();
        self.controls.plain = Default::default();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "controls/parity_tests.rs"]
mod parity_tests;

#[cfg(test)]
#[test]
fn s6fu1_history_coin_market_and_item_catalogue_hotkeys_defer_until_admitted()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        bevy_shell::owner::ActivePlay,
        combat_input::PlayCommand,
        play::{PlayView, play_channel},
    };
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    outbox.begin_exchange_admission();
    owner.play = Some(ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    for code in [11, 65, 12] {
        owner.route_input(
            &[NormalizedInputEvent::Key {
                code: KeyCode::new(code)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control).with(Modifier::Alt),
                repeat: false,
            }],
            false,
        );
    }
    assert!(commands.try_recv().is_err());
    outbox.finish_test_panel_admission();
    for capability in [285, 63, 132] {
        let command = commands.try_recv();
        assert!(
            matches!(command, Ok(PlayCommand::ServerMechanic(command)) if command.capability == capability),
            "missing or out-of-order first read for {capability}"
        );
    }
    Ok(())
}
