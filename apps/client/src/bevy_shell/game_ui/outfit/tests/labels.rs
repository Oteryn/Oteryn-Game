//! Palette parts, catalogue labels and mounts.
use super::*;

#[test]
fn palette_tabs_route_swatches_to_selected_part_only() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _outbox) = editor_app()?;
    let tab = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(id, action)| matches!(action.kind, Kind::ColourPart(2)).then_some(id))
        .ok_or("secondary colour tab")?;
    app.world_mut().trigger(Activate { entity: tab });
    app.update();
    let cells: Vec<_> = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .filter_map(|(id, action)| match &action.kind {
            Kind::Colour(part, index) => Some((id, *part, *index)),
            _ => None,
        })
        .collect();
    assert_eq!(cells.len(), 133);
    assert!(cells.iter().all(|(_, part, _)| *part == 2));
    let cell = cells
        .iter()
        .find(|(_, _, index)| *index == 132)
        .ok_or("last colour")?
        .0;
    app.world_mut().trigger(Activate { entity: cell });
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .fields[3],
        "0,0,132,0"
    );
    Ok(())
}

#[test]
fn catalogue_labels_do_not_change_server_keys() -> Result<(), Box<dyn std::error::Error>> {
    let mut p = panel();
    let key = "oteryn:content.outfit.citizen_outfits";
    let mount = "oteryn:content.mount.night_horse";
    let catalogue = p.catalogue.as_mut().ok_or("fixture")?;
    catalogue.outfits[0].key = key.into();
    catalogue.mounts.push(mount.into());
    assert_eq!(appearance_name(key), caption("Citizen"));
    assert_eq!(
        appearance_name("oteryn:outfit.barbarian"),
        caption("Barbarian")
    );
    assert_eq!(appearance_name(mount), "Night Horse");
    assert_eq!(appearance_name("catalogue familiar"), "catalogue familiar");
    assert!(search::matches(mount, "night horse"));
    assert!(search::matches(key, caption("Citizen")));
    assert!(edit(&mut p, &Kind::Outfit(key.into())));
    assert!(edit(&mut p, &Kind::Mount(mount.into())));
    assert_eq!(p.fields[0], key);
    assert_eq!(p.fields[2], mount);
    Ok(())
}

#[test]
fn citizen_variants_keep_separate_choices_and_consistent_preview_labels()
-> Result<(), Box<dyn std::error::Error>> {
    let mut p = panel();
    let keys = [
        "oteryn:content.outfit.citizen_outfits",
        "oteryn:outfit.citizen",
    ];
    for (outfit, key) in p
        .catalogue
        .as_mut()
        .ok_or("catalogue")?
        .outfits
        .iter_mut()
        .zip(keys)
    {
        outfit.key = key.to_owned();
    }
    for (index, key) in keys.iter().enumerate() {
        assert!(edit(&mut p, &Kind::Outfit(key.to_string())));
        assert_eq!(p.fields[0], *key);
        let labels = outfit_labels(&p);
        assert_eq!(labels.len(), 2);
        assert_eq!(
            labels[p.fields[0].as_str()],
            format!("{} ({})", caption("Citizen"), index + 1)
        );
    }
    Ok(())
}

#[test]
fn mount_tab_exposes_mounts_without_changing_draft() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _outbox) = editor_app()?;
    for mounts in [true, false] {
        let tab = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(id, action)| {
                matches!(action.kind,Kind::MountTab(value) if value == mounts).then_some(id)
            })
            .ok_or("missing tab")?;
        app.world_mut().trigger(Activate { entity: tab });
        app.update();
        let mut actions = app.world_mut().query::<&Action>();
        assert_eq!(
            actions
                .iter(app.world())
                .any(|a| matches!(&a.kind,Kind::Mount(key) if key=="horse")),
            mounts
        );
        assert_eq!(
            actions
                .iter(app.world())
                .any(|a| matches!(&a.kind,Kind::Outfit(key) if key=="knight")),
            !mounts
        );
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .appearance_panel()
                .fields,
            panel().fields
        );
    }
    Ok(())
}
