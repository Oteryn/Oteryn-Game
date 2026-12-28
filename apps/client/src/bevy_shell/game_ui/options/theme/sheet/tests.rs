use super::*;
type TestResult = Result<(), Box<dyn std::error::Error>>;

type Row = (Role, &'static str, &'static [f32]);
const OTERYN: &[Row] = &[
    (Role::Header, "fill", &[27., 43., 35.]),
    (Role::Header, "border", &[105., 95., 68.]),
    (Role::Panel, "fill", &[32., 46., 39.]),
    (Role::Panel, "border", &[105., 95., 68.]),
    (Role::Inset, "fill", &[20., 34., 28.]),
    (Role::Inset, "border", &[105., 95., 68.]),
    (Role::Button, "fill", &[56., 72., 58.]),
    (Role::Button, "border", &[105., 95., 68.]),
    (Role::Selected, "fill", &[62., 73., 56.]),
    (Role::Selected, "border", &[105., 95., 68.]),
    (Role::Primary, "fill", &[215., 171., 100.]),
    (Role::Primary, "border", &[105., 95., 68.]),
    (Role::Text, "text", &[238., 233., 217.]),
    (Role::Muted, "text", &[185., 192., 173.]),
    (Role::Accent, "text", &[230., 207., 151.]),
    (Role::OnPrimary, "text", &[44., 35., 19.]),
];
const SOFT: &[Row] = &[
    (Role::Header, "fill", &[200., 214., 202.]),
    (Role::Header, "border", &[137., 156., 144.]),
    (Role::Panel, "fill", &[230., 235., 228.]),
    (Role::Panel, "border", &[137., 156., 144.]),
    (Role::Inset, "fill", &[244., 246., 240.]),
    (Role::Inset, "border", &[137., 156., 144.]),
    (Role::Button, "fill", &[224., 232., 223.]),
    (Role::Button, "border", &[137., 156., 144.]),
    (Role::Selected, "fill", &[187., 212., 195.]),
    (Role::Selected, "border", &[137., 156., 144.]),
    (Role::Primary, "fill", &[53., 95., 81.]),
    (Role::Primary, "border", &[137., 156., 144.]),
    (Role::Text, "text", &[36., 53., 47.]),
    (Role::Muted, "text", &[69., 89., 79.]),
    (Role::Accent, "text", &[40., 88., 77.]),
    (Role::OnPrimary, "text", &[255., 255., 255.]),
];
const CLASSIC: &[Row] = &[
    (Role::Header, "fill", &[73., 73., 69.]),
    (Role::Header, "border", &[37., 37., 35.]),
    (Role::Panel, "fill", &[62., 62., 59.]),
    (Role::Panel, "border", &[37., 37., 35.]),
    (Role::Inset, "fill", &[48., 48., 46.]),
    (Role::Inset, "border", &[37., 37., 35.]),
    (Role::Button, "fill", &[80., 80., 77.]),
    (Role::Button, "border", &[37., 37., 35.]),
    (Role::Selected, "fill", &[89., 89., 85.]),
    (Role::Selected, "border", &[37., 37., 35.]),
    (Role::Primary, "fill", &[80., 80., 77.]),
    (Role::Primary, "border", &[37., 37., 35.]),
    (Role::Text, "text", &[236., 235., 230.]),
    (Role::Muted, "text", &[193., 192., 185.]),
    (Role::Accent, "text", &[240., 217., 140.]),
    (Role::OnPrimary, "text", &[255., 242., 181.]),
];
const ENTRY: &[Row] = &[
    (Role::TextShadow, "shadow 0", &[12., 13., 16., 150.]),
    (Role::LoginBackdrop, "fill", &[17., 26., 22.]),
    (Role::LoginSceneShade, "top 0", &[5., 4., 17., 66.]),
    (Role::LoginSceneShade, "top 45", &[0., 0., 0., 0.]),
    (Role::LoginSceneShade, "top 100", &[18., 19., 31., 21.]),
    (Role::LoginLogoShadow, "text", &[12., 9., 18.]),
    (Role::LoginCard, "fill", &[54., 56., 63.]),
    (Role::LoginCard, "border", &[20., 21., 23.]),
    (Role::LoginCard, "shadow 0", &[0., 0., 0., 165.]),
    (Role::LoginCardTitle, "fill", &[34., 36., 43.]),
    (Role::LoginCardTitle, "text", &[235., 233., 226.]),
    (Role::LoginBody, "text", &[233., 233., 230.]),
    (Role::LoginNote, "text", &[255., 255., 255.]),
    (Role::LoginNoteMuted, "text", &[201., 202., 208.]),
    (Role::LoginFieldLabel, "text", &[230., 233., 220.]),
    (Role::LoginRule, "border", &[31., 32., 36.]),
    (Role::LoginButton, "fill", &[54., 56., 63.]),
    (Role::LoginButton, "top 0", &[0., 0., 0., 60.]),
    (Role::LoginButton, "top 55", &[0., 0., 0., 0.]),
    (Role::LoginButton, "top 100", &[255., 255., 255., 9.]),
    (Role::LoginButton, "border", &[19., 21., 24.]),
    (Role::LoginButton, "text", &[232., 230., 222.]),
    (Role::LoginButton, "shadow 0", &[0., 0., 0., 150.]),
    (Role::LoginPrimary, "fill", &[54., 56., 63.]),
    (Role::LoginPrimary, "top 0", &[104., 67., 48.]),
    (Role::LoginPrimary, "top 100", &[135., 88., 60.]),
    (Role::LoginPrimary, "border", &[20., 21., 23.]),
    (Role::LoginPrimary, "text", &[255., 239., 205.]),
    (Role::LoginPrimary, "shadow 0", &[0., 0., 0., 150.]),
    (Role::LoginPrimaryIcon, "text", &[255., 215., 132.]),
    (
        Role::LoginPrimaryGlow,
        "shadow 0",
        &[255., 188.7, 81.6, 35.7],
    ),
    (Role::LoginLink, "fill", &[0., 0., 0., 0.]),
    (Role::LoginLink, "border", &[0., 0., 0., 0.]),
    (Role::LoginLink, "text", &[232., 230., 222.]),
    (Role::LoginLinkRule, "fill", &[215., 209., 196.]),
    (Role::LoginSceneButton, "fill", &[17., 23., 32., 185.]),
    (Role::LoginSceneButton, "top 0", &[0., 0., 0., 60.]),
    (Role::LoginSceneButton, "top 55", &[0., 0., 0., 0.]),
    (Role::LoginSceneButton, "top 100", &[255., 255., 255., 9.]),
    (Role::LoginSceneButton, "border", &[19., 21., 24.]),
    (Role::LoginSceneButton, "text", &[255., 255., 255.]),
    (Role::LoginSceneButton, "shadow 0", &[0., 0., 0., 150.]),
    (Role::LoginShieldSecond, "text", &[100., 185., 255.]),
    (Role::QuickScrim, "fill", &[6., 7., 17., 159.]),
    (Role::QuickButton, "text", &[232., 233., 238.]),
    (Role::QuickSelected, "fill", &[80., 71., 55.]),
    (Role::QuickSelected, "top 0", &[0., 0., 0., 60.]),
    (Role::QuickSelected, "top 55", &[0., 0., 0., 0.]),
    (Role::QuickSelected, "top 100", &[255., 255., 255., 9.]),
    (Role::QuickSelected, "border", &[177., 154., 101.]),
    (Role::QuickSelected, "text", &[255., 223., 154.]),
    (Role::QuickSelected, "shadow 0", &[0., 0., 0., 150.]),
    (Role::QuickApply, "fill", &[115., 76., 53.]),
    (Role::QuickApply, "top 0", &[0., 0., 0., 60.]),
    (Role::QuickApply, "top 55", &[0., 0., 0., 0.]),
    (Role::QuickApply, "top 100", &[255., 255., 255., 9.]),
    (Role::QuickApply, "border", &[177., 154., 101.]),
    (Role::QuickApply, "text", &[255., 223., 154.]),
    (Role::QuickApply, "shadow 0", &[0., 0., 0., 150.]),
    (Role::HelpScrim, "fill", &[0., 8., 7., 160.]),
    (Role::HelpCard, "fill", &[54., 56., 63.]),
    (Role::HelpCard, "border", &[194., 164., 105., 150.]),
    (Role::HelpCard, "text", &[230., 233., 220.]),
    (Role::HelpTitle, "text", &[231., 197., 138.]),
    (Role::HelpButton, "fill", &[0., 0., 0., 0.]),
    (Role::HelpButton, "border", &[194., 164., 105., 150.]),
    (Role::HelpButton, "text", &[231., 197., 138.]),
    (Role::HelpRow, "fill", &[0., 0., 0., 0.]),
    (Role::HelpRow, "border", &[166., 164., 125., 38.]),
    (Role::HelpRow, "text", &[230., 233., 220.]),
    (Role::HelpHover, "fill", &[224., 195., 130., 29.]),
    (Role::HelpPressed, "fill", &[224., 195., 130., 60.]),
    (Role::HelpChevron, "border", &[194., 164., 105., 150.]),
    (Role::NewsScrim, "fill", &[1., 10., 7., 178.]),
    (Role::NewsPanel, "right 0", &[32., 49., 40.]),
    (Role::NewsPanel, "right 100", &[19., 34., 28.]),
    (Role::NewsPanel, "border", &[158., 133., 86.]),
    (Role::NewsPanel, "text", &[246., 234., 209.]),
    (Role::NewsPage, "fill", &[5., 17., 13., 135.]),
    (Role::NewsPage, "border", &[205., 179., 116., 95.]),
    (Role::NewsPage, "text", &[212., 221., 211.]),
    (Role::NewsHint, "fill", &[6., 18., 14., 110.]),
    (Role::NewsHint, "border", &[205., 179., 116., 95.]),
    (Role::NewsHint, "text", &[212., 221., 211.]),
    (Role::NewsButton, "fill", &[0., 0., 0., 0.]),
    (Role::NewsButton, "border", &[205., 179., 116., 95.]),
    (Role::NewsButton, "text", &[246., 234., 209.]),
    (Role::NewsButtonHover, "fill", &[57., 77., 59.]),
    (Role::NewsButtonHover, "border", &[231., 198., 134.]),
    (Role::NewsButtonSelected, "fill", &[47., 66., 50.]),
    (Role::NewsButtonSelected, "border", &[231., 198., 134.]),
    (Role::NewsButtonPressed, "fill", &[69., 77., 51.]),
    (Role::NewsClose, "fill", &[231., 198., 134.]),
    (Role::NewsClose, "border", &[205., 179., 116., 95.]),
    (Role::NewsClose, "text", &[39., 31., 15.]),
    (Role::NewsCloseHover, "fill", &[247., 217., 158.]),
    (Role::NewsCloseHover, "border", &[231., 198., 134.]),
    (Role::NewsClosePressed, "fill", &[210., 172., 111.]),
    (Role::LauncherShade, "fill", &[11., 24., 19., 170.]),
    (Role::LauncherCard, "fill", &[22., 36., 28., 246.]),
    (Role::LauncherCard, "border", &[115., 105., 78.]),
    (Role::LauncherCard, "text", &[214., 219., 205.]),
    (Role::LauncherTitle, "text", &[248., 236., 208.]),
    (Role::LauncherPrimary, "fill", &[210., 179., 121.]),
    (Role::LauncherPrimary, "border", &[148., 130., 86.]),
    (Role::LauncherPrimary, "text", &[41., 36., 23.]),
    (Role::LauncherButton, "fill", &[34., 46., 38.]),
    (Role::LauncherButton, "border", &[148., 130., 86.]),
    (Role::LauncherButton, "text", &[234., 226., 204.]),
    (Role::Mast, "fill", &[40., 42., 50.]),
    (Role::Mast, "border", &[243., 203., 128., 64.]),
    (Role::Mast, "text", &[210., 211., 195.]),
    (Role::MastBrand, "text", &[227., 200., 142.]),
    (Role::MastFooter, "fill", &[40., 42., 50., 255.]),
    (Role::MastKey, "border", &[102., 105., 115.]),
    (Role::MastStep, "fill", &[0., 0., 0., 0.]),
    (Role::MastStep, "border", &[200., 202., 211.]),
    (Role::MastStep, "text", &[198., 201., 211.]),
    (Role::MastStepCurrent, "fill", &[227., 200., 142.]),
    (Role::MastStepCurrent, "border", &[227., 200., 142.]),
    (Role::MastStepCurrent, "text", &[227., 200., 142.]),
    (Role::SelectionScrim, "fill", &[0., 0., 0., 178.5]),
    (Role::SelectionWall, "fill", &[25., 25., 25.]),
    (Role::SelectionBoard, "border", &[93., 93., 93., 166.]),
    (Role::SelectionWash, "fill", &[12., 12., 12., 20.]),
    (Role::SelectionPanel, "fill", &[53., 53., 53.]),
    (Role::SelectionPanel, "bottom 0", &[67., 67., 67.]),
    (Role::SelectionPanel, "bottom 100", &[54., 54., 54.]),
    (Role::SelectionPanel, "border", &[23., 23., 23.]),
    (Role::SelectionPanel, "shadow 0", &[5., 5., 5., 168.]),
    (Role::SelectionPanel, "shadow 1", &[18., 18., 18., 218.]),
    (Role::SelectionHeading, "fill", &[36., 36., 36.]),
    (Role::SelectionHeading, "border", &[36., 36., 36.]),
    (Role::SelectionFooter, "fill", &[55., 55., 55.]),
    (Role::SelectionFooter, "border", &[36., 36., 36.]),
    (Role::SelectionList, "fill", &[39., 39., 39.]),
    (Role::SelectionList, "border", &[36., 36., 36.]),
    (Role::SelectionText, "text", &[237., 236., 232.]),
    (Role::SelectionMuted, "text", &[191., 191., 191.]),
    (Role::SelectionRow, "fill", &[57., 57., 57.]),
    (Role::SelectionRow, "bottom 0", &[70., 70., 70.]),
    (Role::SelectionRow, "bottom 100", &[54., 54., 54.]),
    (Role::SelectionRow, "border", &[90., 90., 90.]),
    (Role::SelectionRow, "border low", &[31., 31., 31.]),
    (Role::SelectionRowSelected, "fill", &[75., 75., 75.]),
    (Role::SelectionRowSelected, "bottom 0", &[96., 96., 96.]),
    (Role::SelectionRowSelected, "bottom 100", &[75., 75., 75.]),
    (Role::SelectionRowSelected, "border", &[231., 203., 148.]),
    (Role::SelectionRowDisabled, "fill", &[39., 39., 39.]),
    (Role::SelectionRowDisabled, "border", &[52., 52., 52.]),
    (Role::SelectionRowDisabled, "border low", &[29., 29., 29.]),
    (Role::SelectionRowDisabled, "text", &[138., 138., 138.]),
    (Role::SelectionRowVeil, "fill", &[35., 35., 35., 96.]),
    (Role::SelectionHover, "fill", &[255., 255., 255., 18.]),
    (Role::SelectionPressed, "fill", &[0., 0., 0., 56.]),
    (Role::SelectionButton, "fill", &[58., 58., 58.]),
    (Role::SelectionButton, "bottom 0", &[81., 81., 81.]),
    (Role::SelectionButton, "bottom 100", &[58., 58., 58.]),
    (Role::SelectionButton, "border", &[117., 117., 117.]),
    (Role::SelectionButton, "border low", &[24., 24., 24.]),
    (Role::SelectionButton, "text", &[237., 236., 232.]),
    (Role::SelectionButtonPrimary, "fill", &[81., 81., 81.]),
    (
        Role::SelectionButtonPrimary,
        "bottom 0",
        &[112., 112., 112.],
    ),
    (Role::SelectionButtonPrimary, "bottom 100", &[81., 81., 81.]),
    (Role::SelectionButtonPrimary, "border", &[190., 178., 150.]),
    (Role::SelectionButtonPrimary, "text", &[255., 244., 215.]),
    (Role::SelectionButtonDisabled, "fill", &[48., 48., 48.]),
    (Role::SelectionButtonDisabled, "border", &[61., 61., 61.]),
    (
        Role::SelectionButtonDisabled,
        "border low",
        &[33., 33., 33.],
    ),
    (Role::SelectionButtonDisabled, "text", &[149., 149., 149.]),
    (Role::SelectionLink, "fill", &[0., 0., 0., 0.]),
    (Role::SelectionLink, "border", &[0., 0., 0., 0.]),
    (Role::SelectionLink, "text", &[237., 236., 232.]),
    (Role::RealmAccent, "text", &[231., 203., 148.]),
    (Role::RealmColumns, "fill", &[48., 48., 48.]),
    (Role::RealmColumns, "border", &[36., 36., 36.]),
    (Role::RealmShield, "text", &[255., 255., 255.]),
    (Role::RealmShieldSecond, "text", &[140., 209., 255.]),
    (Role::RealmLoad, "fill", &[25., 25., 25.]),
    (Role::RealmLoad, "border", &[36., 36., 36.]),
    (Role::RealmLoadNormal, "right 0", &[101., 137., 112.]),
    (Role::RealmLoadNormal, "right 100", &[162., 185., 154.]),
    (Role::RealmLoadHigh, "right 0", &[158., 131., 79.]),
    (Role::RealmLoadHigh, "right 100", &[218., 187., 125.]),
    (Role::RealmLoadFull, "right 0", &[167., 138., 109.]),
    (Role::RealmLoadFull, "right 100", &[167., 138., 109.]),
    (Role::CharacterAccent, "text", &[217., 189., 131.]),
    (Role::CharacterPortrait, "border", &[35., 35., 35., 255.]),
    (Role::CharacterFooter, "fill", &[55., 55., 55.]),
    (Role::CharacterFooter, "border", &[35., 35., 35., 255.]),
    (Role::WelcomeShade, "right 0", &[5., 20., 16., 252.]),
    (Role::WelcomeShade, "right 31", &[6., 24., 17., 232.]),
    (Role::WelcomeShade, "right 69", &[0., 0., 0., 0.]),
    (Role::WelcomeAccent, "text", &[236., 202., 139.]),
    (Role::WelcomeText, "text", &[255., 244., 216.]),
];

#[test]
fn every_theme_has_every_role() -> TestResult {
    let sheet = Sheet::parse(EMBEDDED)?;
    for styles in [&sheet.oteryn, &sheet.soft, &sheet.classic] {
        assert!(styles.keys().eq(Role::ALL));
    }
    let file: serde_json::Value = serde_json::from_str(EMBEDDED)?;
    let roles: Vec<_> = file["oteryn"]
        .as_object()
        .ok_or("roles")?
        .keys()
        .cloned()
        .collect();
    for theme in ["oteryn", "soft", "classic"] {
        let mut broken = file.clone();
        broken.as_object_mut().ok_or("themes")?.remove(theme);
        assert!(Sheet::parse(&broken.to_string()).is_err(), "{theme}");
        for role in &roles {
            let mut broken = file.clone();
            broken[theme].as_object_mut().ok_or("theme")?.remove(role);
            assert!(
                Sheet::parse(&broken.to_string()).is_err(),
                "{theme}.{role} is missing"
            );
            let mut broken = file.clone();
            broken[theme][role] = serde_json::json!({});
            assert!(
                Sheet::parse(&broken.to_string()).is_err(),
                "{theme}.{role} has no colour"
            );
        }
    }
    for (part, value) in [
        ("script", serde_json::json!("x")),
        ("fill", serde_json::json!([1, 2])),
        ("fill", serde_json::json!([1, 2, 256])),
        ("text", serde_json::json!([1, 2, 3])),
    ] {
        let mut broken = file.clone();
        broken["oteryn"]["panel"][part] = value;
        assert!(Sheet::parse(&broken.to_string()).is_err(), "{part}");
    }
    let mut broken = file.clone();
    broken["oteryn"]["unknown_role"] = serde_json::json!({"fill": [1, 2, 3]});
    assert!(Sheet::parse(&broken.to_string()).is_err());
    Ok(())
}

fn parts(style: &Style) -> Vec<(String, Color)> {
    let one = |name: &str, value: Option<Rgba>| value.map(|c| (name.to_owned(), c.0));
    let mut found: Vec<_> = [
        one("fill", style.fill),
        one("border", style.border),
        one("border low", style.border_low),
        one("text", style.text),
    ]
    .into_iter()
    .flatten()
    .collect();
    for (i, color) in style.shadow.iter().enumerate() {
        found.push((format!("shadow {i}"), color.0));
    }
    if let Some(ramp) = &style.gradient {
        let side = match ramp.to {
            Side::Top => "top",
            Side::Right => "right",
            Side::Bottom => "bottom",
        };
        for stop in &ramp.stops {
            found.push((format!("{side} {}", stop.at), stop.color.0));
        }
    }
    found
}

#[test]
fn the_embedded_theme_keeps_the_previous_colours() -> TestResult {
    let sheet = Sheet::parse(EMBEDDED)?;
    for (styles, shared) in [
        (&sheet.oteryn, OTERYN),
        (&sheet.soft, SOFT),
        (&sheet.classic, CLASSIC),
    ] {
        for role in Role::ALL {
            let actual = parts(styles.get(role).ok_or("role")?);
            let expected: Vec<_> = shared
                .iter()
                .chain(ENTRY)
                .filter(|(expected, _, _)| expected == role)
                .collect();
            assert_eq!(actual.len(), expected.len(), "{role:?}");
            for (_, part, channels) in expected {
                let (_, color) = actual
                    .iter()
                    .find(|(name, _)| name == part)
                    .ok_or_else(|| format!("{role:?} {part}"))?;
                let color = color.to_srgba();
                let alpha = channels.get(3).copied().unwrap_or(255.);
                for (now, before) in [color.red, color.green, color.blue, color.alpha]
                    .into_iter()
                    .zip([channels[0], channels[1], channels[2], alpha])
                {
                    assert!((now * 255. - before).abs() < 0.001, "{role:?} {part}");
                }
            }
        }
    }
    Ok(())
}
