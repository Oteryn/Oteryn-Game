#[test]
fn premium_trigger_dispatches_for_every_admission_kind() -> Result<(), Box<dyn Error>> {
    run(async {
        for trigger in oteryn_protocol_oteryn::premium_refusal::PremiumTriggerKind::ALL {
            let refusal = AdmissionRefusal::PremiumRequired(trigger);
            let authority = Authority::new(Err(refusal));
            let (end, frames) = drive(&authority, &[bootstrap(1, 1, b"grant")]).await?;
            assert_eq!(end, ConnectionEnd::AdmissionRefused(refusal));
            assert_eq!(authority.calls.get(), 1);
            assert_eq!(frames.len(), 1);
            let envelope = decode_wire_envelope(&frames[0])?;
            assert_eq!(envelope.message_type(), MessageType::ProtocolError);
            assert_eq!(
                oteryn_protocol_oteryn::premium_refusal::decode_premium_refusal(
                    envelope.payload()
                )?,
                Some(trigger)
            );
        }
        Ok(())
    })
}
