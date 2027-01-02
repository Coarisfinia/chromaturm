use super::*;

#[test]
fn three_tier_anchors_shift_outward_with_dermal_and_outerwear_offsets() {
    let bare = SocketAnchors::resolve(SocketId::RightArm, 0.0, 0.0);
    let with_nanomesh = SocketAnchors::resolve(SocketId::RightArm, 0.025, 0.032);

    assert_eq!(bare.bone_origin, [0.0, 0.0, 0.0]);
    assert_eq!(with_nanomesh.bone_origin, [0.0, 0.0, 0.0]);
    assert!(
        with_nanomesh.outer_skin_point[0] > bare.outer_skin_point[0] + 0.02,
        "Nanomesh dermal offset must shift RightArm outer_skin_point outward along +X"
    );
    assert!(
        with_nanomesh.outermost_layer_point[0] > with_nanomesh.outer_skin_point[0] + 0.03,
        "outerwear offset must shift outermost_layer_point strictly beyond outer_skin_point"
    );
}

#[test]
fn missing_parent_cascades_absence_to_all_child_sockets() {
    let mut rig = PawnRigSnapshot::default();
    assert!(rig.is_socket_present(SocketId::LeftHand));
    assert!(rig.is_socket_present(SocketId::LeftIndexFinger));

    rig.mark_missing(SocketId::LeftHand);
    assert!(!rig.is_socket_present(SocketId::LeftHand));
    for finger in [
        SocketId::LeftThumb,
        SocketId::LeftIndexFinger,
        SocketId::LeftMiddleFinger,
        SocketId::LeftRingFinger,
        SocketId::LeftPinkyFinger,
    ] {
        assert!(
            !rig.is_socket_present(finger),
            "missing LeftHand must hide child {finger:?}"
        );
        assert_eq!(rig.socket_hp_ratio(finger), 0.0);
    }
    assert!(rig.is_socket_present(SocketId::LeftArm));
    assert!(rig.is_socket_present(SocketId::RightHand));
}

#[test]
fn rig_snapshot_round_trips_binary_codec_losslessly() {
    let mut rig = PawnRigSnapshot {
        missing_mask: SocketId::LeftHand.bit_mask(),
        damaged_parts: vec![(SocketId::HoloFaceplate, 14.0 / 25.0)],
        global_dermal_offset: 0.025,
        global_outerwear_offset: 0.032,
        faceplate: HoloFaceplateState::from_stats(72.0, 60.0, 14.0, 14.0, 25.0, true),
        attachments: vec![
            AttachmentDesc::new(
                "slice_nanomesh:forearm_blade",
                SocketId::RightArm,
                SocketAnchorTier::OuterSkinPoint,
            )
            .with_dermal_offset(0.005)
            .with_primitive(
                PrimitiveDesc::new(PrimitiveShape::Wedge, [0.03, 0.24, 0.06], 2)
                    .with_offset([0.02, -0.08, 0.04])
                    .with_emissive([0.08, 0.92, 1.0]),
            ),
        ],
        palette: Some(PawnPalette::new(
            [40, 80, 120],
            [180, 140, 60],
            [20, 236, 255],
        )),
        silhouette: SilhouetteProfile {
            headgear: HeadgearStyle::Hood,
            outerwear: OuterwearStyle::Trenchcoat,
            posture: PostureStyle::SlouchedNetrunner,
            height_scale: 1.04,
            shoulder_scale: 0.96,
            gear_flags: SILHOUETTE_GEAR_NETRUNNER_DECK | SILHOUETTE_GEAR_BACKPACK_POUCHES,
        },
    };
    let encoded = rig.encode_bytes();
    let decoded = PawnRigSnapshot::decode_bytes(&encoded).expect("decode rig snapshot");
    assert_eq!(decoded, rig);

    // Verify attachment_pawn_origin reacts to global_dermal_offset dynamically.
    let origin_with_nanomesh = rig.attachment_pawn_origin(&rig.attachments[0]);
    rig.global_dermal_offset = 0.0;
    let origin_without_nanomesh = rig.attachment_pawn_origin(&rig.attachments[0]);
    assert!(
        (origin_with_nanomesh[0] - origin_without_nanomesh[0] - 0.025).abs() < 1e-5,
        "Nanomesh dermal offset must shift OuterSkinPoint attachment outward by +0.025m"
    );
}

#[test]
fn directional_zone_surface_stack_and_explicit_part_coverage_work_without_clipping() {
    let shirt = AttachmentDesc::new(
        "test:shirt",
        SocketId::Torso,
        SocketAnchorTier::OutermostLayerPoint,
    )
    .with_zone(SocketZone::TorsoFront)
    .with_stack_layer(10, 0.012)
    .with_coverage(SocketId::Torso, 100);

    let vest = AttachmentDesc::new(
        "test:kevlar_vest",
        SocketId::Torso,
        SocketAnchorTier::OutermostLayerPoint,
    )
    .with_zone(SocketZone::TorsoFront)
    .with_stack_layer(20, 0.025)
    .with_coverage(SocketId::Torso, 80);

    let fingerless_glove = AttachmentDesc::new(
        "test:fingerless_glove",
        SocketId::RightHand,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_coverage(SocketId::RightIndexFinger, 10);

    let rig = PawnRigSnapshot {
        attachments: vec![shirt.clone(), vest.clone(), fingerless_glove],
        ..PawnRigSnapshot::default()
    };

    let shirt_origin = rig.attachment_pawn_origin(&shirt);
    let vest_origin = rig.attachment_pawn_origin(&vest);
    assert!(
        (vest_origin[2] - shirt_origin[2] - 0.012).abs() < 1e-5,
        "vest (layer 20) must stack strictly outside shirt (layer 10, thickness 0.012m) on TorsoFront"
    );
    assert!(
        rig.is_socket_fully_occluded(SocketId::Torso),
        "100% explicit coverage may cull inner torso layer"
    );
    assert!(
        !rig.is_socket_fully_occluded(SocketId::RightIndexFinger),
        "10% fingerless glove coverage must NEVER cull finger"
    );
}
