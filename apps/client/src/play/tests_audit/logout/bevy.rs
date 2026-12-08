use super::*;

#[test]
fn discarded_skills_query_can_be_requested_after_logout_refusal() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[147, 199]).await?;
        let id = hold_exiva(&link, &mut peer).await?;
        link.skills_group(0, true);
        interrupt(&link, &mut peer, id, &[2, 0, 0]).await?;
        link.skills_group(0, true);
        peer.request(388).await?;
        Ok(())
    })
}

#[test]
fn discarded_stash_confirmation_releases_stow_after_logout_refusal() -> Result<(), WireError> {
    use oteryn_client_ui::stash::ContainerStow;
    use oteryn_session::container_batch::Request;
    use std::num::NonZeroU64;

    wire_test(async {
        let (link, mut peer) = fixture(&[4, 62, 147, 601]).await?;
        let id = hold_exiva(&link, &mut peer).await?;
        let preview = NonZeroU64::MIN;
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.stash.open = true;
            mailbox.stash.container_stow = ContainerStow::Quoted {
                id: preview,
                quantity: 5,
            };
        }
        link.stash_container_request(&link.stash_panel(), Request::Confirm { preview });
        assert_eq!(
            link.stash_panel().container_stow,
            ContainerStow::Confirming(preview)
        );
        interrupt(&link, &mut peer, id, &[2, 0, 0]).await?;
        assert_eq!(link.stash_panel().container_stow, ContainerStow::Idle);
        assert!(!link.stash_panel().pending);
        Ok(())
    })
}

#[test]
fn discarded_proficiency_modify_leaves_mutations_available_after_logout_refusal()
-> Result<(), WireError> {
    use oteryn_client_runtime::weapon_proficiency_state::State;
    use oteryn_client_ui::weapon_proficiency::Intent;

    wire_test(async {
        let (link, mut peer) = fixture(&[4, 147, 195, 448]).await?;
        let id = hold_exiva(&link, &mut peer).await?;
        {
            let mut mailbox = lock(&link.mailbox);
            let panel = &mut mailbox.weapon_proficiency;
            panel.open = true;
            panel.weapon = 258;
            panel.slot = 1;
            panel.revision = 1;
            panel.shaping = Some(State {
                definition: 258,
                revision: 1,
                slots: [None, None],
                modify_dust: [1; 2],
                rank_dust: [1; 10],
                reshape_dust: 1,
                clear_dust: 1,
                orbs: 0,
            });
        }
        link.weapon_proficiency_request(Intent::Modify);
        assert!(link.weapon_proficiency_panel().pending);
        interrupt(&link, &mut peer, id, &[2, 0, 0]).await?;
        let panel = link.weapon_proficiency_panel();
        assert!(!panel.mutation_uncertain && !panel.pending);
        Ok(())
    })
}

#[test]
fn queued_badge_visibility_does_not_replay_after_logout_refusal() -> Result<(), WireError> {
    use oteryn_client_runtime::cyclopedia_character::{Badge, badge_visibility};
    use oteryn_client_ui::cyclopedia_character::Intent;

    wire_test(async {
        let (link, mut peer) = fixture(&[199]).await?;
        use oteryn_input_actions::{
            ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
        };
        assert!(
            link.cyclopedia_character_input(&[NormalizedInputEvent::Key {
                code: KeyCode::new(24).map_err(|_| "Cyclopedia key")?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control),
                repeat: false,
            }])
        );
        assert!(link.cyclopedia_character_request(Intent::Badges));
        let (id, _) = peer.request(387).await?;
        let badge = Badge::FledgelingHero;
        let earned = badge_visibility::Reply {
            earned: vec![badge],
            hidden: vec![],
        }
        .encode()
        .map_err(|_| "badge reply")?;
        peer.reply(id, CommandStatus::Accepted, &earned).await?;
        while !lock(&link.mailbox)
            .cyclopedia_character
            .badge_visibility_known
        {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(link.cyclopedia_character_request(Intent::Badges));
        let (id, _) = peer.request(387).await?;
        assert!(
            link.cyclopedia_character_request(Intent::SetBadgeVisibility {
                badge: badge.id(),
                public: false,
            })
        );
        interrupt(&link, &mut peer, id, &earned).await?;
        assert!(
            tokio::time::timeout(
                Duration::from_millis(80),
                oteryn_session::read_frame(&mut peer.0),
            )
            .await
            .is_err(),
            "the discarded badge edit must not reach the wire",
        );
        Ok(())
    })
}
