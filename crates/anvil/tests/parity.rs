use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use calcite_anvil::{Compression, RegionFile};
use calcite_nbt::{Accounter, Compound, Tag, read_named, write_named};
use calcite_parity::Helper;
use calcite_random::{LegacyRandom, RandomSource};

enum Op {
    Write { x: i32, z: i32, chunk: Compound },
    Clear { x: i32, z: i32 },
}

fn chunk(random: &mut LegacyRandom, longs: i32) -> Compound {
    let mut chunk = Compound::new();
    chunk.insert("DataVersion".to_owned(), Tag::Int(random.next_int()));
    chunk.insert(
        "status".to_owned(),
        Tag::String("minecraft:full".to_owned()),
    );
    let data = (0..longs).map(|_| random.next_long()).collect();
    chunk.insert("Data".to_owned(), Tag::LongArray(data));
    chunk
}

fn script() -> Vec<Op> {
    let mut random = LegacyRandom::new(42);
    let mut ops = Vec::new();
    let mut positions = Vec::new();
    for _ in 0..40 {
        let (x, z) = (random.next_int_bounded(32), random.next_int_bounded(32));
        let longs = if random.next_boolean() {
            random.next_int_bounded(8)
        } else {
            500 + random.next_int_bounded(4500)
        };
        ops.push(Op::Write {
            x,
            z,
            chunk: chunk(&mut random, longs),
        });
        positions.push((x, z));
    }
    for &(x, z) in positions.iter().step_by(4) {
        let longs = random.next_int_bounded(9000);
        ops.push(Op::Write {
            x,
            z,
            chunk: chunk(&mut random, longs),
        });
    }
    for &(x, z) in positions.iter().skip(1).step_by(8) {
        ops.push(Op::Clear { x, z });
    }
    ops.push(Op::Write {
        x: 31,
        z: 31,
        chunk: chunk(&mut random, 200_000),
    });
    ops.push(Op::Write {
        x: 31,
        z: 31,
        chunk: chunk(&mut random, 10),
    });
    ops.push(Op::Write {
        x: 0,
        z: 31,
        chunk: chunk(&mut random, 200_000),
    });
    ops
}

fn expected(ops: &[Op]) -> HashMap<(i32, i32), Compound> {
    let mut chunks = HashMap::new();
    for op in ops {
        match op {
            Op::Write { x, z, chunk } => {
                chunks.insert((*x, *z), chunk.clone());
            }
            Op::Clear { x, z } => {
                chunks.remove(&(*x, *z));
            }
        }
    }
    chunks
}

fn nbt(chunk: &Compound) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_named(chunk, &mut bytes);
    bytes
}

fn parse(bytes: &[u8]) -> Compound {
    read_named(bytes, &mut Accounter::unlimited()).expect("chunk NBT parses")
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("calcite-anvil-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir is writable");
    dir
}

fn forget_write_times(region: &Path) {
    let mut bytes = fs::read(region).expect("the region is readable");
    bytes[WRITE_TIMES].fill(0);
    fs::write(region, bytes).expect("the region is writable");
}

const WRITE_TIMES: std::ops::Range<usize> = 4096..8192;
const COMPRESSIONS: [Compression; 4] = [Compression::Deflate, Compression::Gzip, Compression::None, Compression::Lz4];

#[test]
fn vanilla_reads_our_regions() {
    let ops = script();
    let expected = expected(&ops);
    for compression in COMPRESSIONS {
        let dir = fresh_dir(&format!("ours-{}", compression.id()));
        let path = dir.join("r.0.0.mca");
        let (mut region, problems) = RegionFile::open(&path, compression).expect("region opens");
        assert!(problems.is_empty());
        for op in &ops {
            match op {
                Op::Write { x, z, chunk } => region
                    .write_chunk(*x, *z, &nbt(chunk))
                    .expect("chunk writes"),
                Op::Clear { x, z } => region.clear(*x, *z).expect("chunk clears"),
            }
        }
        region.close().expect("region closes");
        let path_text = path.to_string_lossy().into_owned();
        forget_write_times(&path);
        let vanilla = Helper {
            manifest_dir: env!("CARGO_MANIFEST_DIR"),
            source: "tests/RegionParity.java",
            args: &["read", &path_text],
            input: &[],
            reads: &[&dir],
            writes: &[],
        }
        .run();
        assert_eq!(vanilla.len(), 1024);
        for line in &vanilla {
            let mut parts = line.split(' ').skip(1);
            let x: i32 = parts.next().and_then(|part| part.parse().ok()).expect("x");
            let z: i32 = parts.next().and_then(|part| part.parse().ok()).expect("z");
            let content = parts.next().expect("content");
            match expected.get(&(x, z)) {
                None => assert_eq!(
                    content, "absent",
                    "{compression:?} chunk {x} {z} should be absent"
                ),
                Some(chunk) => {
                    let bytes: Vec<u8> = (0..content.len())
                        .step_by(2)
                        .map(|index| {
                            u8::from_str_radix(&content[index..index + 2], 16).expect("hex")
                        })
                        .collect();
                    assert!(
                        parse(&bytes) == *chunk,
                        "{compression:?} chunk {x} {z} differs in vanilla"
                    );
                }
            }
        }
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn we_read_vanilla_regions() {
    let ops = script();
    let expected = expected(&ops);
    let mut input = (ops.len() as i32).to_be_bytes().to_vec();
    for op in &ops {
        match op {
            Op::Write { x, z, chunk } => {
                let bytes = nbt(chunk);
                input.push(1);
                input.extend_from_slice(&x.to_be_bytes());
                input.extend_from_slice(&z.to_be_bytes());
                input.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
                input.extend_from_slice(&bytes);
            }
            Op::Clear { x, z } => {
                input.push(2);
                input.extend_from_slice(&x.to_be_bytes());
                input.extend_from_slice(&z.to_be_bytes());
            }
        }
    }
    for compression in COMPRESSIONS {
        let dir = fresh_dir(&format!("vanilla-{}", compression.id()));
        let path = dir.join("r.0.0.mca");
        let path_text = path.to_string_lossy().into_owned();
        let id = compression.id().to_string();
        Helper {
            manifest_dir: env!("CARGO_MANIFEST_DIR"),
            source: "tests/RegionParity.java",
            args: &["write", &path_text, &id],
            input: &input,
            reads: &[],
            writes: &[&dir],
        }
        .run();
        assert!(
            dir.join("c.0.31.mcc").is_file(),
            "vanilla should store the oversized chunk externally"
        );
        let (mut region, problems) = RegionFile::open(&path, compression).expect("region opens");
        assert!(problems.is_empty(), "{problems:?}");
        for z in 0..32 {
            for x in 0..32 {
                let ours = region.read_chunk(x, z).expect("chunk reads");
                match (expected.get(&(x, z)), ours) {
                    (None, None) => {}
                    (Some(chunk), Some(bytes)) => {
                        assert!(
                            parse(&bytes) == *chunk,
                            "{compression:?} chunk {x} {z} differs from vanilla"
                        )
                    }
                    (wanted, found) => panic!(
                        "{compression:?} chunk {x} {z}: expected present={}, found present={}",
                        wanted.is_some(),
                        found.is_some()
                    ),
                }
            }
        }
        region.close().expect("region closes");
        let _ = fs::remove_dir_all(dir);
    }
}
