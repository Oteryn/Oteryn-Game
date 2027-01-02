//! Read-only HUD observations reuse the admitted condition, rest and character-stat wires.
use super::{
    Outbox, PlayLink, PlayView,
    mailbox::{Mailbox, lock},
};
use crate::combat_input::PlayCommand;
use oteryn_client_ui::cyclopedia_character::TabExtensions;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

#[path = "skills_stats.rs"]
mod skills_stats;
#[cfg(bevy_shell)]
pub use skills_stats::{CombatLine, GROUPS};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceHudOptions {
    pub combo: bool,
    pub values: bool,
    /// The line above the equipment, which the equipment itself and the skills repeat. Older
    /// files have it on under `soul` and `stamina`, from the time it was on by default.
    #[serde(rename = "soul_line")]
    pub soul: bool,
    #[serde(rename = "stamina_line")]
    pub stamina: bool,
    pub conditions: bool,
    pub rest: bool,
    #[serde(rename = "soul", skip_serializing, deserialize_with = "passed_over")]
    #[doc(hidden)]
    pub earlier_soul: (),
    #[serde(rename = "stamina", skip_serializing, deserialize_with = "passed_over")]
    #[doc(hidden)]
    pub earlier_stamina: (),
}
/// Reads any value and keeps nothing of it.
fn passed_over<'de, D: serde::Deserializer<'de>>(from: D) -> Result<(), D::Error> {
    serde::de::IgnoredAny::deserialize(from).map(|_| ())
}
impl Default for ResourceHudOptions {
    fn default() -> Self {
        Self {
            combo: false,
            values: true,
            soul: false,
            stamina: false,
            conditions: true,
            rest: true,
            earlier_soul: (),
            earlier_stamina: (),
        }
    }
}
#[derive(Debug, Default)]
pub(super) struct MailboxState {
    selected: bool,
    pending: Option<StatisticsRequest>,
    replay: Option<bool>,
    joined_refusal: Option<(
        u64,
        oteryn_client_ui::cyclopedia_character::OwnStatisticsRefusal,
    )>,
    stamina: Option<u16>,
    offline_training: Option<u16>,
    skills_speed: Option<u16>,
    pub(crate) level: Option<u32>,
    vocation: Option<u8>,
    combat: [Option<Vec<skills_stats::CombatLine>>; 3],
    combat_pending: [bool; 3],
}
#[derive(Debug)]
struct StatisticsRequest {
    id: u64,
    journal_joined: bool,
}

impl MailboxState {
    pub(super) fn new(selected: bool) -> Self {
        Self {
            selected,
            ..Self::default()
        }
    }

    pub(super) fn for_destination(&self) -> Self {
        Self {
            replay: self
                .pending
                .as_ref()
                .map(|request| request.journal_joined)
                .or(self.replay),
            joined_refusal: self.joined_refusal,
            stamina: self.stamina,
            offline_training: self.offline_training,
            level: self.level,
            vocation: self.vocation,
            ..Self::default()
        }
    }

    pub(super) fn cancel_statistics_request(&mut self) {
        self.pending = None;
        self.replay = None;
        self.joined_refusal = None;
        self.combat_pending = [false; 3];
    }

    /// The read has no answer; a newer read keeps waiting for its own.
    pub(super) fn stamina_dropped(&mut self, id: u64) {
        self.pending.take_if(|request| request.id == id);
    }

    pub(super) fn combat_dropped(
        &mut self,
        tab: oteryn_client_runtime::cyclopedia_character::CharacterTab,
    ) {
        for ((group, _), pending) in skills_stats::GROUPS.iter().zip(&mut self.combat_pending) {
            *pending &= *group != tab;
        }
    }

    pub(super) fn clear_vocation_refusal(&mut self) {
        self.joined_refusal = None;
    }

    pub(super) fn join_vocation_lookup(&mut self) -> bool {
        self.clear_vocation_refusal();
        if let Some(request) = &mut self.pending {
            request.journal_joined = true;
            true
        } else if let Some(joined) = &mut self.replay {
            *joined = true;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct ViewState {
    active: bool,
    refreshed: Option<Instant>,
    stamina_requested: Option<Instant>,
    stamina: Option<u16>,
    conditions: Option<oteryn_client_ui::condition_status::ConditionStatus>,
    rest: Option<oteryn_client_ui::rest_status::RestStatus>,
    taints: Option<oteryn_client_runtime::boss_encounter::Taints>,
    #[cfg(bevy_shell)]
    pub(super) monk: bool,
    /// What is left of the mana shield and its size, the highest amount seen.
    #[cfg(bevy_shell)]
    pub(super) mana_shield: [u32; 2],
}

pub(super) fn stamina_command() -> oteryn_client_runtime::raw_feature::FeatureCommand {
    oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: 199,
        kind: oteryn_session::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        payload: vec![
            oteryn_session::cyclopedia_character::CharacterTab::GeneralStats as u8,
            0,
            0,
            1,
        ],
    }
}
impl PlayLink {
    /// The confirmed Soul War and Rotten Blood taints, read by the HUD and the status bar.
    pub fn boss_taints(&self) -> Option<oteryn_client_runtime::boss_encounter::Taints> {
        let mailbox = lock(&self.mailbox);
        let panel = &mailbox.boss_encounter;
        panel
            .feedback
            .is_none()
            .then(|| panel.snapshot.as_ref().and_then(|snapshot| snapshot.taints))
            .flatten()
    }
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_taints_fixture(&self, taints: oteryn_client_runtime::boss_encounter::Taints) {
        lock(&self.mailbox).boss_encounter.snapshot =
            Some(oteryn_client_runtime::boss_encounter::Snapshot {
                taints: Some(taints),
                ..Default::default()
            });
    }
    #[cfg(bevy_shell)]
    pub fn hud_stamina_minutes(&self) -> Option<u16> {
        let mailbox = lock(&self.mailbox);
        mailbox.hud_resource.stamina.or_else(|| {
            mailbox
                .cyclopedia_character
                .general
                .map(|stats| stats.stamina_minutes)
        })
    }

    #[cfg(bevy_shell)]
    pub fn refresh_skills_character(&self) {
        self.request_hud_stamina();
    }
    #[cfg(bevy_shell)]
    pub fn own_hud_vocation(&self) -> (Option<u8>, bool) {
        let mailbox = lock(&self.mailbox);
        (
            mailbox.hud_resource.vocation,
            mailbox.hud_resource.pending.is_some() || mailbox.hud_resource.replay.is_some(),
        )
    }
    #[cfg(bevy_shell)]
    pub fn own_vocation_status(
        &self,
    ) -> oteryn_client_ui::cyclopedia_character::OwnStatisticsStatus {
        use oteryn_client_ui::cyclopedia_character::OwnStatisticsStatus;
        let mailbox = lock(&self.mailbox);
        let panel = &mailbox.cyclopedia_character;
        if !panel.selected || !panel.extensions.vocation || panel.own_vocation_id.is_some() {
            return OwnStatisticsStatus::Ready;
        }
        if super::feature_0199_cyclopedia_character::input::vocation_queued(&mailbox) {
            OwnStatisticsStatus::Queued
        } else if let Some((request_id, reason)) = mailbox.hud_resource.joined_refusal {
            OwnStatisticsStatus::Refused { request_id, reason }
        } else if mailbox.hud_resource.replay == Some(true)
            || mailbox
                .hud_resource
                .pending
                .as_ref()
                .is_some_and(|request| request.journal_joined)
        {
            OwnStatisticsStatus::Pending
        } else {
            // An unrelated HUD refresh can supersede a refusal without being a Journal lookup.
            panel.own_statistics.status(
                mailbox.hud_resource.pending.is_some() || mailbox.hud_resource.replay.is_some(),
            )
        }
    }

    pub fn request_hud_stamina(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.hud_resource.selected
            || mailbox.hud_resource.pending.is_some()
            || mailbox.hud_resource.replay.is_some()
            || mailbox.scope_pending
            || mailbox.activity_reset_commands
        {
            return false;
        }
        mailbox.cyclopedia_commands = Some(self.commands.downgrade());
        send_stamina(&mut mailbox, &self.commands, false)
    }
}

pub(super) fn replay_stamina(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) {
    if let Some(journal_joined) = mailbox.hud_resource.replay.take()
        && mailbox.hud_resource.selected
    {
        send_stamina(mailbox, commands, journal_joined);
    }
}

fn send_stamina(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    journal_joined: bool,
) -> bool {
    let mut statistics = mailbox.cyclopedia_character.own_statistics;
    let request_id = statistics.begin_request();
    if commands.send(PlayCommand::HudStamina(request_id)).is_err() {
        mailbox.hud_resource.stamina = None;
        mailbox.hud_resource.offline_training = None;
        mailbox.hud_resource.skills_speed = None;
        return false;
    }
    mailbox.cyclopedia_character.own_statistics = statistics;
    mailbox.hud_resource.joined_refusal = None;
    mailbox.hud_resource.pending = Some(StatisticsRequest {
        id: request_id,
        journal_joined,
    });
    true
}

impl Outbox {
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_own_vocation(&self, vocation: u8) {
        lock(&self.0).hud_resource.vocation = Some(vocation);
    }
    pub fn hud_stamina_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        if selected {
            mailbox.hud_resource.selected = true;
        } else {
            mailbox.hud_resource = MailboxState::default();
        }
    }
    // Admission can queue a HUD refresh before all the reply extensions are installed.
    pub fn hud_stamina_reply_format(&self, request_id: u64) -> Option<(TabExtensions, bool)> {
        let mailbox = lock(&self.0);
        mailbox
            .hud_resource
            .pending
            .as_ref()
            .filter(|request| request.id == request_id)?;
        let character = &mailbox.cyclopedia_character;
        Some((character.extensions, character.movement_speed_selected))
    }

    pub fn hud_stamina_result(
        &self,
        request_id: u64,
        (extensions, movement_speed): (TabExtensions, bool),
        result: &oteryn_session::GatedCommandResult,
    ) {
        use oteryn_client_ui::cyclopedia_character::{
            OwnStatisticsRefusal, decode_statistics_reply,
        };
        use oteryn_session::CommandStatus;
        let mut mailbox = lock(&self.0);
        if mailbox
            .hud_resource
            .pending
            .as_ref()
            .is_none_or(|request| request.id != request_id)
        {
            return;
        }
        let Some(request) = mailbox.hud_resource.pending.take() else {
            return;
        };
        let decoded = decode_statistics_reply(result, extensions, movement_speed);
        let vocation = decoded.as_ref().and_then(|(_, vocation)| *vocation);
        if request.journal_joined && vocation.is_none() {
            let reason = match result.status {
                CommandStatus::Rejected => OwnStatisticsRefusal::Rejected,
                CommandStatus::DuplicateOutcomeExpired => OwnStatisticsRefusal::Expired,
                CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                    OwnStatisticsRefusal::InvalidVocation
                }
            };
            mailbox.hud_resource.joined_refusal = Some((request.id, reason));
        } else if decoded.is_some() {
            mailbox.hud_resource.joined_refusal = None;
            mailbox
                .cyclopedia_character
                .confirm_own_statistics(vocation);
        }
        mailbox.hud_resource.vocation = vocation;
        mailbox.hud_resource.level = decoded.as_ref().map(|(stats, _)| stats.level);
        mailbox.hud_resource.skills_speed =
            decoded
                .as_ref()
                .filter(|_| movement_speed)
                .and_then(|(stats, vocation)| {
                    skills_stats::confirmed_speed(&result.payload, *stats, vocation.is_some())
                });
        mailbox.hud_resource.offline_training = decoded
            .as_ref()
            .map(|(stats, _)| stats.offline_training_minutes);
        mailbox.hud_resource.stamina = decoded.map(|(stats, _)| stats.stamina_minutes);
    }
}
impl PlayView {
    pub fn enable_resource_hud(&mut self, active: bool) {
        self.resource_hud.active = active;
    }

    pub(super) fn sync_resource_hud(&mut self, link: &PlayLink) {
        let conditions = link.condition_status_panel();
        let rest = link.rest_status_panel();
        let taints = link.boss_taints();
        let refresh_taints = {
            let mailbox = lock(&link.mailbox);
            let panel = &mailbox.boss_encounter;
            panel.selected
                && !panel.pending
                && !panel.open
                && !panel.cooldowns_open
                && !panel.gallery_open
        };
        self.resource_hud.taints = taints;
        self.resource_hud.conditions = conditions
            .error
            .is_none()
            .then_some(conditions.snapshot)
            .flatten();
        self.resource_hud.rest = rest.error.is_none().then_some(rest.snapshot).flatten();
        self.resource_hud.stamina = lock(&link.mailbox).hud_resource.stamina;
        #[cfg(bevy_shell)]
        {
            let title = link
                .own_hud_vocation()
                .0
                .and_then(oteryn_client_ui::cyclopedia_character::vocation_title);
            self.resource_hud.monk = matches!(title, Some("Monk" | "Exalted Monk"));
            let held = link.actor_live_state().shield_capacity();
            let left = held.map_or(0, |shield| shield.remaining);
            let [_, seen] = self.resource_hud.mana_shield;
            let size = held
                .and_then(|shield| shield.maximum)
                .unwrap_or_else(|| seen.max(left));
            self.resource_hud.mana_shield = [left, if left == 0 { 0 } else { size }];
        }
        if !self.resource_hud.active {
            return;
        }
        let now = Instant::now();
        if self
            .resource_hud
            .refreshed
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(5))
            && link.quiet_read()
        {
            let options = &self.preferences().resource_hud;
            if options.conditions && refresh_taints {
                link.boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::Refresh);
            }
            if options.conditions && conditions.selected && !conditions.pending {
                link.condition_status_request();
            }
            if (options.rest || options.conditions) && rest.selected && !rest.pending {
                link.rest_status_request();
            }
            self.resource_hud.refreshed = Some(now);
        }
        // The skills show the answer too, so it does not wait for the option of the line.
        if self
            .resource_hud
            .stamina_requested
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(30))
            && link.quiet_read()
            && link.request_hud_stamina()
        {
            self.resource_hud.stamina_requested = Some(now);
        }
    }

    #[must_use]
    pub fn resource_status(&self) -> String {
        let options = &self.preferences().resource_hud;
        let mut parts = Vec::new();
        if options.values {
            parts.push(self.vitals.as_ref().map_or_else(
                || "HP —   MP —".into(),
                |v| {
                    format!(
                        "HP {}/{}   MP {}/{}",
                        v.health, v.max_health, v.mana, v.max_mana
                    )
                },
            ));
        }
        if options.soul {
            parts.push(
                self.vitals
                    .as_ref()
                    .map_or_else(|| "Soul: —".into(), |v| format!("◇ Soul: {}", v.soul)),
            );
        }
        if options.stamina {
            parts.push(self.resource_hud.stamina.map_or_else(
                || "◷ Stamina: —".into(),
                |minutes| format!("◷ Stamina: {:02}:{:02}", minutes / 60, minutes % 60),
            ));
        }
        if self.preferences().show_harmony {
            parts.push(self.vitals.as_ref().map_or_else(
                || "Harmony: —".into(),
                |v| format!("Harmony: {}/5", v.harmony),
            ));
        }
        if options.combo {
            parts.push(self.vitals.as_ref().map_or_else(
                || "Combo charges: —".into(),
                |v| format!("Combo charges: {}/5", v.harmony),
            ));
        }
        if self.preferences().show_serene {
            parts.push(self.vitals.as_ref().map_or_else(
                || "Serene: —".into(),
                |v| format!("Serene: {}", if v.serene { "active" } else { "inactive" }),
            ));
        }
        if options.rest {
            parts.push(self.resource_hud.rest.map_or_else(
                || "Rest: —".into(),
                |rest| {
                    format!(
                        "☾ Rest {}   Food: {}   Stamina regen: {}   Soul regen: {}",
                        if rest.inside_resting_area {
                            "active"
                        } else {
                            "inactive"
                        },
                        if rest.food_remaining_ms == -1 {
                            "unlimited".into()
                        } else {
                            format!(
                                "{}s",
                                rest.food_remaining_ms.div_euclid(1000)
                                    + i32::from(rest.food_remaining_ms % 1000 != 0)
                            )
                        },
                        if rest.stamina { "active" } else { "inactive" },
                        if rest.soul { "active" } else { "inactive" }
                    )
                },
            ));
        }
        if options.conditions {
            parts.push(
                self.special_condition_rows(false)
                    .into_iter()
                    .map(|row| row.2)
                    .collect::<Vec<_>>()
                    .join("   "),
            );
        }
        parts.join("   ")
    }
}

impl PlayView {
    #[must_use]
    pub fn hud_conditions_text(&self) -> String {
        let mut parts = Vec::new();
        if self.preferences().resource_hud.conditions {
            parts.push(
                self.special_condition_rows(true)
                    .into_iter()
                    .map(|row| row.2)
                    .collect::<Vec<_>>()
                    .join("   "),
            );
        }
        if self.preferences().resource_hud.rest {
            let panel = oteryn_client_ui::rest_status::RestStatusPanel {
                selected: true,
                snapshot: self.resource_hud.rest,
                ..Default::default()
            };
            parts.push(oteryn_client_ui::rest_status::panel_text(&panel));
        }
        parts.join("\r\n")
    }
    #[must_use]
    pub fn hud_monk_text(&self) -> String {
        let Some(vitals) = &self.vitals else {
            return "Monk resources: —".into();
        };
        let mut parts = Vec::new();
        if self.preferences().show_harmony {
            parts.push(format!("Harmony: {}/5", vitals.harmony));
        }
        if self.preferences().show_serene {
            parts.push(format!(
                "Serene: {}",
                if vitals.serene { "active" } else { "inactive" }
            ));
        }
        if self.preferences().resource_hud.combo {
            parts.push(format!("Combo charges: {}/5", vitals.harmony));
        }
        parts.join("\r\n")
    }
}

impl PlayView {
    /// Only admitted observations reach either display; both use the same saved order.
    pub(crate) fn special_condition_rows(&self, hud: bool) -> Vec<(String, String, String)> {
        use oteryn_client_ui::condition_status::{icon_key, icon_label};
        let preferences = self.preferences();
        if !preferences.resource_hud.conditions
            || !(if hud {
                preferences.conditions_hud_enabled
            } else {
                preferences.conditions_bar_enabled
            })
        {
            return Vec::new();
        }
        let hidden = if hud {
            &preferences.condition_hud_hidden
        } else {
            &preferences.condition_status_hidden
        };
        let mut rows = Vec::new();
        if let Some(status) = &self.resource_hud.conditions {
            for condition in &status.conditions {
                let (glyph, label) = icon_label(condition.icon);
                let duration = if condition.remaining_ms == -1 {
                    "Permanent".into()
                } else {
                    format!(
                        "{}s",
                        condition.remaining_ms / 1000
                            + i64::from(condition.remaining_ms % 1000 != 0)
                    )
                };
                rows.push((
                    icon_key(condition.icon).to_owned(),
                    glyph.to_owned(),
                    format!("{glyph} {label}: {duration}"),
                ));
            }
        }
        if self
            .resource_hud
            .rest
            .is_some_and(|rest| rest.inside_resting_area)
        {
            rows.push(("Resting Area".into(), "☾".into(), "☾ Resting Area".into()));
        }
        if let Some(taints) = self.resource_hud.taints {
            if taints.soul_war > 0 {
                rows.push((
                    "Soul War".into(),
                    format!("S{}", taints.soul_war),
                    format!("Soul War: {} taints", taints.soul_war),
                ));
            }
            if taints.rotten_blood > 0 || taints.rotten_blood_final {
                rows.push((
                    "Rotten Blood".into(),
                    format!("R{}", taints.rotten_blood),
                    format!(
                        "Rotten Blood: {} taints{}",
                        taints.rotten_blood,
                        if taints.rotten_blood_final {
                            " + final"
                        } else {
                            ""
                        }
                    ),
                ));
            }
        }
        rows.retain(|row| !hidden.contains(&row.0));
        let order = preferences.ordered_condition_keys();
        rows.sort_by_key(|row| {
            order
                .iter()
                .position(|key| *key == row.0)
                .unwrap_or(order.len())
        });
        if hud {
            rows.dedup_by(|left, right| left.0 == right.0);
        }
        rows
    }
}
