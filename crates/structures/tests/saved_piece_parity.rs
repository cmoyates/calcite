use calcite_brigadier::StringReader;
use calcite_nbt::Tag;
use calcite_parity::{compare_lines, run_java};
use calcite_structures::{Problem, StructureStart};

const CASES: &str = include_str!("saved_pieces.snbt");
const ERROR: &str = "ERROR]: ";
const PRINTED: &str = "INFO]: [STDOUT]: ";

fn ours() -> Vec<String> {
    let mut out = Vec::new();
    for (index, line) in CASES.lines().enumerate() {
        let Ok(Tag::Compound(tag)) = calcite_snbt::parse::<calcite_snbt::Problem>(&mut StringReader::new(line)) else {
            panic!("case {index} is a compound");
        };
        out.push(format!("case {index} loads"));
        let mut problems = Vec::new();
        let name = tag.string("id").unwrap_or_default();
        let name = if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") };
        let start = calcite_structures::definition::structure_index(&name).and_then(|structure| StructureStart::load(&tag, 0, structure, &mut problems));
        for problem in problems {
            match problem {
                Problem::Error(message) => out.push(format!("error {}", without_structure_identity(&message))),
                Problem::Warning(message) => out.push(format!("warning {message}")),
            }
        }
        let chunk = [tag.int("ChunkX").unwrap_or(0), tag.int("ChunkZ").unwrap_or(0)];
        out.push(format!("case {index} saved {}", start.map_or_else(|| "nothing".to_owned(), |start| start.save(chunk).to_string())));
    }
    out
}

/// Vanilla logs a start without pieces with the structure's object identity (`JigsawStructure@1d0b8d3c`).
fn without_structure_identity(message: &str) -> String {
    match message.strip_prefix("Structure ").and_then(|rest| rest.strip_suffix(" had no pieces")) {
        Some(_) => "Structure <structure> had no pieces".to_owned(),
        None => message.to_owned(),
    }
}

fn vanilla() -> Vec<String> {
    run_java(env!("CARGO_MANIFEST_DIR"), "tests/SavedPieceParity.java", &[], CASES.as_bytes())
        .into_iter()
        .filter_map(|line| match line.split_once(ERROR) {
            Some((_, message)) => Some(format!("error {}", without_structure_identity(message))),
            None => line.split_once(PRINTED).map(|(_, printed)| printed.to_owned()),
        })
        .collect()
}

#[test]
fn saved_pieces_load_like_vanilla() {
    calcite_parity::install_reference();
    calcite_registries::install_vanilla();
    let (vanilla, ours) = (vanilla(), ours());
    for (expected, actual) in vanilla.iter().zip(&ours).filter(|(expected, actual)| expected != actual) {
        println!("vanilla: {expected}\nours:    {actual}");
    }
    assert_eq!(vanilla.len(), ours.len(), "vanilla printed {} lines and ours {}", vanilla.len(), ours.len());
    compare_lines(&vanilla, &ours);
}
