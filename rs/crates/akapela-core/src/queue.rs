//! The Queue as every device reads it: who sings what, in order, and what a
//! row needs to say about each Track. Plain types and functions, so the Web
//! App shares them; the Library keeps the Queue itself.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, ImportState, SeparationState, TrackId};

/// One Queue Entry with what its row renders, so the page never asks again per entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntryWithTrack {
    pub id: String,
    pub track_id: TrackId,
    pub singer_name: Option<String>,
    pub position: i64,
    pub created_at: i64,
    pub track: QueueTrack,
}

/// The Track a Queue Entry names, as far as its row needs it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueTrack {
    pub id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    /// For the cover's cache key, the way a Library card uses it.
    pub updated_at: i64,
    pub import_state: ImportState,
    pub separation_state: SeparationState,
    /// The running Separation's percentage, the number the Jobs page shows;
    /// 0 while it waits, `None` when the Track is not separating.
    pub separation_progress: Option<f64>,
    pub separation_job_id: Option<String>,
}

/// A singer's name as typed, or `None` when nothing but spaces was.
pub fn normalize_singer_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned)
}

/// The optional `singerName` of a request body: text, nothing, or `null`.
/// Anything else is refused.
pub fn singer_name_field(body: &Value) -> Result<Option<String>, Error> {
    match body.get("singerName") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => Ok(normalize_singer_name(Some(name))),
        Some(_) => Err(Error::invalid("A singer's name is text")),
    }
}

/// `{ trackId, singerName? }`, the body that appends a Queue Entry.
pub fn parse_queue_add(body: &Value) -> Result<(TrackId, Option<String>), Error> {
    let track_id =
        body.get("trackId").and_then(Value::as_str).ok_or_else(|| Error::invalid("Say which Track to queue"))?;
    Ok((TrackId(track_id.to_owned()), singer_name_field(body)?))
}

/// `{ index }`, a whole number, where a moved entry goes.
pub fn parse_queue_move(body: &Value) -> Result<i64, Error> {
    let index = body.get("index").filter(|index| index.is_i64() || index.is_u64());
    index.and_then(Value::as_i64).ok_or_else(|| Error::invalid("Say where in the Queue to move it"))
}

/// `list` with the item at `from` moved to `to`, clamped to the list the
/// way the Library clamps a move, so the order a drag shows is the order the
/// next poll brings back. A `from` outside the list changes nothing.
pub fn move_item<T: Clone>(list: &[T], from: usize, to: i64) -> Vec<T> {
    let mut next = list.to_vec();
    if from >= next.len() {
        return next;
    }
    let item = next.remove(from);
    let to = to.clamp(0, next.len() as i64) as usize;
    next.insert(to, item);
    next
}

/// What Up next says about an entry: "Sara — Creep", or just "Creep" when nobody gave a name.
pub fn up_next_label(entry: &QueueEntryWithTrack) -> String {
    match &entry.singer_name {
        Some(name) => format!("{name} — {}", entry.track.title),
        None => entry.track.title.clone(),
    }
}

/// Whether an entry can go straight to its Sing screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    /// Never asked to separate, or separated: as ready as it will be.
    Ready,
    /// Still separating: asks first whether to sing over the original audio.
    Separating,
    /// Its Separation failed: asks the same, worded for the failure.
    Failed,
}

pub fn entry_readiness(entry: &QueueEntryWithTrack) -> Readiness {
    match entry.track.separation_state {
        SeparationState::Separating => Readiness::Separating,
        SeparationState::Failed => Readiness::Failed,
        SeparationState::None | SeparationState::Ready => Readiness::Ready,
    }
}

/// A singer's colour: the same name always gets the same hue, so Maya is the
/// same colour on Tonight, in Next up and on the Sing screen without anyone
/// choosing one. Names are compared trimmed and case-blind.
pub fn singer_hue(name: &str) -> u32 {
    let mut hash: u32 = 0;
    for char in name.trim().to_lowercase().chars() {
        hash = hash.wrapping_mul(31).wrapping_add(char as u32);
    }
    hash % 360
}

/// The letter on a singer's avatar: the first one of their name, as written.
pub fn singer_initial(name: &str) -> String {
    match name.trim().chars().next() {
        Some(first) => first.to_uppercase().collect(),
        None => "?".into(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn entry(singer: Option<&str>, separation_state: SeparationState) -> QueueEntryWithTrack {
        QueueEntryWithTrack {
            id: "e".into(),
            track_id: TrackId("t".into()),
            singer_name: singer.map(str::to_owned),
            position: 0,
            created_at: 0,
            track: QueueTrack {
                id: TrackId("t".into()),
                title: "Creep".into(),
                artist: None,
                updated_at: 0,
                import_state: ImportState::Ready,
                separation_state,
                separation_progress: None,
                separation_job_id: None,
            },
        }
    }

    #[test]
    fn moves_an_item_to_a_new_index() {
        let list = ["A", "B", "C", "D"];
        assert_eq!(move_item(&list, 0, 3), ["B", "C", "D", "A"]);
        assert_eq!(move_item(&list, 3, 0), ["D", "A", "B", "C"]);
        assert_eq!(move_item(&list, 1, 2), ["A", "C", "B", "D"]);
    }

    #[test]
    fn clamps_a_move_past_either_end_the_way_the_library_does() {
        assert_eq!(move_item(&["A", "B", "C"], 0, 9), ["B", "C", "A"]);
        assert_eq!(move_item(&["A", "B", "C"], 2, -1), ["C", "A", "B"]);
    }

    #[test]
    fn leaves_the_order_for_a_move_to_where_it_is_or_of_nothing() {
        assert_eq!(move_item(&["A", "B"], 1, 1), ["A", "B"]);
        assert_eq!(move_item(&["A", "B"], 5, 0), ["A", "B"]);
    }

    #[test]
    fn up_next_names_the_singer_and_the_track_or_just_the_track() {
        assert_eq!(up_next_label(&entry(Some("Sara"), SeparationState::None)), "Sara — Creep");
        assert_eq!(up_next_label(&entry(None, SeparationState::None)), "Creep");
    }

    #[test]
    fn asks_first_only_while_a_separation_runs_or_after_one_failed() {
        assert_eq!(entry_readiness(&entry(None, SeparationState::None)), Readiness::Ready);
        assert_eq!(entry_readiness(&entry(None, SeparationState::Ready)), Readiness::Ready);
        assert_eq!(entry_readiness(&entry(None, SeparationState::Separating)), Readiness::Separating);
        assert_eq!(entry_readiness(&entry(None, SeparationState::Failed)), Readiness::Failed);
    }

    #[test]
    fn gives_the_same_name_the_same_hue_whatever_its_case_or_spacing() {
        assert_eq!(singer_hue("Maya"), singer_hue(" maya "));
        for name in ["Maya", "Dimas", "Jo", "Priya", ""] {
            assert!(singer_hue(name) < 360);
        }
        let hues: std::collections::HashSet<u32> = ["Maya", "Dimas", "Jo", "Priya"].map(singer_hue).into();
        assert_eq!(hues.len(), 4);
    }

    #[test]
    fn a_singers_initial_is_their_first_letter_upper_cased() {
        assert_eq!(singer_initial("maya"), "M");
        assert_eq!(singer_initial("  Élodie"), "É");
        assert_eq!(singer_initial("𝓜aya"), "𝓜");
        assert_eq!(singer_initial("  "), "?");
    }

    #[test]
    fn reads_a_name_as_text_or_none_and_refuses_anything_else() {
        for blank in
            [json!({}), json!({ "singerName": null }), json!({ "singerName": "" }), json!({ "singerName": "  " })]
        {
            assert_eq!(singer_name_field(&blank).unwrap(), None);
        }
        assert_eq!(singer_name_field(&json!({ "singerName": "  Sara  " })).unwrap().as_deref(), Some("Sara"));
        assert!(singer_name_field(&json!({ "singerName": 42 })).is_err());
    }

    #[test]
    fn a_move_needs_a_whole_number() {
        assert_eq!(parse_queue_move(&json!({ "index": 2 })).unwrap(), 2);
        assert_eq!(parse_queue_move(&json!({ "index": -5 })).unwrap(), -5);
        for bad in [json!({ "index": "last" }), json!({ "index": 1.5 }), json!({})] {
            assert!(parse_queue_move(&bad).is_err());
        }
    }
}
