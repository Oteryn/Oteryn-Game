use super::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type Written = (With<Outline>, Or<(Changed<Transform>, Changed<Visibility>)>);
/// Whether the outline shows, its shape, and how often it was written.
type Seen = (Visibility, Option<Handle<Image>>, usize);

const PANEL: WorldViewport = WorldViewport {
    origin: UVec2::new(100, 40),
    size: UVec2::new(960, 704),
};

/// How often something about the outline was written.
#[derive(Resource, Default)]
struct Writes(usize);

fn count(
    moved: Query<(), Written>,
    materials: Res<Assets<OutlineMaterial>>,
    mut writes: ResMut<Writes>,
) {
    writes.0 += moved.iter().count() + usize::from(materials.is_changed());
}

/// A shape of 64 x 32 source pixels at twice its size.
fn lit(images: &mut Assets<Image>) -> Lit {
    Lit {
        shape: images.add(Image::default()),
        place: Rect::from_corners(Vec2::new(200., 100.), Vec2::new(328., 164.)),
        zoom: 2.,
    }
}

#[test]
fn the_outline_covers_the_shape_and_one_source_pixel_around_it() {
    let lit = lit(&mut Assets::default());
    for factor in [1., 2.] {
        let at = over(&lit, PANEL, factor);
        // The rectangle has its corners half a unit from its middle.
        let corner = |x: f32, y: f32| {
            at.transform_point(Vec3::new(x, y, 0.)).truncate() * factor * Vec2::new(1., -1.)
                + PANEL.origin.as_vec2()
                + PANEL.size.as_vec2() / 2.
        };
        assert_eq!(corner(-0.5, 0.5), Vec2::new(198., 98.), "{factor}");
        assert_eq!(corner(0.5, -0.5), Vec2::new(330., 166.), "{factor}");
        assert_eq!(at.translation.z, DEPTH);
    }
}

#[test]
fn the_outline_shows_with_the_lit_thing_and_is_written_only_when_that_changes() -> TestResult {
    let mut app = App::new();
    app.insert_resource(PANEL)
        .insert_resource(MapPicture)
        .init_resource::<Writes>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<OutlineMaterial>>()
        .add_systems(Startup, setup)
        .add_systems(Update, (project, count).chain());
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    let highlight = app.world_mut().spawn(Outlined::default()).id();
    app.update();
    let mut show = |next: Option<Lit>| -> TestResult<Seen> {
        let world = app.world_mut();
        world.entity_mut(highlight).insert(Outlined(next));
        world.resource_mut::<Writes>().0 = 0;
        app.update();
        let world = app.world_mut();
        let (visibility, material) = world
            .query_filtered::<(&Visibility, &MeshMaterial2d<OutlineMaterial>), With<Outline>>()
            .single(world)?;
        let (visibility, material) = (*visibility, material.0.clone());
        let shape = world
            .resource::<Assets<OutlineMaterial>>()
            .get(&material)
            .and_then(|material| material.shape.clone());
        Ok((visibility, shape, world.resource::<Writes>().0))
    };
    let mut images = Assets::default();
    let first = lit(&mut images);
    assert_eq!(show(None)?, (Visibility::Hidden, None, 0), "no target");

    let shape = Some(first.shape.clone());
    let (visibility, shown, writes) = show(Some(first.clone()))?;
    assert_eq!((visibility, &shown), (Visibility::Visible, &shape));
    assert!(writes > 0);
    let still = show(Some(first.clone()))?;
    assert_eq!(still, (Visibility::Visible, shape.clone(), 0), "at rest");

    let mut moved = first;
    moved.place.min.x += 1.;
    moved.place.max.x += 1.;
    let moving = show(Some(moved))?;
    assert_eq!(moving, (Visibility::Visible, shape, 1), "only its place");

    let (visibility, ..) = show(None)?;
    assert_eq!(visibility, Visibility::Hidden, "the pointer left");
    Ok(())
}
