//! A length of a rule.
use bevy::prelude::*;

/// A number of pixels, a share of the parent such as "50%", or "auto".
#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(try_from = "serde_json::Value")]
pub struct Length(pub Val);

impl Length {
    pub fn px(self) -> Option<f32> {
        match self.0 {
            Val::Px(size) => Some(size),
            _ => None,
        }
    }
    /// Pixels and shares stay inside these limits.
    pub(super) fn within(self, low: f32, high: f32) -> bool {
        match self.0 {
            Val::Px(size) | Val::Percent(size) => (low..=high).contains(&size),
            _ => true,
        }
    }
}
impl From<Length> for Val {
    fn from(length: Length) -> Self {
        length.0
    }
}

impl TryFrom<serde_json::Value> for Length {
    type Error = String;
    fn try_from(value: serde_json::Value) -> Result<Self, String> {
        match &value {
            serde_json::Value::Number(number) => number.as_f64().map(|size| Val::Px(size as f32)),
            serde_json::Value::String(text) if text == "auto" => Some(Val::Auto),
            serde_json::Value::String(text) => text
                .strip_suffix('%')
                .and_then(|share| share.parse::<f32>().ok())
                .map(Val::Percent),
            _ => None,
        }
        .map(Self)
        .ok_or_else(|| format!("{value} is neither pixels, a share nor auto"))
    }
}

#[cfg(feature = "live-ui")]
impl serde::Serialize for Length {
    fn serialize<S: serde::Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Val::Px(size) if size.fract() == 0. => out.serialize_i32(size as i32),
            Val::Px(size) => out.serialize_f32(size),
            Val::Percent(share) => out.serialize_str(&format!("{share}%")),
            _ => out.serialize_str("auto"),
        }
    }
}
