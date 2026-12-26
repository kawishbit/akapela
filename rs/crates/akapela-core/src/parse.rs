//! Reading untrusted JSON the way the Nuxt app's parsers did: a number is a
//! whole number when it has no fraction, whatever JSON wrote it as, and a
//! missing field and `null` are told apart where the old code told them apart.

use serde_json::Value;

pub(crate) fn object(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    value.as_object()
}

/// A whole number from `min` to `max` inclusive.
pub(crate) fn int_between(value: Option<&Value>, min: i64, max: i64) -> Option<i64> {
    let number = value?.as_f64()?;
    if !number.is_finite() || number.fract() != 0.0 || number < min as f64 || number > max as f64 {
        return None;
    }
    Some(number as i64)
}

/// Any finite number from `min` to `max` inclusive.
pub(crate) fn number_between(value: Option<&Value>, min: f64, max: f64) -> Option<f64> {
    let number = value?.as_f64()?;
    (number.is_finite() && number >= min && number <= max).then_some(number)
}

pub(crate) fn boolean(value: Option<&Value>) -> Option<bool> {
    value?.as_bool()
}
