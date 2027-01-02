//! Gameplay toolbar: the button registry and what each button opens.
use super::{Control, ShellToolbar};
use crate::bevy_shell::owner::HostOwner;
use bevy::prelude::*;
pub mod closing;
#[cfg(feature = "live-ui")]
pub mod editor;
pub mod forms;
pub mod grid;
pub mod live;
mod manager;
mod shortcuts;
pub mod widget_styles;
pub(super) use closing::close_behind_dimmed;
pub use manager::Manager;
pub use manager::project_manager;

// Label text doubles as the button caption; entries are ordered by label.
pub(super) const TOOLBAR: &[(&str, Control)] = &[
    ("Achievements", Control::Shortcut("achievements")),
    ("Action Bars", Control::Shortcut("bars")),
    ("Analysers", Control::Analysers),
    ("Animus Mastery", Control::Shortcut("animus")),
    ("Arenas", Control::Shortcut("arenas")),
    ("Battle", Control::Panel("battle")),
    ("Battle Instinct", Control::Shortcut("battle_instinct")),
    ("Bestiary", Control::Panel("bestiary")),
    ("Bestiary Tracker", Control::Shortcut("bestiary_tracker")),
    ("Boss Cooldowns", Control::Shortcut("boss_cooldowns")),
    ("Boss Rewards", Control::Shortcut("boss_rewards")),
    ("Bosstiary", Control::Panel("bosstiary")),
    ("Bosstiary Tracker", Control::Shortcut("bosstiary_tracker")),
    ("Cast Chat", Control::Shortcut("cast_chat")),
    ("Cast Settings", Control::Shortcut("cast_control")),
    ("Change Channel", Control::ChangeChannel),
    ("Character Effects", Control::Shortcut("character_effects")),
    ("Character Information", Control::Shortcut("character_info")),
    ("Chat", Control::Panel("chat")),
    ("Compendium", Control::Notices),
    ("Conditions", Control::Shortcut("conditions")),
    ("Cyclopedia", Control::Shortcut("cyclopedia")),
    ("Cyclopedia Map", Control::CyclopediaMap),
    ("Daily Boost", Control::Shortcut("daily_boost")),
    ("Daily Rewards", Control::Shortcut("rewards")),
    ("Depot", Control::Depot),
    ("Exiva Lists", Control::Shortcut("exiva")),
    ("Forge", Control::Shortcut("forge")),
    ("Guild", Control::Shortcut("guild")),
    ("Guild Bank", Control::Shortcut("guild_bank")),
    ("Guild Wars", Control::Shortcut("guild_wars")),
    ("Guildhall", Control::Shortcut("guildhall")),
    ("Highscores", Control::Shortcut("highscores")),
    ("Hireling", Control::Shortcut("hireling")),
    ("House Move-Out", Control::Shortcut("house_move_out")),
    ("House Podium", Control::Shortcut("house_podium")),
    ("House Transfer", Control::Shortcut("house_transfer")),
    ("Houses", Control::Shortcut("houses")),
    ("Imbuing", Control::Shortcut("imbuing")),
    ("Inspection", Control::Inspection),
    ("Inventory", Control::Panel("inventory")),
    ("Item Hotkeys", Control::Shortcut("item_hotkeys")),
    ("Loot Containers", Control::Loot),
    ("Map Overview", Control::Shortcut("map")),
    ("Market", Control::Market),
    ("Minimap", Control::Panel("minimap")),
    ("NPC Trade", Control::Shortcut("npc")),
    ("Options", Control::Options),
    ("Outfit", Control::Shortcut("outfit")),
    ("Outfit Memorial", Control::Shortcut("memorial")),
    ("Party", Control::Party),
    ("Party Effects", Control::Shortcut("party_effects")),
    ("Potion Durations", Control::Shortcut("potions")),
    ("Premium", Control::Shortcut("premium")),
    ("Prey", Control::Shortcut("prey")),
    ("Private Channels", Control::Shortcut("private")),
    ("Quest Log", Control::Quests),
    ("Raid Schedule", Control::Shortcut("raids")),
    ("Report Bug", Control::Shortcut("bug")),
    ("Report Player", Control::Shortcut("report")),
    ("Rest Status", Control::Shortcut("rest")),
    ("Rule Violation Record", Control::Shortcut("sanctions")),
    ("Skills", Control::Skills),
    ("Social", Control::Social),
    ("Spellbook", Control::Spells),
    ("Stash", Control::Shortcut("stash")),
    ("Store", Control::Shortcut("store")),
    ("Store Inbox", Control::StoreInbox),
    ("Task Board", Control::Shortcut("tasks")),
    ("Unjustified Points", Control::UnjustifiedPoints),
    ("VIP", Control::Panel("vip")),
    ("Weapon Proficiency", Control::Shortcut("proficiency")),
    ("Welcome Back", Control::Shortcut("returner")),
    ("Wheel", Control::Shortcut("wheel")),
    ("World Events", Control::Shortcut("world_events")),
];
pub fn open_toolbar(owner: &mut HostOwner, control: Control) -> bool {
    // The windows of the game open beside the options; only another owner dialog waits for them.
    if owner.input_locked()
        || owner.modal_active() && matches!(control, Control::Options | Control::ChangeChannel)
    {
        return false;
    }
    match control {
        Control::Options => owner.open_graphics(),
        Control::ChangeChannel => owner.request_channel_switch(),
        Control::Shortcut(id) => {
            if !shortcuts::open(owner, id) {
                return false;
            }
        }
        Control::Depot => {
            if let Some(play) = &owner.play {
                play.link.open_depot();
            }
        }
        Control::Market => crate::bevy_shell::game_ui::open_market(owner),
        Control::Party => crate::bevy_shell::game_ui::open_party(owner),
        Control::Quests => crate::bevy_shell::game_ui::open_quests(owner),
        Control::UnjustifiedPoints => crate::bevy_shell::game_ui::open_unjustified_points(owner),
        Control::Spells => crate::bevy_shell::game_ui::open_spells(owner),
        Control::Panel("bestiary") => {
            if let Some(play) = &owner.play {
                play.link.charm_progression_open();
            }
        }
        Control::Panel(id) => {
            if let Some(play) = &owner.play {
                let mut preferences = owner.settings.preferences.clone();
                let visible =
                    preferences.panel_visible(id) || id == "vip" && play.link.vip_is_open();
                if visible {
                    preferences.visible_panels.retain(|panel| panel != id);
                } else {
                    preferences.visible_panels.push(id.into());
                }
                owner.settings.apply(preferences);
                if id == "bosstiary" {
                    owner.boss_tab = Default::default();
                    owner.boss_slots_due = false;
                }
                if id == "bosstiary" && !visible {
                    play.link.boss_encounter_request(
                        oteryn_client_ui::boss_encounter::Intent::Catalogue,
                    );
                }
                if id == "vip" {
                    if visible {
                        play.link.vip_close();
                    } else {
                        play.link.vip_open();
                    }
                }
            }
        }
        Control::CyclopediaMap => {
            if let Some(play) = &owner.play {
                play.link.cyclopedia_atlas_open();
            }
        }
        Control::Analysers => {
            if let Some(play) = &owner.play {
                play.link.analyser_open();
            }
        }
        Control::Inspection => {
            if let Some(play) = &owner.play {
                play.link.inspection_set_open(true);
            }
        }
        Control::Social => {
            if let Some(play) = &owner.play {
                play.link.team_finder_open();
            }
        }
        Control::Loot => {
            if let Some(play) = &owner.play {
                play.link.discovery_open(98);
            }
        }
        Control::Notices => {
            if let Some(play) = &owner.play {
                play.link.notices_set_open(true);
            }
        }
        Control::StoreInbox => {
            if let Some(play) = &owner.play {
                play.link.store_inbox_set_open(true);
            }
        }
        Control::Skills => {
            if let Some(play) = &owner.play {
                play.link.skills_widget_request();
            }
        }
        _ => return false,
    }
    // A toolbar action can open a window before the next WindowStack projection.
    if !matches!(control, Control::Market)
        && let Some(play) = &owner.play
    {
        play.link.market_cancel_open_book();
    }
    true
}

/// Keep admission controls outside the in-game HUD once play is installed.
// One disjoint query changes the toolbar, status and admission button nodes together.
#[allow(clippy::type_complexity)]
pub fn project_toolbar(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    regions: Query<Entity, With<crate::bevy_shell::game_ui::ToolbarRegion>>,
    children: Query<&Children>,
    mut nodes: Query<
        (
            Entity,
            &mut Node,
            Has<ShellToolbar>,
            Option<&Control>,
            Option<&ChildOf>,
        ),
        Or<(With<ShellToolbar>, With<Control>)>,
    >,
) {
    let playing = owner.play.is_some();
    let mut ordered = Vec::new();
    for (entity, mut node, toolbar, control, parent) in &mut nodes {
        if toolbar {
            if playing {
                if let Ok(region) = regions.single() {
                    if parent.is_none_or(|parent| parent.parent() != region) {
                        commands.entity(entity).insert(ChildOf(region));
                    }
                    if node.position_type == PositionType::Relative
                        && node.width == percent(100.)
                        && node.max_width == percent(100.)
                        && node.overflow == Overflow::clip()
                        && [node.top, node.bottom, node.left, node.right] == [Val::Auto; 4]
                    {
                        continue;
                    }
                    node.position_type = PositionType::Relative;
                    node.width = percent(100.);
                    node.max_width = percent(100.);
                    node.overflow = Overflow::clip();
                    node.top = Val::Auto;
                    node.bottom = Val::Auto;
                    node.left = Val::Auto;
                    node.right = Val::Auto;
                }
            } else {
                if parent.is_some() {
                    commands.entity(entity).remove::<ChildOf>();
                }
                if node.position_type == PositionType::Absolute
                    && node.width == Val::Auto
                    && node.max_width == Val::Auto
                    && [node.top, node.left, node.right] == [px(8.); 3]
                    && node.bottom == Val::Auto
                {
                    continue;
                }
                node.position_type = PositionType::Absolute;
                node.width = Val::Auto;
                node.max_width = Val::Auto;
                node.top = px(8.);
                node.bottom = Val::Auto;
                node.left = px(8.);
                node.right = px(8.);
            }
        } else if matches!(
            control,
            Some(control) if matches!(control, Control::ManageButtons) || TOOLBAR.iter().any(|entry| entry.1.id() == control.id())
        ) {
            if let (Some(control), Some(parent)) = (control, parent) {
                let rank = owner
                    .settings
                    .preferences
                    .toolbar_order
                    .as_ref()
                    .map_or_else(
                        || {
                            TOOLBAR
                                .iter()
                                .position(|entry| entry.1.id() == control.id())
                        },
                        |ids| ids.iter().position(|id| id == control.id()),
                    )
                    .unwrap_or(usize::MAX);
                ordered.push((rank, entity, parent.parent()));
            }
            // While playing, the sidebar control buttons replace the text buttons.
            let display = if !playing && matches!(control, Some(Control::Options)) {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        } else if matches!(control, Some(Control::Login | Control::CancelLogin)) {
            let display = if playing {
                Display::None
            } else {
                Display::Flex
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    ordered.sort_by_key(|entry| entry.0);
    if let Some((_, _, parent)) = ordered.first().copied()
        && children.get(parent).is_ok_and(|children| {
            !children
                .iter()
                .take(ordered.len())
                .eq(ordered.iter().map(|(_, entity, _)| *entity))
        })
    {
        for (index, (_, entity, _)) in ordered.iter().enumerate() {
            commands.entity(parent).insert_children(index, &[*entity]);
        }
    }
}

#[cfg(test)]
mod bestiary_tests {
    #[test]
    fn bestiary_is_reachable_from_gameplay_toolbar() -> Result<(), Box<dyn std::error::Error>> {
        let control = super::TOOLBAR
            .iter()
            .find(|(label, _)| *label == "Bestiary")
            .map(|(_, control)| *control)
            .ok_or("Bestiary toolbar entry missing")?;
        let mut owner = super::HostOwner::new(None)?;
        let (link, _, _) = crate::play::play_channel();
        let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        owner.phase = crate::bevy_shell::owner::Phase::Playing;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
        assert!(super::open_toolbar(&mut owner, control));
        assert!(
            owner
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .charm_progression_panel()
                .open
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidebar_toolbar_buttons_toggle_the_settings_owner() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut owner = HostOwner::new(None)?;
        let (link, _commands, _outbox) = crate::play::play_channel();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        for id in ["battle", "chat", "inventory", "minimap", "vip"] {
            let mut preferences = owner.settings.preferences.clone();
            if !preferences.panel_visible(id) {
                preferences.visible_panels.push(id.into());
            }
            owner.settings.apply(preferences);
            assert!(open_toolbar(&mut owner, Control::Panel(id)));
            assert!(
                !owner.settings.preferences.panel_visible(id),
                "{id} must close"
            );
            assert!(open_toolbar(&mut owner, Control::Panel(id)));
            assert!(
                owner.settings.preferences.panel_visible(id),
                "{id} must reopen"
            );
        }
        Ok(())
    }
}

pub fn shortcut_label(label: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return label;
    }
    match label {
        "Skills" => "Umiejętności",
        "Battle" => "Lista walki",
        "Spellbook" => "Księga zaklęć",
        "VIP" => "VIP",
        "Lens Help" => "Pomoc kontekstowa",
        "Quest Log" => "Dziennik zadań",
        "Compendium" => "Kompendium",
        "Cyclopedia" => "Cyklopedia",
        "Highscores" => "Ranking",
        "Player Guide" => "Przewodnik gracza",
        "Manage Shortcuts" => "Zarządzaj skrótami",
        "Party" => "Drużyna",
        "Wheel" => "Koło przeznaczenia",
        "Quest Tracker" => "Śledzenie zadań",
        "Quest tracker" => "Śledzenie zadań",
        "Unjustified Points" => "Nieuzasadnione punkty",
        "Prey" => "Zdobycz",
        "Kill Tracker" => "Licznik zabójstw",
        "Daily Rewards" => "Nagrody dzienne",
        "Analysers" => "Analizatory",
        "Bosstiary" => "Katalog bossów",
        "Boss Slots" => "Miejsca na bossów",
        "Bosstiary Tracker" => "Śledzenie bossów",
        "Bestiary Tracker" => "Śledzenie bestiariusza",
        "Imbuement Tracker" => "Nasycenia",
        "Weapon Proficiency" => "Biegłość w broni",
        "Forge" => "Kuźnia",
        "Social" => "Społeczność",
        "Task Board" => "Tablica zadań",
        "Task Tracker" => "Postęp zadań",
        "Prey Widget" => "Postęp zdobyczy",
        "Manage Buttons — changes are saved immediately" => "Skróty — automatyczny zapis zmian",
        "Up" => "W górę",
        "Down" => "W dół",
        "Restore defaults" => "Przywróć domyślne",
        "Close" => "Zamknij",
        "Refresh" => "Odśwież",
        "Open quest journal" => "Otwórz dziennik zadań",
        "Auto-track new quests: On" => "Śledź nowe zadania: tak",
        "Auto-track new quests: Off" => "Śledź nowe zadania: nie",
        "Auto-untrack completed quests: On" => "Ukrywaj ukończone: tak",
        "Auto-untrack completed quests: Off" => "Ukrywaj ukończone: nie",
        "New tracker window" => "Nowe okno śledzenia",
        "Close tracker" => "Zamknij śledzenie",
        "Action Bars" => "Paski akcji",
        "Bestiary" => "Bestiariusz",
        "Change Channel" => "Zmień kanał",
        "Chat" => "Czat",
        "Cyclopedia Map" => "Mapa cyklopedii",
        "Depot" => "Depozyt",
        "Friends" => "Znajomi",
        "Houses" => "Domy",
        "Imbuing" => "Nasycanie",
        "Inspection" => "Oględziny",
        "Inventory" => "Ekwipunek",
        "Loot Containers" => "Pojemniki na łupy",
        "Map Overview" => "Przegląd mapy",
        "Market" => "Rynek",
        "Minimap" => "Minimapa",
        "NPC Trade" => "Handel z NPC",
        "Outfit" => "Strój",
        "Outfit Memorial" => "Pamiątka stroju",
        "Private Channels" => "Prywatne kanały",
        "Report Bug" => "Zgłoś błąd",
        "Report Player" => "Zgłoś gracza",
        "Rule Violation Record" => "Historia naruszeń",
        "Stash" => "Schowek",
        "Store Inbox" => "Skrzynka sklepu",
        "Welcome Back" => "Witaj ponownie",
        _ => forms::polish(label).unwrap_or(label),
    }
}
