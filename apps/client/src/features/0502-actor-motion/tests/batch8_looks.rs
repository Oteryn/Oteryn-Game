//! A creature that takes the look of an item, and its own look again.
use super::*;

const TORCH: u16 = 2_920;
/// The definition that the server sends for the torch, on the map and as a look.
const TORCH_DEFINITION: u32 = 1 + TORCH as u32;

const TORCH_TILE: ActorPosition = ActorPosition {
    x: 97,
    y: 97,
    floor: 7,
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

const TORCH_LOOK: appearance::Look = appearance::Look::Item {
    definition_ref: TORCH_DEFINITION,
};

fn with_torch<T>(
    scenario: impl FnOnce(Client, Remote, Vec<Sprite>) -> T + Send + 'static,
) -> TestResult
where
    T: Future<Output = TestResult> + 'static,
{
    if in_child_with_artwork()? {
        return Ok(());
    }
    let map = batch8_map(&[tile(TORCH_TILE, &[TORCH])]);
    let torch = batch8_sprites(&[TORCH], map.clone())?.concat();
    let setup = Setup {
        caps: WITH_MAP,
        palette: &[[255; 3]],
        map: Some(map),
        ..Setup::default()
    };
    run_with(setup, move |client, [rat, _]| scenario(client, rat, torch))
}

#[test]
fn an_item_look_replaces_the_outfit_until_the_look_is_restored() -> TestResult {
    async fn scenario(mut client: Client, rat: Remote, _: Vec<Sprite>) -> TestResult {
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
    with_torch(scenario)
}

#[test]
fn a_creature_with_an_item_look_is_drawn_as_the_item() -> TestResult {
    async fn scenario(mut client: Client, rat: Remote, torch: Vec<Sprite>) -> TestResult {
        let expected: BTreeSet<u32> = torch.iter().map(|sprite| sprite.id).collect();
        client.view.advance_presentation(Instant::now())?;
        assert_eq!(client.batch8_shown(&torch, TORCH_TILE), expected);
        assert!(client.batch8_shown(&torch, RAT_TILE).is_empty(), "before");
        client.batch8_send_look(&rat, TORCH_LOOK, 2).await?;
        assert_eq!(client.batch8_shown(&torch, RAT_TILE), expected);
        Ok(())
    }
    with_torch(scenario)
}
