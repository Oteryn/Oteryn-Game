use oteryn_protocol_oteryn::premium_refusal::{
    CAPABILITY_PREMIUM_REFUSAL_V1, PremiumTriggerKind, decode_premium_refusal,
};

#[test]
fn premium_trigger_dispatches_for_every_admission_kind() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                for trigger in PremiumTriggerKind::ALL {
                    let refusal = AdmissionRefusal::PremiumRequired(trigger);
                    let authority = Authority::new(Err(refusal));

                    let (end, frames) = drive(&authority, &[bootstrap(1, 1, b"grant")]).await?;
                    assert_eq!(end, ConnectionEnd::AdmissionRefused(refusal));
                    assert!(frames.is_empty());

                    let bootstrap = oteryn_protocol_oteryn::encode_client_bootstrap(
                        &oteryn_protocol_oteryn::ClientBootstrapValue {
                            schema_revision: 1,
                            character_id: CharacterId::decode(&CHARACTER)?,
                            admission_material: b"grant",
                            client_build_id: "seam-test",
                            supported_capabilities: &[CAPABILITY_PREMIUM_REFUSAL_V1],
                        },
                    )?;
                    let (end, frames) = drive(&authority, &[bootstrap]).await?;
                    assert_eq!(end, ConnectionEnd::AdmissionRefused(refusal));
                    assert_eq!(authority.calls.get(), 2);
                    assert_eq!(frames.len(), 1);
                    let envelope = decode_wire_envelope(&frames[0])?;
                    assert_eq!(envelope.message_type(), MessageType::ProtocolError);
                    envelope.validate(oteryn_protocol_oteryn::Direction::ServerToClient, false)?;
                    assert_eq!(decode_premium_refusal(envelope.payload())?, Some(trigger));
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "premium admission transport test panicked")??;
    Ok(())
}
