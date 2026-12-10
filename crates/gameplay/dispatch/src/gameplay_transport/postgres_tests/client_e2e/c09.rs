use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::world_interaction::{Action, Command, Target, send};

#[test]
fn client_e2e_c09_food_regenerates_vitals_and_full_refusal_preserves_the_stack() -> TestResult {
    let name =
        stringify!(client_e2e_c09_food_regenerates_vitals_and_full_refusal_preserves_the_stack);
    for full in [false, true] {
        super::potion_case(super::Case::ClientFood { full }, name)?;
    }
    Ok(())
}

pub(super) async fn eat(
    client: &mut oteryn_session::Session<tokio::io::DuplexStream>,
) -> TestResult<String> {
    let item = client
        .inventory()
        .and_then(|view| view.entries.first())
        .ok_or("food item")?;
    assert_eq!(item.count.get(), 3);
    Ok(send(
        client,
        &Command {
            target: Target::Item(item.handle),
            action: Action::Use,
            selection: None,
        },
    )
    .await?)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    full: bool,
) -> TestResult {
    support::play(owner, admitted, async |mut client| {
        let before = *client.actor_vitals().ok_or("initial food vitals")?;
        let stack = |client: &oteryn_session::Session<_>| {
            client
                .inventory()?
                .entries
                .first()
                .map(|item| item.count.get())
        };
        let feedback = eat(&mut client).await?;
        if full {
            assert_eq!(feedback, "Use: already full");
            assert_eq!(stack(&client), Some(3));
            assert_eq!(client.actor_vitals(), Some(&before));
        } else {
            assert_eq!(feedback, "Use: completed");
            support::wait_for(&mut client, |client| stack(client) == Some(2)).await?;
            let clock =
                super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
            let start = owner.owner_now().get();
            clock.set(start + 6_000_000);
            support::wait_for(&mut client, |client| {
                client.actor_vitals().is_some_and(|vitals| {
                    vitals.health > before.health && vitals.mana > before.mana
                })
            })
            .await?;
        }
        Ok(())
    })
    .await
}
