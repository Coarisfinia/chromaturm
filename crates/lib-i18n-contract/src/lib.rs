//! Shared message schema for catalog authors, UI producers, and the CI validator.
use chromaturm_slice_sdk::{CodecError, SchemaTyped, SliceContractCommand, TypedKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod message;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub display_name: Option<String>,
    pub fallback: Option<String>,
    pub messages: BTreeMap<String, String>,
}

impl Bundle {
    pub fn parse(text: &str) -> Result<Self, String> {
        let bundle: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        for (id, template) in &bundle.messages {
            message::parse(template).map_err(|e| format!("{id}: {e}"))?;
        }
        Ok(bundle)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum LocalizedText {
    Literal(String),
    Key {
        id: String,
        args: BTreeMap<String, String>,
    },
}

impl LocalizedText {
    const PREFIX: &'static str = "\u{1e}msg:";
    pub fn key(id: &str) -> Self {
        Self::Key {
            id: id.into(),
            args: Default::default(),
        }
    }
    pub fn arg(mut self, name: &str, value: impl ToString) -> Self {
        if let Self::Key { args, .. } = &mut self {
            args.insert(name.into(), value.to_string());
        }
        self
    }
    /// Tagged strings preserve the existing UI wire format and legacy literal fields.
    pub fn wire(self) -> String {
        match self {
            Self::Literal(s) if !s.starts_with(Self::PREFIX) => s,
            _ => format!(
                "{}{}",
                Self::PREFIX,
                serde_json::to_string(&self).expect("string map")
            ),
        }
    }
    pub fn read(text: &str) -> Self {
        text.strip_prefix(Self::PREFIX)
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| Self::Literal(text.into()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetActiveLocaleCmd(pub String);
impl SliceContractCommand for SetActiveLocaleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:i18n/set-active-locale@1.0.0";
    fn encode_contract(&self) -> Vec<u8> {
        self.0.as_bytes().to_vec()
    }
    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let s = std::str::from_utf8(bytes).map_err(|_| CodecError::InvalidUtf8)?;
        if s.is_empty() || s.len() > 64 {
            return Err(CodecError::InvalidValue("invalid locale"));
        }
        Ok(Self(s.into()))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct I18nCatalogSummary {
    pub available: BTreeMap<String, String>,
    pub active: String,
}
pub const CATALOG_KEY: TypedKey<I18nCatalogSummary> = TypedKey::new("slice_i18n", 2);
impl SchemaTyped for I18nCatalogSummary {
    const SCHEMA_NAME: &'static str = "chromaturm:i18n/catalog@1.0.0";
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("string map")
    }
    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        serde_json::from_slice(bytes).map_err(|_| CodecError::InvalidValue("invalid catalog"))
    }
}
