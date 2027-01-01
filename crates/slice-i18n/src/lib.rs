//! Display projection guest. The host schedules this only for presentation.
use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EventTopic, RawTypedStore, Slice, TickOutput, TypedKey, TypedStore,
    WorldQuery, decode_contract_commands, wasi_protocol::MOUNTED_ASSETS,
};
use lib_i18n_contract::{CATALOG_KEY, SetActiveLocaleCmd};
use lib_ui_contract::UI_TREE_KEY;

mod state;
mod ui;
pub const SLICE_ID: &str = "slice-i18n";
#[derive(Default, Debug)]
pub struct I18nSlice {
    active: String,
    assets: chromaturm_slice_sdk::wasi_protocol::MountedAssets,
    catalog: state::Catalog,
}

impl Slice for I18nSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }
    fn poll_empty_tick(&self) -> bool {
        false
    }
    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[ContractTopic::of_command::<SetActiveLocaleCmd>()];
        COMMANDS
    }
    fn on_tick(
        &mut self,
        _: u64,
        events: &[CoreEvent],
        _: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let Ok(Some(assets)) = store.get(MOUNTED_ASSETS) else {
            return TickOutput::new();
        };
        if self.assets.0 != assets.0 {
            self.catalog = state::Catalog::load(&assets);
            self.assets = assets;
        }
        let catalog = &self.catalog;
        for cmd in decode_contract_commands::<SetActiveLocaleCmd>(events)
            .into_iter()
            .flatten()
        {
            if catalog.available.contains_key(&cmd.0) {
                self.active = cmd.0;
            }
        }
        if !catalog.available.contains_key(&self.active) {
            self.active = "en".into();
        }
        let summary = lib_i18n_contract::I18nCatalogSummary {
            available: catalog.available.clone(),
            active: self.active.clone(),
        };
        let _ = store.set(CATALOG_KEY, &summary);
        if let Ok(Some(mut tree)) = store.get(UI_TREE_KEY) {
            ui::project(&mut tree, catalog, &summary);
            let _ = store.set(TypedKey::new(SLICE_ID, UI_TREE_KEY.id), &tree);
        }
        TickOutput::new()
    }
}

#[cfg(test)]
mod tests;
