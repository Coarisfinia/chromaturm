//! Strictly typed cyberpunk biomes across all 5 vertical strata + horizontal districts.

use lib_worldgen_contract::{
    AmbientHazardKind, BiomeSpec, PrefabWeight, StratumLayer, define_biome_tag,
};

use super::prefabs::{
    PREFAB_MAINTENANCE_SHAFT, PREFAB_RIPPERDOC_CLINIC, PREFAB_STREET_STOREFRONT,
    PREFAB_SUNKEN_SERVER_VAULT, PREFAB_UNDERCITY_SUBWAY,
};
use super::{MAT_AMBER, MAT_CATWALK, MAT_CHROME, MAT_CONCRETE, MAT_CYAN, MAT_MAGENTA};
use crate::SLICE_ID;

define_biome_tag!(pub struct SkylineSpire = "slice_biomes_cyberpunk:skyline_spire", const SKYLINE_SPIRE);
define_biome_tag!(pub struct SkylinePenthouse = "slice_biomes_cyberpunk:skyline_penthouse", const SKYLINE_PENTHOUSE);
define_biome_tag!(pub struct SlumSprawlStreet = "slice_biomes_cyberpunk:slum_sprawl_street", const SLUM_SPRAWL_STREET);
define_biome_tag!(pub struct CorpDistrictStreet = "slice_biomes_cyberpunk:corp_district_street", const CORP_DISTRICT_STREET);
define_biome_tag!(pub struct UndercityServiceTunnels = "slice_biomes_cyberpunk:undercity_service_tunnels", const UNDERCITY_SERVICE_TUNNELS);
define_biome_tag!(pub struct UndercityFloodedCistern = "slice_biomes_cyberpunk:undercity_flooded_cistern", const UNDERCITY_FLOODED_CISTERN);
define_biome_tag!(pub struct SunkenOldCityRuins = "slice_biomes_cyberpunk:sunken_old_city_ruins", const SUNKEN_OLD_CITY_RUINS);
define_biome_tag!(pub struct SunkenServerVault = "slice_biomes_cyberpunk:sunken_server_vault", const SUNKEN_SERVER_VAULT);
define_biome_tag!(pub struct GeothermalDarknetCore = "slice_biomes_cyberpunk:geothermal_darknet_core", const GEOTHERMAL_DARKNET_CORE);

/// Returns all 9 cyberpunk [`BiomeSpec`]s covering all 5 vertical strata + horizontal districts.
pub fn cyberpunk_biomes() -> Vec<BiomeSpec> {
    vec![
        BiomeSpec::for_key(
            SKYLINE_SPIRE,
            "Skyline Spire",
            SLICE_ID,
            StratumLayer::Skyline,
            16,
            128,
            0,
            500,
            MAT_CHROME,
            MAT_CATWALK,
            MAT_CYAN,
        )
        .with_cavern_density(620)
        .with_hazard(AmbientHazardKind::AcidSmog)
        .with_ambient_light([20, 190, 255])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_MAINTENANCE_SHAFT.id(),
                weight: 4,
            },
            PrefabWeight {
                prefab_id: PREFAB_SUNKEN_SERVER_VAULT.id(),
                weight: 3,
            },
        ]),
        BiomeSpec::for_key(
            SKYLINE_PENTHOUSE,
            "Skyline Penthouse",
            SLICE_ID,
            StratumLayer::Skyline,
            16,
            128,
            501,
            1000,
            MAT_CONCRETE,
            MAT_CHROME,
            MAT_MAGENTA,
        )
        .with_cavern_density(580)
        .with_hazard(AmbientHazardKind::AcidSmog)
        .with_ambient_light([255, 40, 180])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_STREET_STOREFRONT.id(),
                weight: 5,
            },
            PrefabWeight {
                prefab_id: PREFAB_RIPPERDOC_CLINIC.id(),
                weight: 2,
            },
        ]),
        BiomeSpec::for_key(
            SLUM_SPRAWL_STREET,
            "Slum Sprawl Street",
            SLICE_ID,
            StratumLayer::Street,
            0,
            15,
            0,
            500,
            MAT_CONCRETE,
            MAT_CATWALK,
            MAT_AMBER,
        )
        .with_cavern_density(500)
        .with_hazard(AmbientHazardKind::AcidSmog)
        .with_ambient_light([255, 150, 35])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_STREET_STOREFRONT.id(),
                weight: 5,
            },
            PrefabWeight {
                prefab_id: PREFAB_RIPPERDOC_CLINIC.id(),
                weight: 4,
            },
        ]),
        BiomeSpec::for_key(
            CORP_DISTRICT_STREET,
            "Corp District Street",
            SLICE_ID,
            StratumLayer::Street,
            0,
            15,
            501,
            1000,
            MAT_CHROME,
            MAT_CATWALK,
            MAT_CYAN,
        )
        .with_cavern_density(520)
        .with_hazard(AmbientHazardKind::None)
        .with_ambient_light([30, 210, 255])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_STREET_STOREFRONT.id(),
                weight: 4,
            },
            PrefabWeight {
                prefab_id: PREFAB_SUNKEN_SERVER_VAULT.id(),
                weight: 3,
            },
        ]),
        BiomeSpec::for_key(
            UNDERCITY_SERVICE_TUNNELS,
            "Undercity Service Tunnels",
            SLICE_ID,
            StratumLayer::Undercity,
            -32,
            -1,
            0,
            500,
            MAT_CONCRETE,
            MAT_CATWALK,
            MAT_AMBER,
        )
        .with_cavern_density(480)
        .with_hazard(AmbientHazardKind::HighVoltage)
        .with_ambient_light([240, 140, 30])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_UNDERCITY_SUBWAY.id(),
                weight: 5,
            },
            PrefabWeight {
                prefab_id: PREFAB_MAINTENANCE_SHAFT.id(),
                weight: 4,
            },
            PrefabWeight {
                prefab_id: PREFAB_RIPPERDOC_CLINIC.id(),
                weight: 3,
            },
        ]),
        BiomeSpec::for_key(
            UNDERCITY_FLOODED_CISTERN,
            "Undercity Flooded Cistern",
            SLICE_ID,
            StratumLayer::Undercity,
            -32,
            -1,
            501,
            1000,
            MAT_CHROME,
            MAT_CATWALK,
            MAT_CYAN,
        )
        .with_cavern_density(540)
        .with_hazard(AmbientHazardKind::FloodedCoolant)
        .with_ambient_light([15, 220, 240])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_UNDERCITY_SUBWAY.id(),
                weight: 4,
            },
            PrefabWeight {
                prefab_id: PREFAB_SUNKEN_SERVER_VAULT.id(),
                weight: 4,
            },
        ]),
        BiomeSpec::for_key(
            SUNKEN_OLD_CITY_RUINS,
            "Sunken Old City Ruins",
            SLICE_ID,
            StratumLayer::SunkenOldCity,
            -64,
            -33,
            0,
            500,
            MAT_CONCRETE,
            MAT_CATWALK,
            MAT_AMBER,
        )
        .with_cavern_density(420)
        .with_hazard(AmbientHazardKind::FloodedCoolant)
        .with_ambient_light([210, 120, 40])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_RIPPERDOC_CLINIC.id(),
                weight: 5,
            },
            PrefabWeight {
                prefab_id: PREFAB_UNDERCITY_SUBWAY.id(),
                weight: 3,
            },
        ]),
        BiomeSpec::for_key(
            SUNKEN_SERVER_VAULT,
            "Sunken Server Vault",
            SLICE_ID,
            StratumLayer::SunkenOldCity,
            -64,
            -33,
            501,
            1000,
            MAT_CHROME,
            MAT_CATWALK,
            MAT_CYAN,
        )
        .with_cavern_density(440)
        .with_hazard(AmbientHazardKind::DataStorm)
        .with_ambient_light([20, 230, 255])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_SUNKEN_SERVER_VAULT.id(),
                weight: 6,
            },
            PrefabWeight {
                prefab_id: PREFAB_MAINTENANCE_SHAFT.id(),
                weight: 3,
            },
        ]),
        BiomeSpec::for_key(
            GEOTHERMAL_DARKNET_CORE,
            "Geothermal Darknet Core",
            SLICE_ID,
            StratumLayer::GeothermalCore,
            -256,
            -65,
            0,
            1000,
            MAT_CONCRETE,
            MAT_CHROME,
            MAT_MAGENTA,
        )
        .with_cavern_density(380)
        .with_hazard(AmbientHazardKind::ThermalVent)
        .with_ambient_light([255, 55, 160])
        .with_prefab_weights(vec![
            PrefabWeight {
                prefab_id: PREFAB_SUNKEN_SERVER_VAULT.id(),
                weight: 5,
            },
            PrefabWeight {
                prefab_id: PREFAB_MAINTENANCE_SHAFT.id(),
                weight: 4,
            },
        ]),
    ]
}
