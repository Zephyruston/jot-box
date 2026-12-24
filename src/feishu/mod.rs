//! Feishu Bitable client: auth token cache, schema validation, record CRUD.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::config::FeishuConfig;
use crate::model::{
    FIELD_CONTENT, FIELD_PINNED, FIELD_STATUS, FIELD_TIME, Idea, IdeaDraft, IdeaId, STATUS_TODO,
    Status,
};

const TOKEN_INVALID_CODES: [i64; 2] = [99991663, 99991661];
const READ_RETRY_API_CODES: [i64; 4] = [1254290, 1254291, 1255040, 1254607];
const MAX_RECORD_PAGES: usize = 100;
const MAX_FIELD_PAGES: usize = 20;

#[derive(Debug, thiserror::Error)]
pub enum FeishuError {
    #[error("飞书鉴权失败：{message}")]
    Auth { code: Option<i64>, message: String },
    #[error("飞书接口错误（code={code}）：{message}")]
    Api { code: i64, message: String },
    #[error("网络错误：{message}")]
    Transport { message: String },
    #[error("请求超时")]
    Timeout,
    #[error("飞书响应无法解析：{message}")]
    Decode { message: String },
    #[error("表格结构不符合要求：{problems:?}")]
    Schema { problems: Vec<String> },
}

#[derive(Clone)]
pub struct FeishuClient {
    http: reqwest::Client,
    config: Arc<FeishuConfig>,
    auth: Arc<TokenManager>,
    retry_delay: Duration,
}

struct TokenState {
    token: Option<String>,
    expires_at: Option<Instant>,
}

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

struct TokenManager {
    state: Mutex<TokenState>,
    refresh_margin: Duration,
    min_ttl: Duration,
    clock: Clock,
}

impl TokenManager {
    fn new() -> Self {
        Self {
            state: Mutex::new(TokenState {
                token: None,
                expires_at: None,
            }),
            refresh_margin: Duration::from_secs(300),
            min_ttl: Duration::from_secs(60),
            clock: Arc::new(Instant::now),
        }
    }

    #[cfg(test)]
    fn with_clock(clock: Clock, refresh_margin: Duration, min_ttl: Duration) -> Self {
        Self {
            state: Mutex::new(TokenState {
                token: None,
                expires_at: None,
            }),
            refresh_margin,
            min_ttl,
            clock,
        }
    }

    async fn token(&self, client: &FeishuClient) -> Result<String, FeishuError> {
        let mut state = self.state.lock().await;
        let now = (self.clock)();
        if let (Some(token), Some(expires_at)) = (&state.token, state.expires_at)
            && now < expires_at
        {
            return Ok(token.clone());
        }

        let response = client.request_token().await?;
        let now = (self.clock)();
        let effective = response
            .expires_in
            .saturating_sub(self.refresh_margin.as_secs())
            .max(self.min_ttl.as_secs());
        state.expires_at = Some(now + Duration::from_secs(effective));
        state.token = Some(response.access_token.clone());
        Ok(response.access_token)
    }

    async fn invalidate(&self) {
        let mut state = self.state.lock().await;
        state.token = None;
        state.expires_at = None;
    }
}

struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

struct Endpoint<'a> {
    name: &'a str,
    path: &'a str,
}

struct RequestFailure {
    error: FeishuError,
    retryable_read: bool,
    token_invalid: bool,
}

impl FeishuClient {
    pub fn new(config: FeishuConfig) -> Result<Self, FeishuError> {
        Self::build(
            config,
            Arc::new(TokenManager::new()),
            Duration::from_secs(5),
            Duration::from_secs(15),
            Duration::from_millis(300),
        )
    }

    fn build(
        config: FeishuConfig,
        auth: Arc<TokenManager>,
        connect_timeout: Duration,
        request_timeout: Duration,
        retry_delay: Duration,
    ) -> Result<Self, FeishuError> {
        let http = reqwest::Client::builder()
            .connect_timeout(connect_timeout)
            .timeout(request_timeout)
            .redirect(Policy::limited(5))
            .user_agent(format!("jot-box/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(map_reqwest_error)?;
        Ok(Self {
            http,
            config: Arc::new(config),
            auth,
            retry_delay,
        })
    }

    #[cfg(test)]
    fn new_for_test(
        config: FeishuConfig,
        auth: TokenManager,
        request_timeout: Duration,
        retry_delay: Duration,
    ) -> Result<Self, FeishuError> {
        Self::build(
            config,
            Arc::new(auth),
            Duration::from_millis(200),
            request_timeout,
            retry_delay,
        )
    }

    async fn request_token(&self) -> Result<TokenResponse, FeishuError> {
        let started = Instant::now();
        let form = [
            ("grant_type", "client_credentials"),
            ("client_id", self.config.app_id.as_str()),
            ("client_secret", self.config.app_secret.expose_secret()),
        ];
        let response = self
            .http
            .post(&self.config.auth_url)
            .form(&form)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let status = response.status();
        let text = response.text().await.map_err(map_reqwest_error)?;
        tracing::debug!(
            endpoint = "auth.token",
            method = "POST",
            status_code = status.as_u16(),
            duration_ms = started.elapsed().as_millis() as u64,
            "token request finished"
        );

        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(_) if !status.is_success() => {
                return Err(FeishuError::Transport {
                    message: format!("HTTP {}", status.as_u16()),
                });
            }
            Err(_) => return Err(decode("token 响应不是合法 JSON")),
        };
        let code = value.get("code").and_then(Value::as_i64);
        let access_token = value
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .map(str::to_owned);
        let expires_in = value.get("expires_in").and_then(Value::as_u64);

        if status.is_success() && code == Some(0) {
            let access_token = access_token.ok_or_else(|| decode("token 响应缺少 access_token"))?;
            let expires_in = expires_in.ok_or_else(|| decode("token 响应缺少 expires_in"))?;
            return Ok(TokenResponse {
                access_token,
                expires_in,
            });
        }

        let message = value
            .get("error_description")
            .and_then(Value::as_str)
            .or_else(|| value.get("error").and_then(Value::as_str))
            .or_else(|| value.get("msg").and_then(Value::as_str))
            .map(|m| truncate_chars(m, 200))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        Err(FeishuError::Auth { code, message })
    }

    async fn execute(
        &self,
        endpoint: Endpoint<'_>,
        method: reqwest::Method,
        query: &[(&str, String)],
        body: Option<Value>,
        read: bool,
    ) -> Result<Value, FeishuError> {
        let mut token_retried = false;
        let mut read_retried = false;
        let mut attempt = 0u32;

        loop {
            attempt += 1;
            let token = self.auth.token(self).await?;
            let result = self
                .send_once(&endpoint, &method, query, body.as_ref(), &token, attempt)
                .await;
            match result {
                Ok(value) => return Ok(value),
                Err(failure) => {
                    if failure.token_invalid && !token_retried {
                        token_retried = true;
                        tracing::info!("token invalid; refreshing and retrying once");
                        self.auth.invalidate().await;
                        continue;
                    }
                    if read && failure.retryable_read && !read_retried && attempt < 2 {
                        read_retried = true;
                        tracing::info!("read request failed with retryable error; retrying once");
                        tokio::time::sleep(self.retry_delay).await;
                        continue;
                    }
                    return Err(failure.error);
                }
            }
        }
    }

    async fn send_once(
        &self,
        endpoint: &Endpoint<'_>,
        method: &reqwest::Method,
        query: &[(&str, String)],
        body: Option<&Value>,
        token: &str,
        attempt: u32,
    ) -> Result<Value, RequestFailure> {
        let url = format!(
            "{}{}",
            self.config.api_base.trim_end_matches('/'),
            endpoint.path
        );
        let mut request = self
            .http
            .request(method.clone(), url)
            .bearer_auth(token)
            .query(query);
        if let Some(body) = body {
            request = request
                .header(
                    reqwest::header::CONTENT_TYPE,
                    "application/json; charset=utf-8",
                )
                .body(body.to_string());
        }

        let started = Instant::now();
        let response = match request.send().await {
            Ok(resp) => resp,
            Err(err) => {
                let error = map_reqwest_error(err);
                tracing::warn!(
                    endpoint = endpoint.name,
                    method = method.as_str(),
                    attempt,
                    duration_ms = started.elapsed().as_millis() as u64,
                    "feishu request failed"
                );
                return Err(RequestFailure {
                    error,
                    retryable_read: true,
                    token_invalid: false,
                });
            }
        };

        let status = response.status();
        let text = match response.text().await {
            Ok(text) => text,
            Err(err) => {
                let error = map_reqwest_error(err);
                return Err(RequestFailure {
                    error,
                    retryable_read: true,
                    token_invalid: false,
                });
            }
        };
        let parsed: Option<Value> = serde_json::from_str(&text).ok();
        let code = parsed
            .as_ref()
            .and_then(|v| v.get("code"))
            .and_then(Value::as_i64);

        tracing::debug!(
            endpoint = endpoint.name,
            method = method.as_str(),
            attempt,
            status_code = status.as_u16(),
            code,
            duration_ms = started.elapsed().as_millis() as u64,
            "feishu request finished"
        );

        if !status.is_success() {
            let message = parsed
                .as_ref()
                .and_then(|v| v.get("msg"))
                .and_then(Value::as_str)
                .map(|m| truncate_chars(m, 200))
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            let error = match code {
                Some(code) => FeishuError::Api { code, message },
                None => FeishuError::Transport {
                    message: format!("HTTP {}", status.as_u16()),
                },
            };
            return Err(RequestFailure {
                error,
                retryable_read: status.as_u16() == 429 || status.is_server_error(),
                token_invalid: code.is_some_and(is_token_invalid_code),
            });
        }

        let value = parsed.ok_or_else(|| decode_failure("飞书响应不是合法 JSON"))?;
        let code = value
            .get("code")
            .and_then(Value::as_i64)
            .ok_or_else(|| decode_failure("飞书响应缺少整数 code"))?;
        if code != 0 {
            let message = value
                .get("msg")
                .and_then(Value::as_str)
                .map(|m| truncate_chars(m, 200))
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "未知错误".to_owned());
            return Err(RequestFailure {
                error: FeishuError::Api { code, message },
                retryable_read: READ_RETRY_API_CODES.contains(&code),
                token_invalid: is_token_invalid_code(code),
            });
        }
        Ok(value)
    }

    fn table_path(&self, suffix: &str) -> String {
        format!(
            "/bitable/v1/apps/{}/tables/{}/{}",
            self.config.app_token, self.config.table_id, suffix
        )
    }

    /// Validate that all four required fields exist with the expected types.
    pub async fn validate_schema(&self) -> Result<(), FeishuError> {
        let mut fields = Vec::new();
        let mut page_token: Option<String> = None;
        let mut pages = 0usize;
        loop {
            pages += 1;
            if pages > MAX_FIELD_PAGES {
                return Err(decode("字段分页超过 20 页"));
            }
            let mut query: Vec<(&str, String)> = vec![("page_size", "100".to_owned())];
            if let Some(token) = page_token.take() {
                query.push(("page_token", token));
            }
            let value = self
                .execute(
                    Endpoint {
                        name: "fields.list",
                        path: &self.table_path("fields"),
                    },
                    reqwest::Method::GET,
                    &query,
                    None,
                    true,
                )
                .await?;
            let (items, has_more, next_token) = parse_page(&value, "字段")?;
            for item in items {
                let name = item
                    .get("field_name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| decode("字段项缺少 field_name"))?;
                let ty = item
                    .get("type")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| decode("字段项缺少 type"))?;
                fields.push((name.to_owned(), ty));
            }
            if !has_more {
                break;
            }
            page_token = Some(next_token.ok_or_else(|| decode("字段分页缺少 page_token"))?);
        }

        let expected: [(&str, &str, i64); 4] = [
            (FIELD_CONTENT, "多行文本", 1),
            (FIELD_TIME, "创建时间", 1001),
            (FIELD_STATUS, "单选", 3),
            (FIELD_PINNED, "复选框", 7),
        ];
        let mut problems = Vec::new();
        for (name, label, expected_ty) in expected {
            match fields.iter().find(|(n, _)| n == name) {
                None => problems.push(format!(
                    "缺少字段「{name}」（期望{label} type={expected_ty}）"
                )),
                Some((_, actual)) if *actual != expected_ty => problems.push(format!(
                    "字段「{name}」类型不符：期望{label} type={expected_ty}，实际 type={actual}"
                )),
                Some(_) => {}
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(FeishuError::Schema { problems })
        }
    }

    /// Fetch all records (unsorted; sorting belongs to the app layer).
    pub async fn list_ideas(&self) -> Result<Vec<Idea>, FeishuError> {
        let mut ideas = Vec::new();
        let mut page_token: Option<String> = None;
        let mut pages = 0usize;
        loop {
            pages += 1;
            if pages > MAX_RECORD_PAGES {
                return Err(decode("记录分页超过 100 页"));
            }
            let mut query: Vec<(&str, String)> = vec![("page_size", "500".to_owned())];
            if let Some(token) = page_token.take() {
                query.push(("page_token", token));
            }
            let value = self
                .execute(
                    Endpoint {
                        name: "records.search",
                        path: &self.table_path("records/search"),
                    },
                    reqwest::Method::POST,
                    &query,
                    Some(json!({"automatic_fields": true})),
                    true,
                )
                .await?;
            let (items, has_more, next_token) = parse_page(&value, "记录")?;
            for item in items {
                ideas.push(parse_idea(item)?);
            }
            if !has_more {
                break;
            }
            page_token = Some(next_token.ok_or_else(|| decode("记录分页缺少 page_token"))?);
        }
        Ok(ideas)
    }

    pub async fn create_idea(&self, draft: &IdeaDraft) -> Result<IdeaId, FeishuError> {
        let body = json!({
            "fields": {
                FIELD_CONTENT: draft.as_str(),
                FIELD_STATUS: STATUS_TODO,
                FIELD_PINNED: false,
            }
        });
        let value = self
            .execute(
                Endpoint {
                    name: "records.create",
                    path: &self.table_path("records"),
                },
                reqwest::Method::POST,
                &[],
                Some(body),
                false,
            )
            .await?;
        let record_id = value
            .get("data")
            .and_then(|d| d.get("record"))
            .and_then(|r| r.get("record_id"))
            .and_then(Value::as_str)
            .ok_or_else(|| decode("新增记录响应缺少 record_id"))?;
        IdeaId::parse(record_id).ok_or_else(|| decode("新增记录响应 record_id 为空"))
    }

    pub async fn update_content(&self, id: &IdeaId, draft: &IdeaDraft) -> Result<(), FeishuError> {
        let body = json!({"fields": {FIELD_CONTENT: draft.as_str()}});
        self.update_record(id, body).await
    }

    pub async fn update_status(&self, id: &IdeaId, status: Status) -> Result<(), FeishuError> {
        let body = json!({"fields": {FIELD_STATUS: status.label()}});
        self.update_record(id, body).await
    }

    pub async fn update_pinned(&self, id: &IdeaId, pinned: bool) -> Result<(), FeishuError> {
        let body = json!({"fields": {FIELD_PINNED: pinned}});
        self.update_record(id, body).await
    }

    async fn update_record(&self, id: &IdeaId, body: Value) -> Result<(), FeishuError> {
        let path = self.table_path(&format!("records/{}", id.as_str()));
        self.execute(
            Endpoint {
                name: "records.update",
                path: &path,
            },
            reqwest::Method::PUT,
            &[],
            Some(body),
            false,
        )
        .await?;
        Ok(())
    }

    pub async fn delete_idea(&self, id: &IdeaId) -> Result<(), FeishuError> {
        let path = self.table_path(&format!("records/{}", id.as_str()));
        let value = self
            .execute(
                Endpoint {
                    name: "records.delete",
                    path: &path,
                },
                reqwest::Method::DELETE,
                &[],
                None,
                false,
            )
            .await?;
        if value
            .get("data")
            .and_then(|d| d.get("deleted"))
            .and_then(Value::as_bool)
            == Some(false)
        {
            return Err(decode("删除记录响应 data.deleted=false"));
        }
        Ok(())
    }
}

fn is_token_invalid_code(code: i64) -> bool {
    TOKEN_INVALID_CODES.contains(&code)
}

fn decode(message: impl Into<String>) -> FeishuError {
    FeishuError::Decode {
        message: message.into(),
    }
}

fn decode_failure(message: impl Into<String>) -> RequestFailure {
    RequestFailure {
        error: decode(message),
        retryable_read: false,
        token_invalid: false,
    }
}

fn map_reqwest_error(err: reqwest::Error) -> FeishuError {
    if err.is_timeout() {
        FeishuError::Timeout
    } else {
        let message = err.without_url().to_string();
        FeishuError::Transport {
            message: truncate_chars(&message, 200),
        }
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        text.chars().take(max).collect()
    }
}

fn parse_page(
    value: &Value,
    label: &str,
) -> Result<(Vec<Value>, bool, Option<String>), FeishuError> {
    let data = value
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| decode(format!("{label}响应缺少 data")))?;
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_more = data
        .get("has_more")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let page_token = data
        .get("page_token")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .map(str::to_owned);
    Ok((items, has_more, page_token))
}

fn parse_idea(item: Value) -> Result<Idea, FeishuError> {
    let record_id = item
        .get("record_id")
        .and_then(Value::as_str)
        .ok_or_else(|| decode("记录缺少 record_id"))?;
    let id = IdeaId::parse(record_id).ok_or_else(|| decode("记录 record_id 为空"))?;
    let created_time = item.get("created_time").and_then(Value::as_i64);
    let fields = match item.get("fields") {
        None | Some(Value::Null) => serde_json::Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err(decode("记录 fields 不是对象")),
    };

    let content = parse_content(fields.get(FIELD_CONTENT));
    let created_at_ms = fields
        .get(FIELD_TIME)
        .and_then(Value::as_i64)
        .or(created_time)
        .unwrap_or(0);
    let status = match fields.get(FIELD_STATUS) {
        None | Some(Value::Null) => Status::Todo,
        Some(Value::String(raw)) => Status::parse(Some(raw.as_str())),
        Some(_) => {
            tracing::warn!("status field is not a string; normalizing to Todo");
            Status::Todo
        }
    };
    let pinned = match fields.get(FIELD_PINNED) {
        Some(Value::Bool(value)) => *value,
        None | Some(Value::Null) => false,
        Some(_) => {
            tracing::warn!("pinned field is not a bool; normalizing to false");
            false
        }
    };

    Ok(Idea {
        id,
        content,
        created_at_ms,
        status,
        pinned,
    })
}

fn parse_content(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect(),
        Some(_) => {
            tracing::warn!("content field has unexpected type; using empty string");
            String::new()
        }
    }
}

#[cfg(test)]
mod tests;
