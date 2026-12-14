use super::*;

#[test]
fn validated_pair_precedes_device_roster() -> TestResult {
    with_tls(|| {
        run_with(
            "invalid",
            vec![vec![Step::Http(PUBLIC, public()?)]],
            DeviceMode::Remembered,
            None,
        )?;
        Ok(())
    })
}

#[test]
fn remembered_success_revalidates_without_browser() -> TestResult {
    with_tls(|| {
        let mut steps = device_prefix()?;
        steps.extend([
            Step::Http(PUBLIC, public()?),
            Step::Select(vec!["Roster Knight"], SelectionAction::Cancel),
        ]);
        run_device(steps)?;
        let mut quick = device_prefix()?;
        quick.extend([
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_TICKET, device_response('I', Some(true))?),
            Step::Http(GATEWAY, grant(ANTICA)),
        ]);
        let (_, script) = run_with(ANTICA, vec![quick], DeviceMode::Quick, None)?;
        assert!(script.browser.is_empty());
        assert_eq!(script.gateway[0]["channel_id"], ANTICA);
        Ok(())
    })
}

#[test]
fn return_from_manage_account_waits_for_character_choice() -> TestResult {
    with_tls(|| {
        let mut initial = device_response('E', Some(false))?;
        let mut body: Value = serde_json::from_slice(&initial.body)?;
        body["characters"][0]["character_id"] = "019a5f4a-3000-7000-8000-000000000009".into();
        initial.body = serde_json::to_vec(&body)?;
        let mut steps = vec![
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_ROSTER, initial),
            Step::Http(PUBLIC, public()?),
            Step::Select(vec!["Roster Knight"], SelectionAction::AccountServices),
            Step::Browser("browser game:account-services", true),
            Step::Http(
                EXCHANGE,
                Response::json(json!({
                    "token_type": "Bearer", "access_token": TOKEN,
                    "expires_in": 300, "scope": "game:account-services",
                })),
            ),
            Step::Http(
                "GET /api/v1/native-account/bazaar/auctions?view=all&limit=50 bearer",
                Response::json(json!({
                    "version": 1, "view": "all", "auctions": [], "owned_characters": [],
                    "worlds": [], "balance": 0, "next_cursor": null, "recent_operations": [],
                })),
            ),
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, true),
            Step::Http(EXCHANGE, token()),
            Step::Http(REVOKE, refused(401)),
            Step::Http(ENROLL, device_response('I', None)?),
            Step::Http(ROSTER, roster(WORLD)),
            Step::Http(OWNER, owner()?),
        ];
        steps.push(Step::Select(vec!["Roster Knight"], SelectionAction::Cancel));
        run_with(ANTICA, vec![steps], DeviceMode::Quick, None)?;
        Ok(())
    })
}

#[test]
fn device_roster_failure_rechecks_before_oauth() -> TestResult {
    with_tls(|| {
        run_device(vec![
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_ROSTER, device_denied(401)),
            Step::Http(REVOKE, refused(401)),
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ])
    })
}

#[test]
fn device_terminal_refusal_does_not_open_browser() -> TestResult {
    with_tls(|| {
        run_device(vec![
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_ROSTER, device_denied(429)),
            Step::Http(REVOKE, refused(401)),
        ])
    })
}

#[test]
fn enrollment_recovery_rechecks_before_second_oauth() -> TestResult {
    with_tls(|| {
        let mut steps = prefix()?;
        steps.extend([
            Step::Http(ENROLL, device_denied(401)),
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ]);
        run_with(ANTICA, vec![steps], DeviceMode::Enroll, None)?;
        Ok(())
    })
}

#[test]
fn device_ticket_failure_rechecks_before_oauth() -> TestResult {
    with_tls(|| {
        let mut steps = device_ready()?;
        steps.extend([
            Step::Http(DEVICE_TICKET, device_denied(401)),
            Step::Http(REVOKE, refused(401)),
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, true),
            Step::Http(EXCHANGE, token()),
            Step::Http(ROSTER, roster(WORLD)),
            Step::Http(OWNER, owner()?),
            Step::Http(TICKET, ticket()),
            Step::Http(GATEWAY, gateway_refused()),
        ]);
        run_device(steps)
    })
}

#[test]
fn gateway_device_rejection_rechecks_before_replacement_ticket() -> TestResult {
    with_tls(|| {
        for recover in [false, true] {
            let mut steps = device_ready()?;
            steps.extend([
                Step::Http(DEVICE_TICKET, device_response('I', Some(true))?),
                Step::Http(GATEWAY, gateway_refused()),
            ]);
            if recover {
                steps.extend(through_revalidation()?);
                steps.extend([
                    Step::Http(TICKET, ticket()),
                    Step::Http(GATEWAY, gateway_refused()),
                ]);
            } else {
                steps.push(Step::Http(PUBLIC, refused(503)));
            }
            run_device(steps)?;
        }
        Ok(())
    })
}

#[test]
fn gateway_grant_must_match_confirmed_pair() -> TestResult {
    use oteryn_platform_client::native_login::PublicClass;
    for (response, expected) in [
        (grant(ANTICA), GameplayEntryError::InvalidConfiguration),
        (grant(OBSCURA), GameplayEntryError::TopologyUnavailable),
        (
            gateway_refused(),
            GameplayEntryError::Rejected(PublicClass::AuthenticationRequired),
        ),
    ] {
        let mut steps = through_revalidation()?;
        steps.extend([
            Step::Select(vec!["Roster Knight"], play(None)),
            Step::Http(TICKET, ticket()),
            Step::Http(GATEWAY, response),
        ]);
        let (errors, _) = run(ANTICA, vec![steps])?;
        assert_eq!(errors, [expected]);
    }
    Ok(())
}

#[test]
fn cancel_and_late_replies_cannot_advance_entry() -> TestResult {
    for gate in ["public directory", "character selection"] {
        let (ready, pending) = std::sync::mpsc::channel();
        let (resume, released) = std::sync::mpsc::channel();
        let steps = if gate == "public directory" {
            vec![Step::Hold(public()?, ready, released)]
        } else {
            let mut steps = through_revalidation()?;
            steps.push(Step::HoldCharacter((ready, released), play(None)));
            steps
        };
        let (errors, _) = run_with(
            ANTICA,
            vec![steps],
            DeviceMode::Off,
            Some((pending, resume)),
        )?;
        assert_eq!(
            errors[0],
            GameplayEntryError::Rejected(
                oteryn_platform_client::native_login::PublicClass::SessionUnavailable
            )
        );
    }
    Ok(())
}

#[test]
fn neither_ticket_route_can_bypass_any_entry_gate() -> TestResult {
    fail_public(refused(503), "temporarily unavailable")?;
    browser::invalid_pair_cannot_start_auth()?;
    browser::post_auth_channel_removed_blocks_ticket()?;
    browser::post_auth_roster_mismatch_blocks_ticket()?;
    with_tls(|| {
        run_device(vec![Step::Http(PUBLIC, refused(503))])?;
        run_with(
            "missing",
            vec![vec![Step::Http(PUBLIC, public()?)]],
            DeviceMode::Remembered,
            None,
        )?;
        let mut removed = device_prefix()?;
        removed.push(Step::Http(PUBLIC, vector("directory-empty.json")?));
        run_device(removed)?;
        let mut mismatch = device_response('E', Some(false))?;
        let mut body: Value = serde_json::from_slice(&mismatch.body)?;
        body["characters"][0]["availability"] = "UNAVAILABLE".into();
        mismatch.body = serde_json::to_vec(&body)?;
        run_device(vec![
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_ROSTER, mismatch),
            Step::Http(PUBLIC, public()?),
        ])
    })
}
