//! `GET` and `PUT /api/settings`, ported from tests/api/settings.test.ts.

mod harness;

use akapela_core::{Backend, Hardware, RemoteBackend, SettingsChanges};
use harness::TestApi;
use serde_json::{Value, json};

async fn settings(api: &TestApi) -> Value {
    let res = api.get("/api/settings").await;
    assert_eq!(res.status, 200);
    res.json()
}

mod the_microphone_and_monitoring_defaults {
    use super::*;

    #[tokio::test]
    async fn start_off() {
        let api = TestApi::new();
        let read = settings(&api).await;
        assert_eq!((&read["micProcessingDefault"], &read["monitoringDefault"]), (&json!(false), &json!(false)));
    }

    #[tokio::test]
    async fn are_saved_and_read_back_independently() {
        let api = TestApi::new();
        let res = api.put("/api/settings", json!({ "micProcessingDefault": true })).await;
        assert_eq!(res.status, 200);
        assert_eq!(
            (&res.json()["micProcessingDefault"], &res.json()["monitoringDefault"]),
            (&json!(true), &json!(false))
        );

        api.put("/api/settings", json!({ "monitoringDefault": true })).await;
        let both = settings(&api).await;
        assert_eq!((&both["micProcessingDefault"], &both["monitoringDefault"]), (&json!(true), &json!(true)));
    }

    #[tokio::test]
    async fn saving_one_leaves_the_default_lyrics_provider_alone() {
        let api = TestApi::new();
        api.genius.set_available(true);
        assert_eq!(api.put("/api/settings", json!({ "defaultLyricsProvider": "genius" })).await.status, 200);
        api.put("/api/settings", json!({ "micProcessingDefault": true })).await;
        assert_eq!(settings(&api).await["defaultLyricsProvider"], "genius");
    }

    #[tokio::test]
    async fn a_value_of_the_wrong_kind_is_refused_and_changes_nothing() {
        let api = TestApi::new();
        api.put("/api/settings", json!({ "micProcessingDefault": true, "monitoringDefault": true })).await;
        for body in [json!({ "micProcessingDefault": "on" }), json!({ "monitoringDefault": 1 })] {
            assert_eq!(api.put("/api/settings", body).await.status, 400);
        }
        let read = settings(&api).await;
        assert_eq!((&read["micProcessingDefault"], &read["monitoringDefault"]), (&json!(true), &json!(true)));
    }
}

#[tokio::test]
async fn saving_nothing_is_refused() {
    let api = TestApi::new();
    assert_eq!(api.put("/api/settings", json!({})).await.status, 400);
}

mod cpu_cores {
    use super::*;

    #[tokio::test]
    async fn describe_the_machine_hosting_akapela_and_start_at_all_but_one() {
        let api = TestApi::new();
        let read = settings(&api).await;
        assert_eq!(read["cpuCores"], 7);
        assert_eq!(read["hardware"], json!({ "cores": 8, "gpu": null }));
    }

    #[tokio::test]
    async fn are_saved_and_read_back() {
        let api = TestApi::new();
        let res = api.put("/api/settings", json!({ "cpuCores": 2 })).await;
        assert_eq!((res.status.as_u16(), res.json()["cpuCores"].clone()), (200, json!(2)));
        assert_eq!(settings(&api).await["cpuCores"], 2);
    }

    #[tokio::test]
    async fn more_than_the_machine_has_or_not_a_whole_number_is_refused() {
        let api = TestApi::new();
        for cores in [json!(0), json!(9), json!(2.5), json!("4")] {
            assert_eq!(api.put("/api/settings", json!({ "cpuCores": cores })).await.status, 400, "{cores}");
        }
        assert_eq!(settings(&api).await["cpuCores"], 7);
    }

    #[tokio::test]
    async fn saved_on_bigger_hardware_are_clamped_where_read_and_kept() {
        // What a Library restored from a 16-core server brings with it.
        let small = TestApi::on(Hardware { cores: 4, gpu: None });
        let changes = SettingsChanges { cpu_cores: Some(12), ..Default::default() };
        let services =
            akapela_core::Services { hardware: Hardware { cores: 16, gpu: None }, ..akapela_core::Services::offline() };
        small.library().save_settings(&services, &changes).unwrap();
        assert_eq!(settings(&small).await["cpuCores"], 4);
        assert_eq!(small.library().settings().unwrap().cpu_cores, Some(12));
    }
}

mod the_audio_format {
    use super::*;

    #[tokio::test]
    async fn is_wav_when_never_set_with_three_on_offer() {
        let api = TestApi::new();
        let read = settings(&api).await;
        assert_eq!(read["audioFormat"], "wav");
        assert_eq!(read["audioFormats"], json!(["wav", "flac", "mp3"]));
    }

    #[tokio::test]
    async fn is_saved_and_read_back() {
        let api = TestApi::new();
        assert_eq!(api.put("/api/settings", json!({ "audioFormat": "flac" })).await.json()["audioFormat"], "flac");
        assert_eq!(settings(&api).await["audioFormat"], "flac");
    }

    #[tokio::test]
    async fn anything_else_is_refused() {
        let api = TestApi::new();
        for format in [json!("ogg"), json!("FLAC"), json!("opus"), json!(1)] {
            assert_eq!(api.put("/api/settings", json!({ "audioFormat": format })).await.status, 400);
        }
    }
}

mod the_separation_model {
    use super::*;

    #[tokio::test]
    async fn lists_every_model_with_whether_it_is_here_and_its_size() {
        let api = TestApi::new();
        let models_dir = api.dir.path().join("cache/models");
        std::fs::create_dir_all(&models_dir).unwrap();
        std::fs::write(models_dir.join("UVR-MDX-NET-Inst_HQ_4.onnx"), b"weights").unwrap();

        let read = settings(&api).await;
        assert_eq!(read["separationModel"], "Inst_Main");
        let models = read["separationModels"].as_array().unwrap();
        assert_eq!(models.len(), 8);
        assert_eq!(models[0], json!({ "name": "Inst_Main", "downloaded": false, "downloadBytes": 52_786_726 }));
        assert_eq!(models[2], json!({ "name": "Inst_HQ_4", "downloaded": true, "downloadBytes": 59_074_342 }));
    }

    #[tokio::test]
    async fn is_saved_and_an_unknown_one_refused() {
        let api = TestApi::new();
        assert_eq!(
            api.put("/api/settings", json!({ "separationModel": "Kim_Inst" })).await.json()["separationModel"],
            "Kim_Inst"
        );
        assert_eq!(api.put("/api/settings", json!({ "separationModel": "Inst_HQ_9" })).await.status, 400);
        assert_eq!(settings(&api).await["separationModel"], "Kim_Inst");
    }
}

mod hardware_acceleration {
    use super::*;

    #[tokio::test]
    async fn names_the_gpu_this_server_has_and_is_on_by_default() {
        let api = TestApi::on(Hardware { cores: 8, gpu: Some("DirectML".into()) });
        let read = settings(&api).await;
        assert_eq!(read["hardware"], json!({ "cores": 8, "gpu": "DirectML" }));
        assert_eq!(read["hardwareAcceleration"], true);
        let off = api.put("/api/settings", json!({ "hardwareAcceleration": false })).await;
        assert_eq!(off.json()["hardwareAcceleration"], false);
        assert_eq!(api.put("/api/settings", json!({ "hardwareAcceleration": "no" })).await.status, 400);
    }

    #[tokio::test]
    async fn names_no_gpu_on_a_server_without_one() {
        let api = TestApi::new();
        assert_eq!(settings(&api).await["hardware"]["gpu"], Value::Null);
    }
}

/// A Connected App reads and saves the Server's settings, not its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_remote_backend_reads_and_saves_the_servers_settings() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let read = remote.settings().await.unwrap();
    assert_eq!((read.cpu_cores, read.hardware.cores), (7, 8));

    let changes = SettingsChanges {
        cpu_cores: Some(3),
        audio_format: Some(akapela_core::AudioFormat::Mp3),
        ..Default::default()
    };
    let saved = remote.save_settings(changes).await.unwrap();
    assert_eq!((saved.cpu_cores, saved.audio_format), (3, akapela_core::AudioFormat::Mp3));
    assert_eq!(api.library().settings().unwrap().cpu_cores, Some(3));

    let refused = remote.save_settings(SettingsChanges { cpu_cores: Some(9), ..Default::default() }).await;
    assert!(refused.is_err());
}
