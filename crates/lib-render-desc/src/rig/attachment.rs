//! Pure-Rust primitive-kitbashing descriptors (`AttachmentDesc`, `PrimitiveDesc`, `PrimitiveShape`).
//!
//! Enables mod slices to author visible cyberware, augments, blades, holsters, and sensor bars
//! in ~10 lines of pure Rust with zero Blender/Meshy dependencies.

use crate::material::MaterialId;

use super::socket::{SocketAnchorTier, SocketId};

/// Simple geometric primitive shape supported by the procedural rig renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum PrimitiveShape {
    /// Axis-aligned / oriented box centered at `local_offset` with dimensions `scale`.
    #[default]
    Box = 0,
    /// Sloped triangular prism / blade wedge (tapers from full `+Y` back to thin `+Z`/`+X` edge).
    Wedge = 1,
    /// Octagonal/hexagonal prism approximation of a cylinder aligned along local `Y`.
    Cylinder = 2,
    /// Capped vertical capsule (prism with tapered top & bottom caps).
    Capsule = 3,
    /// Tapered frustum prism (wider at `-Y` base, narrower at `+Y` tip).
    TaperedPrism = 4,
}

impl PrimitiveShape {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Box),
            1 => Some(Self::Wedge),
            2 => Some(Self::Cylinder),
            3 => Some(Self::Capsule),
            4 => Some(Self::TaperedPrism),
            _ => None,
        }
    }
}

/// One primitive piece inside an [`AttachmentDesc`] assembly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimitiveDesc {
    pub shape: PrimitiveShape,
    /// Offset from the resolved socket anchor point in pawn-local meters.
    pub local_offset: [f32; 3],
    /// Full dimensions `(width_x, height_y, depth_z)` in meters.
    pub scale: [f32; 3],
    /// Local Euler rotation `(pitch_x, yaw_y, roll_z)` in radians.
    pub rotation_euler: [f32; 3],
    /// Material palette ID used to shade this primitive.
    pub material: MaterialId,
    /// Optional emissive accent RGB (also emits a subtle local point light when strong).
    pub emissive_tint: Option<[f32; 3]>,
}

impl PrimitiveDesc {
    pub const fn new(shape: PrimitiveShape, scale: [f32; 3], material: MaterialId) -> Self {
        Self {
            shape,
            local_offset: [0.0, 0.0, 0.0],
            scale,
            rotation_euler: [0.0, 0.0, 0.0],
            material,
            emissive_tint: None,
        }
    }

    pub const fn with_offset(mut self, local_offset: [f32; 3]) -> Self {
        self.local_offset = local_offset;
        self
    }

    pub const fn with_rotation(mut self, rotation_euler: [f32; 3]) -> Self {
        self.rotation_euler = rotation_euler;
        self
    }

    pub const fn with_emissive(mut self, rgb: [f32; 3]) -> Self {
        self.emissive_tint = Some(rgb);
        self
    }
}

/// Pure-Rust procedural attachment descriptor anchored to a [`SocketId`] and [`SocketAnchorTier`].
#[derive(Debug, Clone, PartialEq)]
pub struct AttachmentDesc {
    /// Canonical unique ID (e.g. `"slice_nanomesh:forearm_blade"`).
    pub attachment_id: String,
    /// Target anatomical socket on the pawn's skeleton.
    pub socket: SocketId,
    /// Which of the 3 dynamic anchor tiers (`BoneOrigin`, `OuterSkinPoint`, `OutermostLayerPoint`)
    /// this attachment mounts onto.
    pub anchor: SocketAnchorTier,
    /// When `true`, suppresses the base anatomical segment mesh on `socket` (e.g. full cyberlimb).
    pub replaces_base: bool,
    /// Additional dermal thickness pushed outward onto `socket`'s `outer_skin_point` (meters).
    pub dermal_offset: f32,
    /// Additional outerwear thickness pushed outward onto `socket`'s `outermost_layer_point` (meters).
    pub outerwear_offset: f32,
    /// Primitive pieces composing this attachment.
    pub primitives: Vec<PrimitiveDesc>,
}

impl AttachmentDesc {
    pub fn new(
        attachment_id: impl Into<String>,
        socket: SocketId,
        anchor: SocketAnchorTier,
    ) -> Self {
        Self {
            attachment_id: attachment_id.into(),
            socket,
            anchor,
            replaces_base: false,
            dermal_offset: 0.0,
            outerwear_offset: 0.0,
            primitives: Vec::new(),
        }
    }

    pub const fn with_replaces_base(mut self, replaces_base: bool) -> Self {
        self.replaces_base = replaces_base;
        self
    }

    pub const fn with_dermal_offset(mut self, dermal_offset: f32) -> Self {
        self.dermal_offset = dermal_offset;
        self
    }

    pub const fn with_outerwear_offset(mut self, outerwear_offset: f32) -> Self {
        self.outerwear_offset = outerwear_offset;
        self
    }

    pub fn with_primitive(mut self, primitive: PrimitiveDesc) -> Self {
        self.primitives.push(primitive);
        self
    }

    pub fn with_primitives(mut self, primitives: impl IntoIterator<Item = PrimitiveDesc>) -> Self {
        self.primitives.extend(primitives);
        self
    }
}
