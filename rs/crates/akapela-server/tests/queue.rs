//! The Queue routes, ported from tests/api/queue.test.ts. The last tests go
//! through two Remote backends, as two devices on one Server would.

mod harness;

use akapela_core::{Backend, RemoteBackend, TrackId};
use axum::http::Method;
use harness::{TestApi, tone};
use serde_json::{Value, json};

fn run_jobs(api: &TestApi) {
    while api.backend.runner().run_once(None).unwrap() {}
}

/// A Track that has finished importing, from real audio.
async fn imported_track(api: &TestApi, name: &str) -> String {
    let wav = akapela_dsp::wav::pcm16_bytes(&tone(0.2, 44_100, 2)).unwrap();
    let track = api.multipart(Method::POST, "/api/tracks", &[("file", Some(name), &wav)]).await;
    let id = track.json()["id"].as_str().unwrap().to_owned();
    run_jobs(api);
    id
}

async fn queue(api: &TestApi) -> Vec<Value> {
    let res = api.get("/api/queue").await;
    assert_eq!(res.status, 200);
    res.json().as_array().unwrap().clone()
}

async fn add(api: &TestApi, track: &str, singer: Value) -> harness::TestResponse {
    api.post("/api/queue", json!({ "trackId": track, "singerName": singer })).await
}

fn field(entries: &[Value], name: &str) -> Vec<Value> {
    entries.iter().map(|entry| entry[name].clone()).collect()
}

mod the_queue {
    use super::*;

    #[tokio::test]
    async fn is_empty_on_a_fresh_install() {
        let api = TestApi::new();
        assert!(queue(&api).await.is_empty());
    }

    #[tokio::test]
    async fn appends_an_entry_at_the_end_and_returns_it() {
        let api = TestApi::new();
        let first = imported_track(&api, "Creep.wav").await;
        let second = imported_track(&api, "Yesterday.wav").await;

        let res = add(&api, &first, json!("Sara")).await;
        assert_eq!(res.status, 201);
        let entry = res.json();
        assert_eq!(
            (&entry["trackId"], &entry["singerName"], &entry["position"]),
            (&json!(first), &json!("Sara"), &json!(0))
        );
        add(&api, &second, Value::Null).await;

        let entries = queue(&api).await;
        assert_eq!(field(&entries, "trackId"), [json!(first), json!(second)]);
        assert_eq!(field(&entries, "position"), [json!(0), json!(1)]);
    }

    #[tokio::test]
    async fn treats_a_missing_empty_or_blank_name_as_none_and_trims_one_given() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;

        let missing = api.post("/api/queue", json!({ "trackId": track })).await;
        assert_eq!(missing.json()["singerName"], Value::Null);
        for name in [json!(""), json!("   "), Value::Null] {
            assert_eq!(add(&api, &track, name).await.json()["singerName"], Value::Null);
        }
        assert_eq!(add(&api, &track, json!("  Sara  ")).await.json()["singerName"], "Sara");
    }

    #[tokio::test]
    async fn refuses_an_unknown_track_and_a_name_that_is_not_text() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;

        assert_eq!(add(&api, "does-not-exist", Value::Null).await.status, 404);
        assert_eq!(add(&api, &track, json!(42)).await.status, 400);
        assert_eq!(api.post("/api/queue", json!({})).await.status, 400);
        assert!(queue(&api).await.is_empty());
    }

    #[tokio::test]
    async fn refuses_a_track_that_has_not_finished_importing() {
        let api = TestApi::new();
        let importing = api.library().start_upload("Creep.mp3", b"not audio").unwrap().track.id.0;

        let res = add(&api, &importing, Value::Null).await;
        assert_eq!(res.status, 409);
        assert_eq!(res.json()["data"]["code"], "trackNotImported");
    }

    #[tokio::test]
    async fn gives_adds_at_once_different_positions() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;

        tokio::join!(add(&api, &track, json!("A")), add(&api, &track, json!("B")), add(&api, &track, json!("C")));

        let positions: std::collections::HashSet<i64> =
            queue(&api).await.iter().map(|entry| entry["position"].as_i64().unwrap()).collect();
        assert_eq!(positions.len(), 3);
    }

    #[tokio::test]
    async fn lets_one_track_be_queued_several_times_each_entry_on_its_own() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;
        let first = add(&api, &track, json!("Sara")).await.json();
        add(&api, &track, json!("Tom")).await;

        assert_eq!(api.del(&format!("/api/queue/{}", first["id"].as_str().unwrap())).await.status, 204);

        let entries = queue(&api).await;
        assert_eq!(entries.len(), 1);
        assert_eq!((&entries[0]["trackId"], &entries[0]["singerName"]), (&json!(track), &json!("Tom")));
    }

    #[tokio::test]
    async fn carries_what_a_row_needs() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;
        add(&api, &track, json!("Sara")).await;

        let entry = &queue(&api).await[0];
        let row = &entry["track"];
        assert_eq!(row["id"], json!(track));
        assert_eq!(row["title"], "Creep");
        assert_eq!(row["artist"], Value::Null);
        assert_eq!(row["importState"], "ready");
        assert_eq!(row["separationState"], "none");
        assert_eq!(row["separationProgress"], Value::Null);
        assert!(row["updatedAt"].is_i64());
    }

    #[tokio::test]
    async fn loses_a_tracks_entries_when_the_track_is_deleted() {
        let api = TestApi::new();
        let gone = imported_track(&api, "Creep.wav").await;
        let kept = imported_track(&api, "Yesterday.wav").await;
        add(&api, &gone, Value::Null).await;
        add(&api, &kept, Value::Null).await;
        add(&api, &gone, Value::Null).await;

        assert_eq!(api.del(&format!("/api/tracks/{gone}")).await.status, 204);

        assert_eq!(field(&queue(&api).await, "trackId"), [json!(kept)]);
    }

    #[tokio::test]
    async fn removing_an_entry_already_gone_is_a_clean_404() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;
        let entry = add(&api, &track, Value::Null).await.json();
        let path = format!("/api/queue/{}", entry["id"].as_str().unwrap());
        api.del(&path).await;

        let res = api.del(&path).await;
        assert_eq!(res.status, 404);
        assert_eq!(res.json()["data"]["code"], "queueEntryGone");
    }

    #[tokio::test]
    async fn clears_every_entry_and_starts_again_from_the_top() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;
        add(&api, &track, Value::Null).await;
        add(&api, &track, Value::Null).await;

        let res = api.post("/api/queue/clear", json!({})).await;
        assert_eq!((res.status.as_u16(), res.json()["cleared"].clone()), (200, json!(2)));
        assert!(queue(&api).await.is_empty());
        assert_eq!(add(&api, &track, Value::Null).await.json()["position"], 0);
    }
}

mod changing_an_entry_in_place {
    use super::*;

    async fn queue_of(api: &TestApi, names: &[&str]) -> Vec<String> {
        let track = imported_track(api, "Creep.wav").await;
        let mut ids = Vec::new();
        for name in names {
            ids.push(add(api, &track, json!(name)).await.json()["id"].as_str().unwrap().to_owned());
        }
        ids
    }

    async fn move_to(api: &TestApi, id: &str, index: Value) -> harness::TestResponse {
        api.post(&format!("/api/queue/{id}/move"), json!({ "index": index })).await
    }

    async fn play_next(api: &TestApi, id: &str) -> harness::TestResponse {
        api.post(&format!("/api/queue/{id}/play-next"), json!({})).await
    }

    async fn rename(api: &TestApi, id: &str, name: Value) -> harness::TestResponse {
        api.request(Method::PATCH, &format!("/api/queue/{id}"), &[], Some(json!({ "singerName": name }))).await
    }

    async fn order(api: &TestApi) -> Vec<Value> {
        field(&queue(api).await, "singerName")
    }

    async fn positions(api: &TestApi) -> Vec<Value> {
        field(&queue(api).await, "position")
    }

    fn names(names: &[&str]) -> Vec<Value> {
        names.iter().map(|name| json!(name)).collect()
    }

    #[tokio::test]
    async fn moves_the_first_entry_to_last_and_back_again() {
        let api = TestApi::new();
        let ids = queue_of(&api, &["A", "B", "C", "D"]).await;

        assert_eq!(move_to(&api, &ids[0], json!(3)).await.status, 200);
        assert_eq!(order(&api).await, names(&["B", "C", "D", "A"]));
        assert_eq!(positions(&api).await, [json!(0), json!(1), json!(2), json!(3)]);

        move_to(&api, &ids[0], json!(0)).await;
        assert_eq!(order(&api).await, names(&["A", "B", "C", "D"]));
    }

    #[tokio::test]
    async fn moves_into_the_middle_and_clamps_an_index_past_either_end() {
        let api = TestApi::new();
        let ids = queue_of(&api, &["A", "B", "C", "D"]).await;

        move_to(&api, &ids[3], json!(1)).await;
        assert_eq!(order(&api).await, names(&["A", "D", "B", "C"]));
        move_to(&api, &ids[0], json!(99)).await;
        assert_eq!(order(&api).await, names(&["D", "B", "C", "A"]));
        move_to(&api, &ids[2], json!(-5)).await;
        assert_eq!(order(&api).await, names(&["C", "D", "B", "A"]));
    }

    #[tokio::test]
    async fn moves_at_once_leave_a_sane_order() {
        let api = TestApi::new();
        let ids = queue_of(&api, &["A", "B", "C", "D"]).await;

        tokio::join!(move_to(&api, &ids[0], json!(3)), move_to(&api, &ids[3], json!(0)), play_next(&api, &ids[2]));

        assert_eq!(positions(&api).await, [json!(0), json!(1), json!(2), json!(3)]);
        let mut sorted: Vec<String> = order(&api).await.iter().map(|n| n.as_str().unwrap().to_owned()).collect();
        sorted.sort();
        assert_eq!(sorted, ["A", "B", "C", "D"]);
    }

    #[tokio::test]
    async fn refuses_a_move_without_a_whole_number_index() {
        let api = TestApi::new();
        let ids = queue_of(&api, &["A", "B"]).await;

        assert_eq!(move_to(&api, &ids[0], json!("last")).await.status, 400);
        assert_eq!(move_to(&api, &ids[0], json!(1.5)).await.status, 400);
    }

    #[tokio::test]
    async fn play_next_moves_an_entry_to_the_top() {
        let api = TestApi::new();
        let ids = queue_of(&api, &["A", "B", "C"]).await;

        assert_eq!(play_next(&api, &ids[2]).await.status, 200);
        assert_eq!(order(&api).await, names(&["C", "A", "B"]));
    }

    #[tokio::test]
    async fn renames_an_entry_and_clears_a_name_back_to_none() {
        let api = TestApi::new();
        let ids = queue_of(&api, &["Sra"]).await;

        assert_eq!(rename(&api, &ids[0], json!(" Sara ")).await.json()["singerName"], "Sara");
        assert_eq!(order(&api).await, names(&["Sara"]));
        rename(&api, &ids[0], json!("")).await;
        assert_eq!(order(&api).await, [Value::Null]);
        assert_eq!(rename(&api, &ids[0], json!(42)).await.status, 400);
    }

    #[tokio::test]
    async fn moving_promoting_or_renaming_an_entry_that_is_gone_is_a_404() {
        let api = TestApi::new();
        let ids = queue_of(&api, &["A"]).await;
        api.del(&format!("/api/queue/{}", ids[0])).await;

        assert_eq!(move_to(&api, &ids[0], json!(0)).await.status, 404);
        assert_eq!(play_next(&api, &ids[0]).await.status, 404);
        assert_eq!(rename(&api, &ids[0], json!("B")).await.status, 404);
    }
}

/// Two devices on one Server: each a Remote backend, as the App is.
mod two_devices {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn see_the_same_queue_and_each_others_reorder() {
        let api = TestApi::new();
        let track = imported_track(&api, "Creep.wav").await;
        let origin = api.serve().await;
        let phone = RemoteBackend::new(&origin);
        let tv = RemoteBackend::new(&origin);

        let sara = phone.add_to_queue(TrackId(track.clone()), Some("Sara".into())).await.unwrap();
        let tom = tv.add_to_queue(TrackId(track), Some(" Tom ".into())).await.unwrap();
        assert_eq!(tom.singer_name.as_deref(), Some("Tom"));
        let seen: Vec<String> = tv.queue().await.unwrap().into_iter().map(|entry| entry.id).collect();
        assert_eq!(seen, [sara.id.clone(), tom.id.clone()]);

        phone.play_queue_entry_next(tom.id.clone()).await.unwrap();
        let seen: Vec<String> = tv.queue().await.unwrap().into_iter().map(|entry| entry.id).collect();
        assert_eq!(seen, [tom.id.clone(), sara.id.clone()]);

        tv.move_queue_entry(tom.id.clone(), 5).await.unwrap();
        tv.rename_queue_entry(sara.id.clone(), None).await.unwrap();
        let seen = phone.queue().await.unwrap();
        assert_eq!(seen.iter().map(|entry| entry.id.clone()).collect::<Vec<_>>(), [sara.id.clone(), tom.id.clone()]);
        assert_eq!(seen[0].singer_name, None);

        tv.remove_queue_entry(sara.id.clone()).await.unwrap();
        let gone = phone.remove_queue_entry(sara.id).await.unwrap_err();
        assert_eq!(gone.code(), akapela_core::ErrorCode::queueEntryGone);
        assert_eq!(phone.clear_queue().await.unwrap(), 1);
        assert!(tv.queue().await.unwrap().is_empty());
    }
}
