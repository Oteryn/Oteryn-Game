use super::*;

// Deterministic, bounded generated cases since the workspace has no proptest dependency.
fn samples(seed: u32) -> impl Iterator<Item = u32> {
    std::iter::successors(Some(seed.wrapping_mul(0x9e37_79b9)), |previous| {
        let mut next = *previous;
        next ^= next << 13;
        next ^= next >> 17;
        next ^= next << 5;
        Some(next)
    })
}

#[test]
fn generated_envelope_parser_is_total_and_rejects_invalid_wire_data() -> Result<(), WireError> {
    let envelope = canonical(&request()?)?;
    let text = std::str::from_utf8(&envelope)?;
    for seed in 1..=128 {
        let bytes: Vec<u8> = samples(seed).take(128).map(|n| (n >> 24) as u8).collect();
        if let Ok(value) = parse_json(&bytes) {
            assert!(
                serde_json::from_value::<Request>(value).is_err(),
                "seed {seed}"
            );
        }

        let cut = (samples(seed).nth(3).ok_or("sample missing")? as usize) % envelope.len();
        assert!(parse_json(&envelope[..cut]).is_err(), "truncation at {cut}");

        let tainted = [&envelope[..], b"\0", &bytes].concat();
        assert!(parse_json(&tainted).is_err(), "trailing data, seed {seed}");

        let duplicate = text.replacen(
            r#""params":{}"#,
            &format!(r#""params":{{"world_id":{seed},"\u0077orld_id":0}}"#),
            1,
        );
        assert!(
            parse_json(duplicate.as_bytes()).is_err(),
            "duplicate name, seed {seed}"
        );
    }
    Ok(())
}

#[test]
fn generated_equivalent_json_encodings_share_canonical_bytes() -> Result<(), WireError> {
    for sample in samples(1).take(128) {
        let integer = i64::from(sample as i32);
        let raw = format!(r#"{{"😀":{integer}.0e0,"\ue000":-0.0}}"#);
        let parsed = parse_json(raw.as_bytes())?;
        let expected = format!(r#"{{"😀":{integer},"":0}}"#);
        assert_eq!(
            canonical(&parsed)?,
            expected.as_bytes(),
            "integer {integer}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn generated_canonical_envelopes_round_trip_and_tampering_fails_closed()
-> Result<(), WireError> {
    let mut agent = agent()?;
    let base = request()?;
    for seed in 1..=64 {
        let text: String = samples(seed)
            .take(seed as usize)
            .filter_map(|n| char::from_u32(n % 0x11_0000))
            .chain(['\0', '"', '\\', '\u{2028}', '\u{10000}'])
            .collect();
        let mut request = base.clone();
        request.actor.session_ref = text;
        resign(&mut request)?;

        let encoded = canonical(&request)?;
        let parsed = parse_json(&encoded)?;
        assert_eq!(canonical(&parsed)?, encoded, "JCS round trip, seed {seed}");
        let mut decoded: Request = serde_json::from_value(parsed)?;
        verify_signature(&decoded, &decoded.signature, &key().verifying_key())?;
        decoded.actor.session_ref.push('!');
        rejected(
            &mut agent,
            &decoded,
            E::AdmBadSignature,
            &format!("changed signed string, seed {seed}"),
        )
        .await?;
    }
    assert!(agent.store.nonces.is_empty());
    Ok(())
}

#[tokio::test]
async fn generated_unsafe_jcs_integers_fail_closed() -> Result<(), WireError> {
    let mut agent = agent()?;
    let base = request()?;
    for seed in 1..=32 {
        let mut request = base.clone();
        let magnitude = (1_i64 << 53) + i64::from(seed);
        let number = if seed % 2 == 0 { magnitude } else { -magnitude };
        request.params = json!({"value": number});
        assert!(canonical(&request).is_err(), "integer {number}");
        let bytes = serde_json::to_vec(&request)?;
        let decoded: Request = serde_json::from_value(parse_json(&bytes)?)?;
        rejected(
            &mut agent,
            &decoded,
            E::AdmBadSignature,
            &format!("integer {number}"),
        )
        .await?;
    }
    assert!(agent.store.nonces.is_empty());
    Ok(())
}
