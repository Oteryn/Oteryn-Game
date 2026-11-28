use crate::party::{EntityRef, Intent, PartyPanel, party, request};

#[test]
fn party_revoke_requires_the_exact_outgoing_invitation() -> Result<(), &'static str> {
    let target = EntityRef {
        identity: [1; 16],
        generation: 2,
    };
    let mut panel = PartyPanel {
        selected: true,
        own_character_name: "Leader".into(),
        state: Some(party::PartyResult {
            disposition: party::PartyDisposition::Ok,
            shared_xp_enabled: false,
            members: vec![party::PartyEntry {
                channel: None,
                list: Vec::new(),
                handle: 1,
                name: "Leader".into(),
                leader: true,
                expires_at: 0,
                party_spell_remaining_ms: None,
            }],
            invitations: Vec::new(),
        }),
        outgoing_invitations: vec![target],
        ..PartyPanel::default()
    };
    let stale = EntityRef {
        generation: 1,
        ..target
    };
    assert!(request(&mut panel, Intent::Revoke(stale)).is_none());
    assert!(panel.pending.is_none());
    let command = request(&mut panel, Intent::Revoke(target)).ok_or("revoke not prepared")?;
    assert_eq!(command.kind, party::COMMAND_TYPE_PARTY_INTENT);
    assert_eq!(
        party::decode_party_intent(&command.payload).map_err(|_| "invalid revoke")?,
        party::PartyIntent::Revoke(target)
    );
    Ok(())
}
