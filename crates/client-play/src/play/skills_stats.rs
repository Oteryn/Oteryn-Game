//! Live Skills details from the existing character, inventory and boost observations.
use super::*;
use oteryn_client_runtime::cyclopedia_character::{
    CharacterTab,
    combat::{CombatStat, CombatStatUnit, CombatStats},
};
pub const GROUPS: [(CharacterTab, &str); 3] = [
    (CharacterTab::Offence, "Offence"),
    (CharacterTab::Defence, "Defence"),
    (CharacterTab::Misc, "Misc"),
];

/// One line of a combat group.
// Only the bevy shell draws the lines.
#[cfg_attr(not(bevy_shell), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CombatLine {
    pub label: &'static str,
    pub value: String,
    /// The value lowers the damage taken of one element.
    pub resistance: bool,
    pub negative: bool,
    pub hint: &'static str,
}

const FLAT: &str = "This flat bonus is the main source of your character's power, added to most of the damage and healing values you cause.";
const ATTACK: &str = "This is your character's basic attack power whenever you enter a fight with a weapon or your fists. It does not apply to any spells you cast.";
const CRITICAL: &str = "Critical Hits deal more damage than normal attacks. They have a chance to be triggered during combat, inflicting additional damage beyond the standard amount.";
const LIFE_LEECH: &str = "You get this part of the damage dealt as hit points.";
const MANA_LEECH: &str = "You get this part of the damage dealt as mana.";
const ONSLAUGHT: &str =
    "The chance to trigger Onslaught, granting you 60% increased damage for all attacks.";
const DEFENCE: &str = "This is your protection against all physical attacks. Your defence value protects you only from hits of two creatures in a single round.";
const ARMOR: &str = "This shows how well your armor protects you from all physical attacks.";
const MANTRA: &str = "Mantra is a special bonus stat granted by certain monk equipment. It improves your monk-specific abilities and combat effectiveness.";
const MITIGATION: &str = "Mitigation reduces most of the damage you take and varies based on your shielding skill, equipped weapon, chosen combat tactics and any mitigation multipliers acquired in your Wheel of Destiny.";
const DODGE: &str =
    "When attacked, this is the chance to trigger Dodge, which will fully mitigate the damage.";
const MOMENTUM: &str = "During combat, this is the chance to trigger Momentum, which reduces all spell cooldowns by 2 seconds.";
const TRANSCENDENCE: &str = "During combat, this is the chance to trigger Transcendence, which transforms your character into a vocation-specific avatar for 7 seconds.";
const AMPLIFICATION: &str = "Effects of tiered items are amplified by this value.";

/// The rows of modules/game_skills/skills.otui in their order, with the tooltips of skills.lua.
const LINES: [(CombatStat, &str, &str); 26] = [
    (CombatStat::FlatDamageHealing, "Damage/Healing", FLAT),
    (CombatStat::AttackTotal, "Attack Value", ATTACK),
    (CombatStat::ConvertedDamage, "Converted Damage", ""),
    (CombatStat::ConvertedElement, "Converted Element", ""),
    (CombatStat::LifeLeech, "Life Leech", LIFE_LEECH),
    (CombatStat::ManaLeech, "Mana Leech", MANA_LEECH),
    (CombatStat::CriticalChance, "Critical Chance", CRITICAL),
    (CombatStat::CriticalDamage, "Critical Damage", CRITICAL),
    (CombatStat::Onslaught, "Onslaught", ONSLAUGHT),
    (CombatStat::AbsorbPhysical, "Physical", ""),
    (CombatStat::AbsorbFire, "Fire", ""),
    (CombatStat::AbsorbEarth, "Earth", ""),
    (CombatStat::AbsorbEnergy, "Energy", ""),
    (CombatStat::AbsorbIce, "Ice", ""),
    (CombatStat::AbsorbHoly, "Holy", ""),
    (CombatStat::AbsorbDeath, "Death", ""),
    (CombatStat::DefenceTotal, "Defence Value", DEFENCE),
    (CombatStat::Armor, "Armor Value", ARMOR),
    (CombatStat::Mantra, "Mantra Value", MANTRA),
    (CombatStat::Mitigation, "Mitigation", MITIGATION),
    (CombatStat::Dodge, "Dodge", DODGE),
    (CombatStat::PhysicalReflection, "Damage Reflection", ""),
    (CombatStat::Momentum, "Momentum", MOMENTUM),
    (CombatStat::Transcendence, "Transcendence", TRANSCENDENCE),
    (CombatStat::Amplification, "Amplification", AMPLIFICATION),
    (CombatStat::Cleave, "Cleave", ""),
];

/// `setSkillValueWithTooltips` of skills.lua: a zero has no row, a percentage has at most two
/// decimals and a positive one a plus sign.
fn combat_lines(stats: &CombatStats) -> Vec<CombatLine> {
    let keys = CombatStat::for_tab(stats.tab());
    LINES
        .iter()
        .filter(|(key, ..)| keys.contains(key))
        .filter_map(|&(key, label, hint)| {
            let raw = stats.get(key)?;
            let value = if key == CombatStat::ConvertedElement {
                stats
                    .get(CombatStat::ConvertedDamage)
                    .filter(|part| *part != 0)?;
                element_name(raw)?.to_owned()
            } else if key.unit() == CombatStatUnit::PartsPerMillion {
                let hundredths = raw.div_euclid(100);
                if hundredths == 0 {
                    return None;
                }
                let sign = if raw > 0 { "+ " } else { "" };
                format!("{sign}{}%", hundredths as f64 / 100.)
            } else if raw == 0 {
                return None;
            } else if key == CombatStat::AttackTotal
                && let Some(element) = stats.get(CombatStat::AttackElement).and_then(element_name)
            {
                format!("{raw} {element}")
            } else {
                raw.to_string()
            };
            Some(CombatLine {
                label,
                value,
                resistance: is_resistance(key),
                negative: raw < 0,
                hint,
            })
        })
        .collect()
}

/// The server's `element_id`.
fn element_name(id: i64) -> Option<&'static str> {
    Some(match id {
        0 => tr!("Physical"),
        1 => tr!("Fire"),
        2 => tr!("Earth"),
        3 => tr!("Energy"),
        4 => tr!("Ice"),
        5 => tr!("Holy"),
        6 => tr!("Death"),
        _ => return None,
    })
}

#[test]
fn the_attack_names_its_element_and_the_converted_one() -> Result<(), Box<dyn std::error::Error>> {
    let mut stats = CombatStats::new(CharacterTab::Offence, 1, 1, 1).map_err(|_| "stats")?;
    let lines = |stats: &CombatStats| -> Vec<_> {
        combat_lines(stats)
            .into_iter()
            .map(|line| (line.label, line.value))
            .collect()
    };
    for (key, value) in [
        (CombatStat::AttackTotal, 50),
        (CombatStat::AttackElement, 0),
        (CombatStat::ConvertedElement, 1),
        (CombatStat::ConvertedDamage, 0),
    ] {
        stats.set(key, value).map_err(|_| "stat")?;
    }
    assert_eq!(lines(&stats), [("Attack Value", "50 Physical".to_owned())]);
    stats
        .set(CombatStat::ConvertedDamage, 200_000)
        .map_err(|_| "converted")?;
    assert_eq!(
        lines(&stats),
        [
            ("Attack Value", "50 Physical".to_owned()),
            ("Converted Damage", "+ 20%".to_owned()),
            ("Converted Element", "Fire".to_owned()),
        ]
    );
    Ok(())
}

fn is_resistance(key: CombatStat) -> bool {
    matches!(
        key,
        CombatStat::AbsorbPhysical
            | CombatStat::AbsorbFire
            | CombatStat::AbsorbEarth
            | CombatStat::AbsorbEnergy
            | CombatStat::AbsorbIce
            | CombatStat::AbsorbHoly
            | CombatStat::AbsorbDeath
    )
}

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

    pub fn skills_combat_result(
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
            state.combat[index] = Some(combat_lines(&stats));
        }
    }
}
#[cfg(bevy_shell)]
impl PlayLink {
    pub fn skills_group(&self, index: usize, refresh: bool) -> Option<Vec<CombatLine>> {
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
    /// Whether the number of a resource row is an alert, in the order of
    /// `skill_resource_values`: hit points and mana below 30 %, capacity at 20 % or less
    /// (`checkAlert` and `onFreeCapacityChange` of skills.lua). OTClient has no food alert for
    /// clients that show the character's appearance at login.
    /// The free and the whole capacity in ounces.
    pub fn capacity_ounces(&self) -> Option<(u64, u64)> {
        let cap = lock(&self.mailbox).inventory.capacity?;
        Some((u64::from(cap.free) / 100, u64::from(cap.capacity) / 100))
    }
    pub fn skill_resource_alerts(&self) -> [bool; 9] {
        let m = lock(&self.mailbox);
        let low = |value: u32, max: u32, limit: u64| {
            max > 0 && u64::from(value) * 100 / u64::from(max) < limit
        };
        let mut alerts = [false; 9];
        if let Some(vitals) = m.vitals {
            alerts[2] = low(vitals.health, vitals.max_health, 30);
            alerts[3] = low(vitals.mana, vitals.max_mana, 30);
        }
        alerts[5] = m.inventory.capacity.is_some_and(|cap| {
            cap.free == 0 || u64::from(cap.free) * 100 <= u64::from(cap.capacity) * 20
        });
        alerts
    }
    pub fn weapon_filter_character(&self) -> (Option<u32>, Option<&'static str>) {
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
    pub fn skills_xp_details(&self, level: u32) -> String {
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
        let stamina = own_stamina(&m);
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
fn own_stamina(m: &Mailbox) -> Option<u16> {
    m.hud_resource.stamina.or_else(|| {
        m.cyclopedia_character
            .general
            .filter(|_| m.cyclopedia_character.target.is_none())
            .map(|g| g.stamina_minutes)
    })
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
    /// The percent of experience the server gives at the own stamina, once both are known.
    pub fn own_stamina_rate(&self) -> Option<u32> {
        let m = lock(&self.mailbox);
        stamina_rate(&m, own_stamina(&m))
    }
    /// The offline training time left to the own character, in minutes.
    pub fn offline_training_minutes(&self) -> Option<u16> {
        let m = lock(&self.mailbox);
        m.hud_resource.offline_training.or_else(|| {
            m.cyclopedia_character
                .general
                .filter(|_| m.cyclopedia_character.target.is_none())
                .map(|stats| stats.offline_training_minutes)
        })
    }
    /// A single mailbox observation for the nine supplementary skill rows.
    /// The XP rate is in hundredths of a percent, food in ms and stamina in minutes.
    pub fn skill_resource_values(&self) -> [Option<i64>; 9] {
        let m = lock(&self.mailbox);
        let stamina = own_stamina(&m);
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
