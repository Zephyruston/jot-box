//! One-click Feishu app registration and initial Bitable provisioning.
//!
//! `jot-box --register` drives the official device-authorization flow, creates
//! the default `灵感记录` Base/table/fields, shares it with the confirming user
//! and writes the platform config file.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::write::GzEncoder;
use reqwest::{Client, Method, Url};
use serde_json::{Value, json};

use crate::config::{self, ConfigError, SecretString, SetupValues};

pub const APP_NAME: &str = "jot-box 灵感记录";
pub const APP_DESC: &str = "个人灵感记录器（只访问指定多维表格）";
pub const BASE_NAME: &str = "灵感记录";
pub const TABLE_NAME: &str = "灵感记录";
pub const TIME_FORMAT: &str = "yyyy-MM-dd HH:mm";
pub const STATUS_OPTIONS: [&str; 3] = ["只记录", "开工中", "已完结"];

const FEISHU_REGISTRATION_URL: &str = "https://accounts.feishu.cn/oauth/v1/app/registration";
const FEISHU_AUTH_URL: &str = "https://accounts.feishu.cn/oauth/v3/token";
const FEISHU_API_BASE: &str = "https://open.feishu.cn/open-apis";
const LARK_REGISTRATION_URL: &str = "https://accounts.larksuite.com/oauth/v1/app/registration";
const LARK_AUTH_URL: &str = "https://accounts.larksuite.com/oauth/v3/token";
const LARK_API_BASE: &str = "https://open.larksuite.com/open-apis";

/// Endpoints used by the registration flow; tests point these at a mock server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisterEndpoints {
    pub registration_url: String,
    pub auth_url: String,
    pub api_base: String,
}

impl RegisterEndpoints {
    pub fn feishu() -> Self {
        Self {
            registration_url: FEISHU_REGISTRATION_URL.to_owned(),
            auth_url: FEISHU_AUTH_URL.to_owned(),
            api_base: FEISHU_API_BASE.to_owned(),
        }
    }

    pub fn lark() -> Self {
        Self {
            registration_url: LARK_REGISTRATION_URL.to_owned(),
            auth_url: LARK_AUTH_URL.to_owned(),
            api_base: LARK_API_BASE.to_owned(),
        }
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegisterError {
    #[error("检测到已有配置文件：{0}；如需重新注册并覆盖，请加 --force")]
    ConfigExists(PathBuf),
    #[error("无法启动 HTTP 客户端：{0}")]
    Client(String),
    #[error("网络请求失败：{0}")]
    Network(String),
    #[error("飞书返回了无法解析的响应：{0}")]
    Decode(String),
    #[error("飞书请求失败（HTTP {status}）：{message}")]
    Http { status: u16, message: String },
    #[error("飞书接口错误（code={code}）：{message}")]
    Api { code: i64, message: String },
    #[error("应用注册失败：{0}")]
    Registration(String),
    #[error("配置错误：{0}")]
    Config(#[from] ConfigError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provisioned {
    pub base_url: String,
    pub config_path: PathBuf,
}

#[derive(Debug)]
struct RegisteredApp {
    app_id: String,
    app_secret: SecretString,
    open_id: Option<String>,
}

struct BaseInfo {
    app_token: String,
    default_table_id: Option<String>,
    url: String,
}

/// Run the interactive one-click setup with the official Feishu endpoints.
pub async fn run(path: &Path, force: bool) -> Result<Provisioned, RegisterError> {
    let endpoints = RegisterEndpoints::feishu();
    provision(path, force, &endpoints, |url, expire_in| {
        let minutes = (expire_in / 60).max(1);
        println!("\n请在浏览器或飞书中打开以下链接并确认：\n");
        println!("  {url}\n");
        println!("链接约 {minutes} 分钟内有效，确认后会自动继续…");
    })
    .await
}

/// Register the app, create the Bitable, share it and write the config file.
pub async fn provision<F>(
    path: &Path,
    force: bool,
    endpoints: &RegisterEndpoints,
    on_link: F,
) -> Result<Provisioned, RegisterError>
where
    F: FnOnce(&str, u64),
{
    if path.exists() && !force {
        return Err(RegisterError::ConfigExists(path.to_path_buf()));
    }

    let client = build_client()?;
    println!("正在向飞书申请注册应用「{APP_NAME}」…");
    let (app, active_endpoints) = register_app(&client, endpoints, on_link).await?;

    println!("\n应用已创建，正在获取访问凭证…");
    let token = fetch_access_token(
        &client,
        &active_endpoints.auth_url,
        &app.app_id,
        &app.app_secret,
    )
    .await?;

    println!("正在创建多维表格「{BASE_NAME}」…");
    let base = create_base(&client, &active_endpoints.api_base, &token).await?;

    println!("正在创建数据表「{TABLE_NAME}」与字段…");
    let table_id =
        create_ideas_table(&client, &active_endpoints.api_base, &token, &base.app_token).await?;

    if let Some(default_table_id) = base.default_table_id.as_deref()
        && default_table_id != table_id
        && let Err(err) = delete_default_table(
            &client,
            &active_endpoints.api_base,
            &token,
            &base.app_token,
            default_table_id,
        )
        .await
    {
        println!("提示：默认空白数据表未删除（{err}），不影响使用。");
    }

    if let Some(open_id) = app.open_id.as_deref() {
        match share_base(
            &client,
            &active_endpoints.api_base,
            &token,
            &base.app_token,
            open_id,
        )
        .await
        {
            Ok(()) => println!("已将多维表格共享给你（可管理权限）。"),
            Err(err) => {
                println!("警告：自动共享失败（{err}）。");
                println!("请打开 {} 手动将自己添加为可管理协作者。", base.url);
            }
        }
    } else {
        println!(
            "提示：未获取到用户 open_id，请打开 {} 确认自己可以访问该表格。",
            base.url
        );
    }

    let values = SetupValues {
        app_id: app.app_id,
        app_secret: app.app_secret.expose_secret().to_owned(),
        bitable_app_token: base.app_token,
        bitable_table_id: table_id,
    };
    config::save_setup_values(path, &values)?;

    println!("\n初始化完成！");
    println!("  多维表格：{}", base.url);
    println!("  配置文件：{}", path.display());
    println!("现在运行以下命令开始使用：");
    println!("  cargo build --release --locked && ./target/release/jot-box");

    Ok(Provisioned {
        base_url: base.url,
        config_path: path.to_path_buf(),
    })
}

fn build_client() -> Result<Client, RegisterError> {
    Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("jot-box/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|err| RegisterError::Client(err.to_string()))
}

fn error_detail(value: &Value) -> Option<String> {
    for key in ["msg", "error_description", "error"] {
        if let Some(detail) = value.get(key).and_then(Value::as_str)
            && !detail.is_empty()
        {
            return Some(detail.to_owned());
        }
    }
    None
}

async fn send_json(response: reqwest::Response) -> Result<Value, RegisterError> {
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|err| RegisterError::Network(err.to_string()))?;
    if !status.is_success() {
        let parsed = serde_json::from_slice::<Value>(&bytes).ok();
        let message = parsed
            .as_ref()
            .and_then(error_detail)
            .unwrap_or_else(|| "请求被拒绝".to_owned());
        return Err(RegisterError::Http {
            status: status.as_u16(),
            message,
        });
    }
    serde_json::from_slice(&bytes).map_err(|err| RegisterError::Decode(err.to_string()))
}

async fn post_form(
    client: &Client,
    url: &str,
    form: &[(&str, &str)],
) -> Result<Value, RegisterError> {
    let response = client
        .post(url)
        .form(form)
        .send()
        .await
        .map_err(|err| RegisterError::Network(err.to_string()))?;
    send_json(response).await
}

/// Feishu reports device-flow states such as `authorization_pending` with HTTP 400.
/// The body still carries a normal OAuth error payload, so accept it for polling.
async fn poll_form(
    client: &Client,
    url: &str,
    form: &[(&str, &str)],
) -> Result<Value, RegisterError> {
    let response = client
        .post(url)
        .form(form)
        .send()
        .await
        .map_err(|err| RegisterError::Network(err.to_string()))?;
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|err| RegisterError::Network(err.to_string()))?;
    let parsed = serde_json::from_slice::<Value>(&bytes);
    if status.is_success() {
        return parsed.map_err(|err| RegisterError::Decode(err.to_string()));
    }
    if let Ok(value) = parsed {
        if value.get("error").and_then(Value::as_str).is_some() {
            return Ok(value);
        }
        let message = error_detail(&value).unwrap_or_else(|| "请求被拒绝".to_owned());
        return Err(RegisterError::Http {
            status: status.as_u16(),
            message,
        });
    }
    Err(RegisterError::Http {
        status: status.as_u16(),
        message: "请求被拒绝".to_owned(),
    })
}

async fn api_call(
    client: &Client,
    api_base: &str,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, RegisterError> {
    let mut request = client
        .request(method, format!("{api_base}{path}"))
        .bearer_auth(token);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .await
        .map_err(|err| RegisterError::Network(err.to_string()))?;
    let payload = send_json(response).await?;
    let code = payload
        .get("code")
        .and_then(Value::as_i64)
        .ok_or_else(|| RegisterError::Decode("响应缺少 code".to_owned()))?;
    if code != 0 {
        let message = payload
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("未知错误")
            .to_owned();
        return Err(RegisterError::Api { code, message });
    }
    Ok(payload.get("data").cloned().unwrap_or_else(|| json!({})))
}

pub fn encode_addons() -> Result<String, RegisterError> {
    let payload = json!({
        "preset": false,
        "scopes": {"tenant": ["bitable:app"]},
    })
    .to_string();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(payload.as_bytes())
        .map_err(|err| RegisterError::Decode(format!("压缩注册参数失败：{err}")))?;
    let compressed = encoder
        .finish()
        .map_err(|err| RegisterError::Decode(format!("压缩注册参数失败：{err}")))?;
    Ok(URL_SAFE_NO_PAD.encode(compressed))
}

pub fn build_verification_url(uri: &str, addons: &str) -> Result<String, RegisterError> {
    let mut url =
        Url::parse(uri).map_err(|err| RegisterError::Decode(format!("确认链接无效：{err}")))?;
    url.query_pairs_mut()
        .append_pair("from", "sdk")
        .append_pair("tp", "sdk")
        .append_pair("source", "rust/jot-box")
        .append_pair("name", APP_NAME)
        .append_pair("desc", APP_DESC)
        .append_pair("addons", addons)
        .append_pair("createOnly", "true");
    Ok(url.to_string())
}

pub fn table_payload() -> Value {
    json!({
        "table": {
            "name": TABLE_NAME,
            "default_view_name": "表格",
            "fields": [
                {"field_name": "正文", "type": 1},
                {
                    "field_name": "时间",
                    "type": 1001,
                    "property": {"date_formatter": TIME_FORMAT},
                },
                {
                    "field_name": "状态",
                    "type": 3,
                    "property": {"options": STATUS_OPTIONS.map(|name| json!({"name": name}))},
                },
                {"field_name": "置顶", "type": 7},
            ],
        },
    })
}

async fn register_app<F>(
    client: &Client,
    endpoints: &RegisterEndpoints,
    on_link: F,
) -> Result<(RegisteredApp, RegisterEndpoints), RegisterError>
where
    F: FnOnce(&str, u64),
{
    let init = post_form(client, &endpoints.registration_url, &[("action", "init")]).await?;
    let supports_client_secret = init
        .get("supported_auth_methods")
        .and_then(Value::as_array)
        .is_some_and(|methods| methods.iter().any(|m| m.as_str() == Some("client_secret")));
    if !supports_client_secret {
        return Err(RegisterError::Registration(
            "飞书未开放 client_secret 注册方式".to_owned(),
        ));
    }

    let begin = post_form(
        client,
        &endpoints.registration_url,
        &[
            ("action", "begin"),
            ("archetype", "PersonalAgent"),
            ("auth_method", "client_secret"),
            ("request_user_info", "open_id"),
        ],
    )
    .await?;
    let device_code = begin
        .get("device_code")
        .and_then(Value::as_str)
        .ok_or_else(|| RegisterError::Decode("注册响应缺少 device_code".to_owned()))?;
    let verification_uri = begin
        .get("verification_uri_complete")
        .and_then(Value::as_str)
        .ok_or_else(|| RegisterError::Decode("注册响应缺少确认链接".to_owned()))?;
    let expire_in = begin
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(600);
    let mut interval = begin.get("interval").and_then(Value::as_u64).unwrap_or(5);

    let addons = encode_addons()?;
    let url = build_verification_url(verification_uri, &addons)?;
    on_link(&url, expire_in);

    let mut active_endpoints = endpoints.clone();
    let mut domain_switched = false;
    let mut announced_wait = false;
    let deadline = Instant::now() + Duration::from_secs(expire_in);

    loop {
        if Instant::now() >= deadline {
            return Err(RegisterError::Registration(
                "确认链接已过期，请重新运行".to_owned(),
            ));
        }
        let response = poll_form(
            client,
            &active_endpoints.registration_url,
            &[("action", "poll"), ("device_code", device_code)],
        )
        .await?;

        if let (Some(app_id), Some(app_secret)) = (
            response.get("client_id").and_then(Value::as_str),
            response.get("client_secret").and_then(Value::as_str),
        ) {
            let user_info = response.get("user_info");
            let open_id = user_info
                .and_then(|u| u.get("open_id"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            if user_info
                .and_then(|u| u.get("tenant_brand"))
                .and_then(Value::as_str)
                == Some("lark")
            {
                active_endpoints = RegisterEndpoints::lark();
            }
            return Ok((
                RegisteredApp {
                    app_id: app_id.to_owned(),
                    app_secret: SecretString::new(app_secret.to_owned()),
                    open_id,
                },
                active_endpoints,
            ));
        }

        if !domain_switched
            && response
                .get("user_info")
                .and_then(|u| u.get("tenant_brand"))
                .and_then(Value::as_str)
                == Some("lark")
        {
            domain_switched = true;
            active_endpoints = RegisterEndpoints::lark();
            continue;
        }

        match response.get("error").and_then(Value::as_str).unwrap_or("") {
            "authorization_pending" => {
                if !announced_wait {
                    println!("等待确认中…");
                    announced_wait = true;
                }
            }
            "slow_down" => interval = interval.saturating_add(5),
            "access_denied" => {
                return Err(RegisterError::Registration("用户拒绝了授权".to_owned()));
            }
            "expired_token" => {
                return Err(RegisterError::Registration(
                    "确认链接已过期，请重新运行".to_owned(),
                ));
            }
            other => {
                let description = response
                    .get("error_description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let message = if description.is_empty() {
                    format!("未知错误：{other}")
                } else {
                    format!("{other}: {description}")
                };
                return Err(RegisterError::Registration(message));
            }
        }

        let now = Instant::now();
        if now >= deadline {
            return Err(RegisterError::Registration(
                "确认链接已过期，请重新运行".to_owned(),
            ));
        }
        tokio::time::sleep(Duration::from_secs(interval).min(deadline - now)).await;
    }
}

async fn fetch_access_token(
    client: &Client,
    auth_url: &str,
    app_id: &str,
    auth: &SecretString,
) -> Result<String, RegisterError> {
    let payload = post_form(
        client,
        auth_url,
        &[
            ("grant_type", "client_credentials"),
            ("client_id", app_id),
            ("client_secret", auth.expose_secret()),
        ],
    )
    .await?;
    if let Some(token) = payload.get("access_token").and_then(Value::as_str) {
        return Ok(token.to_owned());
    }
    let detail = error_detail(&payload).unwrap_or_else(|| "响应缺少 access_token".to_owned());
    Err(RegisterError::Registration(format!(
        "获取飞书访问凭证失败：{detail}"
    )))
}

async fn create_base(
    client: &Client,
    api_base: &str,
    token: &str,
) -> Result<BaseInfo, RegisterError> {
    let data = api_call(
        client,
        api_base,
        token,
        Method::POST,
        "/bitable/v1/apps",
        Some(json!({"name": BASE_NAME})),
    )
    .await?;
    let app = data
        .get("app")
        .ok_or_else(|| RegisterError::Decode("创建多维表格后未返回 app".to_owned()))?;
    let app_token = app
        .get("app_token")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| RegisterError::Decode("创建多维表格后未返回 app_token".to_owned()))?
        .to_owned();
    let url = app
        .get("url")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("https://feishu.cn/base/{app_token}"));
    Ok(BaseInfo {
        default_table_id: app
            .get("default_table_id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        app_token,
        url,
    })
}

async fn create_ideas_table(
    client: &Client,
    api_base: &str,
    token: &str,
    app_token: &str,
) -> Result<String, RegisterError> {
    let data = api_call(
        client,
        api_base,
        token,
        Method::POST,
        &format!("/bitable/v1/apps/{app_token}/tables"),
        Some(table_payload()),
    )
    .await?;
    data.get("table_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| RegisterError::Decode("创建数据表后未返回 table_id".to_owned()))
}

async fn delete_default_table(
    client: &Client,
    api_base: &str,
    token: &str,
    app_token: &str,
    table_id: &str,
) -> Result<(), RegisterError> {
    api_call(
        client,
        api_base,
        token,
        Method::DELETE,
        &format!("/bitable/v1/apps/{app_token}/tables/{table_id}"),
        None,
    )
    .await
    .map(|_| ())
}

async fn share_base(
    client: &Client,
    api_base: &str,
    token: &str,
    app_token: &str,
    open_id: &str,
) -> Result<(), RegisterError> {
    api_call(
        client,
        api_base,
        token,
        Method::POST,
        &format!("/drive/v1/permissions/{app_token}/members?type=bitable"),
        Some(json!({
            "member_type": "openid",
            "member_id": open_id,
            "perm": "full_access",
        })),
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    use flate2::read::GzDecoder;
    use serde_json::json;
    use wiremock::matchers::{body_json, body_string_contains, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const REGISTRATION_PATH: &str = "/oauth/v1/app/registration";
    const TOKEN_PATH: &str = "/oauth/v3/token";

    fn test_endpoints(server: &MockServer) -> RegisterEndpoints {
        RegisterEndpoints {
            registration_url: format!("{}{REGISTRATION_PATH}", server.uri()),
            auth_url: format!("{}{TOKEN_PATH}", server.uri()),
            api_base: server.uri(),
        }
    }

    fn decode_addons(encoded: &str) -> Value {
        let compressed = URL_SAFE_NO_PAD.decode(encoded).unwrap();
        let mut decoder = GzDecoder::new(compressed.as_slice());
        let mut text = String::new();
        decoder.read_to_string(&mut text).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn addons_payload_is_urlsafe_gzip_with_bitable_scope() {
        let encoded = encode_addons().unwrap();
        let decoded = decode_addons(&encoded);
        assert_eq!(decoded["preset"], json!(false));
        assert_eq!(decoded["scopes"]["tenant"], json!(["bitable:app"]));
        assert!(!encoded.contains('='));
    }

    #[test]
    fn verification_url_keeps_device_code_and_prefills_app() {
        let addons = encode_addons().unwrap();
        let url = build_verification_url(
            "https://open.feishu.cn/page/launcher?user_code=ABCD-EFGH",
            &addons,
        )
        .unwrap();
        let parsed = Url::parse(&url).unwrap();
        let pairs: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            pairs.get("user_code").map(String::as_str),
            Some("ABCD-EFGH")
        );
        assert_eq!(pairs.get("from").map(String::as_str), Some("sdk"));
        assert_eq!(pairs.get("tp").map(String::as_str), Some("sdk"));
        assert_eq!(pairs.get("name").map(String::as_str), Some(APP_NAME));
        assert_eq!(pairs.get("desc").map(String::as_str), Some(APP_DESC));
        assert_eq!(pairs.get("createOnly").map(String::as_str), Some("true"));
        assert_eq!(
            pairs.get("addons").map(String::as_str),
            Some(addons.as_str())
        );
    }

    #[test]
    fn table_payload_matches_expected_schema() {
        let payload = table_payload();
        let fields = payload["table"]["fields"].as_array().unwrap();
        assert_eq!(fields.len(), 4);
        assert_eq!(fields[0]["field_name"], json!("正文"));
        assert_eq!(fields[0]["type"], json!(1));
        assert_eq!(fields[1]["field_name"], json!("时间"));
        assert_eq!(fields[1]["type"], json!(1001));
        assert_eq!(fields[1]["property"]["date_formatter"], json!(TIME_FORMAT));
        assert_eq!(fields[2]["field_name"], json!("状态"));
        assert_eq!(fields[2]["type"], json!(3));
        assert_eq!(
            fields[2]["property"]["options"],
            json!([{"name":"只记录"},{"name":"开工中"},{"name":"已完结"}])
        );
        assert_eq!(fields[3]["field_name"], json!("置顶"));
        assert_eq!(fields[3]["type"], json!(7));
    }

    async fn mount_registration(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=init"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "supported_auth_methods": ["client_secret"]
            })))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=begin"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "device_code": "device_test",
                "interval": 0,
                "expires_in": 60,
                "verification_uri_complete": "https://open.feishu.cn/page/launcher?user_code=TEST"
            })))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=poll"))
            .and(body_string_contains("device_code=device_test"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "client_id": "cli_registered",
                "client_secret": "example_client_secret",
                "user_info": {"open_id": "ou_test", "tenant_brand": "feishu"}
            })))
            .mount(server)
            .await;
    }

    async fn mount_provisioning(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string_contains("grant_type=client_credentials"))
            .and(body_string_contains("client_id=cli_registered"))
            .and(body_string_contains("client_secret=example_client_secret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "code": 0,
                "access_token": "example_access_token",
                "expires_in": 7200,
                "token_type": "Bearer"
            })))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path("/bitable/v1/apps"))
            .and(body_json(json!({"name": "灵感记录"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "code": 0,
                "data": {"app": {
                    "app_token": "app_new",
                    "default_table_id": "tbl_default",
                    "url": "https://example.feishu.cn/base/app_new"
                }}
            })))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path("/bitable/v1/apps/app_new/tables"))
            .and(body_json(table_payload()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "code": 0,
                "data": {"table_id": "tbl_new"}
            })))
            .mount(server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/bitable/v1/apps/app_new/tables/tbl_default"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code": 0})))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path("/drive/v1/permissions/app_new/members"))
            .and(query_param("type", "bitable"))
            .and(body_json(json!({
                "member_type": "openid",
                "member_id": "ou_test",
                "perm": "full_access"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code": 0})))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn provision_registers_creates_shares_and_writes_config() {
        let server = MockServer::start().await;
        mount_registration(&server).await;
        mount_provisioning(&server).await;

        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("jot-box").join("config.toml");
        let endpoints = test_endpoints(&server);
        let mut link_seen = None;

        let outcome = provision(&config_path, false, &endpoints, |url, expire| {
            link_seen = Some((url.to_owned(), expire));
        })
        .await
        .expect("provision");

        let (url, expire) = link_seen.expect("link shown");
        assert!(url.contains("user_code=TEST"));
        assert_eq!(expire, 60);
        assert_eq!(outcome.base_url, "https://example.feishu.cn/base/app_new");

        let values = config::load_setup_values(&config_path);
        assert_eq!(values.app_id, "cli_registered");
        assert_eq!(values.app_secret, "example_client_secret");
        assert_eq!(values.bitable_app_token, "app_new");
        assert_eq!(values.bitable_table_id, "tbl_new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&config_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        server.verify().await;
    }

    #[tokio::test]
    async fn provision_refuses_existing_config_without_force() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        std::fs::write(&config_path, "app_id = \"old\"\n").unwrap();
        let endpoints = RegisterEndpoints::feishu();

        let err = provision(&config_path, false, &endpoints, |_, _| {})
            .await
            .unwrap_err();
        assert!(matches!(err, RegisterError::ConfigExists(_)));
        assert!(err.to_string().contains("--force"));
    }

    #[tokio::test]
    async fn provision_overwrites_existing_config_with_force() {
        let server = MockServer::start().await;
        mount_registration(&server).await;
        mount_provisioning(&server).await;

        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        std::fs::write(&config_path, "app_id = \"old\"\nlog_filter = \"warn\"\n").unwrap();
        let endpoints = test_endpoints(&server);

        provision(&config_path, true, &endpoints, |_, _| {})
            .await
            .expect("provision");
        let values = config::load_setup_values(&config_path);
        assert_eq!(values.app_id, "cli_registered");
        let parsed: toml::Value =
            toml::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
        assert_eq!(parsed["log_filter"].as_str(), Some("warn"));
    }

    #[tokio::test]
    async fn registration_denied_is_reported() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=init"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "supported_auth_methods": ["client_secret"]
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=begin"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "device_code": "device_test",
                "interval": 0,
                "expires_in": 60,
                "verification_uri_complete": "https://open.feishu.cn/page/launcher?user_code=TEST"
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=poll"))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "error": "access_denied",
                "error_description": "user denied"
            })))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let endpoints = test_endpoints(&server);
        let err = provision(
            &dir.path().join("config.toml"),
            false,
            &endpoints,
            |_, _| {},
        )
        .await
        .unwrap_err();
        assert!(matches!(err, RegisterError::Registration(_)));
        assert!(err.to_string().contains("用户拒绝了授权"));
    }

    #[tokio::test]
    async fn poll_waits_on_http_400_authorization_pending_then_succeeds() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=init"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "supported_auth_methods": ["client_secret"]
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=begin"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "device_code": "device_test",
                "interval": 0,
                "expires_in": 60,
                "verification_uri_complete": "https://open.feishu.cn/page/launcher?user_code=TEST"
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=poll"))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "error": "authorization_pending",
                "error_description": "authorization pending"
            })))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(REGISTRATION_PATH))
            .and(body_string_contains("action=poll"))
            .and(body_string_contains("device_code=device_test"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "client_id": "cli_registered",
                "client_secret": "example_client_secret",
                "user_info": {"open_id": "ou_test", "tenant_brand": "feishu"}
            })))
            .with_priority(2)
            .mount(&server)
            .await;
        mount_provisioning(&server).await;

        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        let endpoints = test_endpoints(&server);
        provision(&config_path, false, &endpoints, |_, _| {})
            .await
            .expect("pending poll should be retried");
        let values = config::load_setup_values(&config_path);
        assert_eq!(values.app_id, "cli_registered");
        server.verify().await;
    }

    #[tokio::test]
    async fn api_error_includes_code_and_message() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/bitable/v1/apps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "code": 1254040,
                "msg": "BaseTokenNotFound"
            })))
            .mount(&server)
            .await;
        let client = build_client().unwrap();
        let err = create_base(&client, &server.uri(), "tok")
            .await
            .err()
            .expect("api error");
        assert_eq!(
            err,
            RegisterError::Api {
                code: 1254040,
                message: "BaseTokenNotFound".to_owned()
            }
        );
    }
}
