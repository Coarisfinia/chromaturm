use lib_render_desc::{
    AttachmentDesc, EffectMaterials, ExpressionVisual, FaceplateMood, HoloFaceplateState,
    PawnRigSnapshot, PrimitiveDesc, PrimitiveShape, SocketAnchorTier, SocketId, VoxelPrefab,
};

use super::*;

#[test]
fn missing_left_hand_omits_hand_and_all_five_fingers_from_emitted_rig() {
    let mut rig = PawnRigSnapshot::default();
    rig.mark_missing(SocketId::LeftHand);

    let mut mesh = DynamicVoxelMesh::default();
    let prefab = VoxelPrefab::generic_fallback(1, 2);
    let stats = append_procedural_pawn_rig(
        &mut mesh,
        Vec3f::ZERO,
        &rig,
        ExpressionVisual::Neutral,
        &prefab,
        EffectMaterials::default(),
        false,
    );

    assert!(stats.faceplate_emitted);
    assert!(stats.sockets_emitted.contains(&SocketId::LeftArm));
    assert!(stats.sockets_emitted.contains(&SocketId::RightHand));
    assert!(stats.sockets_emitted.contains(&SocketId::RightIndexFinger));
    for missing in [
        SocketId::LeftHand,
        SocketId::LeftThumb,
        SocketId::LeftIndexFinger,
        SocketId::LeftMiddleFinger,
        SocketId::LeftRingFinger,
        SocketId::LeftPinkyFinger,
    ] {
        assert!(
            !stats.sockets_emitted.contains(&missing),
            "missing LeftHand must omit {missing:?} from procedural rig primitives"
        );
    }
}

#[test]
fn macro_zoom_culls_only_leaf_digits_while_keeping_unified_rig_intact() {
    let rig = PawnRigSnapshot::default();
    let prefab = VoxelPrefab::generic_fallback(1, 2);

    let mut room_mesh = DynamicVoxelMesh::default();
    let room_stats = append_procedural_pawn_rig(
        &mut room_mesh,
        Vec3f::ZERO,
        &rig,
        ExpressionVisual::Happy,
        &prefab,
        EffectMaterials::default(),
        false,
    );

    let mut macro_mesh = DynamicVoxelMesh::default();
    let macro_stats = append_procedural_pawn_rig(
        &mut macro_mesh,
        Vec3f::ZERO,
        &rig,
        ExpressionVisual::Happy,
        &prefab,
        EffectMaterials::default(),
        true,
    );

    assert_eq!(room_stats.leaf_digits_culled, 0);
    assert_eq!(macro_stats.leaf_digits_culled, 20);
    assert!(macro_stats.sockets_emitted.contains(&SocketId::LeftHand));
    assert!(
        macro_stats
            .sockets_emitted
            .contains(&SocketId::HoloFaceplate)
    );
    assert!(
        !macro_stats
            .sockets_emitted
            .contains(&SocketId::LeftIndexFinger)
    );
}

#[test]
fn all_five_primitive_shapes_emit_valid_geometry_and_react_to_nanomesh_anchor() {
    let mut rig = PawnRigSnapshot {
        global_dermal_offset: 0.025,
        faceplate: HoloFaceplateState::from_stats(45.0, 60.0, 9.0, 14.0, 25.0, true),
        ..PawnRigSnapshot::default()
    };
    let att = AttachmentDesc::new(
        "test:kitbash_suite",
        SocketId::RightArm,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_primitives([
        PrimitiveDesc::new(PrimitiveShape::Box, [0.04, 0.08, 0.04], 2),
        PrimitiveDesc::new(PrimitiveShape::Wedge, [0.03, 0.16, 0.05], 3),
        PrimitiveDesc::new(PrimitiveShape::Cylinder, [0.04, 0.10, 0.04], 2),
        PrimitiveDesc::new(PrimitiveShape::Capsule, [0.04, 0.10, 0.04], 3),
        PrimitiveDesc::new(PrimitiveShape::TaperedPrism, [0.05, 0.10, 0.05], 2),
    ]);
    rig.attachments.push(att);

    let mut mesh = DynamicVoxelMesh::default();
    let prefab = VoxelPrefab::generic_fallback(1, 2);
    let stats = append_procedural_pawn_rig(
        &mut mesh,
        Vec3f::ZERO,
        &rig,
        ExpressionVisual::Caffeinated,
        &prefab,
        EffectMaterials::default(),
        false,
    );

    assert_eq!(stats.attachments_emitted, 1);
    assert!(rig.faceplate.is_damaged());
    assert!(rig.faceplate.is_glitching());
    assert_eq!(rig.faceplate.mood, FaceplateMood::Caffeinated);
    assert!(mesh.triangle_count() > 80);
    assert!(!mesh.lights.is_empty());
}

#[test]
fn cylinder_and_capsule_primitives_emit_outward_ccw_normals() {
    for shape in [PrimitiveShape::Cylinder, PrimitiveShape::Capsule] {
        let mut mesh = DynamicVoxelMesh::default();
        let prim = PrimitiveDesc::new(shape, [0.2, 0.4, 0.2], 2);
        push_primitive_desc(&mut mesh, Vec3f::ZERO, &prim);
        assert!(mesh.triangle_count() >= 18);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v0 = mesh.vertices[tri[0] as usize];
            let v1 = mesh.vertices[tri[1] as usize];
            let v2 = mesh.vertices[tri[2] as usize];
            let centroid = Vec3f::new(
                (v0.position.x + v1.position.x + v2.position.x) / 3.0,
                (v0.position.y + v1.position.y + v2.position.y) / 3.0,
                (v0.position.z + v1.position.z + v2.position.z) / 3.0,
            );
            assert!(
                v0.normal.dot(centroid) > 0.0,
                "{shape:?} triangle normal {:?} must point outward (centroid={centroid:?})",
                v0.normal
            );
        }
    }
}

#[test]
fn faceplate_lineages_oled_glyphs_palette_and_silhouettes_emit_tinted_geometry() {
    use lib_render_desc::{
        ConsumerChassisStyle, FACEPLATE_MOD_ANTENNA_STUB, FACEPLATE_MOD_BANDANA_TRIM,
        FACEPLATE_MOD_FARADAY_MESH, FACEPLATE_MOD_STATUS_LED_STRIP, FaceplateLineage,
        HeadgearStyle, OledGlyph, OuterwearStyle, PawnPalette, PostureStyle,
        SILHOUETTE_GEAR_BACKPACK_POUCHES, SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC,
        SILHOUETTE_GEAR_NETRUNNER_DECK, SILHOUETTE_GEAR_SLUNG_RIFLE,
        SILHOUETTE_GEAR_TEAM_LEAD_CREST, SilhouetteProfile,
    };

    let prefab = VoxelPrefab::generic_fallback(5, 6);
    let effects = EffectMaterials::default();
    let palette = PawnPalette::new([148, 36, 48], [46, 52, 68], [255, 168, 28]);

    for (lineage, glyph, headgear, outerwear, posture) in [
        (
            FaceplateLineage::MegacorpVat,
            OledGlyph::CorpBarcode,
            HeadgearStyle::CorpHelmet,
            OuterwearStyle::SleekCorpJumpsuit,
            PostureStyle::Standard,
        ),
        (
            FaceplateLineage::ConsumerStreet,
            OledGlyph::GlitchWave,
            HeadgearStyle::Mohawk,
            OuterwearStyle::Trenchcoat,
            PostureStyle::BroadBruiser,
        ),
        (
            FaceplateLineage::WorkshopDiy,
            OledGlyph::ColonyCrest,
            HeadgearStyle::Hood,
            OuterwearStyle::BulkyHazmat,
            PostureStyle::SlouchedNetrunner,
        ),
    ] {
        let mut rig = PawnRigSnapshot {
            palette: Some(palette),
            silhouette: SilhouetteProfile {
                headgear,
                outerwear,
                posture,
                height_scale: 1.04,
                shoulder_scale: 1.06,
                gear_flags: SILHOUETTE_GEAR_SLUNG_RIFLE
                    | SILHOUETTE_GEAR_NETRUNNER_DECK
                    | SILHOUETTE_GEAR_BACKPACK_POUCHES
                    | SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC
                    | SILHOUETTE_GEAR_TEAM_LEAD_CREST,
            },
            ..PawnRigSnapshot::default()
        };
        rig.faceplate = rig.faceplate.with_identity(
            lineage,
            ConsumerChassisStyle::DualLensOptics,
            glyph,
            FACEPLATE_MOD_ANTENNA_STUB
                | FACEPLATE_MOD_STATUS_LED_STRIP
                | FACEPLATE_MOD_FARADAY_MESH
                | FACEPLATE_MOD_BANDANA_TRIM,
        );
        let mut mesh = DynamicVoxelMesh::default();
        let stats = append_procedural_pawn_rig(
            &mut mesh,
            Vec3f::ZERO,
            &rig,
            ExpressionVisual::Neutral,
            &prefab,
            effects,
            false,
        );
        assert!(stats.faceplate_emitted);
        assert!(
            mesh.vertices.iter().any(|v| v.tint_packed != 0),
            "3-color palette should emit tinted vertices for {lineage:?}"
        );
        assert!(mesh.triangle_count() > 80);
        // Verify every emitted triangle has positive CCW winding aligned with its declared normal.
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v0 = mesh.vertices[tri[0] as usize];
            let v1 = mesh.vertices[tri[1] as usize];
            let v2 = mesh.vertices[tri[2] as usize];
            let ab = Vec3f::new(
                v1.position.x - v0.position.x,
                v1.position.y - v0.position.y,
                v1.position.z - v0.position.z,
            );
            let ac = Vec3f::new(
                v2.position.x - v0.position.x,
                v2.position.y - v0.position.y,
                v2.position.z - v0.position.z,
            );
            assert!(
                ab.cross(ac).dot(v0.normal) > 0.0,
                "inside-out / inverted triangle detected for {lineage:?}"
            );
        }
    }
}
