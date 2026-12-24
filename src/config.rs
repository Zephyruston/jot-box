//! Process configuration: platform `config.toml` with optional environment overrides.

use std::collections::HashMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

/// A secret string whose `Debug` output never reveals its contents.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    /// Wrap a raw secret value.
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// Expose the secret only for building authentication requests.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(\"***\")")
    }
}

/// Feishu Bitable connection parameters.
#[derive(Clone, Debug)]
pub struct FeishuConfig {
    pub app_id: String,
    pub app_secret: SecretString,
    pub app_token: String,
    pub table_id: String,
    pub api_base: String,
    pub auth_url: String,
}

impl FeishuConfig {
    pub const DEFAULT_API_BASE: &'static str = "https://open.feishu.cn/open-apis";
    pub const DEFAULT_AUTH_URL: &'static str = "https://accounts.feishu.cn/oauth/v3/token";

    /// Build configuration with official default endpoints.
    pub fn new(
        app_id: String,
        app_secret: SecretString,
        app_token: String,
        table_id: String,
    ) -> Self {
        Self {
            app_id,
            app_secret,
            app_token,
            table_id,
            api_base: Self::DEFAULT_API_BASE.to_owned(),
            auth_url: Self::DEFAULT_AUTH_URL.to_owned(),
        }
    }
}

/// Application configuration loaded from the platform config file and the environment.
#[derive(Clone, Debug)]
pub struct Config {
    pub feishu: FeishuConfig,
    pub log_filter: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("无法确定配置目录：无法获取当前用户的平台配置目录")]
    NoConfigDir,
    #[error("无法读取配置文件 {path}：{message}")]
    Read { path: PathBuf, message: String },
    #[error("配置文件 {path} 格式错误：{message}")]
    Parse { path: PathBuf, message: String },
    #[error("无法写入配置文件 {path}：{message}")]
    Write { path: PathBuf, message: String },
    #[error("缺少或为空的配置项：{}（请检查 {path} 或对应环境变量）", .missing.join(", "))]
    Missing {
        path: PathBuf,
        missing: Vec<&'static str>,
    },
}

#[derive(Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    app_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    app_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bitable_app_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bitable_table_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    log_filter: Option<String>,
}

/// The four required Feishu settings collected by the first-run setup wizard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupValues {
    pub app_id: String,
    pub app_secret: String,
    pub bitable_app_token: String,
    pub bitable_table_id: String,
}

/// Platform-specific project directories resolved by the `directories` crate.
fn project_dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", "jot-box")
}

/// Resolve the config file path in the platform config directory:
/// - Linux: `$XDG_CONFIG_HOME/jot-box/config.toml` or `~/.config/jot-box/config.toml`
/// - macOS: `~/Library/Application Support/jot-box/config.toml`
/// - Windows: `%APPDATA%\jot-box\config\config.toml`
pub fn config_path() -> Option<PathBuf> {
    Some(config_path_in(&project_dirs()?))
}

fn config_path_in(dirs: &ProjectDirs) -> PathBuf {
    dirs.config_dir().join("config.toml")
}

/// Resolve the directory for persistent logs: the platform state directory when
/// available (Linux XDG state), otherwise the local data directory.
pub fn log_dir() -> Option<PathBuf> {
    Some(log_dir_in(&project_dirs()?))
}

fn log_dir_in(dirs: &ProjectDirs) -> PathBuf {
    dirs.state_dir()
        .unwrap_or_else(|| dirs.data_local_dir())
        .to_path_buf()
}

impl Config {
    /// Load configuration from the platform config file (see [`config_path`]).
    /// Process environment variables override values from the file. The current
    /// working directory is never consulted.
    pub fn load() -> Result<Self, ConfigError> {
        let path = config_path().ok_or(ConfigError::NoConfigDir)?;
        Self::from_path_and_lookup(&path, |key| std::env::var(key).ok())
    }

    /// Load a TOML file at `path` (missing file is treated as empty) and let
    /// `lookup` override individual keys.
    fn from_path_and_lookup<F>(path: &Path, lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let file = load_file_config(path)?;
        let get = |env_key: &str, file_value: Option<&str>| -> Option<String> {
            lookup(env_key)
                .filter(|value| !value.trim().is_empty())
                .or_else(|| file_value.map(str::to_owned))
        };

        let entries = [
            ("FEISHU_APP_ID", file.app_id.as_deref()),
            ("FEISHU_APP_SECRET", file.app_secret.as_deref()),
            (
                "FEISHU_BITABLE_APP_TOKEN",
                file.bitable_app_token.as_deref(),
            ),
            ("FEISHU_BITABLE_TABLE_ID", file.bitable_table_id.as_deref()),
        ];
        let mut missing = Vec::new();
        let mut values = HashMap::new();
        for (key, file_value) in entries {
            match get(key, file_value).map(|v| v.trim().to_owned()) {
                Some(v) if !v.is_empty() => {
                    values.insert(key, v);
                }
                _ => missing.push(key),
            }
        }
        if !missing.is_empty() {
            return Err(ConfigError::Missing {
                path: path.to_path_buf(),
                missing,
            });
        }

        let log_filter = get("RUST_LOG", file.log_filter.as_deref())
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "info".to_owned());

        let take = |key: &str| -> String { values.get(key).cloned().unwrap_or_default() };
        let feishu = FeishuConfig::new(
            take("FEISHU_APP_ID"),
            SecretString::new(take("FEISHU_APP_SECRET")),
            take("FEISHU_BITABLE_APP_TOKEN"),
            take("FEISHU_BITABLE_TABLE_ID"),
        );
        Ok(Self { feishu, log_filter })
    }
}

fn load_file_config(path: &Path) -> Result<FileConfig, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|err| ConfigError::Parse {
            path: path.to_path_buf(),
            message: err.message().to_owned(),
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(FileConfig::default()),
        Err(err) => Err(ConfigError::Read {
            path: path.to_path_buf(),
            message: err.to_string(),
        }),
    }
}

/// Existing values from the config file for prefilling the first-run wizard.
/// A missing or malformed file yields empty fields.
pub fn load_setup_values(path: &Path) -> SetupValues {
    let Ok(file) = load_file_config(path) else {
        return SetupValues::default();
    };
    SetupValues {
        app_id: file.app_id.unwrap_or_default(),
        app_secret: file.app_secret.unwrap_or_default(),
        bitable_app_token: file.bitable_app_token.unwrap_or_default(),
        bitable_table_id: file.bitable_table_id.unwrap_or_default(),
    }
}

/// Write the four required settings to `path`, creating parent directories and the
/// file with owner-only permissions on Unix. An existing `log_filter` is preserved.
/// The file is written to a temporary sibling, synced, and atomically persisted over
/// any existing file (cross-platform, including Windows).
pub fn save_setup_values(path: &Path, values: &SetupValues) -> Result<(), ConfigError> {
    let missing: Vec<&'static str> = [
        ("FEISHU_APP_ID", values.app_id.trim().is_empty()),
        ("FEISHU_APP_SECRET", values.app_secret.trim().is_empty()),
        (
            "FEISHU_BITABLE_APP_TOKEN",
            values.bitable_app_token.trim().is_empty(),
        ),
        (
            "FEISHU_BITABLE_TABLE_ID",
            values.bitable_table_id.trim().is_empty(),
        ),
    ]
    .into_iter()
    .filter_map(|(key, is_empty)| is_empty.then_some(key))
    .collect();
    if !missing.is_empty() {
        return Err(ConfigError::Missing {
            path: path.to_path_buf(),
            missing,
        });
    }

    let existing_log_filter = load_file_config(path).ok().and_then(|f| f.log_filter);
    let file = FileConfig {
        app_id: Some(values.app_id.trim().to_owned()),
        app_secret: Some(values.app_secret.trim().to_owned()),
        bitable_app_token: Some(values.bitable_app_token.trim().to_owned()),
        bitable_table_id: Some(values.bitable_table_id.trim().to_owned()),
        log_filter: existing_log_filter,
    };
    let text = toml::to_string(&file).map_err(|err| ConfigError::Write {
        path: path.to_path_buf(),
        message: err.to_string(),
    })?;

    let write_error = |err: std::io::Error| ConfigError::Write {
        path: path.to_path_buf(),
        message: err.to_string(),
    };
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(parent).map_err(write_error)?;

    let mut tmp_file = tempfile::NamedTempFile::new_in(parent).map_err(write_error)?;
    tmp_file
        .as_file_mut()
        .write_all(text.as_bytes())
        .map_err(write_error)?;
    tmp_file.as_file().sync_all().map_err(write_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tmp_file
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(write_error)?;
    }
    tmp_file
        .persist(path)
        .map_err(|err| write_error(err.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn env_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| map.get(key).cloned()
    }

    fn write_config(dir: &tempfile::TempDir, content: &str) -> PathBuf {
        let path = dir.path().join("config.toml");
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn missing_all_lists_four_keys_with_path() {
        let path = Path::new("/tmp/jot-box-test/config.toml");
        let err = Config::from_path_and_lookup(path, |_| None).unwrap_err();
        assert_eq!(
            err,
            ConfigError::Missing {
                path: path.to_path_buf(),
                missing: vec![
                    "FEISHU_APP_ID",
                    "FEISHU_APP_SECRET",
                    "FEISHU_BITABLE_APP_TOKEN",
                    "FEISHU_BITABLE_TABLE_ID",
                ],
            }
        );
        assert_eq!(
            err.to_string(),
            "缺少或为空的配置项：FEISHU_APP_ID, FEISHU_APP_SECRET, FEISHU_BITABLE_APP_TOKEN, FEISHU_BITABLE_TABLE_ID（请检查 /tmp/jot-box-test/config.toml 或对应环境变量）"
        );
    }

    #[test]
    fn missing_partial_only_lists_missing() {
        let path = Path::new("/tmp/jot-box-test/config.toml");
        let lookup = env_map(&[
            ("FEISHU_APP_ID", "cli_test"),
            ("FEISHU_BITABLE_TABLE_ID", "tbl_test"),
        ]);
        let err = Config::from_path_and_lookup(path, lookup).unwrap_err();
        assert_eq!(
            err,
            ConfigError::Missing {
                path: path.to_path_buf(),
                missing: vec!["FEISHU_APP_SECRET", "FEISHU_BITABLE_APP_TOKEN"],
            }
        );
    }

    #[test]
    fn trims_values_and_defaults_log_filter() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_config(
            &dir,
            r#"
app_id = "  cli_test  "
app_secret = "  example-secret  "
bitable_app_token = "  example-app-token  "
bitable_table_id = " tbl_1 "
log_filter = "  debug  "
"#,
        );
        let cfg = Config::from_path_and_lookup(&path, |_| None).unwrap();
        assert_eq!(cfg.feishu.app_id, "cli_test");
        assert_eq!(cfg.feishu.app_secret.expose_secret(), "example-secret");
        assert_eq!(cfg.feishu.app_token, "example-app-token");
        assert_eq!(cfg.feishu.table_id, "tbl_1");
        assert_eq!(cfg.log_filter, "debug");

        let dir = tempfile::tempdir().unwrap();
        let path = write_config(
            &dir,
            r#"
app_id = "cli_test"
app_secret = "example-secret"
bitable_app_token = "example-app-token"
bitable_table_id = "tbl_1"
"#,
        );
        let cfg = Config::from_path_and_lookup(&path, |_| None).unwrap();
        assert_eq!(cfg.log_filter, "info");
    }

    #[test]
    fn empty_values_are_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_config(
            &dir,
            r#"
app_id = "   "
app_secret = "example-secret"
bitable_app_token = ""
bitable_table_id = "tbl_1"
"#,
        );
        let err = Config::from_path_and_lookup(&path, |_| None).unwrap_err();
        assert_eq!(
            err,
            ConfigError::Missing {
                path,
                missing: vec!["FEISHU_APP_ID", "FEISHU_BITABLE_APP_TOKEN"],
            }
        );
    }

    #[test]
    fn environment_takes_priority_over_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_config(
            &dir,
            r#"
app_id = "from_file"
app_secret = "example-file-secret"
bitable_app_token = "example-file-token"
bitable_table_id = "file_table"
log_filter = "warn"
"#,
        );
        let lookup = env_map(&[
            ("FEISHU_APP_ID", "from_env"),
            ("FEISHU_APP_SECRET", "example-env-secret"),
        ]);
        let cfg = Config::from_path_and_lookup(&path, lookup).unwrap();
        assert_eq!(cfg.feishu.app_id, "from_env");
        assert_eq!(cfg.feishu.app_secret.expose_secret(), "example-env-secret");
        assert_eq!(cfg.feishu.app_token, "example-file-token");
        assert_eq!(cfg.feishu.table_id, "file_table");
        assert_eq!(cfg.log_filter, "warn");
    }

    #[test]
    fn unknown_field_and_malformed_toml_are_parse_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_config(&dir, "app_id = \"cli_test\"\nunknown_key = 1\n");
        let err = Config::from_path_and_lookup(&path, |_| None).unwrap_err();
        assert!(matches!(&err, ConfigError::Parse { path: p, .. } if p == &path));
        assert!(err.to_string().contains("unknown_key"));

        let path = write_config(&dir, "app_secret = \"super-secret-unterminated\n");
        let err = Config::from_path_and_lookup(&path, |_| None).unwrap_err();
        assert!(matches!(err, ConfigError::Parse { .. }));
        assert!(!err.to_string().contains("super-secret-unterminated"));
    }

    #[test]
    fn config_and_log_paths_come_from_project_dirs() {
        let dirs = ProjectDirs::from_path(PathBuf::from("jot-box-test")).unwrap();
        assert_eq!(config_path_in(&dirs), dirs.config_dir().join("config.toml"));
        let expected_log_dir = dirs
            .state_dir()
            .unwrap_or_else(|| dirs.data_local_dir())
            .to_path_buf();
        assert_eq!(log_dir_in(&dirs), expected_log_dir);
        if let Some(path) = config_path() {
            assert_eq!(path.file_name(), Some(Path::new("config.toml").as_os_str()));
            assert_eq!(
                path.parent(),
                project_dirs().as_ref().map(|dirs| dirs.config_dir())
            );
        }
    }

    #[test]
    fn empty_env_does_not_override_file_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_config(
            &dir,
            "app_id = \"from_file\"\napp_secret = \"example-secret\"\nbitable_app_token = \"example-app-token\"\nbitable_table_id = \"file_table\"\n",
        );
        let lookup = env_map(&[("FEISHU_APP_ID", "   ")]);
        let cfg = Config::from_path_and_lookup(&path, lookup).unwrap();
        assert_eq!(cfg.feishu.app_id, "from_file");
    }

    #[test]
    fn setup_values_roundtrip_preserves_log_filter_and_file_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jot-box").join("config.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "app_id = \"old\"\napp_secret = \"example-old-secret\"\nbitable_app_token = \"example-old-token\"\nbitable_table_id = \"tbl_old\"\nlog_filter = \"debug\"\n",
        )
        .unwrap();
        let values = SetupValues {
            app_id: "  cli_new  ".to_owned(),
            app_secret: "  example-new-secret  ".to_owned(),
            bitable_app_token: "  example-new-token  ".to_owned(),
            bitable_table_id: " tbl_new ".to_owned(),
        };
        save_setup_values(&path, &values).unwrap();
        let loaded = load_setup_values(&path);
        assert_eq!(loaded.app_id, "cli_new");
        assert_eq!(loaded.app_secret, "example-new-secret");
        assert_eq!(loaded.bitable_app_token, "example-new-token");
        assert_eq!(loaded.bitable_table_id, "tbl_new");
        let cfg = Config::from_path_and_lookup(&path, |_| None).unwrap();
        assert_eq!(cfg.log_filter, "debug");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("config.toml")]);
    }

    #[test]
    fn save_setup_values_replaces_existing_file_and_leaves_no_temp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jot-box").join("config.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "app_id = \"old\"\n").unwrap();
        let values = SetupValues {
            app_id: "cli_new".to_owned(),
            app_secret: "example-new-secret".to_owned(),
            bitable_app_token: "example-new-token".to_owned(),
            bitable_table_id: "tbl_new".to_owned(),
        };
        save_setup_values(&path, &values).unwrap();
        assert_eq!(load_setup_values(&path), values);
        let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("config.toml")]);
        assert!(!path.with_extension("toml.tmp").exists());
    }

    #[test]
    fn save_setup_values_creates_missing_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("b").join("config.toml");
        let values = SetupValues {
            app_id: "cli_test".to_owned(),
            app_secret: "example-secret".to_owned(),
            bitable_app_token: "example-app-token".to_owned(),
            bitable_table_id: "tbl_1".to_owned(),
        };
        save_setup_values(&path, &values).unwrap();
        assert!(path.exists());
        assert_eq!(load_setup_values(&path), values);
    }

    #[test]
    fn save_setup_values_rejects_missing_fields_and_write_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let values = SetupValues {
            app_id: "cli_test".to_owned(),
            app_secret: "   ".to_owned(),
            bitable_app_token: String::new(),
            bitable_table_id: "tbl_1".to_owned(),
        };
        let err = save_setup_values(&path, &values).unwrap_err();
        assert_eq!(
            err,
            ConfigError::Missing {
                path: path.clone(),
                missing: vec!["FEISHU_APP_SECRET", "FEISHU_BITABLE_APP_TOKEN"],
            }
        );
        assert!(!path.exists());

        let blocker = dir.path().join("blocker");
        fs::write(&blocker, "not a directory").unwrap();
        let values = SetupValues {
            app_secret: "example-secret".to_owned(),
            bitable_app_token: "example-app-token".to_owned(),
            ..values
        };
        let err = save_setup_values(&blocker.join("config.toml"), &values).unwrap_err();
        assert!(matches!(err, ConfigError::Write { .. }));
    }

    #[test]
    fn load_setup_values_handles_missing_and_malformed_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        assert_eq!(load_setup_values(&missing), SetupValues::default());
        let bad = write_config(&dir, "not valid = [\n");
        assert_eq!(load_setup_values(&bad), SetupValues::default());
    }

    #[test]
    fn secret_debug_is_redacted() {
        let secret = SecretString::new("super-secret-value".to_owned());
        let debug = format!("{secret:?}");
        assert_eq!(debug, "SecretString(\"***\")");
        assert!(!debug.contains("super-secret-value"));
    }
}
