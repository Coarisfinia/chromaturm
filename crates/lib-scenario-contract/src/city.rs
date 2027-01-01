//! Dense blocks interleaved with open pedestrian avenues.
use crate::ScenarioHost;
use chromaturm_slice_sdk::*;
use lib_render_desc::slots::*;
use lib_transport_contract::SetMoveTarget;

pub const BLOCKS: i32 = 10;
pub const PITCH: i32 = 10;
pub const WIDTH: i32 = BLOCKS * PITCH;
pub const POPULATION: usize = (BLOCKS * BLOCKS * 3) as usize;

fn set(host: &mut impl ScenarioHost, x: i32, y: i32, z: i32, material: u16) {
    host.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(x, y, z),
        material,
    }));
}

pub fn district(host: &mut impl ScenarioHost) {
    for row in 0..BLOCKS {
        for col in 0..BLOCKS {
            let x = col * PITCH;
            let z = row * PITCH;
            let seed = row * 17 + col * 7 + row * col;
            let trim = [MAT_NEON_AMBER, MAT_NEON_CYAN, MAT_NEON_MAGENTA][seed as usize % 3];
            let roof = 6 + 3 * (seed % 3);
            for i in 0..PITCH {
                for j in 0..PITCH {
                    set(
                        host,
                        x + i,
                        0,
                        z + j,
                        if j == 6 {
                            MAT_CATWALK_GRATE
                        } else {
                            MAT_NEON_CONCRETE
                        },
                    );
                    if i >= 6 || j >= 6 {
                        continue;
                    }
                    for y in 1..=roof {
                        let corner = (i == 0 || i == 5) && (j == 0 || j == 5);
                        let material = if y % 3 == 0 {
                            if j == 5 && y == roof {
                                trim
                            } else {
                                MAT_CHROME_STEEL
                            }
                        } else if corner {
                            MAT_CHROME_STEEL
                        } else if i == 0 || j == 0 || (i == 5 && j < 4) {
                            if y % 3 == 2 && (i + j + seed) % 4 == 0 {
                                trim
                            } else {
                                MAT_ACRYLIC_GLASS
                            }
                        } else {
                            continue;
                        };
                        set(host, x + i, y, z + j, material);
                    }
                }
            }
        }
        // Keep each initialization wave bounded even on larger maps.
        host.advance();
    }
}

pub fn populate(host: &mut impl ScenarioHost) -> (Vec<EntityId>, Vec<EntityId>) {
    let before = host.entity_ids().len();
    for element in ["slice_needs:neon_bed", "slice_movement:runner_pawn"] {
        for n in 0..POPULATION {
            let (x, z) = lane(n);
            let transform = if element == "slice_needs:neon_bed" {
                Transform::from_xyz(
                    x as f32 + 1.,
                    1.,
                    (z / PITCH * PITCH + 1 + (n % 3) as i32 * 2) as f32,
                )
            } else {
                Transform::from_xyz(x as f32, 1., z as f32)
            };
            host.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: element.into(),
                transform,
                mesh: None,
            }));
        }
        host.advance();
    }
    let ids = host.entity_ids();
    let (props, pawns) = ids[before..before + POPULATION * 2].split_at(POPULATION);
    (props.to_vec(), pawns.to_vec())
}

pub fn lane(n: usize) -> (i32, i32) {
    let block = n as i32 / 3;
    (
        block % BLOCKS * PITCH + 2,
        block / BLOCKS * PITCH + 7 + (n % 3) as i32,
    )
}

pub fn commute(host: &mut impl ScenarioHost, pawns: &[EntityId], reverse: bool) {
    for (n, &entity) in pawns.iter().enumerate() {
        let (x, z) = lane(n);
        let target = Vec3::new(
            (if reverse {
                x
            } else if x < WIDTH / 2 {
                x + 50
            } else {
                x - 50
            }) as f32,
            1.,
            z as f32,
        );
        host.dispatch_contract_command(&SetMoveTarget { entity, target });
    }
}
