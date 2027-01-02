use super::*;

#[test]
fn spike_reports_settle_after_eight_nests_or_any_four_distinct_outposts() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = crate::quest::reward_callbacks::load_for(catalogue)?;
    let mut sites = Vec::new();
    // q115 train 2 authored journeys also bind NPC areas; count only the Spike sites.
    for row in &callbacks {
        if row.quest == "oteryn:quest.spike_task" && row.npc_area.is_some() {
            sites.push(row.key.as_str());
        }
    }
    assert_eq!(sites.len(), 5);
    let apply =
        |key: &str, tracks: &mut std::collections::BTreeMap<String, i64>| -> Result<(), String> {
            let transition = catalogue
                .transition(key)
                .ok_or_else(|| format!("missing {key}"))?;
            for change in catalogue
                .evaluate(transition, tracks, 100_000)
                .map_err(|error| format!("{key}: {error:?}"))?
            {
                tracks.insert(change.track, change.after);
            }
            Ok(())
        };
    for omitted in &sites {
        let mut tracks = std::collections::BTreeMap::new();
        apply("oteryn:quest-reward/l12-spike-parcel-accept", &mut tracks)?;
        for site in sites.iter().filter(|site| *site != omitted) {
            assert!(apply("oteryn:quest-reward/l12-spike-parcel-report", &mut tracks).is_err());
            apply(site, &mut tracks)?;
            assert!(apply(site, &mut tracks).is_err());
        }
        apply("oteryn:quest-reward/l12-spike-parcel-report", &mut tracks)?;
    }

    let mut tracks = std::collections::BTreeMap::new();
    apply("oteryn:quest-reward/l12-spike-nests-accept", &mut tracks)?;
    apply(
        "oteryn:quest-callback/spike/transform-32242-32610-11",
        &mut tracks,
    )?;
    let nest = "oteryn:quest-callback/spike/nest-32162-32507-11";
    for _ in 0..8 {
        assert!(apply("oteryn:quest-reward/l12-spike-nests-report", &mut tracks).is_err());
        apply(nest, &mut tracks)?;
    }
    assert!(apply(nest, &mut tracks).is_err());
    apply("oteryn:quest-reward/l12-spike-nests-report", &mut tracks)?;
    Ok(())
}

#[test]
fn each_mound_draw_has_one_result_and_only_the_soul_settles_release() -> Result<(), String> {
    let callbacks = crate::quest::world_callbacks::load()?;
    let mut mounds = std::collections::BTreeMap::new();
    let mut nests = 0;
    let mut pads = 0;
    for row in &callbacks {
        if let Some(range) = chances(row) {
            let p = row.selector.position.ok_or("mound position")?;
            let magic = row.effects.magic.as_ref().ok_or("mound effect")?;
            assert_eq!((magic.position, magic.effect), (Some(p), 35));
            let draws = mounds.entry((p.x, p.y, p.floor)).or_insert([0u8; 100]);
            assert_eq!(
                row.committed_message(&[])
                    .is_some_and(|text| text.contains("Gnomilly")),
                range.contains(&100)
            );
            for draw in range {
                draws[usize::from(draw - 1)] += 1;
                let phase = row
                    .storage
                    .iter()
                    .find(|s| s.track.ends_with("/release/progress"))
                    .ok_or("release phase")?;
                assert_eq!(phase.set == 2, draw >= 90);
                assert_eq!(
                    row.item_on_target.as_ref().ok_or("spirit shovel")?.reusable,
                    draw < 90
                );
            }
        } else if row.key.starts_with("oteryn:quest-callback/spike/nest-") {
            assert_eq!(row.lever, Some([19209, 19210]));
            assert_eq!(row.effects.reset_after_ms, Some(120000));
            assert!(row.storage[0].increment && row.storage[0].maximum == 8);
            assert!(matches!(
                row.state_ops[0].from,
                crate::quest::reward_callbacks::StateCondition::ElapsedLessThan { seconds: 120 }
            ));
            for before in 1..=8 {
                let change = crate::quest::QuestTrackChange {
                    track: row.storage[0].track.clone(),
                    before,
                    after: before + 1,
                };
                let message = row.committed_message(&[change]).ok_or("nest feedback")?;
                assert_eq!(message.contains("Gnombold"), before == 8);
            }
            nests += 1;
        } else if row
            .key
            .starts_with("oteryn:quest-callback/spike/transform-")
        {
            let magic = row.effects.magic.as_ref().ok_or("transformer effect")?;
            assert_eq!((magic.position, magic.effect), (row.selector.position, 11));
            assert_eq!(row.trigger, Trigger::StepIn);
            assert!(row.return_on_failure);
            assert!(matches!(
                row.state_ops[0].effect,
                crate::quest::reward_callbacks::StateMutation::SetNow
            ));
            assert_eq!((row.storage[0].minimum, row.storage[0].maximum), (1, 8));
            pads += 1;
        }
    }
    assert_eq!((mounds.len(), nests, pads), (29, 29, 2));
    assert!(mounds.contains_key(&(32067, 32715, -10)));
    assert!(mounds.values().all(|draws| *draws == [1; 100]));
    Ok(())
}
