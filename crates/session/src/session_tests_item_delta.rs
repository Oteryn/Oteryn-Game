#[test]
fn a_pushed_item_delta_with_a_wrong_revision_or_a_duplicate_handle_fails_closed()
-> Result<(), BoxError> {
    block_on(async {
        let mut duplicate = item_view::encode_open_container(&OpenContainer {
            container_handle: Some(handle(0x40)),
            entries: vec![entry(0x51, 1, 1), entry(0x52, 1, 1)],
        })
        .map_err(|error| format!("{error:?}"))?;
        for byte in &mut duplicate {
            if *byte == 0x52 {
                *byte = 0x51;
            }
        }
        let stale_base = container_push(41, 9, 10, &OpenContainer::default())?;
        let dup_push = Step::Send(encode_state_delta(
            1,
            41,
            STATE_DOMAIN_OPEN_CONTAINER,
            4,
            5,
            item_view::DELTA_TYPE_OPEN_CONTAINER_V1,
            &duplicate,
        )?);
        for (push, check) in [
            (
                stale_base,
                (|error: &SessionError| matches!(error, SessionError::StateRevisionMismatch { .. }))
                    as fn(&SessionError) -> bool,
            ),
            (dup_push, |error: &SessionError| {
                matches!(error, SessionError::ItemView(_))
            }),
        ] {
            let (client, peer) = item_peer(
                item_snapshot(vec![])?,
                vec![container_domain(4, &OpenContainer::default())?],
                vec![ItemStep::Send(push)],
            );
            let mut session = Session::admit(client, item_admission()?).await?;
            let error = session
                .service_liveness(Duration::from_millis(200))
                .await
                .err()
                .ok_or("the push must fail closed")?;
            assert!(check(&error), "{error:?}");
            assert_eq!(session.open_container(), Some(&OpenContainer::default()));
            assert!(matches!(
                session.use_item(handle(1)).await,
                Err(SessionError::SessionUnusable)
            ));
            drop(session);
            peer.await??;
        }
        Ok(())
    })?
}
