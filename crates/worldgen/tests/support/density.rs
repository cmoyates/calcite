use calcite_parity::{compare_lines, float_bits};
use calcite_random::{LegacyRandom, RandomSource};
use calcite_worldgen::definition::settings;
use calcite_worldgen::{ContextSampler, Function, RandomState, SamplerContext, Volume};

pub const SEEDS: [i64; 6] = [0, 1, -1, 42, 123_456_789, -8_935_476_845_738_935];
pub const FIXED: [[i32; 3]; 13] = [
    [0, 0, 0],
    [1, 2, 3],
    [-1, -1, -1],
    [7, -64, -9],
    [-8, 319, 8],
    [15, 63, -16],
    [30_000_000, 100, -30_000_000],
    [-29_999_999, -64, 29_999_999],
    [33_554_431, 64, -33_554_432],
    [1_073_741_824, 0, -1_073_741_824],
    [-2_000_000_000, 200, 2_000_000_000],
    [4, 8, 4],
    [-4, -8, -4],
];
pub const RANDOM_POSITIONS: usize = 48;
pub const ROUTER_FIELDS: [&str; 8] = ["temperature", "vegetation", "continents", "erosion", "depth", "ridges", "chunk_surface_level", "final_density"];
pub const AQUIFER_FIELDS: [&str; 6] = ["barrier", "fluid_level_floodedness", "fluid_level_spread", "lava", "exclusion", "surface_level"];

pub struct Alpha;

impl ContextSampler for Alpha {
    fn sample(&self, x: i32, _y: i32, z: i32) -> f32 {
        x.wrapping_mul(7).wrapping_add(z.wrapping_mul(13)).rem_euclid(5) as f32 / 4.0
    }
}

pub struct Offset;

impl ContextSampler for Offset {
    fn sample(&self, x: i32, _y: i32, z: i32) -> f32 {
        x.wrapping_mul(3).wrapping_sub(z.wrapping_mul(5)).rem_euclid(11) as f32 / 10.0 - 0.5
    }
}

pub struct Named {
    name: &'static str,
    function: Function,
}

#[derive(Default)]
pub struct Output(pub Vec<String>);

impl Output {
    pub fn float(&mut self, label: &str, value: f32) {
        self.0.push(format!("{label}={}", float_bits(value)));
    }

    fn columns(&mut self, label: &str, state: &RandomState, named: &Named, ctx: &mut SamplerContext, volume: &Volume) {
        let mut buffer = vec![0.0; volume.len()];
        state.sample_volume(ctx, named.function, &mut buffer, volume);
        for z in 0..volume.size_z {
            for x in 0..volume.size_x {
                let mut hash = 0xcbf2_9ce4_8422_2325u64;
                for y in 0..volume.size_y {
                    hash ^= u64::from(float_bits(buffer[volume.index(x, y, z)]) as u32);
                    hash = hash.wrapping_mul(0x0100_0000_01b3);
                }
                self.0.push(format!("{label} {} {x},{z}={}", named.name, hash as i64));
            }
        }
    }

    fn points(
        &mut self,
        label: &str,
        state: &RandomState,
        functions: &[Named],
        ctx: &mut SamplerContext,
        positions: &[[i32; 3]],
    ) {
        for &[x, y, z] in positions {
            for named in functions {
                let value = state.sample(ctx, named.function, x, y, z);
                self.float(&format!("{label} {} {x},{y},{z}", named.name), value);
            }
        }
    }
}

pub fn random_positions(seed: i64) -> Vec<[i32; 3]> {
    let mut random = LegacyRandom::new(seed);
    (0..RANDOM_POSITIONS)
        .map(|_| {
            let x = random.next_int_bounded(20_000_001) - 10_000_000;
            let y = random.next_int_bounded(529) - 128;
            let z = random.next_int_bounded(20_000_001) - 10_000_000;
            [x, y, z]
        })
        .collect()
}

pub fn script(out: &mut Output, seed: i64, settings_name: &str) {
    let settings = settings(&qualified(settings_name)).expect("the settings are loaded");
    let state = RandomState::new(seed, settings);
    let mut functions: Vec<Named> = ROUTER_FIELDS
        .iter()
        .zip(state.router())
        .map(|(&name, function)| Named {
            name,
            function: *function,
        })
        .collect();
    if let Some(aquifers) = state.aquifers() {
        functions.extend(AQUIFER_FIELDS.iter().zip(aquifers).map(|(&name, function)| Named {
            name,
            function: *function,
        }));
    }
    let prefix = format!("{seed} {settings_name}");
    for named in &functions {
        out.float(&format!("{prefix} range {} min", named.name), named.function.range.min);
        out.float(&format!("{prefix} range {} max", named.name), named.function.range.max);
    }
    let (min_y, height) = (settings.min_y, settings.height);
    let chunk_x = (seed.wrapping_mul(31).rem_euclid(41) - 20) as i32;
    let chunk_z = (seed.wrapping_mul(17).rem_euclid(37) - 18) as i32;
    let block_x = chunk_x * 16;
    let block_z = chunk_z * 16;
    let (alpha, offset) = (Alpha, Offset);

    let mut uncached = SamplerContext::uncached();
    uncached.set_blend_samplers(&alpha, &offset);
    out.points(&format!("{prefix} uncached"), &state, &functions, &mut uncached, &FIXED);
    let positions = random_positions(seed ^ 0x5_DEEC_E66D);
    out.points(&format!("{prefix} uncached"), &state, &functions, &mut uncached, &positions);
    let cells = Volume::stepped([5, height / 8 + 1, 5], [block_x, min_y, block_z], [4, 8, 4]);
    for named in &functions {
        out.columns(&format!("{prefix} uncached cells"), &state, named, &mut uncached, &cells);
    }

    let mut cached = SamplerContext::cached();
    cached.set_blend_samplers(&alpha, &offset);
    let chunk = Volume::blocks([16, height, 16], [block_x, min_y, block_z]);
    out.columns(&format!("{prefix} chunk"), &state, &functions[7], &mut cached, &chunk);
    let quarts = Volume::stepped([4, height / 4, 4], [block_x, min_y, block_z], [4, 4, 4]);
    for named in &functions[..6] {
        out.columns(&format!("{prefix} quarts"), &state, named, &mut cached, &quarts);
    }
    let surface = Volume::blocks([16, 1, 16], [block_x, 0, block_z]);
    out.columns(&format!("{prefix} surface"), &state, &functions[6], &mut cached, &surface);
    if functions.len() > 8 {
        let aquifer_surface = Volume::stepped([5, 1, 5], [block_x, 0, block_z], [4, 1, 4]);
        out.columns(&format!("{prefix} aquifer surface"), &state, &functions[13], &mut cached, &aquifer_surface);
    }
    let misaligned = Volume::blocks([7, 13, 5], [block_x + 3, min_y + 101, block_z - 2]);
    let stepped = Volume::stepped([3, 5, 3], [block_x + 1, min_y + 37, block_z + 5], [3, 5, 2]);
    let column = Volume::blocks([1, height, 1], [block_x + 9, min_y, block_z + 4]);
    let single = Volume::blocks([1, 1, 1], [block_x + 2, 70, block_z + 11]);
    for named in &functions {
        out.columns(&format!("{prefix} cells"), &state, named, &mut cached, &cells);
        out.columns(&format!("{prefix} misaligned"), &state, named, &mut cached, &misaligned);
        out.columns(&format!("{prefix} stepped"), &state, named, &mut cached, &stepped);
        out.columns(&format!("{prefix} column"), &state, named, &mut cached, &column);
        out.columns(&format!("{prefix} single"), &state, named, &mut cached, &single);
    }
    let probes = [
        [block_x, min_y, block_z],
        [block_x + 5, min_y + 70, block_z + 9],
        [block_x + 5, min_y + 70, block_z + 9],
        [block_x + 5, min_y + 71, block_z + 9],
        [block_x + 15, min_y + height - 1, block_z + 15],
        [block_x + 16, min_y, block_z],
        [block_x - 1, 64, block_z - 1],
        [block_x + 9, 70, block_z + 4],
        [block_x + 40, 70, block_z + 40],
        [block_x + 40 + (1 << 26), 70, block_z + 40],
        [block_x + 40, 70 + 4096, block_z + 40],
        [block_x + 40, 70, block_z + 40 - (1 << 26)],
        [block_x + 4, min_y + 8, block_z + 4],
        [block_x + 2, 70, block_z + 11],
        [block_x + 2, 0, block_z + 11],
        [block_x - 300, 12, block_z + 77],
    ];
    out.points(&format!("{prefix} cached"), &state, &functions, &mut cached, &probes);
}


fn qualified(name: &str) -> String {
    if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") }
}

pub fn compare(vanilla: &[String], ours: &[String]) {
    let differing: Vec<_> = vanilla.iter().zip(ours).filter(|(expected, actual)| expected != actual).collect();
    for (expected, actual) in differing.iter().take(40) {
        println!("vanilla: {expected}
ours:    {actual}");
    }
    println!("{} of {} lines differ", differing.len(), vanilla.len());
    // Which outputs differ: each line's words up to its coordinates.
    let mut kinds: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for (expected, _) in &differing {
        let kind: Vec<&str> = expected.split(' ').take_while(|word| !word.contains(',') && !word.contains('=')).collect();
        *kinds.entry(kind.join(" ")).or_default() += 1;
    }
    for (kind, count) in &kinds {
        println!("differs {count}: {kind}");
    }
    compare_lines(vanilla, ours);
}
