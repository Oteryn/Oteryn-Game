use super::*;
#[test]
fn rich_pages_are_opt_in_bounded_and_reject_truncation() -> Result<(), Error> {
    for target in [None, Some([7; 16])] {
        let request = AchievementRequest { page: 255, target };
        assert_eq!(decode_request(&request.encode())?, request);
        assert!(super::super::decode_tab_request(&request.encode()).is_err());
        let mut invalid = request.encode();
        invalid.push(0);
        assert!(decode_request(&invalid).is_err());
    }
    let page = AchievementPage {
        character: [7; 16],
        name: "Test Hero".into(),
        page: AccountAchievementsResult::default(),
    };
    let bytes = page.encode()?;
    assert_eq!(AchievementPage::decode(&bytes)?, page);
    for end in 0..bytes.len() {
        assert!(AchievementPage::decode(&bytes[..end]).is_err());
    }
    let mut invalid = bytes;
    invalid.push(0);
    assert!(AchievementPage::decode(&invalid).is_err());
    Ok(())
}

#[test]
fn filtered_requests_round_trip_and_reject_invalid_fields() -> Result<(), Error> {
    for (value, completion) in [
        Completion::Completed,
        Completion::Incomplete,
        Completion::All,
    ]
    .into_iter()
    .enumerate()
    {
        for target in [None, Some([7; 16])] {
            let request = FilteredRequest {
                completion,
                page: 255,
                target,
            };
            let mut bytes = request.encode();
            assert_eq!(bytes[0], value as u8);
            assert_eq!(FilteredRequest::decode(&bytes)?, request);
            bytes.push(0);
            assert_eq!(FilteredRequest::decode(&bytes), Err(Error::Malformed));
        }
    }
    for malformed in [&[][..], &[0], &[3, 0], &[2, 0, 7], &[0; 17]] {
        assert_eq!(FilteredRequest::decode(malformed), Err(Error::Malformed));
    }
    Ok(())
}
