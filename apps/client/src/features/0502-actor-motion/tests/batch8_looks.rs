//! A creature that takes the look of an item, and its own look again.
use super::*;

/// The definition that the server sends for a torch as a look.
const TORCH_LOOK: appearance::Look = appearance::Look::Item {
    definition_ref: 2_921,
};

impl Client {
    /// The server gives the creature `look`, the `revision`th since the join.
    async fn batch8_send_look(
        &mut self,
        rat: &Remote,
        look: appearance::Look,
        revision: u64,
    ) -> TestResult {
        let context = appearance::Context {
            content_generation: [1; 32],
            cosmetics_digest: [2; 32],
        };
        let entity = rat.entity.entity;
        let mappings = appearance::Mappings {
            context,
            upserts: vec![appearance::Binding {
                context,
                appearance_ref: 2,
                entity,
                root_revision: revision,
                condition_revision: 1,
                owner_time_us: 1,
                look: look.clone(),
                selection_revision: None,
                forge_stacks: None,
            }],
            forgets: Vec::new(),
        }
        .encode()
        .map_err(|error| format!("appearance: {error:?}"))?;
        self.send_delta(
            appearance::STATE_DOMAIN_APPEARANCE,
            appearance::DELTA_TYPE_APPEARANCE_MAPPINGS,
            &mappings,
        )
        .await?;
        self.tick_until(|view| {
            view.appearances
                .iter()
                .any(|entry| entry.entity.entity == entity && entry.look.as_ref() == Some(&look))
        })
        .await?;
        self.view.advance_presentation(Instant::now())?;
        Ok(())
    }
}

#[test]
fn an_item_look_replaces_the_outfit_until_the_look_is_restored() -> TestResult {
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        let tile = client.tile(&rat);
        client.view.advance_presentation(Instant::now())?;
        client.assert_drawn(&rat, StepDirection::West, tile, "before")?;

        client.batch8_send_look(&rat, TORCH_LOOK, 2).await?;
        let still = rat.sightings(&client.view)?;
        assert!(still.is_empty(), "the outfit is still at {still:?}");

        let outfit = appearance::Look::Outfit {
            look_type: RAT,
            colours: [0; 4],
            addons: 0,
        };
        client.batch8_send_look(&rat, outfit, 3).await?;
        client.assert_drawn(&rat, StepDirection::West, tile, "in its own look again")
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let map = batch8_map(&[]);
    batch8_sprites(&[], map.clone())?;
    let setup = Setup {
        caps: WITH_MAP,
        palette: &[[255; 3]],
        map: Some(map),
        ..Setup::default()
    };
    run_with(setup, scenario)
}
