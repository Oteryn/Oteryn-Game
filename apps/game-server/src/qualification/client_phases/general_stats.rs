//! Qualification-only GeneralStats boundary; the production panel owns decoding.
//! GeneralStats uses capability 487; capability 488 extends history tabs only.
use super::*;
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::{DevClientSession, client_runtime, client_ui};

/// The negotiated capabilities that change the GeneralStats payload layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    pub(super) vocation: bool,
    pub(super) movement_speed: bool,
}

impl Selection {
    pub(super) fn from_capabilities(selected_capabilities: &[u32]) -> Self {
        use oteryn_protocol_oteryn::cyclopedia_character as wire;
        Self {
            vocation: selected_capabilities
                .contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1),
            movement_speed: selected_capabilities
                .contains(&wire::CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1),
        }
    }
}

pub(super) fn decode_live(
    reply: &GatedCommandResult,
    selected_capabilities: &[u32],
) -> Option<(
    oteryn_protocol_oteryn::cyclopedia_character::GeneralStats,
    Option<u8>,
)> {
    use client_ui::cyclopedia_character::{TabExtensions, decode_statistics_reply};

    let selection = Selection::from_capabilities(selected_capabilities);
    let extensions = TabExtensions {
        vocation: selection.vocation,
        death_details: false,
    };
    decode_statistics_reply(reply, extensions, selection.movement_speed)
}

pub(super) async fn query(
    client: &mut DevClientSession,
    limit: u8,
) -> TestResult<(
    oteryn_protocol_oteryn::cyclopedia_character::GeneralStats,
    Option<u8>,
)> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let request = [wire::CharacterTab::GeneralStats as u8, 0, 0, limit];
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &request,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("native GeneralStats query refused: {reply:?}").into());
    }
    decode_live(&reply, client.selected_capabilities())
        .ok_or_else(|| "malformed native GeneralStats frame".into())
}

pub(super) fn selected(client: &DevClientSession) -> Selection {
    Selection::from_capabilities(client.selected_capabilities())
}

pub(super) fn validate(payload: &[u8], selection: Selection) -> TestResult<Option<u8>> {
    use client_ui::cyclopedia_character::{CyclopediaCharacterPanel, Intent, TabExtensions};
    let base = 42 + usize::from(selection.vocation);
    // The movement speed suffix announces its own size in its presence byte.
    let length = match (selection.movement_speed, payload.get(base)) {
        (false, _) => Some(base),
        (true, Some(0)) => Some(base + 1),
        (true, Some(1)) => Some(base + 5),
        (true, _) => None,
    };
    if length != Some(payload.len()) {
        return Err("GeneralStats length does not match negotiated capabilities".into());
    }
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        extensions: TabExtensions {
            vocation: selection.vocation,
            death_details: false,
        },
        movement_speed_selected: selection.movement_speed,
        ..Default::default()
    };
    client_ui::cyclopedia_character::request(&mut panel, Intent::Tab)
        .ok_or("GeneralStats validation request unavailable")?;
    // This local envelope only invokes the production decoder. Its placeholder command/
    // sequence numbers are never sent or captured as live command/provenance evidence.
    let reply = client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: payload.to_vec(),
    };
    if !client_ui::cyclopedia_character::apply_result(&mut panel, &reply) {
        return Err("GeneralStats rejected by negotiated production decoder".into());
    }
    Ok(panel.vocation_id)
}

/// Each raw capture retains its own actual negotiated mode and decoded vocation.
pub(super) fn record_selection(name: &str, payload: &[u8], selection: Selection) -> TestResult {
    let vocation = validate(payload, selection)?;
    if let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        std::fs::write(
            Path::new(&directory).join(format!("{name}.selection")),
            format!(
                "vocation_selected={}\nvocation_id={}\nmovement_speed_selected={}\n",
                u8::from(selection.vocation),
                vocation.map_or_else(|| "none".to_owned(), |id| id.to_string()),
                u8::from(selection.movement_speed),
            ),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::cyclopedia_character::{
        GeneralStats, MovementSpeed, TabExtension, TabView,
    };

    #[test]
    fn selected_general_stats_are_strict_and_keep_the_real_vocation() -> TestResult {
        let view = TabView::GeneralStats(GeneralStats::default());
        let legacy = view.encode().map_err(|_| "legacy stats encode")?;
        let none = oteryn_protocol_oteryn::cyclopedia_character::vocation_id("none")
            .ok_or("canonical none vocation")?;
        assert_eq!(none, 1);
        let selected = view
            .encode_extended(&TabExtension {
                vocation_id: Some(none),
                ..Default::default()
            })
            .map_err(|_| "selected stats encode")?;
        let plain = Selection::default();
        let vocation = Selection {
            vocation: true,
            ..plain
        };
        assert_eq!(validate(&legacy, plain)?, None);
        assert_eq!(validate(&selected, vocation)?, Some(none));
        assert!(validate(&legacy, vocation).is_err());
        assert!(validate(&selected, plain).is_err());
        for invalid in [0, 12, u8::MAX] {
            let mut bytes = selected.clone();
            bytes[42] = invalid;
            assert!(validate(&bytes, vocation).is_err());
        }
        let mut trailing = selected;
        trailing.push(1);
        assert!(validate(&trailing, vocation).is_err());
        Ok(())
    }

    #[test]
    fn selected_movement_speed_suffix_is_required_exactly_when_negotiated() -> TestResult {
        let view = TabView::GeneralStats(GeneralStats::default());
        let legacy = view.encode().map_err(|_| "legacy stats encode")?;
        let knight = oteryn_protocol_oteryn::cyclopedia_character::vocation_id("knight")
            .ok_or("canonical knight vocation")?;
        let with_vocation = view
            .encode_extended(&TabExtension {
                vocation_id: Some(knight),
                ..Default::default()
            })
            .map_err(|_| "selected stats encode")?;
        for (base, vocation, expected) in
            [(legacy, false, None), (with_vocation, true, Some(knight))]
        {
            let claimed = Selection {
                vocation,
                movement_speed: true,
            };
            let unclaimed = Selection {
                vocation,
                movement_speed: false,
            };
            assert!(validate(&base, claimed).is_err());
            for speed in [
                None,
                Some(MovementSpeed {
                    current: 310,
                    base: 220,
                }),
            ] {
                let mut payload = base.clone();
                MovementSpeed::encode_suffix(speed, &mut payload);
                assert_eq!(validate(&payload, claimed)?, expected);
                assert!(validate(&payload, unclaimed).is_err());
                assert!(validate(&payload[..payload.len() - 1], claimed).is_err());
                payload.push(0);
                assert!(validate(&payload, claimed).is_err());
            }
        }
        Ok(())
    }
}
