use std::env;
use std::fmt::Write;
use std::path::Path;

use serde_json::{Map, Value};

use crate::extractor::Extraction;
use crate::read_json;

pub const EXTRACTION: Extraction = Extraction { source: "build/BlockSounds.java", outputs: &["block_sounds.json"] };
const TYPE_BITS: u64 = 1 << 12;

pub fn generate(
    state_count: usize,
    out: &mut String,
) {
    let out_dir = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let extracted = Path::new(&out_dir).join(EXTRACTION.outputs[0]);
    let sounds: Map<String, Value> = read_json(&extracted);
    let kinds = sounds["types"].as_array().expect("sound types are a list");
    let wooden: Vec<&str> = kinds
        .iter()
        .map(|kind| if kind[3].as_u64() == Some(1) { "true" } else { "false" })
        .collect();
    let types: Vec<String> = kinds
        .iter()
        .map(|kind| {
            let fields: Vec<i64> = kind
                .as_array()
                .expect("a sound type is a list")
                .iter()
                .map(|field| field.as_i64().expect("sound type fields are numbers"))
                .collect();
            let [step, volume, pitch, _] = fields[..] else {
                panic!("a sound type is [step sound, volume, pitch, wooden]");
            };
            // -1: the sound set has no step sound.
            let step = if step < 0 { "None".to_owned() } else { format!("Some({step})") };
            format!("({step},f32::from_bits({volume:#x}),f32::from_bits({pitch:#x}))")
        })
        .collect();
    assert!(
        (types.len() as u64) < TYPE_BITS,
        "sound type ids fit below the flags"
    );
    let states: Vec<String> = sounds["states"]
        .as_array()
        .expect("sound states are a list")
        .iter()
        .map(|state| {
            let fields: Vec<u64> = state
                .as_array()
                .expect("a sound state is a list")
                .iter()
                .map(|field| field.as_u64().expect("sound state fields are numbers"))
                .collect();
            let [kind, _] = fields[..] else {
                panic!("a sound state is [sound type, block]");
            };
            kind.to_string()
        })
        .collect();
    assert_eq!(
        states.len(),
        state_count,
        "the sound extractor and blocks.json disagree on the state count"
    );
    writeln!(
        out,
        "pub static SOUND_TYPES: [(Option<u32>, f32, f32); {}] = [{}];",
        types.len(),
        types.join(",")
    )
    .unwrap();
    writeln!(
        out,
        "pub static WOODEN_SOUND_TYPES: [bool; {}] = [{}];",
        wooden.len(),
        wooden.join(",")
    )
    .unwrap();
    writeln!(
        out,
        "pub static STATE_SOUNDS: [u16; {}] = [{}];",
        states.len(),
        states.join(",")
    )
    .unwrap();
}
