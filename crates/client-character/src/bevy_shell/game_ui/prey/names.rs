//! Creature names that stay on one line, cut to the room of their card or row.

/// How wide a letter of the window's bold 11 px font is, rounded up.
fn letter(letter: char) -> f32 {
    match letter {
        'i' | 'l' | ' ' | '\'' | '.' => 3.9,
        'j' | 'f' | '-' => 5.3,
        't' | 'r' => 5.6,
        'I' | 'J' => 6.2,
        'm' | 'w' | 'M' | 'W' | '…' => 12.5,
        'A'..='Z' => 9.4,
        _ => 7.9,
    }
}

fn width(text: &str) -> f32 {
    text.chars().map(letter).sum()
}

/// The name, or as much of it as `room` pixels hold with an ellipsis behind.
pub fn fitted(name: &str, room: f32) -> String {
    if width(name) <= room {
        return name.to_owned();
    }
    let mut left = room - letter('…');
    let mut short: String = name
        .chars()
        .take_while(|next| {
            left -= letter(*next);
            left >= 0.
        })
        .collect();
    short.truncate(short.trim_end().len());
    short.push('…');
    short
}

#[test]
fn a_name_is_cut_only_when_it_is_too_long() {
    assert_eq!(fitted("Cave Rat", 62.), "Cave Rat");
    assert_eq!(fitted("Dragon", 62.), "Dragon");
    assert_eq!(fitted("Giant Spider", 62.), "Giant S…");
    assert_eq!(fitted("Giant Spider", 190.), "Giant Spider");
    assert_eq!(fitted("Giant Spider", 50.), "Giant…");
}
