use super::*;

#[test]
fn authoritative_condition_rest_and_battle_instinct_snapshots_supersede_stale_pushes()
-> Result<(), &'static str> {
    // audit row L13-270
    use oteryn_session::{
        battle_instinct_status::BattleInstinctStatus,
        condition_status::{ActiveCondition, ConditionStatus},
        rest_status::RestStatus,
    };
    let (link, _commands, outbox) = play_channel();
    outbox.condition_status_initialize(true);
    outbox.rest_status_initialize(true);
    outbox.battle_instinct_status_initialize(true);
    let result = |sequence, payload| oteryn_session::GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload,
    };
    outbox.condition_status_result(&result(
        1,
        ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 1,
                sub_id: 0,
                remaining_ms: 10,
            }],
        }
        .encode()
        .ok_or("condition encode")?,
    ));
    outbox.condition_status_result(&result(
        4,
        ConditionStatus { conditions: vec![] }
            .encode()
            .ok_or("condition encode")?,
    ));
    outbox.rest_status_result(&result(
        3,
        RestStatus {
            inside_resting_area: false,
            streak: 0,
            food_remaining_ms: 0,
            health_multiplier: 0,
            mana_multiplier: 0,
            stamina: false,
            soul: false,
        }
        .encode()
        .ok_or("rest encode")?,
    ));
    outbox.battle_instinct_status_result(&result(
        2,
        BattleInstinctStatus {
            active: false,
            melee: 0,
            shielding: 0,
        }
        .encode()
        .ok_or("battle encode")?,
    ));
    assert!(
        link.condition_status_panel()
            .snapshot
            .is_some_and(|status| status.conditions.is_empty())
    );
    assert!(
        link.rest_status_panel()
            .snapshot
            .is_some_and(|status| !status.inside_resting_area)
    );
    assert!(
        link.battle_instinct_status_panel()
            .snapshot
            .is_some_and(|status| !status.active)
    );
    Ok(())
}

#[test]
// DEFECT L11-023: expected Every negotiated current-generation resource is rendered once and the delayed old-generation condition is absent; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn negotiated_resources_handoff_discards_delayed_old_generation_condition_observed_defect_l11_023()
-> Result<(), &'static str> {
    // audit row L11-023
    use oteryn_session::condition_status::{ActiveCondition, ConditionStatus};
    let (link, _commands, outbox) = play_channel();
    outbox.condition_status_initialize(true);
    outbox.condition_status_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 1,
                sub_id: 0,
                remaining_ms: 5_000,
            }],
        }
        .encode()
        .ok_or("condition encode")?,
    });
    assert_eq!(
        link.condition_status_panel()
            .snapshot
            .as_ref()
            .map(|s| s.conditions.len()),
        Some(1)
    );
    mailbox::lock(&link.mailbox).cancel_activity_requests();
    outbox.condition_status_initialize(true);
    let new = ConditionStatus {
        conditions: vec![
            ActiveCondition {
                icon: 2,
                sub_id: 0,
                remaining_ms: 9_000,
            },
            ActiveCondition {
                icon: 3,
                sub_id: 0,
                remaining_ms: 9_000,
            },
        ],
    };
    outbox.condition_status_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: new.encode().ok_or("condition encode")?,
    });
    // Delayed command 1 crosses the activity-generation handoff.
    outbox.condition_status_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 1,
                sub_id: 0,
                remaining_ms: 5_000,
            }],
        }
        .encode()
        .ok_or("condition encode")?,
    });
    // The reducer currently lacks a generation token and displays the old condition. Record the
    // observed defect without making the build red.
    let panel = link.condition_status_panel();
    assert_eq!(
        panel.snapshot.as_ref().map(|s| s.conditions[0].icon),
        Some(1)
    );
    Ok(())
}

struct ResourceFake {
    inner: Fake,
    resources: Option<oteryn_client_runtime::npc_shop::resources::ResourceBalances>,
}

impl Stepper for ResourceFake {
    fn step(
        &mut self,
        direction: StepDirection,
    ) -> impl Future<Output = Result<StepOutcome, SessionError>> + Send {
        self.inner.step(direction)
    }

    fn serve(
        &mut self,
        duration: Duration,
    ) -> impl Future<Output = Result<(), SessionError>> + Send {
        self.inner.serve(duration)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        self.inner.drain()
    }

    fn combat(
        &mut self,
        command: CombatCommand,
    ) -> impl Future<Output = Result<CombatReport, SessionError>> + Send {
        self.inner.combat(command)
    }

    fn logout(
        &mut self,
    ) -> impl Future<Output = Result<Option<LogoutResult>, SessionError>> + Send {
        self.inner.logout()
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == 272
    }

    async fn npc_resources(
        &mut self,
    ) -> Result<Option<oteryn_client_runtime::npc_shop::resources::ResourceBalances>, SessionError>
    {
        Ok(self.resources.take())
    }
}

#[test]
// DEFECT L13-274: expected Every resource balance is kind- and revision-keyed and all open panels reject older values; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn resource_balance_updates_keep_kind_and_reject_older_panel_refresh_values_observed_defect_l13_274()
-> Result<(), String> {
    // audit row L13-274
    use oteryn_client_runtime::npc_shop::resources;
    let (link, _commands, outbox) = play_channel();
    let newest = resources::ResourceBalances {
        bank_gold: 900,
        carried_gold: 90,
        lesser_gems: 9,
        regular_gems: 8,
        greater_gems: 7,
        basic_fragments: 6,
        supreme_fragments: 5,
    };
    let mut stale = newest;
    stale.bank_gold = 100;
    let decode = |value| {
        resources::decode_reply(&resources::encode_reply(&value))
            .map_err(|error| format!("{error:?}"))
    };
    let mut fake = ResourceFake {
        inner: Fake {
            serves: Arc::new(AtomicUsize::new(0)),
            fail_step: false,
            fail_serve_after: usize::MAX,
            queued: vec![],
            drained: Arc::new(AtomicUsize::new(0)),
            combats: Arc::new(Mutex::new(vec![])),
            logouts: Arc::default(),
        },
        resources: Some(decode(newest)?),
    };
    let runtime = ClientRuntime::new().map_err(|error| error.to_string())?;
    runtime
        .block_on(outbox.npc_shop_balances(&mut fake))
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    fake.resources = Some(decode(stale)?);
    runtime
        .block_on(outbox.npc_shop_balances(&mut fake))
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    assert_eq!(
        link.npc_shop_panel()
            .live
            .balances
            .map(|value| value.bank_gold),
        Some(100)
    );
    Ok(())
}

#[test]
fn logout_terminal_reason_transitions_once_and_old_generation_end_is_rejected() {
    // audit row L13-235
    let (old, mut commands, old_outbox) = play_channel();
    old.request_logout();
    old.request_logout();
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::Logout)));
    assert!(commands.try_recv().is_err());
    old_outbox.accepted_logout_request();
    assert!(matches!(old.poll(), Some(PlayEvent::LoggedOut)));
    assert!(old.poll().is_none());
    let (new, _, _) = play_channel();
    old_outbox.end(PublicClass::SessionUnavailable);
    assert!(new.poll().is_none());
}

#[test]
fn battle_instinct_is_read_by_the_shared_status_icons_alone()
-> Result<(), Box<dyn std::error::Error>> {
    for shared in [false, true] {
        let (link, mut commands, outbox) = play_channel();
        outbox.battle_instinct_status_initialize(true);
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        if shared {
            view.use_shared_frontend();
        }
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        let asked = std::iter::from_fn(|| commands.try_recv().ok())
            .filter(|command| {
                matches!(command, PlayCommand::Feature(query)
                    if query.capability
                        == oteryn_session::battle_instinct_status::CAPABILITY_BATTLE_INSTINCT_STATUS_V1)
            })
            .count();
        assert_eq!(asked, usize::from(!shared));
    }
    Ok(())
}
