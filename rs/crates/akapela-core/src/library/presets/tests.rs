//! Ported from tests/api/presets.test.ts and tests/unit/preset.test.ts.

use serde_json::json;

use crate::{Adjustments, EffectsTarget, ErrorCode, Library, PresetCreate};

fn library() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    (dir, library)
}

fn my_sound(name: &str) -> PresetCreate {
    PresetCreate::parse(&json!({
        "name": name,
        "adjustments": { "pitchSemitones": -2, "tempoPercent": 90, "linked": false, "reverbAmount": 40, "lowpassHz": 12000 },
    }))
    .unwrap()
}

#[test]
fn lists_the_three_built_ins_before_any_of_the_singers() {
    let (_dir, library) = library();
    let names: Vec<_> = library.presets().unwrap().into_iter().map(|p| (p.name, p.built_in)).collect();
    assert_eq!(
        names,
        [("Slowed and Reverb".to_owned(), true), ("Nightcore".to_owned(), true), ("Practice".to_owned(), true)]
    );
}

#[test]
fn lists_the_singers_after_the_built_ins_newest_first() {
    let (_dir, library) = library();
    let first = library.create_preset(&my_sound("My Sound")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
    let second = library.create_preset(&my_sound("Another Sound")).unwrap();
    let list = library.presets().unwrap();
    assert!(list[..3].iter().all(|p| p.built_in));
    assert_eq!(list[3..].iter().map(|p| p.id.clone()).collect::<Vec<_>>(), [second.id, first.id]);
}

#[test]
fn saves_the_adjustments_under_a_name() {
    let (_dir, library) = library();
    let preset = library.create_preset(&my_sound("My Sound")).unwrap();
    assert_eq!(preset.name, "My Sound");
    assert_eq!(
        (preset.pitch_semitones, preset.tempo_percent, preset.linked, preset.reverb_amount, preset.lowpass_hz),
        (-2, 90, false, 40, 12000)
    );
    assert!(!preset.built_in);
}

#[test]
fn refuses_a_name_already_taken_case_insensitively() {
    let (_dir, library) = library();
    assert_eq!(library.create_preset(&my_sound("nightcore")).unwrap_err().code(), ErrorCode::presetNameTaken);
    library.create_preset(&my_sound("My Sound")).unwrap();
    assert_eq!(library.create_preset(&my_sound("MY SOUND")).unwrap_err().code(), ErrorCode::presetNameTaken);
    // Composed and decomposed é are the same name.
    library.create_preset(&my_sound("Caf\u{e9}")).unwrap();
    assert_eq!(library.create_preset(&my_sound("cafe\u{301}")).unwrap_err().code(), ErrorCode::presetNameTaken);
    assert_eq!(library.presets().unwrap().len(), 5);
}

#[test]
fn refuses_what_is_not_a_preset() {
    for body in [
        json!({}),
        json!({ "name": "   ", "adjustments": { "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "reverbAmount": 0, "lowpassHz": 20000 } }),
        json!({ "name": "x", "adjustments": { "pitchSemitones": 99, "tempoPercent": 100, "linked": false, "reverbAmount": 0, "lowpassHz": 20000 } }),
        json!({ "name": "x", "adjustments": { "pitchSemitones": 0, "tempoPercent": 999, "linked": false, "reverbAmount": 0, "lowpassHz": 20000 } }),
        json!({ "name": "x", "adjustments": { "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "reverbAmount": -1, "lowpassHz": 20000 } }),
        json!({ "name": "x", "adjustments": { "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "reverbAmount": 0, "lowpassHz": 50 } }),
    ] {
        assert_eq!(PresetCreate::parse(&body).unwrap_err().code(), ErrorCode::invalidRequest, "{body}");
    }
}

#[test]
fn deletes_the_singers_own_but_never_a_built_in() {
    let (_dir, library) = library();
    let preset = library.create_preset(&my_sound("My Sound")).unwrap();
    library.delete_preset(&preset.id).unwrap();
    assert_eq!(library.presets().unwrap().len(), 3);

    let built_in = library.presets().unwrap().remove(0);
    let refused = library.delete_preset(&built_in.id).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::presetBuiltIn);
    assert!(refused.message.contains("ships with the app"));
    assert_eq!(library.delete_preset("nope").unwrap_err().code(), ErrorCode::presetNotFound);
    assert_eq!(library.presets().unwrap().len(), 3);
}

#[test]
fn a_presets_adjustments_aim_the_effects_at_the_backing_track() {
    let (_dir, library) = library();
    let preset = library.create_preset(&my_sound("My Sound")).unwrap();
    assert_eq!(
        preset.adjustments(),
        Adjustments {
            pitch_semitones: -2,
            tempo_percent: 90,
            linked: false,
            reverb_amount: 40,
            lowpass_hz: 12000,
            effects_target: EffectsTarget::Backing,
        }
    );
}
