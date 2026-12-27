//! Presets and a Track's last Adjustments over HTTP, ported from
//! tests/api/presets.test.ts and adjustments.test.ts. The rules themselves
//! are covered in core; these check the routes' statuses and shapes.

mod harness;

use akapela_core::{Adjustments, Backend, EffectsTarget, ErrorCode, PresetCreate, RemoteBackend};
use harness::{TestApi, tone};
use serde_json::{Value, json};

fn custom() -> Value {
    json!({
        "name": "My Sound",
        "adjustments": { "pitchSemitones": -2, "tempoPercent": 90, "linked": false, "reverbAmount": 40, "lowpassHz": 12000 },
    })
}

#[tokio::test]
async fn presets_are_listed_created_and_deleted() {
    let api = TestApi::new();
    let listed = api.get("/api/presets").await.json();
    let names: Vec<_> = listed.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect();
    assert_eq!(names, ["Slowed and Reverb", "Nightcore", "Practice"]);

    let created = api.post("/api/presets", custom()).await;
    assert_eq!(created.status, 201);
    let preset = created.json();
    assert_eq!(preset["name"], "My Sound");
    assert_eq!((preset["pitchSemitones"].clone(), preset["builtIn"].clone()), (json!(-2), json!(false)));

    let blank = api.post("/api/presets", json!({ "name": "  ", "adjustments": custom()["adjustments"] })).await;
    assert_eq!(blank.status, 400);
    let taken = api.post("/api/presets", json!({ "name": "nightcore", "adjustments": custom()["adjustments"] })).await;
    assert_eq!(taken.status, 409);
    assert_eq!(taken.json()["data"]["code"], "presetNameTaken");

    let built_in = &listed[0]["id"];
    let refused = api.del(&format!("/api/presets/{}", built_in.as_str().unwrap())).await;
    assert_eq!(refused.status, 409);
    assert!(refused.json()["statusMessage"].as_str().unwrap().contains("ships with the app"));
    assert_eq!(api.del("/api/presets/nope").await.status, 404);

    let deleted = api.del(&format!("/api/presets/{}", preset["id"].as_str().unwrap())).await;
    assert_eq!(deleted.status, 204);
    assert_eq!(api.get("/api/presets").await.json().as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn presets_through_a_remote_backend_match_the_library() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let input = PresetCreate::parse(&custom()).unwrap();
    let created = remote.create_preset(input.clone()).await.unwrap();
    assert_eq!(remote.presets().await.unwrap(), api.backend.presets().await.unwrap());
    assert_eq!(remote.create_preset(input).await.unwrap_err().code(), ErrorCode::presetNameTaken);
    remote.delete_preset(created.id).await.unwrap();
    assert_eq!(remote.presets().await.unwrap().len(), 3);
}

#[tokio::test]
async fn a_tracks_last_adjustments_are_saved_and_read_back() {
    let api = TestApi::new();
    let track = api.library().import_audio("Yesterday", "yesterday.wav", tone(0.25, 44_100, 2)).unwrap();
    let defaults = json!({ "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "reverbAmount": 0, "lowpassHz": 20000, "effectsTarget": "backing" });
    assert_eq!(api.get(&format!("/api/tracks/{}", track.id)).await.json()["adjustments"], defaults);

    let saved = json!({ "pitchSemitones": -2, "tempoPercent": 90, "linked": true, "reverbAmount": 25, "lowpassHz": 6000, "effectsTarget": "both" });
    let response = api.put(&format!("/api/tracks/{}/adjustments", track.id), saved.clone()).await;
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["adjustments"], saved);
    assert_eq!(api.get(&format!("/api/tracks/{}", track.id)).await.json()["adjustments"], saved);
    assert_eq!(api.get("/api/tracks").await.json()[0]["adjustments"], saved);

    // A body from before the Effects defaults both of them to bypassed.
    let phase_one = api
        .put(
            &format!("/api/tracks/{}/adjustments", track.id),
            json!({ "pitchSemitones": -2, "tempoPercent": 90, "linked": false }),
        )
        .await;
    assert_eq!(phase_one.status, 200);
    let expected = Adjustments { pitch_semitones: -2, tempo_percent: 90, ..Adjustments::default() };
    assert_eq!(api.backend.track(track.id.clone()).await.unwrap().adjustments, expected);
    assert_eq!(expected.effects_target, EffectsTarget::Backing);
}

#[tokio::test]
async fn adjustments_out_of_range_are_refused_and_change_nothing() {
    let api = TestApi::new();
    let track = api.library().import_audio("Yesterday", "yesterday.wav", tone(0.25, 44_100, 2)).unwrap();
    let path = format!("/api/tracks/{}/adjustments", track.id);
    let kept = json!({ "pitchSemitones": 4, "tempoPercent": 80, "linked": false, "reverbAmount": 10, "lowpassHz": 5000, "effectsTarget": "vocal" });
    api.put(&path, kept.clone()).await;
    let defaults = json!({ "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "reverbAmount": 0, "lowpassHz": 20000, "effectsTarget": "backing" });
    let with = |key: &str, value: Value| {
        let mut body = defaults.clone();
        body[key] = value;
        body
    };
    for body in [
        json!({ "pitchSemitones": 13, "tempoPercent": 100, "linked": false }),
        json!({ "pitchSemitones": 0, "tempoPercent": 49, "linked": false }),
        json!({ "pitchSemitones": 0, "tempoPercent": 151, "linked": false }),
        json!({ "pitchSemitones": 0.5, "tempoPercent": 100, "linked": false }),
        json!({ "pitchSemitones": "2", "tempoPercent": 100, "linked": false }),
        json!({ "pitchSemitones": 0, "tempoPercent": 100 }),
        with("reverbAmount", json!(-1)),
        with("reverbAmount", json!(101)),
        with("lowpassHz", json!(199)),
        with("lowpassHz", json!(20001)),
        with("effectsTarget", json!("everything")),
        json!("slower please"),
    ] {
        let refused = api.put(&path, body.clone()).await;
        assert_eq!(refused.status, 400, "{body}");
        assert!(refused.json()["statusMessage"].as_str().unwrap().contains("whole-number pitch from -12 to 12"));
    }
    assert_eq!(api.get(&format!("/api/tracks/{}", track.id)).await.json()["adjustments"], kept);
    assert_eq!(api.put("/api/tracks/nope/adjustments", defaults).await.status, 404);
}
