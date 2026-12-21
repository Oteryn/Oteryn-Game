use super::*;

#[test]
fn fresh_entry_starts_with_anonymous_directory() -> TestResult {
    run(
        ANTICA,
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ]],
    )?;
    Ok(())
}

#[test]
fn reentry_retry_fetches_directory_again() -> TestResult {
    run(
        ANTICA,
        vec![
            vec![Step::Http(PUBLIC, refused(503))],
            vec![Step::Http(PUBLIC, public()?), Step::Browser(BROWSER, false)],
        ],
    )?;
    Ok(())
}

#[test]
fn public_200_presents_worlds_and_channels() -> TestResult {
    run(
        "",
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Topology(false, None),
        ]],
    )?;
    Ok(())
}

#[test]
fn public_empty_blocks_device_and_browser() -> TestResult {
    empty_directory_stays_offline_without_oauth()?;
    fail_public(
        Response::json(
            json!({"epoch":7,"worlds":[{"id":WORLD,"name":"Aurora","channels":[],"characters":[]}]}),
        ),
        "No Worlds",
    )?;
    with_tls(|| run_device(vec![Step::Http(PUBLIC, vector("directory-empty.json")?)]))
}

#[test]
fn public_503_is_classified_before_decode() -> TestResult {
    fail_public(
        Response::new(503, vec![b'x'; 1024 * 1024]),
        "temporarily unavailable",
    )
}

#[test]
fn public_404_blocks_entry_as_feature_off() -> TestResult {
    fail_public(Response::new(404, vec![b'x'; 1024 * 1024]), "disabled")
}

#[test]
fn public_decode_failure_blocks_all_auth() -> TestResult {
    for response in [
        vector("directory-rejected-route-key.json")?,
        vector("directory-unknown-pvp-type.json")?,
        Response::new(200, "not json"),
        Response::new(200, vec![b' '; 1024 * 1024]),
    ] {
        fail_public(response, "invalid")?;
    }
    Ok(())
}

#[test]
fn public_request_failure_blocks_all_auth() -> TestResult {
    for response in [refused(500), refused(201), refused(0)] {
        fail_public(response, "could not be read")?;
    }
    Ok(())
}

#[test]
pub(super) fn invalid_pair_cannot_start_auth() -> TestResult {
    run("missing-channel", vec![vec![Step::Http(PUBLIC, public()?)]])?;
    run(
        "",
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Topology(
                false,
                Some(TopologySelection {
                    world_id: "another-world".into(),
                    channel_id: ANTICA.into(),
                }),
            ),
            Step::Topology(true, None),
        ]],
    )?;
    let mut directory: Value = serde_json::from_slice(&public()?.body)?;
    let worlds = directory["worlds"].as_array_mut().ok_or("worlds")?;
    let mut other = worlds[0].clone();
    other["id"] = "other-world".into();
    other["channels"] = json!([{
        "id":"other-channel", "name":"Other", "pvp_type":"OPEN_PVP", "region":"eu-central"
    }]);
    worlds.push(other);
    run(
        "other-channel",
        vec![vec![Step::Http(PUBLIC, Response::json(directory.clone()))]],
    )?;
    let worlds = directory["worlds"].as_array_mut().ok_or("worlds")?;
    worlds.push(worlds[0].clone());
    run(
        ANTICA,
        vec![vec![Step::Http(PUBLIC, Response::json(directory))]],
    )?;
    Ok(())
}

#[test]
fn validated_pair_precedes_browser_handoff() -> TestResult {
    three_channels_select_then_emits_oauth_start()
}

#[test]
fn valid_callback_exchanges_code_after_selection() -> TestResult {
    run(
        ANTICA,
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, true),
            Step::Http(EXCHANGE, refused(400)),
        ]],
    )?;
    Ok(())
}

#[test]
fn failed_callback_never_reaches_ticket() -> TestResult {
    run(
        ANTICA,
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ]],
    )?;
    Ok(())
}

#[test]
fn oauth_success_reads_separate_owner_roster() -> TestResult {
    owner_roster_failure_never_issues_ticket()
}

#[test]
fn failed_exchange_never_reads_roster_or_tickets() -> TestResult {
    valid_callback_exchanges_code_after_selection()
}

#[test]
fn owner_roster_is_followed_by_bearer_directory() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.push(Step::Select(vec!["Roster Knight"], SelectionAction::Cancel));
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn owner_roster_failure_never_issues_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.push(Step::Http(ROSTER, refused(401)));
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn post_auth_pair_filters_playable_roster() -> TestResult {
    let mut steps = prefix()?;
    steps.push(Step::Http(ROSTER, Response::json(json!({"protocol_version":2,"characters":[
        {"character_id":CHARACTER,"world_id":WORLD,"name":"Roster Knight","availability":"AVAILABLE"},
        {"character_id":"019a5f4a-3000-7000-8000-000000000010","world_id":"019a5f4a-3000-7000-8000-000000000011","name":"Other World","availability":"AVAILABLE"}
    ]}))));
    steps.extend([
        Step::Http(OWNER, owner()?),
        Step::Select(vec!["Roster Knight"], SelectionAction::Cancel),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn empty_owner_roster_can_create_without_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.extend([
        Step::Http(ROSTER, empty_roster()),
        Step::Http(OWNER, owner()?),
        Step::Select(vec![], SelectionAction::Create),
        Step::Browser("browser create", true),
        Step::Http(ROSTER, empty_roster()),
        Step::Http(OWNER, owner()?),
        Step::Select(vec![], SelectionAction::Cancel),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
pub(super) fn post_auth_roster_mismatch_blocks_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.extend([
        Step::Http(ROSTER, roster("019a5f4a-3000-7000-8000-000000000011")),
        Step::Http(OWNER, owner()?),
    ]);
    let (errors, _) = run(ANTICA, vec![steps])?;
    assert_eq!(errors, [GameplayEntryError::CharacterWorldMismatch]);
    Ok(())
}

#[test]
pub(super) fn post_auth_channel_removed_blocks_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.extend([
        Step::Http(ROSTER, roster(WORLD)),
        Step::Http(OWNER, vector("directory-empty.json")?),
    ]);
    let (errors, _) = run(ANTICA, vec![steps])?;
    assert_eq!(errors, [GameplayEntryError::TopologyUnavailable]);
    Ok(())
}

#[test]
fn post_auth_directory_failure_blocks_both_ticket_routes() -> TestResult {
    let cases = || {
        [
            (refused(404), GameplayEntryError::DirectoryDisabled),
            (refused(503), GameplayEntryError::DirectoryUnavailable),
            (refused(500), GameplayEntryError::DirectoryRequestFailed),
            (
                Response::new(200, "invalid"),
                GameplayEntryError::DirectoryInvalid,
            ),
        ]
    };
    for (response, expected) in cases() {
        let mut steps = prefix()?;
        steps.extend([
            Step::Http(ROSTER, roster(WORLD)),
            Step::Http(OWNER, response),
        ]);
        let (errors, _) = run(ANTICA, vec![steps])?;
        assert_eq!(errors, [expected]);
    }
    with_tls(|| {
        for (response, expected) in cases() {
            let mut steps = device_prefix()?;
            steps.push(Step::Http(PUBLIC, response));
            let (errors, _) = run_with(ANTICA, vec![steps], DeviceMode::Remembered, None)?;
            assert_eq!(errors, [expected]);
        }
        Ok(())
    })
}

#[test]
fn eligible_character_issues_ticket_for_confirmed_pair() -> TestResult {
    ticket_handoff_preserves_selected_channel()
}

#[test]
fn invalid_character_action_cannot_issue_ticket() -> TestResult {
    for action in [
        play(Some(OBSCURA)),
        SelectionAction::Play {
            character_id: "missing".into(),
            channel_id: None,
        },
        SelectionAction::TrainMany { characters: vec![] },
    ] {
        let mut steps = through_revalidation()?;
        steps.push(Step::Select(vec!["Roster Knight"], action));
        run(ANTICA, vec![steps])?;
    }
    Ok(())
}

#[test]
fn character_refresh_revalidates_pair_before_ticket() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], SelectionAction::Refresh),
        Step::Http(ROSTER, roster(WORLD)),
        Step::Http(OWNER, vector("directory-empty.json")?),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn return_from_services_rechecks_before_game_oauth() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], SelectionAction::AccountServices),
        Step::Browser("browser game:account-services", false),
        Step::Http(PUBLIC, refused(503)),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn ticket_handoff_preserves_selected_channel() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], play(None)),
        Step::Http(TICKET, ticket()),
        Step::Http(GATEWAY, gateway_refused()),
    ]);
    let (_, script) = run(OBSCURA, vec![steps])?;
    assert_eq!(script.gateway[0]["character_id"], CHARACTER);
    assert_eq!(script.gateway[0]["channel_id"], OBSCURA);
    Ok(())
}

#[test]
fn terminal_ticket_refusal_does_not_fallback() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], play(None)),
        Step::Http(TICKET, refused(401)),
    ]);
    run(ANTICA, vec![steps])?;
    with_tls(|| {
        let mut steps = device_ready()?;
        steps.extend([
            Step::Http(DEVICE_TICKET, device_denied(429)),
            Step::Http(REVOKE, refused(401)),
        ]);
        run_device(steps)
    })
}

#[test]
fn three_channels_select_then_emits_oauth_start() -> TestResult {
    let mut states = std::collections::HashSet::new();
    for channel in [ANTICA, OBSCURA, PYTHERA] {
        let (_, script) = run(
            "",
            vec![vec![
                Step::Http(PUBLIC, public()?),
                Step::Topology(
                    false,
                    Some(TopologySelection {
                        world_id: WORLD.into(),
                        channel_id: channel.into(),
                    }),
                ),
                Step::Browser(BROWSER, true),
                Step::Http(EXCHANGE, refused(400)),
            ]],
        )?;
        let url = &script.browser[0];
        assert_eq!(url.path(), "/oauth/authorize");
        let pairs = url.query_pairs().collect::<Vec<_>>();
        assert_eq!(pairs.len(), 7);
        let fields: std::collections::HashMap<_, _> = pairs.into_iter().collect();
        assert_eq!(fields["client_id"], CLIENT);
        assert_eq!(fields["response_type"], "code");
        assert_eq!(fields["scope"], "game:ticket");
        assert_eq!(fields["code_challenge_method"], "S256");
        assert_eq!(fields["code_challenge"].len(), 43);
        let redirect = Url::parse(&fields["redirect_uri"])?;
        assert_eq!(redirect.scheme(), "http");
        assert_eq!(redirect.host_str(), Some("127.0.0.1"));
        assert!(redirect.port().is_some_and(|port| port != 0));
        assert_eq!(redirect.path(), "/callback");
        assert!(redirect.query().is_none());
        assert!(redirect.fragment().is_none());
        assert!(!fields["state"].is_empty());
        assert!(states.insert(fields["state"].to_string()));
    }
    Ok(())
}

#[test]
fn empty_directory_stays_offline_without_oauth() -> TestResult {
    fail_public(vector("directory-empty.json")?, "No Worlds")
}

#[test]
fn unavailable_directory_stays_offline_without_oauth() -> TestResult {
    fail_public(
        vector("directory-unavailable.json")?,
        "temporarily unavailable",
    )
}

#[test]
fn directory_owner_labels_never_supply_the_playable_roster() -> TestResult {
    let owner_body = vector("directory-owner.json")?;
    let owner_json: Value = serde_json::from_slice(&owner_body.body)?;
    let world = owner_json["worlds"][0]["id"]
        .as_str()
        .ok_or("owner world")?;
    let channel = owner_json["worlds"][0]["channels"][0]["id"]
        .as_str()
        .ok_or("owner channel")?;
    assert_ne!(world, "");
    assert_ne!(channel, "");
    let anonymous = || vector("directory-anonymous.json");
    let mut empty = vec![
        Step::Http(PUBLIC, anonymous()?),
        Step::Browser(BROWSER, true),
        Step::Http(EXCHANGE, token()),
    ];
    empty.extend([
        Step::Http(ROSTER, empty_roster()),
        Step::Http(OWNER, owner_body),
        Step::Select(vec![], SelectionAction::Cancel),
    ]);
    let mut populated = vec![
        Step::Http(PUBLIC, anonymous()?),
        Step::Browser(BROWSER, true),
        Step::Http(EXCHANGE, token()),
    ];
    populated.extend([
        Step::Http(ROSTER, roster(WORLD)),
        Step::Http(OWNER, vector("directory-owner.json")?),
        Step::Select(vec!["Roster Knight"], SelectionAction::Cancel),
    ]);
    run(
        channel,
        vec![
            populated,
            empty,
            vec![
                Step::Http(PUBLIC, anonymous()?),
                Step::Browser(BROWSER, false),
            ],
        ],
    )?;
    Ok(())
}
