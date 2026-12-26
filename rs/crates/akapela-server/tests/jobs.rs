//! The Jobs routes, ported from tests/api/jobs.test.ts and job-actions.test.ts.

mod harness;

use akapela_core::{Backend, ErrorCode, JobState, RemoteBackend};
use harness::TestApi;
use serde_json::json;

#[tokio::test]
async fn an_enqueued_noop_job_is_retrievable_as_queued() {
    let api = TestApi::new();
    let created = api.post("/api/jobs", json!({ "type": "noop" })).await;
    assert_eq!(created.status, 201);
    let id = created.json()["id"].as_str().unwrap().to_owned();
    let fetched = api.get(&format!("/api/jobs/{id}")).await;
    assert_eq!(fetched.status, 200);
    assert_eq!(fetched.json()["state"], "queued");
    assert_eq!(fetched.json()["type"], "noop");
    assert_eq!(fetched.json()["targetId"], serde_json::Value::Null);
}

#[tokio::test]
async fn an_unknown_job_type_is_rejected_and_an_unknown_id_is_a_404() {
    let api = TestApi::new();
    let refused = api.post("/api/jobs", json!({ "type": "teleport" })).await;
    assert_eq!(refused.status, 400);
    assert_eq!(refused.json()["data"]["code"], "invalidRequest");
    let missing = api.get("/api/jobs/nope").await;
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json()["data"]["code"], "jobNotFound");
    assert_eq!(api.post("/api/jobs/nope/cancel", json!({})).await.status, 404);
}

#[tokio::test]
async fn busy_while_a_job_is_queued_and_quiet_once_it_finished() {
    let api = TestApi::new();
    assert_eq!(api.get("/api/jobs/busy").await.json(), json!({ "busy": false }));
    let id = api.post("/api/jobs", json!({ "type": "noop" })).await.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(api.get("/api/jobs/busy").await.json(), json!({ "busy": true }));

    assert!(api.backend.runner().run_once(None).unwrap());

    assert_eq!(api.get("/api/jobs/busy").await.json(), json!({ "busy": false }));
    assert_eq!(api.get(&format!("/api/jobs/{id}")).await.json()["state"], "succeeded");
}

#[tokio::test]
async fn a_finished_job_cannot_be_cancelled_and_only_a_failed_one_retried() {
    let api = TestApi::new();
    let id = api.post("/api/jobs", json!({ "type": "noop" })).await.json()["id"].as_str().unwrap().to_owned();
    let retry = api.post(&format!("/api/jobs/{id}/retry"), json!({})).await;
    assert_eq!((retry.status.as_u16(), retry.json()["data"]["code"].clone()), (409, json!("notRetryable")));

    let cancelled = api.post(&format!("/api/jobs/{id}/cancel"), json!({})).await;
    assert_eq!((cancelled.status.as_u16(), cancelled.json()["state"].clone()), (200, json!("cancelled")));
    let again = api.post(&format!("/api/jobs/{id}/cancel"), json!({})).await;
    assert_eq!((again.status.as_u16(), again.json()["data"]["code"].clone()), (409, json!("jobFinished")));
}

#[tokio::test]
async fn the_list_and_clearing_go_through_the_remote_backend_too() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    assert!(remote.list_jobs().await.unwrap().is_empty());

    let job = remote.enqueue_job("noop".into(), Some("target".into())).await.unwrap();
    assert!(remote.jobs_busy().await.unwrap());
    let listed = remote.list_jobs().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].job.id.as_str(), listed[0].lane), (job.id.as_str(), akapela_core::Lane::Light));

    assert_eq!(remote.cancel_job(job.id.clone()).await.unwrap().state, JobState::Cancelled);
    assert_eq!(remote.retry_job(job.id.clone()).await.unwrap_err().code(), ErrorCode::notRetryable);
    assert_eq!(remote.clear_finished_jobs().await.unwrap(), 1);
    assert!(!remote.jobs_busy().await.unwrap());
    assert_eq!(remote.job(job.id).await.unwrap_err().code(), ErrorCode::jobNotFound);
}
