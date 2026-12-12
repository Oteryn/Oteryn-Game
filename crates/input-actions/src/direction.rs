use crate::KeyCode;

/// Direction indicated by a physical arrow or numeric keypad key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDirection {
    Up,
    Right,
    Down,
    Left,
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
}

impl KeyCode {
    /// Return the direction indicated by an arrow or directional numeric keypad key.
    #[must_use]
    pub const fn direction(self) -> Option<KeyDirection> {
        use KeyDirection::*;
        match self {
            Self::ARROW_UP => Some(Up),
            Self::ARROW_RIGHT => Some(Right),
            Self::ARROW_DOWN => Some(Down),
            Self::ARROW_LEFT => Some(Left),
            // Stable HID positions for the keypad's eight keys around Numpad5.
            key => match key.get() {
                89 => Some(DownLeft),
                90 => Some(Down),
                91 => Some(DownRight),
                92 => Some(Left),
                94 => Some(Right),
                95 => Some(UpLeft),
                96 => Some(Up),
                97 => Some(UpRight),
                _ => None,
            },
        }
    }
}
