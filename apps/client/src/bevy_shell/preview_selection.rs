//! Offline sample roster for the explicitly requested selection preview.
use super::owner::{HostOwner, Phase};
use crate::character_selection::{ChannelChoice, CharacterRow, SelectionAction};
use bevy::prelude::*;
use oteryn_platform_client::native_login::{CharacterAvailability, OwnerCharacter};
use oteryn_platform_contracts::DirectoryPvpType::{self, OpenPvp, OptionalPvp};

fn channel(
    id: &str,
    name: &str,
    pvp_type: DirectoryPvpType,
    sample_ping: Option<u32>,
) -> ChannelChoice {
    ChannelChoice {
        id: id.into(),
        name: name.into(),
        pvp_type,
        region: "EU".into(),
        ping: std::sync::Arc::new(
            sample_ping
                .map(std::sync::OnceLock::from)
                .unwrap_or_default(),
        ),
    }
}

fn character(name: &str, world: &str, channels: Vec<ChannelChoice>) -> CharacterRow {
    CharacterRow {
        character: OwnerCharacter {
            level: Some(match name {
                "Maerith" => 42,
                "Arven" => 28,
                _ => 61,
            }),
            vocation: None,
            character_id: name.into(),
            name: name.into(),
            world_id: world.into(),
            availability: CharacterAvailability::Available,
        },
        world_name: world.into(),
        channels,
        available: true,
    }
}

/// Whether the sample worlds can be opened now: not during a sign-in or another choice.
pub(in crate::bevy_shell) fn available(owner: &HostOwner) -> bool {
    owner.phase == Phase::Offline
        && !owner.login.form.pending()
        && !owner.login.save_pending()
        && owner.selection.pending().is_none()
        && !owner.selection.preview_active()
}
pub(in crate::bevy_shell) fn open(owner: &mut HostOwner) {
    open_world(owner, 0);
}
pub(in crate::bevy_shell) fn open_world(owner: &mut HostOwner, index: usize) {
    if !available(owner) {
        return;
    }
    let veyra = vec![
        channel("veyra-1", "Jutrzenka", OptionalPvp, Some(24)),
        channel("veyra-2", "Południe", OpenPvp, Some(48)),
        channel("veyra-3", "Zmierzch", OpenPvp, Some(97)),
        channel("veyra-4", "Zorza", OptionalPvp, None),
        channel("veyra-5", "Północ", OpenPvp, None),
    ];
    let nerath = vec![
        channel("nerath-1", "Brzask", OpenPvp, Some(32)),
        channel("nerath-2", "Zenit", OptionalPvp, Some(75)),
        channel("nerath-3", "Wieczór", OptionalPvp, None),
        channel("nerath-4", "Świt", OpenPvp, Some(103)),
        channel("nerath-5", "Przesilenie", OpenPvp, Some(43)),
    ];
    owner.selection.open_preview(
        vec![
            character("Maerith", "Veyra", veyra.clone()),
            character("Arven", "Veyra", veyra),
            character("Edran", "Nerath", nerath),
        ],
        if index == 1 { "Edran" } else { "Maerith" },
    );
}

fn finish(owner: &mut HostOwner) {
    if owner.phase == Phase::Closed {
        return;
    }
    let Some(action) = owner.selection.take_preview_result() else {
        return;
    };
    owner.request_login();
    if action != SelectionAction::Cancel {
        owner.login.form.inform(
            "Podgląd światów i postaci",
            "To były dane przykładowe. Zaloguj się, aby przejść do gry na swoim koncie.".into(),
        );
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (|mut owner: NonSendMut<HostOwner>| finish(&mut owner)).after(super::selection::poll),
    );
}

/// The offline preview alone has simulated capacity. The live directory only reports latency.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Availability {
    Open,
    Full,
    Offline,
}

pub(super) fn capacity(request: u64, id: &str) -> Option<(Availability, Option<(u16, u16)>)> {
    if request != u64::MAX {
        return None;
    }
    use Availability::{Full, Offline, Open};
    Some(match id {
        "veyra-1" => (Open, Some((64, 200))),
        "veyra-2" => (Open, Some((172, 200))),
        "veyra-3" => (Full, Some((200, 200))),
        "nerath-5" => (Open, None),
        "veyra-4" | "veyra-5" | "nerath-3" => (Offline, None),
        "nerath-1" => (Open, Some((112, 200))),
        "nerath-2" => (Open, Some((34, 150))),
        "nerath-4" => (Full, Some((150, 150))),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_load_is_never_used_for_a_live_request() {
        assert!(capacity(1, "veyra-3").is_none());
        assert!(matches!(
            capacity(u64::MAX, "veyra-3"),
            Some((Availability::Full, Some((200, 200))))
        ));
        assert!(matches!(
            capacity(u64::MAX, "nerath-3"),
            Some((Availability::Offline, None))
        ));
    }
    #[test]
    fn preview_actions_return_to_login_without_admission_or_device_sign_out()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        for play in [false, true] {
            open(&mut owner);
            let request = owner.selection.pending().ok_or("preview not shown")?;
            assert_eq!(request.rows.len(), 3);
            let id = request.id;
            if play {
                assert!(owner.selection.respond(
                    id,
                    SelectionAction::Play {
                        character_id: "Maerith".into(),
                        channel_id: Some("veyra-1".into())
                    }
                ));
            } else {
                owner.cancel_picker(id);
            }
            finish(&mut owner);
            assert!(owner.login.visible);
            assert!(owner.play.is_none());
            assert!(owner.selection.known_worlds().is_empty());
            assert_eq!(owner.phase, Phase::Offline);
            assert_eq!(owner.login.form.alert().is_some(), play);
        }
        Ok(())
    }
}
