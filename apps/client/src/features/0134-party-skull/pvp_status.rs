use oteryn_client_runtime::{
    party_skull::PvpStatus,
    raw_feature::{CommandStatus, GatedCommandResult},
};
use oteryn_client_ui::party_skull::{FragWindow, Panel, SkullTimer, UnjustifiedSnapshot};
pub(in crate::play) fn apply(panel: &mut Panel, result: &GatedCommandResult) {
    let requested_at = panel.pending_requested_at.take();
    panel.incoming_situations = None;
    panel.incoming_ids = None;
    panel.incoming_attackers.clear();
    panel.outgoing_remaining_ms = None;
    panel.unjustified = None;
    panel.skull_timer = None;
    panel.black_limits_milli = None;
    panel.status_received_at = None;
    panel.status_requested_at = None;
    if !crate::play::feature_0115_mail::protocol::accepted(result) {
        // The party-skull route returns the busy token with a rejected command.
        record_failure(
            panel,
            result.status == CommandStatus::Rejected && result.payload.as_slice() == b"busy",
        );
        panel.feedback = "The server refused the PvP observation".into();
        return;
    }
    let Some(status) = PvpStatus::decode(&result.payload).ok().filter(|status| {
        status.situations.iter().all(|s| {
            s.situation_id.is_some() == panel.situation_identity
                && s.attacker_placement.is_some() == (panel.situation_attacker && s.incoming)
        })
    }) else {
        record_failure(panel, false);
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
        panel.outgoing_remaining_ms = status
            .situations
            .iter()
            .filter(|situation| !situation.incoming)
            .map(|situation| situation.remaining_ms)
            .max();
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
                    format!(
                        "{} attack: {}s at observation",
                        if s.incoming { "Incoming" } else { "Outgoing" },
                        s.remaining_ms.div_ceil(1000)
                    )
                })
                .collect(),
        ),
    });
    panel.skull_timer = Some(SkullTimer {
        skull: status.skull,
        remaining_ms: Some(status.remaining_ms),
    });
    panel.status_received_at = Some(std::time::Instant::now());
    panel.status_requested_at = requested_at;
    panel.black_limits_milli = Some(status.black_limits_milli);
    panel.feedback = "PvP status updated".into();
}

fn record_failure(panel: &mut Panel, busy: bool) {
    if panel.situation_attacker {
        panel.status_failed_at = Some(std::time::Instant::now());
        if !busy {
            panel.status_non_busy_failed_at = panel.status_failed_at;
        }
    }
}

#[cfg(test)]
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
            );
            assert_eq!(panel.feedback, "Invalid PvP status reply");
            assert!(panel.status_received_at.is_none());
        }
    }
    Ok(())
}

#[cfg(test)]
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
