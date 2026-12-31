
use super::*;
use crate::play::{PlayView, play_channel};
#[test]
fn help_page_exports_and_imports_the_active_world_minimap() -> Result<(), Box<dyn std::error::Error>>
{
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("bevy-minimap-transfer");
    std::fs::create_dir_all(&root)?;
    let export = root.join("portable.json");
    let mut app = super::super::tests::app(Page::Help, None)?;
    let (link, _, _) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), -7, &[])?;
    view.bind_test_minimap(root.join("maps"));
    app.world_mut().non_send_mut::<HostOwner>().play =
        Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let field = app
        .world_mut()
        .spawn((TransferPath, EditableText::new(export.to_string_lossy())))
        .id();
    let button = |app: &mut App, import: bool| {
        app.world_mut()
            .spawn(Transfer { import })
            .observe(transfer)
            .id()
    };
    let export_button = button(&mut app, false);
    app.world_mut().trigger(Activate {
        entity: export_button,
    });
    assert_eq!(
        app.world().non_send::<HostOwner>().settings.feedback,
        "Minimap transfer saved"
    );
    assert!(export.is_file());
    app.world_mut().trigger(Activate {
        entity: export_button,
    });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .settings
            .feedback
            .starts_with("Minimap transfer failed: "),
        "export never overwrites an existing file"
    );
    let import_button = button(&mut app, true);
    app.world_mut().trigger(Activate {
        entity: import_button,
    });
    assert_eq!(
        app.world().non_send::<HostOwner>().settings.feedback,
        "Minimap transfer saved"
    );
    app.world_mut().entity_mut(field).insert(EditableText::new(
        root.join("missing.json").to_string_lossy(),
    ));
    app.world_mut().trigger(Activate {
        entity: import_button,
    });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .settings
            .feedback
            .starts_with("Minimap transfer failed: ")
    );
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    Ok(())
}
