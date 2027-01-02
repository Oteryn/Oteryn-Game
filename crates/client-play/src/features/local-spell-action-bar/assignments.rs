//! Persisted heterogeneous slot assignments; every active action uses an existing command path.
use super::super::protocol::{
    bare_parameter, local_speech, send_parameter_cast, send_text_cast, waits_for_chat,
};
use super::item_actions::{item_source, rune_entry};
use crate::combat_input::{BarFallback, PlayCommand};
#[path = "multiaction.rs"]
mod multiaction;
#[path = "readiness.rs"]
mod readiness;
use crate::play::feature_0287_actor_spell_catalog::view::ArchiveBindings;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use multiaction::activate_multi;
pub(in crate::play) use multiaction::{bar_cast_current, open_for_paste};
use oteryn_session::spell_catalog::SpellCatalogEntry;
pub(super) use readiness::{shown_action, waits_for_answer};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU32, time::Instant};

use oteryn_session::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PassiveAbility {
    BattleInstinct,
    Harmony,
    Serene,
    GiftOfLife,
    /// A saved passive that this client does not recognize.
    #[serde(other)]
    Unknown,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellAim {
    Facing,
    Cursor,
    SelfOrigin,
    #[default]
    Target,
}
impl SpellAim {
    /// Dialog order of "Target Options".
    pub const ALL: [Self; 4] = [Self::Target, Self::Facing, Self::Cursor, Self::SelfOrigin];
    pub fn option(self) -> oteryn_client_ui::spell_action_bar::TargetOption {
        use oteryn_client_ui::spell_action_bar::TargetOption;
        match self {
            Self::Target => TargetOption::TowardsTarget,
            Self::Facing => TargetOption::FacingDirection,
            Self::Cursor => TargetOption::TowardsCursor,
            Self::SelfOrigin => TargetOption::SelfOrigin,
        }
    }
}
/// Cardinal direction from the caster to the cursor tile: east/west win ties over north/south.
pub(crate) fn cursor_direction(
    own: (i32, i32),
    cursor: (i32, i32),
) -> Option<oteryn_session::StepDirection> {
    use oteryn_session::StepDirection;
    let (dx, dy) = (cursor.0 - own.0, cursor.1 - own.1);
    if dx == 0 && dy == 0 {
        None
    } else if dx.abs() >= dy.abs() {
        Some(if dx < 0 {
            StepDirection::West
        } else {
            StepDirection::East
        })
    } else {
        Some(if dy < 0 {
            StepDirection::North
        } else {
            StepDirection::South
        })
    }
}
#[cfg(any(test, feature = "test-support"))]
mod cursor_direction_tests {
    use super::*;
    use oteryn_session::StepDirection;
    #[test]
    fn cursor_direction_prefers_east_west_on_ties_and_the_dominant_axis() {
        assert_eq!(
            cursor_direction((10, 10), (12, 12)),
            Some(StepDirection::East)
        );
        assert_eq!(
            cursor_direction((10, 10), (8, 8)),
            Some(StepDirection::West)
        );
        assert_eq!(
            cursor_direction((10, 10), (11, 13)),
            Some(StepDirection::South)
        );
        assert_eq!(
            cursor_direction((10, 10), (9, 6)),
            Some(StepDirection::North)
        );
        assert_eq!(cursor_direction((10, 10), (10, 10)), None);
    }
    #[test]
    fn spell_aim_options_follow_the_dialog_order_and_labels() {
        assert_eq!(
            SpellAim::ALL.map(|aim| aim.option().label()),
            [
                "Cast towards target",
                "Cast in facing direction",
                "Cast towards cursor position",
                "Center on my tile"
            ]
        );
    }
}
/// Highest item upgrade tier an Equip hotkey can be bound to.
pub const MAX_UPGRADE_TIER: u8 = 10;
fn send_by_default() -> bool {
    true
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum BarAction {
    ToggleContainer {
        definition: NonZeroU32,
    },
    Special {
        action: crate::play::SpecialAction,
    },
    /// Live catalog identity, resolved again on every activation.
    Spell {
        name: String,
        words: String,
        #[serde(default)]
        aim: SpellAim,
    },
    Multi {
        actions: Vec<BarAction>,
    },
    Equip {
        definition: NonZeroU32,
        /// Exact upgrade tier on tiered worlds (0 = unforged).
        #[serde(default)]
        upgrade_tier: u8,
    },
    Text {
        text: String,
        /// `true` sends the text at once, `false` inserts it into the chat input.
        #[serde(default = "send_by_default")]
        send_automatically: bool,
    },
    /// A spell with its parameter, as "Assign Spell" saves it: it is always cast, whereas a text
    /// goes to the open chat tab.
    ParameterSpell {
        text: String,
    },
    Use {
        definition: NonZeroU32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub_type: Option<u32>,
        mode: super::item_actions::ItemUseMode,
    },
    Passive {
        ability: PassiveAbility,
    },
}
impl BarAction {
    /// The words that a press says at once.
    pub fn sent_text(&self) -> Option<&str> {
        match self {
            Self::Text {
                text,
                send_automatically: true,
            }
            | Self::ParameterSpell { text } => Some(text),
            _ => None,
        }
    }
    pub fn equip_tier_supported(&self, tiered: bool) -> bool {
        tiered || !matches!(self, Self::Equip { upgrade_tier, .. } if *upgrade_tier != 0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BarActions(pub BTreeMap<usize, BarAction>);
impl BarActions {
    pub fn valid(&self) -> bool {
        self.0.iter().all(|(slot, action)| {
            *slot < oteryn_client_runtime::spell::ACTION_BAR_SLOTS && valid_action(action)
        })
    }
}
fn valid_leaf(action: &BarAction) -> bool {
    match action {
        BarAction::Spell { name, words, .. } => {
            !name.is_empty()
                && name.len() <= 128
                && words.len() <= 128
                && !name.chars().chain(words.chars()).any(char::is_control)
        }
        BarAction::Text { text, .. } | BarAction::ParameterSpell { text } => {
            !text.trim().is_empty() && text.len() <= 1020 && !text.contains('\0')
        }
        BarAction::Equip { upgrade_tier, .. } => *upgrade_tier <= MAX_UPGRADE_TIER,
        BarAction::ToggleContainer { .. }
        | BarAction::Special { .. }
        | BarAction::Multi { .. }
        | BarAction::Passive { .. } => false,
        _ => true,
    }
}
fn valid_action(action: &BarAction) -> bool {
    match action {
        BarAction::Multi { actions } => {
            (1..=3).contains(&actions.len()) && actions.iter().all(valid_leaf)
        }
        BarAction::ToggleContainer { .. }
        | BarAction::Special { .. }
        | BarAction::Passive { .. } => true,
        _ => valid_leaf(action),
    }
}
#[derive(Debug)]
pub(crate) struct ItemCooldownRead {
    pub slot: NonZeroU32,
    /// `None` is the learned spell of a slot without a saved action.
    pub action: Option<BarAction>,
    pub definitions: Vec<u32>,
    pub activate: bool,
    pub ready: bool,
    pub cursor: Option<(
        oteryn_client_runtime::world_interaction::Target,
        oteryn_client_runtime::world_interaction::Selection,
    )>,
    pub cursor_place: CursorPlace,
    /// The chat tab at the press, which takes a text of the action.
    pub tab: Option<oteryn_client_ui::chat::ChannelTab>,
    /// The learned spell of the slot at the press, when `action` is `None`.
    pub spell: Option<NonZeroU32>,
    /// The clicked tile of an armed spell, whose index `slot` then holds.
    pub cast_at: Option<oteryn_session::SpellTargetPosition>,
}
/// What the pointer is on, for the items used at the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorPlace {
    #[default]
    Tile,
    /// The tile of the own character, whom the creatures in view leave out.
    Own,
    /// No tile: a spell can face it, but no item can be used there.
    OffMap,
}
#[derive(Debug, Default)]
pub(crate) struct BarActionsState {
    pub scope: u64,
    pub saved: BarActions,
    gift_status_scope: Option<u64>,
    pub parameters_selected: bool,
    pub self_origin_selected: bool,
    pub parameter_feedback: Option<(String, std::time::Instant)>,
    /// The access list a house spell opened, until the editor takes it.
    pub house_list: Option<crate::play::feature_0049_house::state::SpellList>,
    pub equip_pending: bool,
    pub item_cooldowns_selected: bool,
    pub item_cooldowns: BTreeMap<u32, (std::time::Instant, u64)>,
    pub item_cooldown_read: Option<ItemCooldownRead>,
    /// The presses that wait behind that read, in the order they were given.
    pub deferred_presses: std::collections::VecDeque<ItemCooldownRead>,
    pub item_cooldown_rejected: std::collections::BTreeSet<u32>,
    pub layout: super::layout::BarLayout,
    pub keys: super::hotkeys::ActionKeys,
    pub reserved: Vec<(
        oteryn_input_actions::KeyCode,
        oteryn_input_actions::Modifiers,
    )>,
    pub own_actor: Option<oteryn_session::WorldSpatialEntity>,
    pub cursor: Option<(
        oteryn_client_runtime::world_interaction::Target,
        oteryn_client_runtime::world_interaction::Selection,
    )>,
    pub cursor_place: CursorPlace,
    pub dirty: bool,
    pub edit: u64,
}
impl BarActionsState {
    pub(super) fn edited(&mut self) {
        self.dirty = true;
        self.edit = crate::play::feature_0017_attack::view::next_edit();
    }
}
pub(in crate::play) fn clear_extra(mailbox: &mut Mailbox, slot: usize) {
    if mailbox.bar_actions.saved.0.remove(&slot).is_some() {
        mailbox.bar_actions.edited();
    }
}
impl PlayLink {
    pub fn assign_bar_action(&self, slot: usize, action: BarAction) -> bool {
        set_action(&mut lock(&self.mailbox), slot, action)
    }

    pub fn clear_bar_action(&self, slot: usize) {
        clear_extra(&mut lock(&self.mailbox), slot);
    }
}
// These ordinary position spells also accept self origin when the session has selected
// capability 724.
fn ordinary_position_spell(entry: &SpellCatalogEntry) -> bool {
    entry.rune_item.is_none()
        && [
            "exevo mort ora",
            "exori dir san",
            "exevo tempo mas san",
            "exori dir moe",
            "exori mas amp pug",
        ]
        .iter()
        .any(|words| words.eq_ignore_ascii_case(&entry.words))
}

fn cursor_aim_supported(entry: &SpellCatalogEntry) -> bool {
    // Older sessions omit target_or_direction and use the shipped spell definitions.
    const TARGET_OR_DIRECTION_WORDS: &[&str] =
        include!(concat!(env!("OUT_DIR"), "/spell_target_or_direction.rs"));
    entry.needs_direction == Some(true)
        || entry.target_or_direction.unwrap_or_else(|| {
            entry.rune_item.is_none()
                && TARGET_OR_DIRECTION_WORDS
                    .iter()
                    .any(|words| words.eq_ignore_ascii_case(&entry.words))
        })
}

fn aim_supported(mailbox: &Mailbox, aim: SpellAim, entry: &SpellCatalogEntry) -> bool {
    aim != SpellAim::SelfOrigin
        || (mailbox.bar_actions.self_origin_selected && ordinary_position_spell(entry))
}

pub(in crate::play) fn set_action(mailbox: &mut Mailbox, slot: usize, action: BarAction) -> bool {
    let can_assign = |action: &BarAction| match action {
        BarAction::Equip { definition, .. } => {
            mailbox.hotkey_equip.items.contains(&definition.get())
        }
        BarAction::Spell { name, words, aim } if *aim == SpellAim::SelfOrigin => {
            ArchiveBindings::matching_spell(name, words, mailbox.spell_catalog.catalog.entries())
                .is_some_and(|entry| aim_supported(mailbox, *aim, entry))
        }
        _ => true,
    };
    let assignable = match &action {
        BarAction::Multi { actions } => actions.iter().all(can_assign),
        other => can_assign(other),
    };
    if !assignable {
        return false;
    }
    let mut next = mailbox.bar_actions.saved.clone();
    next.0.insert(slot, action);
    if !next.valid() {
        return false;
    }
    mailbox.bar_actions.saved = next;
    mailbox.bar_actions.edited();
    true
}
fn action_ready(mailbox: &Mailbox, action: &BarAction, preview: bool) -> bool {
    action.equip_tier_supported(mailbox.hotkey_equip.tiered)
        && readiness::action_ready(mailbox, action, preview)
}

pub(in crate::play) fn activate(link: &PlayLink, slot: NonZeroU32) -> bool {
    let (handled, insert) = {
        let mut mailbox = lock(&link.mailbox);
        // Only an insert made by this press opens chat, not an earlier one.
        mailbox.custom_chat_paste = None;
        let handled = activate_shared(&mut mailbox, &link.commands, slot);
        (handled, mailbox.custom_chat_paste.is_some())
    };
    if insert {
        link.open_chat();
    }
    handled
}
pub(in crate::play) fn activate_shared(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    slot: NonZeroU32,
) -> bool {
    activate_inner(mailbox, commands, slot, true)
}
pub(super) fn activate_without_item_read(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    slot: NonZeroU32,
) -> bool {
    activate_inner(mailbox, commands, slot, false)
}
fn activate_inner(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    slot: NonZeroU32,
    read_items: bool,
) -> bool {
    with_notice(mailbox, |mailbox| {
        activate_slot(mailbox, commands, slot, read_items)
    })
}
/// Runs a press. Nothing draws `spell_bar.feedback`: what the press reports goes to the notices.
fn with_notice<T>(mailbox: &mut Mailbox, press: impl FnOnce(&mut Mailbox) -> T) -> T {
    #[cfg(bevy_shell)]
    let before = std::mem::take(&mut mailbox.spell_bar.feedback);
    let handled = press(mailbox);
    #[cfg(bevy_shell)]
    {
        let feedback = mailbox.spell_bar.feedback.clone();
        if feedback.is_empty() {
            mailbox.spell_bar.feedback = before;
        } else {
            mailbox.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                feedback,
            );
        }
    }
    handled
}
fn activate_slot(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    slot: NonZeroU32,
    read_items: bool,
) -> bool {
    let Some(action) = mailbox
        .bar_actions
        .saved
        .0
        .get(&(slot.get() as usize - 1))
        .cloned()
    else {
        return false;
    };
    if mailbox.world_input_blocked() {
        return true;
    }
    if !action.equip_tier_supported(mailbox.hotkey_equip.tiered) {
        mailbox.spell_bar.feedback = tr!("This world does not support exact upgrade tiers.").into();
        return true;
    }
    // Putting a text into the chat input sends nothing, so it keeps no order.
    let inserts = matches!(
        action,
        BarAction::Text {
            send_automatically: false,
            ..
        }
    );
    if read_items
        && !inserts
        && super::item_cooldowns::begin(mailbox, commands, slot, &action, true)
    {
        return true;
    }
    if let BarAction::Multi { actions } = action {
        activate_multi(mailbox, commands, slot.get() as usize - 1, 0, actions);
    } else {
        activate_action(mailbox, commands, action, None);
    }
    true
}

/// Called under the mailbox lock so admission, enqueue and provenance share one scope.
pub(in crate::play) fn refresh_gift_status(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) {
    use oteryn_session::activity_scope::ActivityScope;

    if mailbox.wheel_shutdown
        || mailbox.world_input_blocked()
        || mailbox.server_modal.is_active()
        || mailbox
            .activity_scope
            .as_ref()
            .is_some_and(|snapshot| matches!(snapshot.scope, ActivityScope::Instance { .. }))
    {
        return;
    }
    let panel = &mut mailbox.wheel;
    if panel.retry.is_some()
        || panel.gems.review.is_some()
        || panel.gems.pending.is_some()
        || panel.diagram.pending.is_some()
    {
        return;
    }
    let Some(command) = oteryn_client_ui::wheel_allocation::gift_status_query(panel) else {
        return;
    };
    if commands.send(PlayCommand::Wheel(command)).is_ok() {
        mailbox.bar_actions.gift_status_scope = Some(mailbox.chat.scope);
    } else {
        panel.pending = None;
    }
}

enum GiftStatus {
    Unavailable,
    Unknown,
    Checking,
    Inactive,
    Ready(u8),
    Cooldown { stage: u8, seconds: u64 },
}

fn gift_status_at(mailbox: &Mailbox, now: Instant) -> GiftStatus {
    let panel = &mailbox.wheel;
    if !panel.selected {
        return GiftStatus::Unavailable;
    }
    if mailbox.bar_actions.gift_status_scope != Some(mailbox.chat.scope)
        || mailbox.wheel_shutdown
        || mailbox.logout_pending()
    {
        return GiftStatus::Unknown;
    }
    if panel
        .pending
        .as_ref()
        .is_some_and(|request| request.kind == COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS)
    {
        return GiftStatus::Checking;
    }
    match panel.gift_status {
        Some((0, _)) => GiftStatus::Inactive,
        Some((stage @ 1..=3, seconds)) => {
            let Some(deadline) = panel
                .gift_status_refresh_at
                .filter(|deadline| *deadline > now)
            else {
                return GiftStatus::Unknown;
            };
            if seconds == 0 {
                GiftStatus::Ready(stage)
            } else {
                let remaining = deadline.duration_since(now);
                GiftStatus::Cooldown {
                    stage,
                    seconds: remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0),
                }
            }
        }
        _ => GiftStatus::Unknown,
    }
}

pub(super) fn gift_status_label(mailbox: &Mailbox, compact: bool, numbers: bool) -> String {
    use oteryn_client_ui::localization::tr as translate;

    let name = if compact {
        translate("Gift")
    } else {
        translate("Gift of Life")
    };
    let status: String = match gift_status_at(mailbox, Instant::now()) {
        GiftStatus::Unavailable if compact => tr!("Unavailable").into(),
        GiftStatus::Unavailable => tr!("Unavailable in this session").into(),
        GiftStatus::Unknown if compact => tr!("Unknown").into(),
        GiftStatus::Unknown => format!(
            "{}\n{}",
            tr!("Unknown"),
            translate("Press to refresh status.")
        ),
        GiftStatus::Checking => translate("Checking status…").into(),
        GiftStatus::Inactive => tr!("Inactive").into(),
        GiftStatus::Ready(_) if compact => tr!("Ready").into(),
        GiftStatus::Ready(stage) => {
            translate("Stage {stage} · Ready").replace("{stage}", &stage.to_string())
        }
        GiftStatus::Cooldown { .. }
            if compact && !mailbox.local_preferences.action_bar.cooldowns =>
        {
            return name.into();
        }
        GiftStatus::Cooldown { seconds, .. } if compact && numbers => {
            translate("{seconds} s").replace("{seconds}", &seconds.to_string())
        }
        GiftStatus::Cooldown { .. } if compact => tr!("Cooldown").into(),
        GiftStatus::Cooldown { stage, seconds } => {
            translate("Stage {stage} · Cooldown {seconds} s")
                .replace("{stage}", &stage.to_string())
                .replace("{seconds}", &seconds.to_string())
        }
    };
    format!("{name}\n{status}")
}

fn activate_action(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    action: BarAction,
    fallback: Option<Box<BarFallback>>,
) {
    match action {
        BarAction::Spell { name, words, aim } => {
            if let Some(entry) = ArchiveBindings::matching_spell(
                &name,
                &words,
                mailbox.spell_catalog.catalog.entries(),
            ) && entry.available
                && let Some(index) = NonZeroU32::new(entry.cast_index)
            {
                if !aim_supported(mailbox, aim, entry) {
                    mailbox.spell_bar.feedback =
                        tr!("This spell cannot be centered on your tile.").into();
                    return;
                }
                if aim != SpellAim::SelfOrigin
                    && fallback.is_none()
                    && let Some(parameter) = bare_parameter(mailbox, &entry.words)
                {
                    send_parameter_cast(mailbox, commands, index, parameter);
                    return;
                }
                let command = if aim == SpellAim::Cursor {
                    let Some((_, cursor)) = &mailbox.bar_actions.cursor else {
                        mailbox.spell_bar.feedback =
                            tr!("Cursor is outside the game window or battle list").into();
                        return;
                    };
                    let position = oteryn_session::SpellTargetPosition {
                        x: cursor.position.x,
                        y: cursor.position.y,
                        floor: cursor.position.floor,
                    };
                    if entry.target_or_direction != Some(true) && ordinary_position_spell(entry) {
                        crate::combat_input::CombatCommand::CastAt {
                            spell: index,
                            position,
                        }
                    } else {
                        let Some(actor) = mailbox.bar_actions.own_actor else {
                            return;
                        };
                        let direction = cursor_direction(
                            (actor.position.x, actor.position.y),
                            (position.x, position.y),
                        );
                        if cursor_aim_supported(entry) {
                            crate::combat_input::CombatCommand::CastCursor {
                                spell: index,
                                position,
                                direction,
                            }
                        } else {
                            // Keep the legacy turn-and-cast for other spells and older catalogues.
                            crate::combat_input::CombatCommand::CastFacing {
                                spell: index,
                                direction,
                            }
                        }
                    }
                } else {
                    let Some(command) =
                        oteryn_client_ui::spell_aim_mode::cast_command(aim.option(), index, None)
                    else {
                        return;
                    };
                    command
                };
                let request = match fallback {
                    Some(fallback) => PlayCommand::BarCast(command, fallback),
                    None => PlayCommand::Combat(command),
                };
                let _ = commands.send(request);
            } else {
                mailbox.spell_bar.feedback = tr!("Spell unavailable in the live catalogue").into();
            }
        }
        BarAction::ToggleContainer { definition } => {
            let carried = super::item_actions::carried_items(mailbox);
            let mut matching = carried
                .iter()
                .filter(|item| item.item_definition_ref == definition);
            let open_view = matching.clone().find_map(|item| {
                mailbox
                    .containers
                    .views
                    .as_ref()?
                    .views
                    .iter()
                    .find(|view| view.container_handle == item.handle && view.browse.is_none())
                    .map(|view| view.view_id)
            });
            let intent = if let Some(view) = open_view {
                if !mailbox.containers.activate(view) {
                    return;
                }
                mailbox.containers.close()
            } else {
                matching
                    .next()
                    .and_then(|item| mailbox.containers.open(item.handle, None))
            };
            if let Some(intent) = intent
                && mailbox.send_container_view(commands, intent)
            {
                mailbox.containers.open = true;
            }
        }
        BarAction::Special { action } => {
            action.execute(mailbox, commands);
        }
        BarAction::Multi { .. } => {}
        BarAction::Use {
            definition,
            sub_type,
            mode,
        } => super::item_actions::use_item(mailbox, commands, definition, sub_type, mode),
        BarAction::Equip {
            definition,
            upgrade_tier,
        } => {
            mailbox.hotkey_equip.item_definition = definition.get();
            mailbox.hotkey_equip.upgrade_tier = upgrade_tier;
            let Some(command) =
                oteryn_client_ui::hotkey_equip::control_request(&mut mailbox.hotkey_equip)
            else {
                return;
            };
            let sent = commands.send(PlayCommand::ServerMechanic(command)).is_ok();
            mailbox.bar_actions.equip_pending = sent;
            if !sent {
                mailbox.hotkey_equip.pending = false;
                mailbox.spell_bar.feedback = tr!("Session unavailable").into();
            }
        }
        BarAction::Text {
            text,
            send_automatically: false,
        } => {
            use oteryn_client_ui::chat::ComposerMode;
            mailbox.chat.text.clone_from(&text);
            mailbox.custom_chat_paste = Some(text);
            if mailbox.chat.console.mode == ComposerMode::Off {
                mailbox.chat.console.mode = ComposerMode::Temporary;
            }
        }
        BarAction::Text { text, .. } => {
            send_text_cast(mailbox, commands, text);
        }
        BarAction::ParameterSpell { text } => {
            // Said aloud, whatever chat tab is open: another tab would hand the words to it.
            let tab = mailbox.chat.console.current.take();
            send_text_cast(mailbox, commands, text);
            mailbox.chat.console.current = tab;
        }
        BarAction::Passive {
            ability: PassiveAbility::GiftOfLife,
        } => {
            refresh_gift_status(mailbox, commands);
        }
        BarAction::Passive { .. } => {
            mailbox.spell_bar.feedback = tr!("Passive status: no cast command is sent").into();
        }
    }
}

pub(in crate::play) fn label(mailbox: &Mailbox, action: &BarAction) -> String {
    match action {
        BarAction::ToggleContainer { definition } => format!("Toggle container #{definition}"),
        BarAction::Special { action } => action.label().into(),
        BarAction::Spell { name, .. } => name.clone(),
        BarAction::Multi { actions } => format!("Multiaction ({} actions)", actions.len()),
        BarAction::Use {
            definition,
            sub_type,
            mode,
        } => format!(
            "Use {definition}{}\nVisible: {}",
            if *mode == super::item_actions::ItemUseMode::Use {
                String::new()
            } else {
                format!(" on {}", mode.label())
            },
            super::amount::visible_subtype_count(mailbox, definition.get(), *sub_type)
                .map_or_else(|| "?".into(), |count| count.to_string())
        ),
        BarAction::Equip {
            definition,
            upgrade_tier,
        } => format!(
            "Equip {definition}{}\n{}\nVisible: {}",
            if *upgrade_tier == 0 {
                String::new()
            } else {
                format!(" (tier {upgrade_tier})")
            },
            if mailbox.hotkey_equip.items.contains(&definition.get()) {
                "Carried"
            } else {
                "Unavailable"
            },
            super::amount::visible_count(mailbox, definition.get())
                .map_or_else(|| "?".into(), |count| count.to_string())
        ),
        BarAction::Text {
            text,
            send_automatically,
        } => format!(
            "{}: {text}",
            if *send_automatically { "Say" } else { "Insert" }
        ),
        BarAction::ParameterSpell { text } => format!("Say: {text}"),
        BarAction::Passive { ability } => match ability {
            PassiveAbility::GiftOfLife => gift_status_label(mailbox, false, true),
            PassiveAbility::Unknown => tr!("Unknown").into(),
            PassiveAbility::BattleInstinct => mailbox.battle_instinct_status.snapshot.map_or_else(
                || "Battle Instinct\nUnknown".into(),
                |state| {
                    format!(
                        "Battle Instinct\n{}",
                        if state.active { "Active" } else { "Inactive" }
                    )
                },
            ),
            PassiveAbility::Harmony => mailbox.vitals.map_or_else(
                || "Harmony\nUnknown".into(),
                |vitals| format!("Harmony {}/5", vitals.harmony),
            ),
            PassiveAbility::Serene => mailbox.vitals.map_or_else(
                || "Serene\nUnknown".into(),
                |vitals| {
                    format!(
                        "Serene\n{}",
                        if vitals.serene { "Active" } else { "Inactive" }
                    )
                },
            ),
        },
    }
}

pub(in crate::play) fn slot_label(mailbox: &Mailbox, _slot: usize, action: &BarAction) -> String {
    if let BarAction::Multi { actions } = action {
        return actions
            .iter()
            .enumerate()
            .find_map(|(index, action)| {
                if let BarAction::Use {
                    definition,
                    sub_type,
                    ..
                } = action
                    && item_source(mailbox, *definition, *sub_type).is_some()
                    && rune_entry(mailbox, *definition).is_none()
                    && !mailbox
                        .bar_actions
                        .item_cooldowns
                        .contains_key(&definition.get())
                {
                    return Some(
                        if !mailbox.bar_actions.item_cooldowns_selected
                            || mailbox
                                .bar_actions
                                .item_cooldown_rejected
                                .contains(&definition.get())
                        {
                            "Item cooldown data unavailable"
                        } else {
                            "Checking item cooldowns"
                        }
                        .into(),
                    );
                }
                action_ready(mailbox, action, true).then(|| {
                    format!(
                        "Next {}/{}: {}",
                        index + 1,
                        actions.len(),
                        label(mailbox, action)
                    )
                })
            })
            .unwrap_or_else(|| "Multiaction: cooling down".into());
    }
    label(mailbox, action)
}
