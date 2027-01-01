//! One reusable guest binary. Each manifest receives a private WASI environment and store.
use chromaturm_slice_sdk::*;
use lib_ui_contract::{RegisterUiPanelCmd, UiDock, UiPanel};

#[derive(Debug)]
struct CityProbe {
    id: &'static str,
    key: TypedKey<u64>,
}

struct UiPanelProjection;
impl UiPanelProjection {
    fn project(owner: &str, count: u64) -> UiPanel {
        UiPanel {
            panel_id: owner.into(),
            owner_slice: owner.into(),
            title: format!("City pulse {count}"),
            dock: UiDock::Left,
            order: 0,
            nodes: Vec::new(),
        }
    }
}

impl Slice for CityProbe {
    fn id(&self) -> &'static str {
        self.id
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }
    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        _: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut output = TickOutput::new();
        if events.contains(&CoreEvent::TickStarted(tick)) {
            let count = store.get(self.key).unwrap().unwrap_or_default() + 1;
            store.set(self.key, &count).unwrap();
            // Keep the composed HUD within its panel limit.
            if self.id.ends_with("000") {
                output.push_contract_command(&RegisterUiPanelCmd::new(UiPanelProjection::project(
                    self.id, count,
                )));
            }
        }
        output
    }
}

fn main() {
    let id = std::env::var("CHROMATURM_COMPONENT_ID").unwrap().leak();
    let key = TypedKey::new(canonical_slice_namespace(id).leak(), 1);
    wasi_protocol::run_slice_guest(&mut CityProbe { id, key }).unwrap();
}
