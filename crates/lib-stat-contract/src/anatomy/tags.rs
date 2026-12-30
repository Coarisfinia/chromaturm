//! Compile-time zero-sized [`StatKey`] constants for every body part in [`super::BodyPartId`].

use crate::define_stat_tag;

define_stat_tag!(pub struct Torso = "slice_anatomy:torso", const TORSO);
define_stat_tag!(pub struct Heart = "slice_anatomy:heart", const HEART);
define_stat_tag!(pub struct Lungs = "slice_anatomy:lungs", const LUNGS);
define_stat_tag!(pub struct Liver = "slice_anatomy:liver", const LIVER);
define_stat_tag!(pub struct Stomach = "slice_anatomy:stomach", const STOMACH);
define_stat_tag!(pub struct Kidneys = "slice_anatomy:kidneys", const KIDNEYS);
define_stat_tag!(pub struct Spine = "slice_anatomy:spine", const SPINE);

define_stat_tag!(pub struct Head = "slice_anatomy:head", const HEAD);
define_stat_tag!(pub struct HoloFaceplate = "slice_anatomy:holo_faceplate", const HOLO_FACEPLATE);
define_stat_tag!(pub struct LeftEar = "slice_anatomy:left_ear", const LEFT_EAR);
define_stat_tag!(pub struct RightEar = "slice_anatomy:right_ear", const RIGHT_EAR);
define_stat_tag!(pub struct Nose = "slice_anatomy:nose", const NOSE);
define_stat_tag!(pub struct Mouth = "slice_anatomy:mouth", const MOUTH);
define_stat_tag!(pub struct Brain = "slice_anatomy:brain", const BRAIN);

define_stat_tag!(pub struct LeftArm = "slice_anatomy:left_arm", const LEFT_ARM);
define_stat_tag!(pub struct LeftHand = "slice_anatomy:left_hand", const LEFT_HAND);
define_stat_tag!(pub struct LeftThumb = "slice_anatomy:left_thumb", const LEFT_THUMB);
define_stat_tag!(pub struct LeftIndexFinger = "slice_anatomy:left_index_finger", const LEFT_INDEX_FINGER);
define_stat_tag!(pub struct LeftMiddleFinger = "slice_anatomy:left_middle_finger", const LEFT_MIDDLE_FINGER);
define_stat_tag!(pub struct LeftRingFinger = "slice_anatomy:left_ring_finger", const LEFT_RING_FINGER);
define_stat_tag!(pub struct LeftPinkyFinger = "slice_anatomy:left_pinky_finger", const LEFT_PINKY_FINGER);

define_stat_tag!(pub struct RightArm = "slice_anatomy:right_arm", const RIGHT_ARM);
define_stat_tag!(pub struct RightHand = "slice_anatomy:right_hand", const RIGHT_HAND);
define_stat_tag!(pub struct RightThumb = "slice_anatomy:right_thumb", const RIGHT_THUMB);
define_stat_tag!(pub struct RightIndexFinger = "slice_anatomy:right_index_finger", const RIGHT_INDEX_FINGER);
define_stat_tag!(pub struct RightMiddleFinger = "slice_anatomy:right_middle_finger", const RIGHT_MIDDLE_FINGER);
define_stat_tag!(pub struct RightRingFinger = "slice_anatomy:right_ring_finger", const RIGHT_RING_FINGER);
define_stat_tag!(pub struct RightPinkyFinger = "slice_anatomy:right_pinky_finger", const RIGHT_PINKY_FINGER);

define_stat_tag!(pub struct LeftLeg = "slice_anatomy:left_leg", const LEFT_LEG);
define_stat_tag!(pub struct LeftFoot = "slice_anatomy:left_foot", const LEFT_FOOT);
define_stat_tag!(pub struct LeftBigToe = "slice_anatomy:left_big_toe", const LEFT_BIG_TOE);
define_stat_tag!(pub struct LeftSecondToe = "slice_anatomy:left_second_toe", const LEFT_SECOND_TOE);
define_stat_tag!(pub struct LeftMiddleToe = "slice_anatomy:left_middle_toe", const LEFT_MIDDLE_TOE);
define_stat_tag!(pub struct LeftFourthToe = "slice_anatomy:left_fourth_toe", const LEFT_FOURTH_TOE);
define_stat_tag!(pub struct LeftPinkyToe = "slice_anatomy:left_pinky_toe", const LEFT_PINKY_TOE);

define_stat_tag!(pub struct RightLeg = "slice_anatomy:right_leg", const RIGHT_LEG);
define_stat_tag!(pub struct RightFoot = "slice_anatomy:right_foot", const RIGHT_FOOT);
define_stat_tag!(pub struct RightBigToe = "slice_anatomy:right_big_toe", const RIGHT_BIG_TOE);
define_stat_tag!(pub struct RightSecondToe = "slice_anatomy:right_second_toe", const RIGHT_SECOND_TOE);
define_stat_tag!(pub struct RightMiddleToe = "slice_anatomy:right_middle_toe", const RIGHT_MIDDLE_TOE);
define_stat_tag!(pub struct RightFourthToe = "slice_anatomy:right_fourth_toe", const RIGHT_FOURTH_TOE);
define_stat_tag!(pub struct RightPinkyToe = "slice_anatomy:right_pinky_toe", const RIGHT_PINKY_TOE);
