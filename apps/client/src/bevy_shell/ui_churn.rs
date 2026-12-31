//! Developer build only: which code writes interface components, and how often the layout runs.
//! An idle interface should write nothing. Component and source names only.
use bevy::{
    prelude::*,
    text::ComputedTextBlock,
    ui::{ContentSize, UiGlobalTransform},
};
use std::collections::HashMap;

const FRAMES: u32 = 120;

#[derive(Resource, Default)]
struct Churn {
    frames: u32,
    layouts: u32,
    writes: HashMap<(&'static str, String), u32>,
}

pub(super) fn install(app: &mut App) {
    if std::env::var("OTERYN_FRAME_PROFILE").as_deref() != Ok("1") {
        return;
    }
    app.init_resource::<Churn>();
    macro_rules! watch {
        ($($component:ty),*) => {$(
            app.add_systems(Last, count::<$component>.before(report));
        )*};
    }
    watch!(
        Node,
        ContentSize,
        ScrollPosition,
        UiTransform,
        Children,
        Text,
        TextFont,
        TextColor,
        ComputedTextBlock,
        ImageNode,
        BackgroundColor,
        BorderColor,
        Visibility,
        InheritedVisibility,
        ComputedNode,
        UiGlobalTransform
    );
    app.add_systems(Last, report).add_systems(
        PostUpdate,
        (|mut churn: ResMut<Churn>| churn.layouts += 1).in_set(bevy::ui::UiSystems::Layout),
    );
}

fn count<T: Component>(mut churn: ResMut<Churn>, changed: Query<Ref<T>, (Changed<T>, With<Node>)>) {
    for item in &changed {
        let source = item
            .changed_by()
            .into_option()
            .map(|at| format!("{}:{}", at.file(), at.line()))
            .unwrap_or_default();
        let name = std::any::type_name::<T>().rsplit("::").next().unwrap_or("");
        *churn.writes.entry((name, source)).or_default() += 1;
    }
}

fn report(mut churn: ResMut<Churn>) {
    churn.frames += 1;
    if churn.frames < FRAMES {
        return;
    }
    let seen = std::mem::take(&mut *churn);
    let mut rows: Vec<_> = seen.writes.into_iter().collect();
    rows.sort_unstable_by_key(|row| std::cmp::Reverse(row.1));
    eprintln!("ui_churn layouts={}/{FRAMES}", seen.layouts);
    for ((component, source), writes) in rows.into_iter().take(40) {
        eprintln!("ui_churn {writes} {component} {source}");
    }
}
