//! Deterministic room orders and contact reactions.
use chromaturm_slice_sdk::*;
use lib_combat_contract::CombatCmd;
use lib_door_contract::DoorStateChangedEvent;
use lib_factions_contract::RaidDispatchedEvent;
use lib_firmware_contract::{ChromeGlitchEvent, ChromeOverclockedEvent, FirmwarePatchedEvent};
use lib_ui_contract::viewport::ViewportCmd;
mod sim;
mod state;
mod ui;
pub use state::CombatSlice;
pub const SLICE_ID: &str = "slice-combat";

impl Slice for CombatSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }
    fn registered_elements(&self) -> Vec<ElementRegistration> {
        [
            (
                "slice_combat:marksman",
                "colonist_pawn",
                &["humanoid", "ranged", "skilled"][..],
            ),
            (
                "slice_combat:operator",
                "colonist_pawn",
                &["humanoid", "cyberdeck"][..],
            ),
            (
                "slice_combat:sentry",
                "faction_npc",
                &["gang_thug", "sleeping"][..],
            ),
        ]
        .into_iter()
        .map(|(id, group, tags)| {
            let reg = ElementRegistration::new(
                id,
                FallbackChain::builder()
                    .prefer_tag(group)
                    .floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN)
            .with_tag(group);
            tags.iter().fold(reg, |r, &t| r.with_tag(t))
        })
        .collect()
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }
    fn published_contracts(&self) -> &[ContractTopic] {
        const P: &[ContractTopic] = &[ContractTopic::of::<lib_intel_contract::Incapacitated>()];
        P
    }
    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const S: &[ContractTopic] = &[
            ContractTopic::of::<RaidDispatchedEvent>(),
            ContractTopic::of::<DoorStateChangedEvent>(),
            ContractTopic::of::<ChromeGlitchEvent>(),
            ContractTopic::of::<ChromeOverclockedEvent>(),
            ContractTopic::of::<FirmwarePatchedEvent>(),
            ContractTopic::of::<lib_firmware_contract::FirmwareInfectedEvent>(),
        ];
        S
    }
    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const C: &[ContractTopic] = &[
            ContractTopic::of_command::<CombatCmd>(),
            ContractTopic::of_command::<ViewportCmd>(),
        ];
        C
    }
    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        q: &dyn WorldQuery,
        s: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let out = self.run(tick, events, q, s);
        let mut active = std::collections::BTreeSet::new();
        for m in &self.missions {
            active.extend(m.squad.iter().copied());
            if let lib_combat_contract::Target::Entity(e) = m.target {
                active.insert(e);
            }
        }
        if let Some((enemy, _, _)) = &self.alert {
            active.insert(*enemy);
        }
        let snap = lib_combat_contract::ActiveCombatantsSnapshot { entities: active };
        let prev = s
            .get(lib_combat_contract::ACTIVE_COMBATANTS_KEY)
            .ok()
            .flatten();
        if prev.as_ref() != Some(&snap) {
            let _ = s.set(lib_combat_contract::ACTIVE_COMBATANTS_KEY, &snap);
        }
        out
    }
    fn save(&self) -> Result<Snapshot, SliceError> {
        postcard::to_allocvec(self)
            .map(|p| Snapshot::new(1, p))
            .map_err(|e| SliceError::new(e.to_string()))
    }
    fn load(&mut self, s: Snapshot) -> Result<(), SliceError> {
        let (next, tail) =
            postcard::take_from_bytes(&s.payload).map_err(|e| SliceError::new(e.to_string()))?;
        if s.schema_version != 1 || !tail.is_empty() {
            return Err(SliceError::new("invalid combat snapshot"));
        }
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
