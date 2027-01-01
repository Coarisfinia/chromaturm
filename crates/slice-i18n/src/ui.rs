use crate::{SLICE_ID, state::Catalog};
use chromaturm_slice_sdk::SliceContractCommand;
use lib_i18n_contract::{I18nCatalogSummary, LocalizedText, SetActiveLocaleCmd};
use lib_ui_contract::*;

pub fn project(tree: &mut UiTree, catalog: &Catalog, summary: &I18nCatalogSummary) {
    tree.map_text(|s| catalog.resolve(&summary.active, LocalizedText::read(s)));
    if tree.panels.len() < MAX_PANELS {
        tree.panels
            .push(UiPanelProjection::language(catalog, summary));
    }
}

struct UiPanelProjection;
impl UiPanelProjection {
    fn language(catalog: &Catalog, summary: &I18nCatalogSummary) -> UiPanel {
        let nodes = summary
            .available
            .iter()
            .take(MAX_PANEL_NODES)
            .map(|(id, name)| UiNode::Button {
                label: if *id == summary.active {
                    format!("[{name}]")
                } else {
                    name.clone()
                },
                action: UiAction::Project(SetActiveLocaleCmd(id.clone()).to_envelope()),
            })
            .collect();
        UiPanel {
            panel_id: "language".into(),
            owner_slice: SLICE_ID.into(),
            title: catalog.resolve(&summary.active, LocalizedText::key("language")),
            dock: UiDock::TopBar,
            order: 0,
            nodes,
        }
    }
}
