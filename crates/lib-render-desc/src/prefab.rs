//! Data-driven simple blocky voxel prefab descriptors & expression-responsive visor tables.
//!
//! Strictly adheres to Chromaturm's simple-voxel-shapes rule: every prefab is a
//! list of axis-aligned voxel boxes (`[min, max]`) plus optional point lights.

use std::collections::BTreeMap;

use crate::material::MaterialId;

/// Pure zero-dependency expression visual slot mirroring colonist face/visor states.
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default,
)]
#[repr(u8)]
pub enum ExpressionVisual {
    #[default]
    Neutral = 0,
    Happy = 1,
    Annoyed = 2,
    Caffeinated = 3,
    Exhausted = 4,
    CyberpsychosisTwitch = 5,
}

/// Visual appearance for an expression-responsive visor & optional overhead alert pip.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct VisorStyle {
    pub material: MaterialId,
    pub light_rgb: [f32; 3],
    pub show_alert_pip: bool,
    pub alert_pip_material: MaterialId,
}

impl Default for VisorStyle {
    fn default() -> Self {
        Self {
            material: 0,
            light_rgb: [0.06, 0.90, 1.0],
            show_alert_pip: false,
            alert_pip_material: 0,
        }
    }
}

/// Lookup table mapping [`ExpressionVisual`] states to visor material & light colors.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct ExpressionVisorTable {
    pub neutral: VisorStyle,
    pub happy: VisorStyle,
    pub annoyed: VisorStyle,
    pub caffeinated: VisorStyle,
    pub exhausted: VisorStyle,
    pub cyberpsychosis_twitch: VisorStyle,
}

impl ExpressionVisorTable {
    pub const fn style_for(&self, expression: ExpressionVisual) -> VisorStyle {
        match expression {
            ExpressionVisual::Neutral => self.neutral,
            ExpressionVisual::Happy => self.happy,
            ExpressionVisual::Annoyed => self.annoyed,
            ExpressionVisual::Caffeinated => self.caffeinated,
            ExpressionVisual::Exhausted => self.exhausted,
            ExpressionVisual::CyberpsychosisTwitch => self.cyberpsychosis_twitch,
        }
    }
}

impl Default for ExpressionVisorTable {
    fn default() -> Self {
        let base = VisorStyle::default();
        Self {
            neutral: base,
            happy: base,
            annoyed: VisorStyle {
                light_rgb: [1.0, 0.16, 0.10],
                show_alert_pip: true,
                ..base
            },
            caffeinated: VisorStyle {
                light_rgb: [1.0, 0.12, 0.68],
                ..base
            },
            exhausted: VisorStyle {
                light_rgb: [1.0, 0.58, 0.12],
                ..base
            },
            cyberpsychosis_twitch: VisorStyle {
                light_rgb: [1.0, 0.16, 0.10],
                show_alert_pip: true,
                ..base
            },
        }
    }
}

/// Material source for one box inside a [`VoxelPrefab`].
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxMaterial {
    /// Fixed [`MaterialId`] resolved through [`crate::MaterialPalette`].
    Fixed(MaterialId),
    /// Dynamic visor material resolved from the entity's active [`ExpressionVisual`].
    ExpressionVisor,
    /// Dynamic alert pip material resolved from the entity's active [`ExpressionVisual`].
    ExpressionAlertPip,
}

/// One axis-aligned blocky voxel box in local entity space (`[min, max]`).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct VoxelBoxSpec {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub material: BoxMaterial,
}

impl VoxelBoxSpec {
    pub const fn fixed(min: [f32; 3], max: [f32; 3], material: MaterialId) -> Self {
        Self {
            min,
            max,
            material: BoxMaterial::Fixed(material),
        }
    }

    pub const fn visor(min: [f32; 3], max: [f32; 3]) -> Self {
        Self {
            min,
            max,
            material: BoxMaterial::ExpressionVisor,
        }
    }

    pub const fn alert_pip(min: [f32; 3], max: [f32; 3]) -> Self {
        Self {
            min,
            max,
            material: BoxMaterial::ExpressionAlertPip,
        }
    }
}

/// Color source for a point light attached to a [`VoxelPrefab`].
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum LightColorSource {
    Fixed([f32; 3]),
    ExpressionVisor,
}

/// Optional point light emitted by a [`VoxelPrefab`] relative to the entity's position.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct PrefabLightSpec {
    pub offset: [f32; 3],
    pub color: LightColorSource,
    pub intensity: f32,
    pub radius: f32,
}

/// Complete simple blocky voxel assembly for an entity element ID or tag.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct VoxelPrefab {
    /// Always-visible local-space voxel boxes.
    pub boxes: Vec<VoxelBoxSpec>,
    /// Extra local-space voxel boxes shown only when the active expression requests an alert pip.
    pub alert_pip_boxes: Vec<VoxelBoxSpec>,
    /// Dynamic local-space point lights attached to this entity.
    pub lights: Vec<PrefabLightSpec>,
    /// Optional expression-to-visor style mapping for actors with reactive visors.
    pub visor_table: Option<ExpressionVisorTable>,
}

impl VoxelPrefab {
    pub fn new(boxes: Vec<VoxelBoxSpec>) -> Self {
        Self {
            boxes,
            alert_pip_boxes: Vec::new(),
            lights: Vec::new(),
            visor_table: None,
        }
    }

    /// Generic 0.8x0.8x0.8 blocky placeholder crate used when no prefab matches.
    pub fn generic_fallback(body_mat: MaterialId, beacon_mat: MaterialId) -> Self {
        Self::new(vec![
            VoxelBoxSpec::fixed([-0.40, 0.0, -0.40], [0.40, 0.80, 0.40], body_mat),
            VoxelBoxSpec::fixed([-0.18, 0.80, -0.18], [0.18, 0.96, 0.18], beacon_mat),
        ])
    }
}

/// Data-driven registry mapping element IDs and typed tags to [`VoxelPrefab`] assemblies.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct VoxelPrefabRegistry {
    by_element_id: BTreeMap<String, VoxelPrefab>,
    by_tag: BTreeMap<String, VoxelPrefab>,
    fallback: VoxelPrefab,
}

impl Default for VoxelPrefabRegistry {
    fn default() -> Self {
        Self::new(VoxelPrefab::generic_fallback(0, 0))
    }
}

impl VoxelPrefabRegistry {
    pub fn new(fallback: VoxelPrefab) -> Self {
        Self {
            by_element_id: BTreeMap::new(),
            by_tag: BTreeMap::new(),
            fallback,
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.by_element_id.extend(other.by_element_id);
        self.by_tag.extend(other.by_tag);
    }

    pub fn set_fallback(&mut self, fallback: VoxelPrefab) {
        self.fallback = fallback;
    }

    pub fn register_element(&mut self, element_id: impl Into<String>, prefab: VoxelPrefab) {
        self.by_element_id.insert(element_id.into(), prefab);
    }

    pub fn register_tag(&mut self, tag: impl Into<String>, prefab: VoxelPrefab) {
        let raw = tag.into();
        let normalized = raw.strip_prefix("tag:").unwrap_or(&raw).to_string();
        self.by_tag.insert(normalized, prefab);
    }

    pub fn extend_elements(&mut self, entries: impl IntoIterator<Item = (String, VoxelPrefab)>) {
        self.by_element_id.extend(entries);
    }

    /// Resolves a prefab strictly by exact `element_id`, then by any registered tag,
    /// then falls back to `self.fallback` (zero substring guessing).
    pub fn resolve(&self, element_id: &str, tags: &[String]) -> &VoxelPrefab {
        if let Some(prefab) = self.by_element_id.get(element_id) {
            return prefab;
        }
        for tag in tags {
            let normalized = tag.strip_prefix("tag:").unwrap_or(tag.as_str());
            if let Some(prefab) = self.by_tag.get(normalized) {
                return prefab;
            }
        }
        &self.fallback
    }

    /// Resolves a prefab by exact `element_id`, falling back to `self.fallback`.
    pub fn resolve_by_id(&self, element_id: &str) -> &VoxelPrefab {
        self.by_element_id.get(element_id).unwrap_or(&self.fallback)
    }

    pub fn element_count(&self) -> usize {
        self.by_element_id.len()
    }

    pub fn tag_count(&self) -> usize {
        self.by_tag.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_exact_element_then_tag_then_fallback() {
        let mut reg = VoxelPrefabRegistry::default();
        let pawn = VoxelPrefab::new(vec![VoxelBoxSpec::visor(
            [-0.2, 1.4, -0.2],
            [0.2, 1.6, 0.2],
        )]);
        let prop = VoxelPrefab::new(vec![VoxelBoxSpec::fixed(
            [-0.5, 0.0, -0.5],
            [0.5, 1.0, 0.5],
            5,
        )]);

        reg.register_element("acme:runner", pawn.clone());
        reg.register_tag("tag:kiosk", prop.clone());

        assert_eq!(reg.resolve("acme:runner", &[]), &pawn);
        assert_eq!(
            reg.resolve("other:custom_kiosk", &["kiosk".to_string()]),
            &prop
        );
        assert_eq!(
            reg.resolve("unknown:thing", &[]),
            &VoxelPrefab::generic_fallback(0, 0)
        );
    }
}
