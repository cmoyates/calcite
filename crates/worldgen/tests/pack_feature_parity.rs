#[path = "support/features.rs"]
mod features;
#[path = "support/pack_source.rs"]
mod pack_source;
#[path = "support/pack_world.rs"]
mod pack_world;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::Path;

use features::{blocks, print, terrain};
use pack_source::PackSource;
use pack_world::install_world;
use calcite_parity::{Helper, compare_lines};
use calcite_worldgen::biome::{biome, biome_names};
use calcite_worldgen::chunk::SECTION_BLOCKS;
use calcite_worldgen::definition::settings;
use calcite_worldgen::feature::defs::placed_names;
use calcite_worldgen::feature::{Decorator, Region};
use calcite_worldgen::{BiomeSource, CarverBiomes, LastResult, NoiseGenerator, ProtoChunk, RandomState};

const PACK_VARIABLE: &str = "FEATURE_PACK";
const BIOMES_VARIABLE: &str = "FEATURE_PACK_BIOMES";
const SEED: i64 = 0;
const CHUNKS: [[i32; 2]; 2] = [[0, 0], [7, -3]];
const OTHER_DIMENSIONS: [&str; 10] = [
    "minecraft:nether_wastes",
    "minecraft:soul_sand_valley",
    "minecraft:crimson_forest",
    "minecraft:warped_forest",
    "minecraft:basalt_deltas",
    "minecraft:the_end",
    "minecraft:end_highlands",
    "minecraft:end_midlands",
    "minecraft:small_end_islands",
    "minecraft:end_barrens",
];
const TERRAIN: &str = "terrain";
const FEATURE: &str = "feature";
const END_STATE: &str = "the chunks after every feature";
const SHOWN: usize = 60;

#[derive(Default)]
struct Run<'a> {
    terrain: Option<&'a str>,
    features: Vec<(&'a str, &'a str)>,
    rest: Vec<&'a str>,
}

fn runs(lines: &[String]) -> BTreeMap<(&str, &str), Run<'_>> {
    let mut found: BTreeMap<(&str, &str), Run> = BTreeMap::new();
    for line in lines {
        let mut words = line.splitn(4, ' ');
        let (Some(name), Some(chunk), Some(kind), Some(rest)) = (words.next(), words.next(), words.next(), words.next()) else {
            continue;
        };
        let run = found.entry((name, chunk)).or_default();
        match kind {
            TERRAIN => run.terrain = Some(rest),
            FEATURE => {
                let mut parts = rest.splitn(3, ' ');
                let (_, Some(id), Some(hash)) = (parts.next(), parts.next(), parts.next()) else {
                    continue;
                };
                run.features.push((id, hash));
            }
            _ => run.rest.push(line),
        }
    }
    found
}

fn report(vanilla: &[String], ours: &[String]) {
    let (vanilla, ours) = (runs(vanilla), runs(ours));
    let mut matched: BTreeSet<&str> = BTreeSet::new();
    let mut differing: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    for (key, expected) in &vanilla {
        let place = format!("{} {}", key.0, key.1);
        let Some(actual) = ours.get(key) else {
            continue;
        };
        reached.extend(expected.features.iter().map(|(id, _)| *id));
        if expected.terrain != actual.terrain {
            differing.entry(TERRAIN.to_owned()).or_default().push(place);
            continue;
        }
        let same = expected.features.iter().zip(&actual.features).take_while(|(left, right)| left == right).count();
        matched.extend(expected.features[..same].iter().map(|(id, _)| *id));
        match (expected.features.get(same), actual.features.get(same)) {
            (Some((id, _)), Some((other, _))) if id != other => differing.entry(format!("order: vanilla places {id} where ours places {other}")).or_default().push(place),
            (Some((id, _)), _) => differing.entry((*id).to_owned()).or_default().push(place),
            (None, Some((other, _))) => differing.entry(format!("order: ours also places {other}")).or_default().push(place),
            (None, None) if expected.rest != actual.rest => differing.entry(END_STATE.to_owned()).or_default().push(place),
            (None, None) => {}
        }
    }
    let differs = |id: &str| differing.contains_key(id);
    let clean: Vec<&str> = matched.iter().copied().filter(|id| !differs(id)).collect();
    let hidden: Vec<&str> = reached.iter().copied().filter(|id| !matched.contains(id) && !differs(id)).collect();
    println!("{} placed features ran, {} matched everywhere they were reached, {} differ, {} only ran after a difference", reached.len(), clean.len(), differing.len(), hidden.len());
    let mut worst: Vec<(&String, &Vec<String>)> = differing.iter().collect();
    worst.sort_by_key(|(_, places)| std::cmp::Reverse(places.len()));
    for (id, places) in worst.iter().take(SHOWN) {
        println!("differs: {id} in {} chunks, first {}", places.len(), places[0]);
    }
    println!("only after a difference: {}", hidden.join(" "));
}

#[test]
fn pack_features_match_vanilla() {
    calcite_parity::install_reference();
    let Ok(pack) = env::var(PACK_VARIABLE) else {
        println!("{PACK_VARIABLE} names no datapack folder, so there is nothing to compare");
        return;
    };
    install_world(&PackSource::new(&pack));
    let only = env::var(BIOMES_VARIABLE).ok();
    let wanted = |name: &str| only.as_ref().is_none_or(|only| only.split(',').any(|listed| listed == name));
    let names: Vec<&str> = biome_names().iter().copied().filter(|name| !OTHER_DIMENSIONS.contains(name) && wanted(name)).collect();
    let settings = settings("minecraft:overworld").expect("the overworld settings exist");
    let generator = NoiseGenerator::new(settings);
    let state = RandomState::new(SEED, settings);
    let mut out = Vec::new();
    for name in &names {
        let source = BiomeSource::Fixed(biome(name));
        let decorator = Decorator::new(&source);
        let mut carver_biomes = CarverBiomes::default();
        for pos in CHUNKS {
            let prefix = format!("{name} {},{}", pos[0], pos[1]);
            let mut chunks = terrain(SEED, "overworld", &state, &generator, &source, &mut LastResult::default(), &mut carver_biomes, pos);
            out.push(format!("{prefix} {TERRAIN} {}", blocks(&chunks)));
            let mut region = Region::new(SEED, generator.shape(), &mut chunks);
            decorator.decorate_observed(&mut region, &mut |_, _, _, _| {}, &mut |step, placed, region| {
                let id = placed_names().get(usize::from(placed)).copied().unwrap_or("inline");
                out.push(format!("{prefix} {FEATURE} {step} {id} {}", blocks(region.chunks())));
            });
            for (index, chunk) in chunks.iter().enumerate() {
                let offset = [index as i32 % 3 - 1, index as i32 / 3 - 1];
                print(&mut out, &format!("{prefix} {},{}", offset[0], offset[1]), chunk);
            }
        }
    }
    let mut args = vec![pack.as_str()];
    args.extend(&names);
    let vanilla = Helper {
        manifest_dir: env!("CARGO_MANIFEST_DIR"),
        source: "tests/FeatureParity.java",
        args: &args,
        input: &[],
        reads: &[Path::new(&pack)],
        writes: &[],
    }
    .run();
    report(&vanilla, &out);
    compare_lines(&vanilla, &out);
}
