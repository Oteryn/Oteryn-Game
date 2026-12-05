use crate::play::feature_0115_mail::protocol::{accepted, uuid};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
use oteryn_client_ui::house_podium::{Intent, Panel};
use oteryn_session::property_services::house_podium as wire;

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    if intent == Intent::Preview {
        let request = wire::preview::Request {
            display_kind: panel.fields[1]
                .trim()
                .parse()
                .map_err(|_| "Choose a display kind")?,
            direction: panel.fields[2]
                .trim()
                .parse()
                .map_err(|_| "Choose a direction")?,
            key: panel.fields[3].trim().into(),
        };
        return Ok(FeatureCommand {
            capability: 150,
            kind: wire::preview::COMMAND_PREVIEW,
            payload: request.encode().ok_or("Invalid preview draft")?,
        });
    }
    let item = uuid(&panel.fields[0])?;
    let (kind, payload) = match intent {
        Intent::Preview => return Err("Invalid preview draft".into()),
        Intent::Refresh => (wire::COMMAND_QUERY, item.to_vec()),
        Intent::Projection => (wire::COMMAND_PROJECTION, item.to_vec()),
        Intent::Set => {
            if panel.loaded_item != panel.fields[0] {
                return Err(tr!("Refresh this podium before editing").into());
            }
            let request = wire::SetRequest {
                item,
                expected_revision: panel
                    .revision
                    .ok_or(tr!("Refresh this podium before editing"))?,
                display_kind: panel.fields[1]
                    .trim()
                    .parse()
                    .map_err(|_| tr!("Choose display kind 1, 2 or 3"))?,
                direction: panel.fields[2]
                    .trim()
                    .parse()
                    .map_err(|_| tr!("Choose direction 0, 1, 2 or 3"))?,
                key: panel.fields[3].trim().into(),
            };
            let payload = oteryn_client_ui::house_podium_flags::set_payload(panel, &request)
                .ok_or(tr!("Enter a display content key of at most 160 bytes"))?;
            wire::SetRequest::decode_selected(panel.flagged, &payload)
                .ok_or(tr!("Invalid display kind or direction"))?;
            (wire::COMMAND_SET, payload)
        }
    };
    Ok(FeatureCommand {
        capability: 150,
        kind,
        payload,
    })
}
pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    if !panel.pending || panel.pending_kind != command.kind {
        return;
    }
    panel.pending = false;
    if !accepted(result) {
        panel.artwork = None;
        panel.revision = None;
        panel.feedback = tr!("The server refused the podium request").into();
        return;
    }
    if command.kind == wire::preview::COMMAND_PREVIEW {
        panel.artwork = wire::preview::Artwork::decode(&result.payload).flatten();
        panel.feedback = if panel.artwork.is_some() {
            "Artwork preview loaded; this grants no ownership"
        } else {
            "Artwork is unavailable for this content key"
        }
        .into();
        return;
    }
    panel.artwork = None;
    if command.kind == wire::COMMAND_SET {
        match wire::SetResult::decode(&result.payload) {
            Some(wire::SetResult::Accepted { revision }) => {
                panel.revision = Some(revision);
                panel.summary.clear();
                panel.projection.clear();
                panel.feedback =
                    tr!("Display saved. Refresh the projection to view the committed display")
                        .into();
            }
            Some(wire::SetResult::Refused(reason)) => {
                panel.revision = None;
                panel.feedback = lfmt!(
                    "Podium edit refused: {reason:?}. Refresh before retrying",
                    reason = reason
                );
            }
            None => {
                panel.revision = None;
                panel.feedback = tr!("Invalid podium reply").into();
            }
        }
        return;
    }
    match oteryn_client_ui::house_podium_flags::decode_projection(panel, &result.payload) {
        Some(projection) => {
            let flags = projection.as_ref().and_then(|(_, flags)| *flags);
            let projection = projection.map(|(p, _)| p);
            panel.flags = flags.unwrap_or_default();
            panel.loaded_item = panel.fields[0].clone();
            panel.revision = Some(projection.as_ref().map_or(0, |p| p.revision));
            if let Some(p) = &projection {
                panel.fields[1] = p.display_kind.to_string();
                panel.fields[2] = p.direction.to_string();
                panel.fields[3] = p.key.clone();
            } else {
                panel.fields[1..].fill(String::new());
            }
            panel.projection = projection.map_or_else(
                || tr!("Empty podium").into(),
                |p| {
                    lfmt!(
                        "Display: {} | kind {} | facing {} | revision {}",
                        p.key,
                        p.display_kind,
                        p.direction,
                        p.revision
                    )
                },
            );
            panel.summary = panel.projection.clone();
            panel.feedback = tr!("Projection confirmed by the server").into();
        }
        None => {
            panel.revision = None;
            panel.feedback = tr!("Invalid podium projection").into();
        }
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    #[test]
    fn empty_podium_projection_resets_all_display_draft_fields() -> Result<(), Box<dyn std::error::Error>> {
        for flagged in [false, true] {
            let mut panel = Panel {
                selected: true, flagged,
                fields: ["new podium".into(), "3".into(), "2".into(), "old creature".into()],
                flags: wire::DisplayFlags { show_platform: false, show_outfit: false, show_mount: false },
                pending: true, pending_kind: wire::COMMAND_PROJECTION,
                ..Default::default()
            };
            let payload = if flagged {
                wire::Projection::encode_flagged(None)
            } else {
                wire::Projection::encode(None)
            }.ok_or("projection")?;
            apply(&mut panel, &FeatureCommand { capability: 150, kind: wire::COMMAND_PROJECTION, payload: Vec::new() },
                &GatedCommandResult { command_id: 1, server_sequence: 1,
                    status: oteryn_session::CommandStatus::Accepted, payload });
            assert_eq!(panel.projection, "Empty podium");
            assert_eq!(panel.fields[0], "new podium");
            assert_eq!(&panel.fields[1..], &[String::new(), String::new(), String::new()]);
            assert_eq!(panel.flags, wire::DisplayFlags::default());
            assert_eq!(panel.revision, Some(0));
            assert_eq!(panel.loaded_item, "new podium");
        }
        Ok(())
    }

    #[test]
    fn podium_retry_loads_owned_character_monster_and_boss_catalogues_once() -> Result<(), Box<dyn std::error::Error>> {
        // audit row L13-293
        let mut panel = Panel { selected: true, fields: ["01010101-0101-0101-0101-010101010101".into(), String::new(), String::new(), String::new()], ..Default::default() };
        let projection = wire::Projection { revision: 7, podium_kind: 1, display_kind: 3, direction: 1, key: "owned:boss:ferumbras".into() };
        let payload = wire::Projection::encode(Some(&projection)).ok_or("projection")?;
        let command = command(&panel, Intent::Refresh)?;
        for command_id in [1, 2] {
            panel.pending = true;
            panel.pending_kind = wire::COMMAND_QUERY;
            apply(&mut panel, &command, &GatedCommandResult { command_id, server_sequence: command_id,
                status: oteryn_session::CommandStatus::Accepted, payload: payload.clone() });
        }
        assert_eq!(panel.fields[3], "owned:boss:ferumbras");
        assert_eq!(panel.summary.matches("owned:boss:ferumbras").count(), 1);
        Ok(())
    }

    fn projection(revision: u64, key: &str, direction: u8, flags: wire::DisplayFlags) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let projection = wire::Projection {
            podium_kind: 1, display_kind: 3, direction, revision, key: key.into(),
        };
        wire::Projection::encode_flagged(Some((&projection, flags))).ok_or_else(|| "projection encode".into())
    }

    fn apply_projection(panel: &mut Panel, sequence: u64, payload: Vec<u8>) {
        panel.pending = true;
        panel.pending_kind = wire::COMMAND_PROJECTION;
        apply(panel, &FeatureCommand { capability: 150, kind: wire::COMMAND_PROJECTION, payload: vec![] },
            &GatedCommandResult { command_id: sequence, server_sequence: sequence,
                status: oteryn_session::CommandStatus::Accepted, payload });
    }

    #[test]
// DEFECT L13-304: expected The newest podium selection, direction, and visibility flags are retained; this test pins the observed behaviour and must be inverted when the defect is fixed.
    fn podium_details_reordering_retains_the_observed_stale_selection_observed_defect_l13_304() -> Result<(), Box<dyn std::error::Error>> {
        // audit row L13-304
        let mut panel = Panel { selected: true, flagged: true, fields: ["item".into(), String::new(), String::new(), String::new()], ..Default::default() };
        let new_flags = wire::DisplayFlags { show_platform: false, show_outfit: true, show_mount: false };
        apply_projection(&mut panel, 2, projection(2, "new", 3, new_flags)?);
        apply_projection(&mut panel, 1, projection(1, "old", 1, wire::DisplayFlags::default())?);
        // DEFECT: the reducer has no sequence fence, so the delayed old details replace the new ones.
        assert_eq!((&panel.fields[3], &panel.fields[2], panel.flags), (&"old".to_owned(), &"1".to_owned(), wire::DisplayFlags::default()));
        Ok(())
    }

    #[test]
    fn monster_podium_retry_has_exactly_one_observed_selection() -> Result<(), Box<dyn std::error::Error>> {
        // audit row L13-305
        let mut panel = Panel { selected: true, flagged: true, fields: ["item".into(), String::new(), String::new(), String::new()], ..Default::default() };
        // The first window frame is lost; the retry is decoded by the real podium reducer.
        apply_projection(&mut panel, 2, projection(2, "owned:dragon", 0, wire::DisplayFlags::default())?);
        assert_eq!(panel.fields[3], "owned:dragon");
        assert_eq!(panel.fields.iter().filter(|value| value.as_str() == "owned:dragon").count(), 1);
        Ok(())
    }

    #[test]
    fn set_monster_podium_duplicate_replay_converges_to_chosen_details() -> Result<(), Box<dyn std::error::Error>> {
        // audit row L13-306
        let flags = wire::DisplayFlags { show_platform: false, show_outfit: false, show_mount: true };
        let item = "00000000-0000-7000-8000-000000000001";
        let mut panel = Panel { selected: true, flagged: true, fields: [item.into(), "3".into(), "2".into(), "owned:dragon".into()], flags, loaded_item: item.into(), revision: Some(1), pending: true, pending_kind: wire::COMMAND_SET, ..Default::default() };
        let command = command(&panel, Intent::Set)?;
        apply(&mut panel, &command, &GatedCommandResult { command_id: 7, server_sequence: 7, status: oteryn_session::CommandStatus::DuplicateReplay, payload: wire::SetResult::Accepted { revision: 2 }.encode() });
        apply_projection(&mut panel, 8, projection(2, "owned:dragon", 2, flags)?);
        assert_eq!((&panel.fields[3], &panel.fields[2], panel.flags, panel.revision), (&"owned:dragon".to_owned(), &"2".to_owned(), flags, Some(2)));
        Ok(())
    }
}
