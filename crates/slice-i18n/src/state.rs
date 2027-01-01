use chromaturm_slice_sdk::wasi_protocol::MountedAssets;
use lib_i18n_contract::{Bundle, LocalizedText, message};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Catalog {
    pub available: BTreeMap<String, String>,
    fallback: BTreeMap<String, String>,
    messages: BTreeMap<String, BTreeMap<String, String>>,
}

impl Catalog {
    pub fn load(assets: &MountedAssets) -> Self {
        let mut catalog = Self::default();
        for ((_, path), text) in &assets.0 {
            let Some(lang) = path
                .strip_prefix("locales/")
                .and_then(|s| s.strip_suffix(".toml"))
                .filter(|s| !s.is_empty() && s.len() <= 64 && !s.contains('/'))
            else {
                continue;
            };
            let Ok(bundle) = Bundle::parse(text) else {
                continue;
            };
            let display = catalog
                .available
                .entry(lang.into())
                .or_insert_with(|| lang.into());
            if let Some(name) = bundle
                .display_name
                .filter(|s| !s.trim().is_empty() && s.len() <= lib_ui_contract::MAX_TEXT_LEN - 2)
            {
                *display = name;
            }
            if let Some(f) = bundle.fallback {
                catalog.fallback.insert(lang.into(), f);
            }
            catalog
                .messages
                .entry(lang.into())
                .or_default()
                .extend(bundle.messages);
        }
        catalog
    }

    pub fn resolve(&self, active: &str, text: LocalizedText) -> String {
        match text {
            LocalizedText::Literal(s) => s,
            LocalizedText::Key { id, args } => {
                let fallback = self.fallback.get(active).map_or("en", String::as_str);
                for lang in [active, fallback, "en"] {
                    if let Some(template) = self.messages.get(lang).and_then(|m| m.get(&id))
                        && let Ok(parts) = message::parse(template)
                        && let Some(s) = message::render(&parts, &args, None)
                    {
                        return s;
                    }
                }
                id
            }
        }
    }
}
