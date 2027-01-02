//! The opacity options of the effects and of the missiles, from the server's frame to the alpha
//! that the shader gets.
use super::*;
use oteryn_renderer::lighting::LIT_INSTANCE_BYTES;
use wire::presentation::{self, PresentationEvent, PresentationEventKind, PresentationSource};

/// The options of the player's own, the other players' and the creatures' effects, in percent.
const PERCENT: [u8; 3] = [50, 60, 70];
const MISSILE: u32 = 1;

impl Client {
    /// The alpha of every sprite of the scene.
    fn batch21_alphas(&self) -> Vec<f32> {
        let sprites = self.view.scene().sprites();
        sprites
            .lighting
            .instance_bytes(sprites.instances())
            .as_chunks::<LIT_INSTANCE_BYTES>()
            .0
            .iter()
            .map(|chunk| {
                let alpha = &chunk[LIT_INSTANCE_BYTES - 4..];
                f32::from_ne_bytes(alpha.try_into().unwrap_or_default())
            })
            .collect()
    }

    /// The sprites that the only event of a frame of the server adds to the scene: how many of
    /// them have the alpha `percent`, and how many another one.
    async fn batch21_show(
        &mut self,
        kind: PresentationEventKind,
        percent: u8,
    ) -> Result<[isize; 2], Failure> {
        let alpha = f32::from(percent) / 100.;
        let count = |client: &Self| -> Result<[isize; 2], Failure> {
            let alphas = client.batch21_alphas();
            let same = alphas.iter().filter(|value| **value == alpha).count();
            Ok([
                isize::try_from(same)?,
                isize::try_from(alphas.len() - same)?,
            ])
        };
        // The last event is over.
        self.view.visuals.clear();
        let now = Instant::now();
        self.view.advance_presentation(now)?;
        let before = count(self)?;
        let payload = presentation::encode_presentation_batch(&[PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind,
        }])
        .map_err(|error| format!("event: {error:?}"))?;
        self.send_delta(
            presentation::STATE_DOMAIN_WORLD_PRESENTATION,
            presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
            &payload,
        )
        .await?;
        self.until(|view| view.visuals.len() == 1).await?;
        let started = self.view.visuals.iter().map(|cue| cue.received).max();
        let started = started.ok_or("no event")?;
        self.view.advance_presentation(started + FIRST_PICTURE)?;
        let after = count(self)?;
        Ok([after[0] - before[0], after[1] - before[1]])
    }
}

/// OTClient sets the opacity of the source on the effect and on the missile alike.
#[test]
fn effects_and_missiles_have_the_opacity_of_their_source() -> TestResult {
    async fn scenario(mut client: Client) -> TestResult {
        let from = OWN;
        let to = ActorPosition {
            x: OWN.x + 4,
            ..OWN
        };
        let sources = [
            (PresentationSource::Own, Some(0)),
            (PresentationSource::Others, Some(1)),
            (PresentationSource::Creatures, Some(2)),
            // No option is about the effects of the world.
            (PresentationSource::Global, None),
        ];
        for options in [[100; 3], PERCENT] {
            let mut preferences = client.view.preferences().clone();
            preferences.effect_opacity = options;
            client
                .view
                .set_preferences(preferences)
                .map_err(|error| format!("options: {error:?}"))?;
            for (source, option) in sources {
                let percent = option.map_or(100, |index: usize| options[index]);
                for kind in [
                    PresentationEventKind::MagicEffect {
                        position: to,
                        effect_id: BLOOD,
                        source,
                    },
                    PresentationEventKind::Missile {
                        from,
                        to,
                        missile_id: MISSILE,
                        source,
                    },
                ] {
                    let [same, others] = client.batch21_show(kind, percent).await?;
                    assert!(
                        same > 0 && others == 0,
                        "{kind:?} at {percent} percent: {same} sprites, {others} with another alpha"
                    );
                }
            }
        }
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let join = Join {
        caps: WITH_EFFECTS,
        own: OWN,
        others: false,
        map: None,
        clock: NOON,
    };
    joined(join, move |client, _| scenario(client))
}
