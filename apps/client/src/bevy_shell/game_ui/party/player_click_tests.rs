//! Inviting a player from the world menu, then the server's accept, in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors};
use crate::bevy_shell::game_ui::hud_panes::{Side, SidebarArrow};
use oteryn_client_runtime::{
    party::{PartyResponse, party},
    party_skull,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, CommandStatus, EntityKind, SessionEvent};

const PARTNER: EntityRef = EntityRef {
    identity: [4; 16],
    generation: 8,
};
/// `ShieldBlue` of the reference: a member of the player's party.
const MEMBER_SHIELD: u8 = 3;

/// The server's answer with this roster, the first name leading.
fn roster(names: &[&str]) -> TestResult<PartyResponse> {
    let view = party::PartyResult {
        disposition: party::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members: (1_u64..)
            .zip(names)
            .map(|(handle, name)| party::PartyEntry {
                channel: None,
                list: Vec::new(),
                handle,
                name: (*name).to_owned(),
                leader: handle == 1,
                expires_at: 0,
                party_spell_remaining_ms: None,
            })
            .collect(),
        invitations: Vec::new(),
    };
    let bytes = party::encode_party_result(&view).map_err(|error| format!("{error:?}"))?;
    Ok(PartyResponse {
        status: CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    })
}

/// The party list row that carries the partner's name.
fn partner_row(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    let texts: Vec<_> = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .filter(|(_, text)| text.0.contains("Partner"))
        .map(|(entity, _)| entity)
        .collect();
    texts.into_iter().find_map(|mut entity| {
        loop {
            if world
                .get::<Name>(entity)
                .is_some_and(|name| name.as_str() == "party.member")
            {
                return Some(entity);
            }
            entity = world.get::<ChildOf>(entity)?.parent();
        }
    })
}

/// The party shield in the partner's battle row, the only row there.
fn shield(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name, &Node)>()
        .iter(world)
        .find(|(_, name, node)| {
            name.as_str() == "Battle party shield" && node.display != Display::None
        })
        .map(|(entity, ..)| entity)
}

/// The party and the battle list are both read in full, so this runs in the larger window only.
#[test]
fn an_invited_player_who_accepts_gets_a_member_row_and_a_shield() -> TestResult {
    scenario(|| {
        let partner = actor(EntityKind::Player, PARTNER, "Partner", [101, 100]);
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            outbox.bevy_party_selected(true, true, "Leader");
            outbox.bevy_pvp_initialize();
            show_actors(owner, vec![partner])?;
            outbox.battle_publish(None, Some(7), std::slice::from_ref(&partner));
            Ok(())
        })?;
        // The opened party list would minimise the battle list below it in one full sidebar.
        client.click("the arrow for a second sidebar", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &SidebarArrow)>()
                .iter(world)
                .find_map(|(entity, arrow)| {
                    (arrow.side == Side::Right && arrow.add).then_some(entity)
                })
        })?;
        // The client learns that the player is in no party yet.
        client.link()?.open_party();
        let outbox = client.outbox.clone();
        client.command("party query", |command| {
            outbox.fixture_party_command(command)
        })?;
        outbox.bevy_party_response(&roster(&[])?);
        client.link()?.party_close();
        client.drain();

        client.right_click_tile(TileCoord::new(101, 100))?;
        client.choose("Invite to Party")?;
        let invite = client.command("party invite", |command| {
            outbox
                .fixture_party_command(command)
                .filter(|command| command.kind == party::COMMAND_TYPE_PARTY_INTENT)
        })?;
        assert_eq!(
            party::decode_party_intent(&invite.payload).map_err(|error| format!("{error:?}"))?,
            party::PartyIntent::Invite(PARTNER)
        );
        let invited = roster(&["Leader"])?;
        outbox.bevy_party_response(&invited);
        client.wait("the player's own party", |app| {
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .is_some_and(|play| play.link.party_panel().is_leader())
        })?;
        assert_eq!(partner_row(&mut client.app), None, "invited, not a member");
        assert_eq!(shield(&mut client.app), None, "invited, not a member");

        // The partner accepts: the server marks the player and adds the member.
        let icons = party_skull::encode_party_icons(&[party_skull::PartyIcon {
            entity: PARTNER,
            shield: MEMBER_SHIELD,
            skull: 0,
        }])
        .map_err(|error| format!("{error:?}"))?;
        let icons =
            party_skull::decode_party_icons(&icons).map_err(|error| format!("{error:?}"))?;
        outbox.push(vec![SessionEvent::PartyIcons(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: icons,
        })]);
        let accepted = roster(&["Leader", "Partner"])?;
        client.wait("the partner's member row", |app| {
            // The open list asks for the roster again; every question gets the new one.
            outbox.bevy_party_response(&accepted);
            partner_row(app).is_some()
        })?;
        client.shown("the partner's shield", shield)?;
        Ok(())
    })
}
