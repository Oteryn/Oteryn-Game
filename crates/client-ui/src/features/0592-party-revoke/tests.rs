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

#[test]
fn party_icons_map_shield_two_to_outgoing_and_shield_one_to_incoming() {
    use oteryn_client_runtime::party_skull::PartyIcon;
    let invited = EntityRef {
        identity: [3; 16],
        generation: 1,
    };
    let inviter = EntityRef {
        identity: [4; 16],
        generation: 1,
    };
    let mut panel = PartyPanel::default();
    // Server party_skull.rs: `invited_by_observer` gives shield 2, `invites_observer` shield 1.
    crate::party::replace_outgoing_invitations(
        &mut panel,
        &[
            PartyIcon {
                entity: invited,
                shield: 2,
                skull: 0,
            },
            PartyIcon {
                entity: inviter,
                shield: 1,
                skull: 0,
            },
        ],
    );
    assert_eq!(panel.outgoing_invitations, vec![invited]);
}
