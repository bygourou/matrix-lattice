//! Element-compatible `config.json` loader (`default_server_config`, `brand`, `features`…).
//! Unknown keys are kept in `extra` so they round-trip.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors from [`load`].
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The file exists but cannot be read.
    #[error("cannot read config {}: {source}", path.display())]
    Io {
        /// File that failed to read.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid JSON for this config.
    #[error("invalid config {}: {source}", path.display())]
    Invalid {
        /// File that failed to parse.
        path: PathBuf,
        /// Underlying JSON error.
        #[source]
        source: serde_json::Error,
    },
}

/// A feature flag value as Element accepts it: a boolean, or the legacy strings
/// `"enable"`, `"disable"` and `"labs"` (the last one means "no override").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FeatureValue {
    /// `true` or `false`.
    Bool(bool),
    /// `"enable"`, `"disable"`, `"labs"`, or any other string (ignored by readers).
    Str(String),
}

/// The subset of Element Desktop's `config.json` that Lattice reads, plus unknown keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Homeserver config in the `.well-known` shape (`"m.homeserver": {"base_url": …}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_server_config: Option<serde_json::Value>,
    /// Name of the default homeserver.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_server_name: Option<String>,
    /// Default homeserver URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_hs_url: Option<String>,
    /// Default identity server URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_is_url: Option<String>,
    /// Brand name shown in the UI.
    pub brand: String,
    /// Map style URL for location sharing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_style_url: Option<String>,
    /// Endpoint for bug reports.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bug_report_endpoint_url: Option<String>,
    /// URL of the signed update manifest. May hold `{{target}}`, `{{arch}}` and
    /// `{{current_version}}`. Without it the app does not update itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_manifest_url: Option<String>,
    /// Minisign public key (base64) that signs the updates. Without it the updater is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_pubkey: Option<String>,
    /// Feature flags, by name.
    pub features: BTreeMap<String, FeatureValue>,
    /// Keys this struct does not know, kept as they were read.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            default_server_config: None,
            default_server_name: None,
            default_hs_url: None,
            default_is_url: None,
            brand: brand::APP_NAME.to_owned(),
            map_style_url: None,
            bug_report_endpoint_url: None,
            update_manifest_url: None,
            update_pubkey: None,
            features: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl AppConfig {
    /// Homeserver URL: `default_server_config["m.homeserver"]["base_url"]` when set,
    /// else `default_hs_url`.
    pub fn homeserver_url(&self) -> Option<String> {
        self.default_server_config
            .as_ref()
            .and_then(|config| config.get("m.homeserver"))
            .and_then(|hs| hs.get("base_url"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .or_else(|| self.default_hs_url.clone())
    }
}

/// Loads `config.json` at `path`. A missing file gives the default config.
pub fn load(path: &Path) -> Result<AppConfig, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AppConfig::default());
        }
        Err(source) => {
            return Err(ConfigError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    serde_json::from_str(&text).map_err(|source| ConfigError::Invalid {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_config(json: &str) -> Result<(tempfile::TempDir, PathBuf), std::io::Error> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.json");
        std::fs::write(&path, json)?;
        Ok((dir, path))
    }

    #[test]
    fn load_missing_file_gives_default() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let config = load(&dir.path().join("config.json"))?;
        assert_eq!(config, AppConfig::default());
        assert_eq!(config.brand, brand::APP_NAME);
        Ok(())
    }

    #[test]
    fn load_invalid_json_errors() -> Result<(), std::io::Error> {
        let (_dir, path) = write_config("{ not json")?;
        assert!(matches!(load(&path), Err(ConfigError::Invalid { .. })));
        Ok(())
    }

    #[test]
    fn load_accepts_legacy_feature_strings() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, path) = write_config(
            r#"{"features":{"feature_a":"labs","feature_b":"enable","feature_c":"disable","feature_d":true}}"#,
        )?;
        let config = load(&path)?;
        assert_eq!(
            config.features.get("feature_a"),
            Some(&FeatureValue::Str("labs".to_owned()))
        );
        assert_eq!(
            config.features.get("feature_b"),
            Some(&FeatureValue::Str("enable".to_owned()))
        );
        assert_eq!(
            config.features.get("feature_c"),
            Some(&FeatureValue::Str("disable".to_owned()))
        );
        assert_eq!(
            config.features.get("feature_d"),
            Some(&FeatureValue::Bool(true))
        );
        Ok(())
    }

    #[test]
    fn serialize_omits_absent_options() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, path) = write_config(r#"{"brand":"Acme"}"#)?;
        let back = serde_json::to_value(load(&path)?)?;
        let object = back.as_object().ok_or("config is not a JSON object")?;
        assert!(!object.contains_key("default_hs_url"));
        assert!(!object.contains_key("default_server_config"));
        assert!(!object.contains_key("map_style_url"));
        assert_eq!(back["brand"], "Acme");
        Ok(())
    }

    #[test]
    fn config_reads_update_keys() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, path) = write_config(
            r#"{"update_manifest_url":"https://updates.example.org/latest.json","update_pubkey":"dGVzdA=="}"#,
        )?;
        let config = load(&path)?;
        assert_eq!(
            config.update_manifest_url.as_deref(),
            Some("https://updates.example.org/latest.json")
        );
        assert_eq!(config.update_pubkey.as_deref(), Some("dGVzdA=="));
        let default = AppConfig::default();
        assert_eq!(default.update_manifest_url, None);
        assert_eq!(default.update_pubkey, None);
        Ok(())
    }

    #[test]
    fn load_keeps_unknown_keys() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, path) =
            write_config(r#"{"brand":"Acme","features":{"feature_x":true},"custom_key":{"a":1}}"#)?;
        let config = load(&path)?;
        assert_eq!(config.brand, "Acme");
        assert_eq!(
            config.features.get("feature_x"),
            Some(&FeatureValue::Bool(true))
        );
        assert_eq!(
            config.extra.get("custom_key"),
            Some(&serde_json::json!({"a": 1}))
        );

        let back = serde_json::to_value(&config)?;
        assert_eq!(back["custom_key"], serde_json::json!({"a": 1}));
        assert_eq!(back["brand"], "Acme");
        Ok(())
    }

    #[test]
    fn homeserver_url_prefers_server_config() {
        let config = AppConfig {
            default_server_config: Some(serde_json::json!({
                "m.homeserver": {"base_url": "https://matrix.example.org"}
            })),
            default_hs_url: Some("https://old.example.org".to_owned()),
            ..AppConfig::default()
        };
        assert_eq!(
            config.homeserver_url().as_deref(),
            Some("https://matrix.example.org")
        );

        let fallback = AppConfig {
            default_hs_url: Some("https://old.example.org".to_owned()),
            ..AppConfig::default()
        };
        assert_eq!(
            fallback.homeserver_url().as_deref(),
            Some("https://old.example.org")
        );
    }
}
