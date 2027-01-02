use oteryn_client_runtime::{party_skull::PvpStatus, raw_feature::GatedCommandResult};
use oteryn_client_ui::party_skull::{FragWindow, Panel, SkullTimer, UnjustifiedSnapshot};
pub(in crate::play) fn apply(
    panel: &mut Panel,
    result: &GatedCommandResult,
    entities: &[oteryn_session::WorldSpatialEntity],
) {
    panel.incoming_situations = None;
    panel.incoming_ids = None;
    panel.incoming_attackers.clear();
    panel.outgoing_ids.clear();
    panel.unjustified = None;
    panel.skull_timer = None;
    panel.black_limits_milli = None;
    panel.status_received_at = None;
    if !crate::play::feature_0115_mail::protocol::accepted(result) {
        panel.feedback = "The server refused the PvP observation".into();
        return;
    }
    let Some(status) = PvpStatus::decode(&result.payload).ok().filter(|status| {
        status.situations.iter().all(|s| {
            s.situation_id.is_some() == panel.situation_identity
                && s.attacker_placement.is_some() == (panel.situation_attacker && s.incoming)
        })
    }) else {
        panel.feedback = "Invalid PvP status reply".into();
        return;
    };
    if panel.situation_identity {
        panel.incoming_ids = status
            .situations
            .iter()
            .filter(|s| s.incoming)
            .map(|s| s.situation_id)
            .collect();
    }
    panel.incoming_attackers.extend(
        status
            .situations
            .iter()
            .filter_map(|s| {
                let (id, attacker) = s.situation_id.zip(s.attacker_placement)?;
                Some((id, attacker, s.remaining_ms))
            }),
    );
    if panel.situation_attacker {
        panel.outgoing_ids.extend(
            status.situations.iter().filter(|s| !s.incoming).filter_map(|s| s.situation_id),
        );
    }
    let mut incoming: Vec<_> = status
        .situations
        .iter()
        .filter(|s| s.incoming)
        .map(|s| s.remaining_ms)
        .collect();
    incoming.sort_unstable_by(|a, b| b.cmp(a));
    panel.incoming_situations = Some(incoming);
    panel.unjustified = Some(UnjustifiedSnapshot {
        windows: std::array::from_fn(|i| FragWindow {
            points_milli: status.points_milli[i],
            limit_milli: status.red_limits_milli[i],
        }),
        open_situations: Some(
            status
                .situations
                .iter()
                .map(|s| {
                    let seconds = s.remaining_ms.div_ceil(1000);
                    let name = s.attacker_placement.and_then(|placement| {
                        entities
                            .iter()
                            .find(|entity| entity.entity.identity == placement)
                            .and_then(|entity| entity.display_name.as_ref())
                            .and_then(|name| name.as_str().ok())
                    });
                    match (s.incoming, name) {
                        (true, Some(name)) => {
                            format!("Incoming attack from {name}: {seconds}s at observation")
                        }
                        (true, None) => format!("Incoming attack: {seconds}s at observation"),
                        (false, _) => format!("Outgoing attack: {seconds}s at observation"),
                    }
                })
                .collect(),
        ),
    });
    panel.skull_timer = Some(SkullTimer {
        skull: status.skull,
        remaining_ms: Some(status.remaining_ms),
    });
    panel.status_received_at = Some(std::time::Instant::now());
    panel.black_limits_milli = Some(status.black_limits_milli);
    panel.feedback = "PvP status updated".into();
}

pub(in crate::play) fn show_incoming_attackers(
    panel: &mut Panel,
    entities: &[oteryn_session::WorldSpatialEntity],
) {
    for (_, placement, remaining_ms) in &panel.incoming_attackers {
        let name = entities
            .iter()
            .find(|entity| entity.entity.identity == *placement)
            .and_then(|entity| entity.display_name.as_ref())
            .and_then(|name| name.as_str().ok());
        let seconds = remaining_ms.div_ceil(1000);
        let line = match name {
            Some(name) => format!("Incoming attack from {name}: {seconds}s at observation"),
            None => format!("Incoming attack: {seconds}s at observation"),
        };
        panel.feedback.push('\n');
        panel.feedback.push_str(&line);
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn pvp_status_rejects_identity_selection_mismatch() -> Result<(), String> {
    use oteryn_client_runtime::party_skull::PvpSituation;
    for selected in [false, true] {
        for incoming in [false, true] {
            let mut panel = Panel {
                situation_identity: selected,
                ..Default::default()
            };
            let status = PvpStatus {
                points_milli: [0; 3],
                red_limits_milli: [3000; 3],
                black_limits_milli: [6000; 3],
                skull: 0,
                remaining_ms: 0,
                situations: vec![PvpSituation {
                    incoming,
                    remaining_ms: 9000,
                    situation_id: (!selected).then_some(9),
                    attacker_placement: None,
                }],
            };
            apply(
                &mut panel,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: oteryn_session::CommandStatus::Accepted,
                    payload: status.encode().map_err(|e| format!("{e:?}"))?,
                },
                &[],
            );
            assert_eq!(panel.feedback, "Invalid PvP status reply");
            assert!(panel.status_received_at.is_none());
        }
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn pvp_status_requires_attacker_placement_only_when_negotiated() -> Result<(), String> {
    use oteryn_client_runtime::party_skull::PvpSituation;
    let attacker = [17; 16];
    for selected in [false, true] {
        for placement in [None, Some(attacker)] {
            let mut panel = Panel {
                situation_identity: true,
                situation_attacker: selected,
                ..Default::default()
            };
            let status = PvpStatus {
                points_milli: [0; 3],
                red_limits_milli: [3000; 3],
                black_limits_milli: [6000; 3],
                skull: 0,
                remaining_ms: 0,
                situations: vec![PvpSituation {
                    incoming: true,
                    remaining_ms: 9000,
                    situation_id: Some(9),
                    attacker_placement: placement,
                }],
            };
            apply(
                &mut panel,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: oteryn_session::CommandStatus::Accepted,
                    payload: status.encode().map_err(|e| format!("{e:?}"))?,
                },
                &[],
            );
            assert_eq!(panel.status_received_at.is_some(), selected == placement.is_some());
            if selected && placement.is_some() {
                assert_eq!(panel.incoming_attackers, [(9, attacker, 9000)]);
            } else {
                assert!(panel.incoming_attackers.is_empty());
            }
        }
    }
    Ok(())
}
