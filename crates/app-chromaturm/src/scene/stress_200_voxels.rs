use chromaturm_core::{Simulation, VoxelPos};
use slice_voxel_build::{
    DesignateBuild, MAT_CATWALK_GRATE, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE,
    MAT_NEON_CYAN, MAT_NEON_MAGENTA,
};

pub(super) fn dispatch_stress_200_enclave_voxels(sim: &mut Simulation) {
    let mut designate = |pos: VoxelPos, material| {
        sim.dispatch_contract_command(&DesignateBuild { pos, material });
    };

    // 1. Ground plaza slab (y = 0, 28x28) with neon avenue grids & catwalk lanes.
    for x in 0..28 {
        for z in 0..28 {
            let mat = if (x == 27 && (2..26).contains(&z)) || (z == 27 && (2..26).contains(&x)) {
                MAT_NEON_CYAN
            } else if (x == 12 && (2..26).contains(&z)) || (z == 12 && (2..26).contains(&x)) {
                MAT_NEON_MAGENTA
            } else if (x == 13 || x == 14) && (2..26).contains(&z)
                || (z == 13 || z == 14) && (2..26).contains(&x)
            {
                MAT_CATWALK_GRATE
            } else if (x == 0 || x == 27) && (z == 0 || z == 27) {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 0, z), mat);
        }
    }

    // Protruding cantilevered perimeter catwalks around open front edges (y = 0).
    for i in 1..27 {
        designate(VoxelPos::new(28, 0, i), MAT_CATWALK_GRATE);
        designate(VoxelPos::new(i, 0, 28), MAT_CATWALK_GRATE);
    }
    for (x, z) in [(28, 0), (28, 27), (0, 28), (27, 28), (28, 28)] {
        designate(VoxelPos::new(x, 0, z), MAT_CHROME_STEEL);
    }

    // 2. Corner steel megastructure spine (y = 0..11) + glowing amber rooftop beacon.
    for y in 0..11 {
        designate(VoxelPos::new(0, y, 0), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(0, 11, 0), MAT_NEON_AMBER);

    // 3. Stepped backdrop walls along x=0 and z=0 with glowing neon billboard bands.
    for z in 1..28 {
        let max_y = if z <= 11 {
            11
        } else if z <= 22 {
            7
        } else {
            4
        };
        for y in 1..max_y {
            let mat = if z % 6 == 0 || z == 27 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..25).contains(&z) {
                MAT_NEON_CYAN
            } else if y == 6 && (2..21).contains(&z) {
                MAT_NEON_MAGENTA
            } else if y == 9 && (2..10).contains(&z) {
                MAT_NEON_CYAN
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(0, y, z), mat);
        }
    }
    for x in 1..28 {
        let max_y = if x <= 11 {
            11
        } else if x <= 22 {
            7
        } else {
            4
        };
        for y in 1..max_y {
            let mat = if x % 6 == 0 || x == 27 {
                MAT_CHROME_STEEL
            } else if y == 3 && (2..25).contains(&x) {
                MAT_NEON_MAGENTA
            } else if y == 6 && (2..21).contains(&x) {
                MAT_NEON_CYAN
            } else if y == 9 && (2..10).contains(&x) {
                MAT_NEON_MAGENTA
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, y, 0), mat);
        }
    }

    // 4. Level 1 Mezzanine Decks (y = 4) + connecting skybridges + steel columns.
    // 4a. NW Mezzanine (x=1..13, z=1..11)
    for x in 1..13 {
        for z in 1..11 {
            let mat = if (x == 12 && (1..10).contains(&z)) || (z == 10 && (1..12).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 12 && z == 10 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // 4b. NE Mezzanine (x=16..26, z=1..11)
    for x in 16..26 {
        for z in 1..11 {
            let mat = if (x == 25 && (1..10).contains(&z))
                || (z == 10 && (16..25).contains(&x))
                || (x == 16 && (1..10).contains(&z))
            {
                MAT_NEON_MAGENTA
            } else if (x == 25 || x == 16) && z == 10 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // 4c. Catwalk Skybridge connecting NW & NE decks (x=13..16, z=4..8)
    for x in 13..16 {
        for z in 4..8 {
            let mat = if z == 4 || z == 7 {
                MAT_NEON_AMBER
            } else {
                MAT_CATWALK_GRATE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    // 4d. SW Terrace Deck (x=1..11, z=15..25) + connecting catwalk bridge (x=4..8, z=11..15)
    for x in 1..11 {
        for z in 15..25 {
            let mat = if (x == 10 && (15..24).contains(&z)) || (z == 24 && (1..10).contains(&x)) {
                MAT_NEON_CYAN
            } else if x == 10 && z == 24 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }
    for x in 4..8 {
        for z in 11..15 {
            let mat = if x == 4 || x == 7 {
                MAT_NEON_AMBER
            } else {
                MAT_CATWALK_GRATE
            };
            designate(VoxelPos::new(x, 4, z), mat);
        }
    }

    // Ground-to-Level-1 steel support pillars.
    for &(cx, cz) in &[
        (12, 10),
        (12, 1),
        (1, 10),
        (16, 10),
        (25, 10),
        (25, 1),
        (10, 15),
        (10, 24),
        (1, 24),
    ] {
        for y in 1..4 {
            designate(VoxelPos::new(cx, y, cz), MAT_CHROME_STEEL);
        }
    }
    // Mezzanine corner amber beacons.
    designate(VoxelPos::new(25, 5, 10), MAT_NEON_AMBER);
    designate(VoxelPos::new(10, 5, 24), MAT_NEON_AMBER);
    designate(VoxelPos::new(12, 5, 10), MAT_NEON_AMBER);

    // 5. Level 2 Rooftop Penthouse Deck (y = 8, x=1..11, z=1..10) + steel pillars.
    for x in 1..11 {
        for z in 1..10 {
            let mat = if (x == 10 && (1..9).contains(&z)) || (z == 9 && (1..10).contains(&x)) {
                MAT_NEON_MAGENTA
            } else if x == 10 && z == 9 {
                MAT_CHROME_STEEL
            } else {
                MAT_NEON_CONCRETE
            };
            designate(VoxelPos::new(x, 8, z), mat);
        }
    }
    for &(cx, cz) in &[(10, 9), (10, 1), (1, 9)] {
        for y in 5..8 {
            designate(VoxelPos::new(cx, y, cz), MAT_CHROME_STEEL);
        }
    }
    designate(VoxelPos::new(10, 9, 9), MAT_NEON_AMBER);

    // Upper rooftop cornice accents (y = 10).
    for z in 1..6 {
        designate(VoxelPos::new(1, 10, z), MAT_CHROME_STEEL);
    }
    for x in 2..6 {
        designate(VoxelPos::new(x, 10, 1), MAT_CHROME_STEEL);
    }
    designate(VoxelPos::new(2, 10, 2), MAT_NEON_CYAN);
}
