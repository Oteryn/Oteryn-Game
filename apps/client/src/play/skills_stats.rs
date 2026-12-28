//! Live Skills details from the existing character, inventory and boost observations.
use super::*;
use oteryn_client_runtime::cyclopedia_character::{CharacterTab, combat::CombatStats};
pub(crate) const GROUPS: [(CharacterTab, &str); 3] = [
    (CharacterTab::Offence, "Offence"),
    (CharacterTab::Defence, "Defence"),
    (CharacterTab::Misc, "Misc"),
];

fn combat_command(tab: CharacterTab) -> oteryn_client_runtime::raw_feature::FeatureCommand {
    let mut command = stamina_command();
    command.payload[0] = tab as u8;
    command
}
impl Outbox {
    pub(in crate::play) async fn hud_character_query<S: crate::play::Stepper>(
        &self,
        session: &mut S,
        command: PlayCommand,
    ) -> Result<(), oteryn_session::SessionError> {
        if let PlayCommand::SkillsCombat(tab) = command {
            let result = session.feature(&combat_command(tab)).await?;
            self.skills_combat_result(tab, &result);
        } else if let PlayCommand::HudStamina(request_id) = command
            && let Some(format) = self.hud_stamina_reply_format(request_id)
        {
            let result = session.feature(&stamina_command()).await?;
            self.hud_stamina_result(request_id, format, &result);
        }
        Ok(())
    }

    pub(crate) fn skills_combat_result(
        &self,
        tab: CharacterTab,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        let Some(index) = GROUPS.iter().position(|(t, _)| *t == tab) else {
            return;
        };
        let state = &mut mailbox.hud_resource;
        if !std::mem::take(&mut state.combat_pending[index]) {
            return;
        }
        state.combat[index] = None;
        if matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        ) && let Ok(stats) = CombatStats::decode(&result.payload)
            && stats.tab() == tab
        {
            let panel = oteryn_client_ui::cyclopedia_character::CyclopediaCharacterPanel {
                tab,
                combat: Some(stats),
                ..Default::default()
            };
            state.combat[index] = Some(
                oteryn_client_ui::cyclopedia_character::combat_rows(&panel)
                    .into_iter()
                    .map(|row| format!("{}: {}", row.label, row.value))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
    }
}
#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn skills_group(&self, index: usize, refresh: bool) -> Option<String> {
        let (tab, _) = *GROUPS.get(index)?;
        let mut m = lock(&self.mailbox);
        if !m.cyclopedia_character.selected {
            return None;
        }
        let state = &mut m.hud_resource;
        if refresh && !state.combat_pending[index] {
            state.combat_pending[index] =
                self.commands.send(PlayCommand::SkillsCombat(tab)).is_ok();
        }
        state.combat[index].clone()
    }
    pub(crate) fn weapon_filter_character(&self) -> (Option<u32>, Option<&'static str>) {
        let m = lock(&self.mailbox);
        (
            m.skill_progress
                .complete
                .as_ref()
                .map(|v| v.level)
                .or(m.hud_resource.level),
            m.cyclopedia_character
                .vocation_id
                .or(m.hud_resource.vocation)
                .and_then(oteryn_client_ui::cyclopedia_character::vocation_title),
        )
    }
    pub(crate) fn skills_xp_details(&self, level: u32) -> String {
        let m = lock(&self.mailbox);
        let low = 1200 - 25 * (level.clamp(2, 50) - 2);
        let mut text = format!(
            "Base XP rate: 100%\nLow-level bonus: {:.2}%",
            f64::from(low) / 12.
        );
        let potions = &m.potion_durations;
        let boosts = potions
            .snapshot
            .as_ref()
            .zip(potions.received_at)
            .map(|(snapshot, at)| {
                let elapsed = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
                let lines =
                    oteryn_client_ui::daily_boost::xp_boost_lines(&snapshot.active, elapsed);
                if !lines.is_empty() {
                    text.push('\n');
                    text.push_str(lines.trim_end());
                }
                snapshot
                    .active
                    .iter()
                    .filter(|p| matches!(p.source, 3 | 4) && p.remaining_ms > elapsed)
                    .map(|p| u32::from(p.percent))
                    .sum::<u32>()
            });
        let stamina = m.hud_resource.stamina.or_else(|| {
            m.cyclopedia_character
                .general
                .filter(|_| m.cyclopedia_character.target.is_none())
                .map(|g| g.stamina_minutes)
        });
        let multiplier = stamina_rate(&m, stamina);
        if let Some(rate) = multiplier {
            text.push_str(&format!("\nStamina rate: {rate}%"));
            if let Some(boost) = boosts {
                text.push_str(&format!(
                    "\nXP gain rate: {:.2}%",
                    (100. + f64::from(low) / 12. + f64::from(boost)) * f64::from(rate) / 100.
                ));
            }
        }
        if let Some(cap) = m.inventory.capacity {
            text.push_str(&format!(
                "\nCapacity: {:.2} / {:.2} oz",
                f64::from(cap.free) / 100.,
                f64::from(cap.capacity) / 100.
            ));
        }
        text
    }
}

#[cfg(bevy_shell)]
fn stamina_rate(m: &Mailbox, stamina: Option<u16>) -> Option<u32> {
    stamina.and_then(|minutes| match minutes {
        0 => Some(0),
        1..=840 => Some(50),
        841..=2340 => Some(100),
        _ => m
            .premium_game
            .view
            .current_premium()
            .map(|p| if p { 150 } else { 100 }),
    })
}

#[cfg(bevy_shell)]
impl PlayLink {
    /// A single mailbox observation for the nine supplementary skill rows.
    /// The XP rate is in hundredths of a percent, food in ms and stamina in minutes.
    pub(crate) fn skill_resource_values(&self) -> [Option<i64>; 9] {
        let m = lock(&self.mailbox);
        let stamina = m.hud_resource.stamina.or_else(|| {
            m.cyclopedia_character
                .general
                .filter(|_| m.cyclopedia_character.target.is_none())
                .map(|g| g.stamina_minutes)
        });
        let vitals = m.vitals;
        let level = m
            .skill_progress
            .complete
            .as_ref()
            .map(|full| full.level)
            .or(m.hud_resource.level);
        let potions = &m.potion_durations;
        let boost = potions
            .snapshot
            .as_ref()
            .zip(potions.received_at)
            .filter(|_| potions.error.is_none())
            .map(|(snapshot, at)| {
                let elapsed = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
                snapshot
                    .active
                    .iter()
                    .filter(|p| matches!(p.source, 3 | 4) && p.remaining_ms > elapsed)
                    .map(|p| u32::from(p.percent))
                    .sum::<u32>()
            });
        let xp = level
            .zip(boost)
            .zip(stamina_rate(&m, stamina))
            .map(|((level, bonus), rate)| {
                let low = 1200 - 25 * (level.clamp(2, 50) - 2);
                ((100. + f64::from(low) / 12. + f64::from(bonus)) * f64::from(rate)).round() as i64
            });
        [
            xp,
            boost.map(i64::from),
            vitals.map(|v| i64::from(v.health)),
            vitals.map(|v| i64::from(v.mana)),
            vitals.map(|v| i64::from(v.soul)),
            m.inventory.capacity.map(|cap| i64::from(cap.free_oz())),
            m.hud_resource.skills_speed.map(i64::from),
            m.rest_status
                .snapshot
                .as_ref()
                .filter(|_| m.rest_status.error.is_none())
                .map(|r| i64::from(r.food_remaining_ms)),
            stamina.map(i64::from),
        ]
    }
}

/// Only called for an accepted, decoded self-statistics reply. The optional
/// vocation byte precedes speed. Never use the currently inspected character.
pub(super) fn confirmed_speed(
    payload: &[u8],
    stats: oteryn_client_runtime::cyclopedia_character::GeneralStats,
    vocation: bool,
) -> Option<u16> {
    use oteryn_client_runtime::cyclopedia_character::{MovementSpeed, TabView};
    let prefix = TabView::GeneralStats(stats).encode().ok()?.len() + usize::from(vocation);
    MovementSpeed::decode_suffix(payload.get(prefix..)?)
        .ok()
        .flatten()
        .map(|speed| speed.current)
}

#[test]
fn skills_speed_requires_the_confirmed_current_value() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, MovementSpeed, TabView};
    let stats = GeneralStats::default();
    for vocation in [true, false] {
        let mut bytes = TabView::GeneralStats(stats)
            .encode()
            .map_err(|_| "encoded statistics")?;
        if vocation {
            bytes.push(4);
        }
        let mut missing = bytes.clone();
        MovementSpeed::encode_suffix(None, &mut missing);
        assert_eq!(confirmed_speed(&missing, stats, vocation), None);
        MovementSpeed::encode_suffix(
            Some(MovementSpeed {
                current: 266,
                base: 110,
            }),
            &mut bytes,
        );
        assert_eq!(confirmed_speed(&bytes, stats, vocation), Some(266));
        bytes.pop();
        assert_eq!(confirmed_speed(&bytes, stats, vocation), None);
    }
    Ok(())
}
