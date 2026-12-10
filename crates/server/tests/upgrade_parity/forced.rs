use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use calcite_nbt::{Accounter, Compound, Tag, read_named, write_named};

const RADIUS: i32 = 1;
const TICKING_MARGIN: i32 = 1;
const FULL_MARGIN: i32 = 2;
const RANDOM_TICK_SPEED: &str = "randomTickSpeed";

pub struct Area {
    x: i32,
    z: i32,
    radius: i32,
    ticking_kept: bool,
}

impl Area {
    pub fn is_full(&self, x: i32, z: i32) -> bool {
        self.within(x, z, FULL_MARGIN) && (self.ticking_kept || !self.is_ticking(x, z))
    }

    /// The outermost full ring: it borders old chunks still short of full.
    pub fn is_full_edge(&self, x: i32, z: i32) -> bool {
        self.within(x, z, FULL_MARGIN) && !self.within(x, z, FULL_MARGIN - 1)
    }

    pub fn is_ticking(&self, x: i32, z: i32) -> bool {
        self.within(x, z, TICKING_MARGIN)
    }

    fn within(&self, x: i32, z: i32, margin: i32) -> bool {
        (x - self.x).abs() <= self.radius + margin && (z - self.z).abs() <= self.radius + margin
    }

    fn chunks(&self) -> impl Iterator<Item = i64> + '_ {
        (self.x - self.radius..=self.x + self.radius)
            .flat_map(move |x| (self.z - self.radius..=self.z + self.radius).map(move |z| pack(x, z)))
    }
}

pub fn force_chunks(world: &Path, sites: Option<&[(i32, i32)]>) -> Vec<Area> {
    let level = read(&world.join("level.dat")).expect("the old world has a level.dat");
    let data = level.compound("Data").expect("level.dat has Data");
    let (x, z) = spawn(data);
    let version = data.get("DataVersion").and_then(Tag::int_value).unwrap_or(-1);
    let path = world.join("data/chunks.dat");
    let mut root = read(&path).unwrap_or_else(|| {
        let mut root = Compound::new();
        root.insert("DataVersion".to_owned(), Tag::Int(version));
        root
    });
    let mut saved = root.compound("data").cloned().unwrap_or_default();
    let areas: Vec<Area> = match sites {
        Some(sites) => sites.iter().map(|&(x, z)| Area { x, z, radius: 0, ticking_kept: false }).collect(),
        None => vec![Area { x: x >> 4, z: z >> 4, radius: RADIUS, ticking_kept: true }],
    };
    let forced = areas.iter().flat_map(Area::chunks).collect();
    saved.insert("Forced".to_owned(), Tag::LongArray(forced));
    root.insert("data".to_owned(), Tag::Compound(saved));
    write(&path, &root);
    areas
}

pub fn stop_random_ticks(world: &Path) {
    let path = world.join("level.dat");
    let mut level = read(&path).expect("the old world has a level.dat");
    let Some(Tag::Compound(data)) = level.get_mut("Data") else { return };
    let mut rules = data.compound("GameRules").cloned().unwrap_or_default();
    rules.insert(RANDOM_TICK_SPEED.to_owned(), Tag::String("0".to_owned()));
    data.insert("GameRules".to_owned(), Tag::Compound(rules));
    write(&path, &level);
}

fn spawn(data: &Compound) -> (i32, i32) {
    match data.compound("spawn").and_then(|spawn| spawn.int_array("pos")) {
        Some([x, _, z]) => (*x, *z),
        _ => (data.int("SpawnX").unwrap_or(0), data.int("SpawnZ").unwrap_or(0)),
    }
}

fn pack(x: i32, z: i32) -> i64 {
    (i64::from(x) & 0xFFFF_FFFF) | ((i64::from(z) & 0xFFFF_FFFF) << 32)
}

pub fn read(path: &Path) -> Option<Compound> {
    let bytes = fs::read(path).ok()?;
    let mut raw = Vec::new();
    GzDecoder::new(bytes.as_slice()).read_to_end(&mut raw).ok()?;
    read_named(&raw, &mut Accounter::unlimited()).ok()
}

pub fn write(path: &Path, root: &Compound) {
    let mut written = Vec::new();
    write_named(root, &mut written);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&written).expect("gzip writes to memory");
    fs::create_dir_all(path.parent().expect("a data folder")).expect("the data folder is writable");
    fs::write(path, encoder.finish().expect("gzip finishes")).expect("the forced chunks file is writable");
}
