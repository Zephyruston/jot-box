use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use wiremock::matchers::{body_json, body_string_contains, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::config::SecretString;
use crate::model::{IdeaDraft, IdeaId, Status};

const TOKEN_PATH: &str = "/oauth/v3/token";
const TABLE_ROOT: &str = "/bitable/v1/apps/app_test/tables/tbl_test";

fn test_config(server: &MockServer) -> FeishuConfig {
    let mut config = FeishuConfig::new(
        "cli_test".to_owned(),
        SecretString::new("secret_test".to_owned()),
        "app_test".to_owned(),
        "tbl_test".to_owned(),
    );
    config.api_base = server.uri();
    config.auth_url = format!("{}{TOKEN_PATH}", server.uri());
    config
}

fn token_body(token: &str, expires_in: u64) -> Value {
    json!({
        "code": 0,
        "access_token": token,
        "expires_in": expires_in,
        "token_type": "Bearer",
        "scope": "bitable:app",
    })
}

async fn mount_token(server: &MockServer, token: &str) {
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .and(body_string_contains("grant_type=client_credentials"))
        .and(body_string_contains("client_id=cli_test"))
        .and(body_string_contains("client_secret=secret_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body(token, 7200)))
        .mount(server)
        .await;
}

async fn mount_table_post(server: &MockServer, suffix: &str, body: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{TABLE_ROOT}/{suffix}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

fn test_client(server: &MockServer) -> FeishuClient {
    FeishuClient::new_for_test(
        test_config(server),
        TokenManager::new(),
        Duration::from_millis(500),
        Duration::from_millis(10),
    )
    .expect("test client")
}

fn test_client_with_clock(server: &MockServer, auth: TokenManager) -> FeishuClient {
    FeishuClient::new_for_test(
        test_config(server),
        auth,
        Duration::from_millis(500),
        Duration::from_millis(10),
    )
    .expect("test client")
}

#[tokio::test]
async fn auth_uses_form_body_and_caches_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .and(body_string_contains("grant_type=client_credentials"))
        .and(body_string_contains("client_id=cli_test"))
        .and(body_string_contains("client_secret=secret_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body("tok_1", 7200)))
        .expect(1)
        .mount(&server)
        .await;
    mount_table_post(
        &server,
        "records/search",
        json!({"code":0,"data":{"items":[],"has_more":false}}),
    )
    .await;

    let client = test_client(&server);
    assert!(client.list_ideas().await.is_ok());
    assert!(client.list_ideas().await.is_ok());
    server.verify().await;
    let requests = server.received_requests().await.unwrap_or_default();
    let search_requests: Vec<_> = requests
        .iter()
        .filter(|r| r.url.path().ends_with("records/search"))
        .collect();
    assert_eq!(search_requests.len(), 2);
    for request in search_requests {
        let value = request
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        assert_eq!(value, Some("Bearer tok_1"));
    }
}

#[tokio::test]
async fn token_refreshes_before_expiry_and_handles_concurrency() {
    let server = MockServer::start().await;
    let token_mock = Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body("tok_1", 7200)));
    token_mock.mount(&server).await;
    mount_table_post(
        &server,
        "records/search",
        json!({"code":0,"data":{"items":[],"has_more":false}}),
    )
    .await;

    let base = Instant::now();
    let ticks = Arc::new(AtomicU64::new(0));
    let clock_ticks = Arc::clone(&ticks);
    let clock: Clock =
        Arc::new(move || base + Duration::from_secs(clock_ticks.load(Ordering::SeqCst)));
    let auth = TokenManager::with_clock(clock, Duration::from_secs(300), Duration::from_secs(60));
    let client = test_client_with_clock(&server, auth);

    assert!(client.list_ideas().await.is_ok());
    ticks.store(6899, Ordering::SeqCst);
    assert!(client.list_ideas().await.is_ok());
    ticks.store(6901, Ordering::SeqCst);
    assert!(client.list_ideas().await.is_ok());
    let token_requests = server
        .received_requests()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.url.path() == TOKEN_PATH)
        .count();
    assert_eq!(token_requests, 2);

    // Two concurrent calls share one token fetch.
    let server2 = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(50))
                .set_body_json(token_body("tok_concurrent", 7200)),
        )
        .mount(&server2)
        .await;
    mount_table_post(
        &server2,
        "records/search",
        json!({"code":0,"data":{"items":[],"has_more":false}}),
    )
    .await;
    let client2 = test_client(&server2);
    let (a, b) = tokio::join!(client2.list_ideas(), client2.list_ideas());
    assert!(a.is_ok());
    assert!(b.is_ok());
    let token_requests = server2
        .received_requests()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.url.path() == TOKEN_PATH)
        .count();
    assert_eq!(token_requests, 1);
}

#[tokio::test]
async fn token_invalid_retries_once_and_refreshes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_body("tok_1", 7200)))
        .mount(&server)
        .await;

    let search_path = format!("{TABLE_ROOT}/records/search");
    Mock::given(method("POST"))
        .and(path(&search_path))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"code":99991663,"msg":"token invalid"})),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(&search_path))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"code":0,"data":{"items":[],"has_more":false}})),
        )
        .mount(&server)
        .await;

    let client = test_client(&server);
    assert!(client.list_ideas().await.is_ok());
    let requests = server.received_requests().await.unwrap_or_default();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.url.path() == TOKEN_PATH)
            .count(),
        2
    );
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.url.path() == search_path)
            .count(),
        2
    );

    // A second token-invalid response is returned instead of retrying forever.
    let server2 = MockServer::start().await;
    mount_token(&server2, "tok_1").await;
    Mock::given(method("POST"))
        .and(path(&search_path))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"code":99991663,"msg":"still invalid"})),
        )
        .mount(&server2)
        .await;
    let client2 = test_client(&server2);
    let err = client2.list_ideas().await.unwrap_err();
    assert!(matches!(err, FeishuError::Api { code: 99991663, .. }));
    let requests = server2.received_requests().await.unwrap_or_default();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.url.path() == search_path)
            .count(),
        2
    );
}

#[tokio::test]
async fn schema_validation_paginates_and_reports_problems() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_1").await;
    let fields_path = format!("{TABLE_ROOT}/fields");
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .and(query_param("page_size", "100"))
        .and(query_param("page_token", "p2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {"items": [
                {"field_name": "状态", "type": 3},
                {"field_name": "置顶", "type": 7}
            ], "has_more": false}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .and(query_param("page_size", "100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {"items": [
                {"field_name": "正文", "type": 1},
                {"field_name": "时间", "type": 1001}
            ], "has_more": true, "page_token": "p2"}
        })))
        .mount(&server)
        .await;
    let client = test_client(&server);
    assert!(client.validate_schema().await.is_ok());

    let server2 = MockServer::start().await;
    mount_token(&server2, "tok_1").await;
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {"items": [
                {"field_name": "正文", "type": 1},
                {"field_name": "状态", "type": 1}
            ], "has_more": false}
        })))
        .mount(&server2)
        .await;
    let err = test_client(&server2).validate_schema().await.unwrap_err();
    let FeishuError::Schema { problems } = err else {
        panic!("expected schema error");
    };
    assert!(problems.iter().any(|p| p.contains("缺少字段「时间」")));
    assert!(problems.iter().any(|p| p.contains("字段「状态」类型不符")));
    assert!(problems.iter().any(|p| p.contains("缺少字段「置顶」")));
}

#[tokio::test]
async fn list_ideas_paginates_parses_variants_and_rejects_missing_token() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_1").await;
    let search_path = format!("{TABLE_ROOT}/records/search");
    Mock::given(method("POST"))
        .and(path(&search_path))
        .and(query_param("page_size", "500"))
        .and(query_param("page_token", "next"))
        .and(body_json(json!({"automatic_fields": true})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {"items": [
                {"record_id": "rec2", "created_time": 111, "fields": {
                    "正文": "plain string",
                    "状态": "已完结",
                    "置顶": false
                }},
                {"record_id": "rec3", "created_time": 333, "fields": null}
            ], "has_more": false}
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(&search_path))
        .and(query_param("page_size", "500"))
        .and(body_json(json!({"automatic_fields": true})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {"items": [
                {"record_id": "rec1", "created_time": 999, "fields": {
                    "正文": [{"type":"text","text":"hello "},{"type":"text","text":"world"}],
                    "时间": 123,
                    "状态": "开工中",
                    "置顶": true
                }}
            ], "has_more": true, "page_token": "next"}
        })))
        .mount(&server)
        .await;

    let ideas = test_client(&server).list_ideas().await.unwrap();
    assert_eq!(ideas.len(), 3);
    assert_eq!(ideas[0].id.as_str(), "rec1");
    assert_eq!(ideas[0].content, "hello world");
    assert_eq!(ideas[0].created_at_ms, 123);
    assert_eq!(ideas[0].status, Status::InProgress);
    assert!(ideas[0].pinned);
    assert_eq!(ideas[1].id.as_str(), "rec2");
    assert_eq!(ideas[1].content, "plain string");
    assert_eq!(ideas[1].created_at_ms, 111);
    assert_eq!(ideas[1].status, Status::Done);
    assert_eq!(ideas[2].content, "");
    assert_eq!(ideas[2].created_at_ms, 333);
    assert_eq!(ideas[2].status, Status::Todo);
    assert!(!ideas[2].pinned);

    let server2 = MockServer::start().await;
    mount_token(&server2, "tok_1").await;
    Mock::given(method("POST"))
        .and(path(&search_path))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0,
            "data": {"items": [], "has_more": true}
        })))
        .mount(&server2)
        .await;
    let err = test_client(&server2).list_ideas().await.unwrap_err();
    assert!(matches!(err, FeishuError::Decode { .. }));
}

#[tokio::test]
async fn write_endpoints_send_exact_fields() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_1").await;
    let record_path = format!("{TABLE_ROOT}/records");
    let one_path = format!("{TABLE_ROOT}/records/rec1");

    Mock::given(method("POST"))
        .and(path(&record_path))
        .and(body_json(
            json!({"fields":{"正文":"hello","状态":"只记录","置顶":false}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 0, "data": {"record": {"record_id": "rec_new"}}
        })))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(&one_path))
        .and(body_json(json!({"fields":{"正文":"new"}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code":0,"data":{}})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(&one_path))
        .and(body_json(json!({"fields":{"状态":"开工中"}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code":0,"data":{}})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(&one_path))
        .and(body_json(json!({"fields":{"置顶":true}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code":0,"data":{}})))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(&one_path))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"code":0,"data":{"deleted":true}})),
        )
        .mount(&server)
        .await;

    let client = test_client(&server);
    let draft = IdeaDraft::new("  hello  ".to_owned()).unwrap();
    let id = client.create_idea(&draft).await.unwrap();
    assert_eq!(id.as_str(), "rec_new");
    let id = IdeaId::parse("rec1").unwrap();
    client
        .update_content(&id, &IdeaDraft::new("new".to_owned()).unwrap())
        .await
        .unwrap();
    client.update_status(&id, Status::InProgress).await.unwrap();
    client.update_pinned(&id, true).await.unwrap();
    client.delete_idea(&id).await.unwrap();
    server.verify().await;
}

#[tokio::test]
async fn create_missing_record_id_is_decode_error() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_1").await;
    Mock::given(method("POST"))
        .and(path(format!("{TABLE_ROOT}/records")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code":0,"data":{}})))
        .mount(&server)
        .await;
    let draft = IdeaDraft::new("hello".to_owned()).unwrap();
    let err = test_client(&server).create_idea(&draft).await.unwrap_err();
    assert!(matches!(err, FeishuError::Decode { .. }));
}

#[tokio::test]
async fn read_retries_once_but_write_does_not() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_1").await;
    let search_path = format!("{TABLE_ROOT}/records/search");
    Mock::given(method("POST"))
        .and(path(&search_path))
        .respond_with(ResponseTemplate::new(500).set_body_string("server error"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(&search_path))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"code":0,"data":{"items":[],"has_more":false}})),
        )
        .mount(&server)
        .await;
    assert!(test_client(&server).list_ideas().await.is_ok());
    let requests = server.received_requests().await.unwrap_or_default();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.url.path() == search_path)
            .count(),
        2
    );

    let server2 = MockServer::start().await;
    mount_token(&server2, "tok_1").await;
    let create_path = format!("{TABLE_ROOT}/records");
    Mock::given(method("POST"))
        .and(path(&create_path))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"code":1254290,"msg":"too many requests"})),
        )
        .mount(&server2)
        .await;
    let draft = IdeaDraft::new("hello".to_owned()).unwrap();
    let err = test_client(&server2).create_idea(&draft).await.unwrap_err();
    assert!(matches!(err, FeishuError::Api { code: 1254290, .. }));
    let requests = server2.received_requests().await.unwrap_or_default();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.url.path() == create_path)
            .count(),
        1
    );
}

#[tokio::test]
async fn read_retries_api_rate_limit_once() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_1").await;
    let fields_path = format!("{TABLE_ROOT}/fields");
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"code":1254290,"msg":"rate limit"})),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"code":0,"data":{"items":[
            {"field_name":"正文","type":1},{"field_name":"时间","type":1001},
            {"field_name":"状态","type":3},{"field_name":"置顶","type":7}
        ],"has_more":false}})),
        )
        .mount(&server)
        .await;
    assert!(test_client(&server).validate_schema().await.is_ok());
}

#[tokio::test]
async fn error_mapping_and_timeout() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_1").await;
    let fields_path = format!("{TABLE_ROOT}/fields");
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"code":1254302,"msg":"no permission"})),
        )
        .mount(&server)
        .await;
    let err = test_client(&server).validate_schema().await.unwrap_err();
    assert!(matches!(err, FeishuError::Api { code: 1254302, .. }));

    let server2 = MockServer::start().await;
    mount_token(&server2, "tok_1").await;
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(ResponseTemplate::new(200).set_body_string("not-json"))
        .mount(&server2)
        .await;
    let err = test_client(&server2).validate_schema().await.unwrap_err();
    assert!(matches!(err, FeishuError::Decode { .. }));

    let server3 = MockServer::start().await;
    mount_token(&server3, "tok_1").await;
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(400))
                .set_body_json(json!({"code":0,"data":{"items":[],"has_more":false}})),
        )
        .mount(&server3)
        .await;
    let fast = FeishuClient::new_for_test(
        test_config(&server3),
        TokenManager::new(),
        Duration::from_millis(100),
        Duration::from_millis(10),
    )
    .unwrap();
    let err = fast.validate_schema().await.unwrap_err();
    assert!(matches!(err, FeishuError::Timeout));
}

#[tokio::test]
async fn auth_failure_is_reported_without_secret() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": 10003, "error": "invalid_client", "error_description": "bad credentials"
        })))
        .mount(&server)
        .await;
    let client = test_client(&server);
    let err = client.list_ideas().await.unwrap_err();
    assert!(matches!(
        err,
        FeishuError::Auth {
            code: Some(10003),
            ..
        }
    ));
    let text = err.to_string();
    assert!(!text.contains("secret_test"));
    assert!(!text.contains("cli_test"));
    let debug = format!("{:?}", test_config(&server));
    assert!(debug.contains("SecretString(\"***\")"));
    assert!(!debug.contains("secret_test"));
}

#[tokio::test]
async fn token_non_json_http_failure_is_transport() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>bad gateway</html>"))
        .mount(&server)
        .await;
    let err = test_client(&server).list_ideas().await.unwrap_err();
    match &err {
        FeishuError::Transport { message } => assert!(message.contains("502")),
        other => panic!("expected Transport, got {other:?}"),
    }
    let text = err.to_string();
    assert!(!text.contains("secret_test"));
    assert!(!text.contains("bad gateway"));
}

#[tokio::test]
async fn http_non_2xx_maps_to_transport_or_api_and_hides_token() {
    let server = MockServer::start().await;
    mount_token(&server, "tok_secret_1").await;
    let fields_path = format!("{TABLE_ROOT}/fields");
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(ResponseTemplate::new(503).set_body_string("service unavailable"))
        .mount(&server)
        .await;
    let err = test_client(&server).validate_schema().await.unwrap_err();
    assert!(matches!(err, FeishuError::Transport { .. }));
    let text = err.to_string();
    assert!(!text.contains("tok_secret_1"));
    assert!(!text.contains("service unavailable"));

    let server2 = MockServer::start().await;
    mount_token(&server2, "tok_secret_2").await;
    Mock::given(method("GET"))
        .and(path(&fields_path))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(json!({"code":1254302,"msg":"no permission"})),
        )
        .mount(&server2)
        .await;
    let err = test_client(&server2).validate_schema().await.unwrap_err();
    match &err {
        FeishuError::Api { code, message } => {
            assert_eq!(*code, 1254302);
            assert_eq!(message, "no permission");
        }
        other => panic!("expected Api, got {other:?}"),
    }
    assert!(!err.to_string().contains("tok_secret_2"));
}
