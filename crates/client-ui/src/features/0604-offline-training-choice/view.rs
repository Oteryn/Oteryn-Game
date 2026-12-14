use oteryn_client_runtime::raw_feature::loop_training::OfflineTrainingSkills;

pub fn choice_buttons(comparison_ready: bool) -> &'static [&'static str] {
    if comparison_ready {
        &[
            "Offline",
            "Start",
            "Status",
            "Stop",
            "Compare skills",
            "Train Magic",
            "Train Fist",
            "Train Club",
            "Train Sword",
            "Train Axe",
            "Train Distance",
        ]
    } else {
        &["Offline", "Start", "Status", "Stop", "Compare skills"]
    }
}

pub fn comparison_text(skills: OfflineTrainingSkills) -> String {
    let [magic, fist, club, sword, axe, distance] = skills.levels;
    let levels = format!(
        "{}: {magic}   {}: {fist}   {}: {club}\r\n{}: {sword}   {}: {axe}   {}: {distance}",
        tr!("Magic"),
        tr!("Fist"),
        tr!("Club"),
        tr!("Sword"),
        tr!("Axe"),
        tr!("Distance"),
    );
    lfmt!(
        "{}\nOffline training: {} minutes",
        levels,
        skills.pool_minutes
    )
}
