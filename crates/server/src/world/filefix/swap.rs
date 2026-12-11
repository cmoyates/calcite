use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use calcite_java::uuid::{random_uuid, uuid_to_string};

use super::super::session_lock::SessionLock;
use crate::log;
use crate::log::MAIN_THREAD;

pub const FILE_FIX_FOLDER: &str = "filefix";
pub const NEW_WORLD: &str = "new_world";
pub const IN_PROGRESS: &str = "upgrade_in_progress.json";
const UPGRADED_SUFFIX: &str = " upgraded";
const OUTDATED_SUFFIX: &str = " OUTDATED";
const ABORTED: &str = "net.minecraft.util.filefix.AbortedFileFixException";
const ATOMIC_MOVE_UNSUPPORTED: &str = "net.minecraft.util.filefix.AtomicMoveNotSupportedFileFixException";

#[derive(Clone, Copy)]
pub struct Capabilities {
    pub atomic_move: bool,
    pub hard_links: bool,
}

impl Capabilities {
    pub fn detect(dir: &Path) -> io::Result<Capabilities> {
        Ok(Capabilities { atomic_move: probe(dir, |from, to| fs::rename(from, to))?, hard_links: probe(dir, |from, to| fs::hard_link(from, to))? })
    }

    pub fn require_atomic_move(self) -> io::Result<()> {
        match self.atomic_move {
            true => Ok(()),
            false => Err(io::Error::new(io::ErrorKind::Unsupported, ATOMIC_MOVE_UNSUPPORTED)),
        }
    }

    fn announce(self) {
        log::info_from(
            MAIN_THREAD,
            &format!("File system capabilities: FileSystemCapabilities[atomicMove={}, hardLinks={}]", self.atomic_move, self.hard_links),
        );
    }
}

fn probe(dir: &Path, operation: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<bool> {
    let source = dir.join(random_name()?);
    let target = dir.join(random_name()?);
    fs::File::create_new(&source)?;
    let supported = operation(&source, &target).is_ok();
    remove_if_present(&source)?;
    remove_if_present(&target)?;
    Ok(supported)
}

fn random_name() -> io::Result<String> {
    random_uuid().map(uuid_to_string).map_err(|error| io::Error::other(error.to_string()))
}

pub enum SwapFailure {
    Aborted(io::Error),
    Failed(io::Error),
}

impl From<io::Error> for SwapFailure {
    fn from(error: io::Error) -> SwapFailure {
        SwapFailure::Failed(error)
    }
}

pub struct FileMove {
    pub from: PathBuf,
    pub to: PathBuf,
}

pub fn read_moves(world: &Path, temp_world: &Path, file: &Path) -> io::Result<Vec<FileMove>> {
    let text = fs::read_to_string(file)?;
    let json: Value = serde_json::from_str(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let moves = json.get("moves").and_then(Value::as_array).ok_or_else(|| invalid("No key moves in MapLike"))?;
    moves
        .iter()
        .map(|entry| {
            Ok(FileMove {
                from: world.join(guarded(entry.get("from").and_then(Value::as_str).ok_or_else(|| invalid("No key from in MapLike"))?)?),
                to: temp_world.join(guarded(entry.get("to").and_then(Value::as_str).ok_or_else(|| invalid("No key to in MapLike"))?)?),
            })
        })
        .collect()
}

fn guarded(text: &str) -> io::Result<PathBuf> {
    let mut normalized = PathBuf::new();
    for component in Path::new(text).components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir if normalized.pop() => {}
            Component::ParentDir => return Err(invalid(&format!("Illegal path traversal: {text}"))),
            Component::RootDir | Component::Prefix(_) => return Err(invalid(&format!("Illegal absolute path: {text}"))),
        }
    }
    match normalized.as_os_str().is_empty() {
        true => Err(invalid(&format!("Path is empty: {text}"))),
        false => Ok(normalized),
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("java.lang.IllegalStateException: {message}"))
}

fn announce_new_world_moved(capabilities: Capabilities) {
    if capabilities.hard_links {
        log::info_from(MAIN_THREAD, "Moving new hardlinked world to top level");
    } else {
        log::info_from(MAIN_THREAD, "Moving files into new file structure");
        log::info_from(MAIN_THREAD, "Moving new world to top level");
        log::info_from(MAIN_THREAD, "Complete move");
    }
}

pub fn swap_in(world: &Path, level_id: &str, lock: &mut SessionLock, moves: &[FileMove], temp_world: &Path, file_fix: &Path) -> Result<(), SwapFailure> {
    let capabilities = Capabilities::detect(file_fix).map_err(aborted)?;
    let saves = world.parent().unwrap_or(Path::new("."));
    let name = world.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let upgraded = saves.join(available_name(saves, &format!("{name}{UPGRADED_SUFFIX}")));
    let outdated = saves.join(available_name(saves, &format!("{name}{OUTDATED_SUFFIX}")));
    capabilities.require_atomic_move()?;
    capabilities.announce();
    let in_progress = file_fix.join(IN_PROGRESS);
    match capabilities.hard_links {
        true => link_files(moves),
        false => write_moves(moves, world, temp_world, &in_progress),
    }
    .map_err(aborted)?;
    log::info_from(MAIN_THREAD, &format!("Applying file structure changes for world \"{level_id}\""));
    announce_new_world_moved(capabilities);
    if !capabilities.hard_links {
        move_files(moves).map_err(aborted)?;
    }
    fs::rename(temp_world, &upgraded).map_err(aborted)?;
    if !capabilities.hard_links {
        remove_if_present(&in_progress)?;
    }
    log::info_from(MAIN_THREAD, "Start cleanup");
    if let Err(error) = remove_if_present(&world.join("level.dat")).and_then(|()| remove_if_present(&world.join("level.dat_old"))) {
        log::warn_from(MAIN_THREAD, &format!("Failed to delete outdated level.dat files: \n{error}"));
    }
    lock.release();
    log::info_from(MAIN_THREAD, "Moving out old world folder");
    if let Err(error) = fs::rename(world, &outdated) {
        log::warn_from(MAIN_THREAD, &format!("Failed to move outdated world folder out of the way; will try to delete instead: \n{error}"));
        fs::remove_dir_all(world)?;
    }
    log::info_from(MAIN_THREAD, "Moving in new world folder");
    fs::rename(&upgraded, world)?;
    lock.acquire().map_err(io::Error::other)?;
    log::info_from(MAIN_THREAD, &format!("Done applying file structure changes for world \"{level_id}\". Cleaning up outdated data..."));
    if outdated.exists()
        && let Err(error) = fs::remove_dir_all(&outdated)
    {
        log::warn_from(MAIN_THREAD, &format!("Failed to clean up old world folder\n{error}"));
    }
    log::info_from(MAIN_THREAD, &format!("Upgrade done for world \"{level_id}\""));
    Ok(())
}

fn write_moves(moves: &[FileMove], world: &Path, temp_world: &Path, file: &Path) -> io::Result<()> {
    let relative = |path: &Path, base: &Path| -> io::Result<String> {
        path.strip_prefix(base).map(|path| path.to_string_lossy().into_owned()).map_err(|error| io::Error::other(error.to_string()))
    };
    let entries = moves
        .iter()
        .map(|file_move| Ok(json!({ "from": relative(&file_move.from, world)?, "to": relative(&file_move.to, temp_world)? })))
        .collect::<io::Result<Vec<Value>>>()?;
    let text = serde_json::to_string_pretty(&json!({ "moves": entries })).map_err(|error| io::Error::other(error.to_string()))?;
    let mut output = fs::OpenOptions::new().write(true).create(true).truncate(false).open(file)?; // vanilla writeMoves: CREATE, WRITE, DSYNC, no TRUNCATE_EXISTING
    output.write_all(text.as_bytes())?;
    output.sync_data()
}

fn link_files(moves: &[FileMove]) -> io::Result<()> {
    for file_move in moves {
        if file_move.to.exists() {
            continue;
        }
        if !file_move.from.is_file() {
            return Err(io::Error::other(format!("java.lang.IllegalStateException: Not a regular file: {}", file_move.from.display())));
        }
        fs::hard_link(&file_move.from, &file_move.to)?;
    }
    Ok(())
}

fn move_files(moves: &[FileMove]) -> io::Result<()> {
    for file_move in moves {
        if file_move.from.exists() || !file_move.to.exists() {
            if !file_move.from.is_file() {
                return Err(io::Error::other(format!("java.io.IOException: Not a regular file: {}", file_move.from.display())));
            }
            fs::rename(&file_move.from, &file_move.to)?;
        }
    }
    Ok(())
}

fn aborted(error: io::Error) -> SwapFailure {
    SwapFailure::Aborted(io::Error::other(format!("{ABORTED}: {error}")))
}

fn available_name(folder: &Path, name: &str) -> String {
    let mut candidate = name.to_owned();
    let mut count = 1;
    while folder.join(&candidate).exists() {
        candidate = format!("{name} ({count})");
        count += 1;
    }
    candidate
}

pub fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
