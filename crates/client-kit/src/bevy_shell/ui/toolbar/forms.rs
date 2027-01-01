//! The buttons of windows that had no way in but a chord.
use crate::play::PlayLink;
use oteryn_input_actions::NormalizedInputEvent;

/// A button: its id, the chord registered for its window, the handler of that chord and the
/// Polish label.
pub type Form = (
    &'static str,
    &'static str,
    fn(&PlayLink, &[NormalizedInputEvent]) -> bool,
    &'static str,
);

pub const FORMS: &[Form] = &[
    (
        "achievements",
        "local-account-achievements-keybindings",
        PlayLink::achievements_input,
        "Osiągnięcia",
    ),
    (
        "animus",
        "0168-animus-mastery-open",
        PlayLink::animus_input,
        "Mistrzostwo Animus",
    ),
    ("arenas", "0170-arena-open", PlayLink::arena_input, "Areny"),
    (
        "battle_instinct",
        "0278-battle-instinct-status-open",
        PlayLink::battle_instinct_status_input,
        "Instynkt bitewny",
    ),
    (
        "boss_cooldowns",
        "0117-boss-encounter-cooldowns-open",
        PlayLink::boss_encounter_input,
        "Czasy odnowienia bossów",
    ),
    (
        "boss_rewards",
        "0224-boss-rewards-open",
        PlayLink::boss_rewards_input,
        "Nagrody z bossów",
    ),
    (
        "cast_chat",
        "0291-cast-chat-open",
        PlayLink::cast_chat_input,
        "Czat transmisji",
    ),
    (
        "cast_control",
        "0290-cast-control-open",
        PlayLink::cast_control_input,
        "Transmisja",
    ),
    (
        "character_effects",
        "0384-mechanics-status-open",
        PlayLink::mechanics_status_input,
        "Efekty postaci",
    ),
    (
        "character_info",
        "0097-character-info-open",
        PlayLink::character_info_input,
        "Informacje o postaci",
    ),
    (
        "conditions",
        "0276-condition-status-open",
        PlayLink::condition_status_input,
        "Stany postaci",
    ),
    (
        "daily_boost",
        "0151-daily-boost-open",
        PlayLink::daily_boost_input,
        "Wzmocnione stwory dnia",
    ),
    (
        "exiva",
        "0147-exiva-settings-open",
        PlayLink::exiva_input,
        "Listy Exiva",
    ),
    ("guild", "0040-guild-open", PlayLink::guild_input, "Gildia"),
    (
        "guild_bank",
        "0055-guild-bank-open",
        PlayLink::guild_bank_input,
        "Bank gildii",
    ),
    (
        "guild_wars",
        "0103-guild-war-open",
        PlayLink::guild_war_input,
        "Wojny gildii",
    ),
    (
        "guildhall",
        "0099-guildhall-open",
        PlayLink::guildhall_input,
        "Siedziba gildii",
    ),
    (
        "hireling",
        "0165-hireling-open",
        PlayLink::hireling_input,
        "Najemnik",
    ),
    (
        "house_move_out",
        "0059-house-move-out-open",
        PlayLink::house_move_out_input,
        "Wyprowadzka z domu",
    ),
    (
        "house_podium",
        "0150-house-podium-open",
        PlayLink::house_podium_input,
        "Podium w domu",
    ),
    (
        "house_transfer",
        "0086-house-transfer-open",
        PlayLink::house_transfer_input,
        "Przekazanie domu",
    ),
    (
        "item_hotkeys",
        "0179-hotkey-equip-open",
        PlayLink::hotkey_equip_input,
        "Skróty przedmiotów",
    ),
    (
        "party_effects",
        "0280-party-effects-open",
        PlayLink::party_effects_input,
        "Efekty drużyny",
    ),
    (
        "potions",
        "0381-potion-durations-open",
        PlayLink::potion_durations_input,
        "Czas działania mikstur",
    ),
    (
        "raids",
        "0149-raid-schedule-open",
        PlayLink::raid_schedule_input,
        "Harmonogram najazdów",
    ),
    (
        "rest",
        "0277-rest-status-open",
        PlayLink::rest_status_input,
        "Odpoczynek",
    ),
    (
        "world_events",
        "0053-world-event-open",
        PlayLink::world_event_input,
        "Wydarzenia świata",
    ),
];

/// Opens the window of the button `id`; `None` when the button is not one of these.
pub fn open(link: &PlayLink, id: &str) -> Option<bool> {
    let (_, chord, handler, _) = FORMS.iter().find(|form| form.0 == id)?;
    let press = oteryn_client_ui::registered_key::press(chord)?;
    Some(handler(link, &[press]))
}

#[cfg(any(test, feature = "test-support"))]
pub fn has(id: &str) -> bool {
    FORMS.iter().any(|form| form.0 == id)
}

/// The Polish label of a button by its English one.
pub fn polish(label: &str) -> Option<&'static str> {
    let (_, control) = super::TOOLBAR.iter().find(|entry| entry.0 == label)?;
    let form = FORMS.iter().find(|form| form.0 == control.id())?;
    Some(form.3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bevy_shell::owner::HostOwner, play::FeatureForm};

    #[test]
    fn every_button_opens_a_window_of_its_own() -> Result<(), Box<dyn std::error::Error>> {
        let mut seen = Vec::new();
        for (id, ..) in FORMS {
            let (label, control) = super::super::TOOLBAR
                .iter()
                .find(|entry| entry.1.id() == *id)
                .ok_or(*id)?;
            assert!(polish(label).is_some(), "{label}");
            let mut owner = HostOwner::new(None)?;
            let (link, _commands, _outbox) = crate::play::play_channel();
            link.use_shared_frontend();
            owner.phase = crate::bevy_shell::owner::Phase::Playing;
            owner.play = Some(crate::bevy_shell::owner::ActivePlay {
                view: crate::play::PlayView::new(
                    oteryn_renderer::TileCoord::new(100, 100),
                    7,
                    &[],
                )?,
                link,
            });
            let shown = |owner: &HostOwner| {
                let link = owner.play.as_ref().map(|play| &play.link);
                FeatureForm::all()
                    .iter()
                    .filter_map(|form| {
                        let link = link?;
                        let open = link.feature_form_view(*form).open;
                        open.then(|| form.title(link).to_string())
                    })
                    .collect::<Vec<_>>()
            };
            assert!(shown(&owner).is_empty(), "{label}");
            assert!(super::super::open_toolbar(&mut owner, *control), "{label}");
            let windows = shown(&owner);
            assert_eq!(windows.len(), 1, "{label}: {windows:?}");
            assert!(!seen.contains(&windows), "{label}: {windows:?}");
            seen.push(windows);
        }
        Ok(())
    }
}
