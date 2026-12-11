use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use calcite_vanilla::Vanilla;

use crate::SERVER_MAIN;

const FOLDER: &str = "quick-start";
const AGENT_PREFIX: &str = "-javaagent:";
const AGENT_MODULES: [&str; 2] = ["--add-modules", "java.instrument"];
const TRAINING_PROPERTIES: &str = "server-port=0\nonline-mode=false\nlevel-type=flat\n";
const TRAINING_EULA: &str = "eula=true\n";
const READY: &str = "Done (";
const STOP: &[u8] = b"stop\n";
const SHOWN_LINES: usize = 20;

#[derive(Clone, Copy)]
pub enum Launch {
    Main,
    Agent,
}

impl Launch {
    pub fn of(jvm_args: &[String]) -> Launch {
        if jvm_args.iter().any(|arg| arg.starts_with(AGENT_PREFIX)) { Launch::Agent } else { Launch::Main }
    }

    fn name(self) -> &'static str {
        match self {
            Launch::Main => "main",
            Launch::Agent => "agent",
        }
    }
}

pub fn flag(vanilla: &Vanilla, launch: Launch) -> OsString {
    static CACHES: [OnceLock<PathBuf>; 2] = [OnceLock::new(), OnceLock::new()];
    let cache = CACHES[launch as usize].get_or_init(|| ready(vanilla, launch));
    cache_flag("-XX:AOTCache=", cache)
}

fn cache_flag(option: &str, cache: &Path) -> OsString {
    let mut flag = OsString::from(option);
    flag.push(cache);
    flag
}

fn ready(vanilla: &Vanilla, launch: Launch) -> PathBuf {
    let dir = vanilla.dir().join(FOLDER);
    fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("cannot create {}: {error}", dir.display()));
    let name = launch.name();
    let cache = dir.join(format!("{name}.aot"));
    let key_path = dir.join(format!("{name}.key"));
    let key = key(vanilla);
    if is_current(&cache, &key_path, &key) {
        return cache;
    }
    let lock_path = dir.join(format!("{name}.lock"));
    let lock = File::create(&lock_path).unwrap_or_else(|error| panic!("cannot create {}: {error}", lock_path.display()));
    lock.lock().unwrap_or_else(|error| panic!("cannot lock {}: {error}", lock_path.display()));
    if !is_current(&cache, &key_path, &key) {
        train(vanilla, launch, &dir, &cache);
        fs::write(&key_path, &key).unwrap_or_else(|error| panic!("cannot write {}: {error}", key_path.display()));
    }
    cache
}

fn is_current(cache: &Path, key_path: &Path, key: &str) -> bool {
    cache.is_file() && fs::read_to_string(key_path).is_ok_and(|saved| saved == key)
}

fn key(vanilla: &Vanilla) -> String {
    let mut key = String::from(TRAINING_PROPERTIES);
    let mut files = vec![crate::shelf::java(vanilla)];
    files.extend(vanilla.classpath());
    for file in files {
        let metadata = fs::metadata(&file).unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .unwrap_or_else(|| panic!("{} has no modification time", file.display()));
        writeln!(key, "{} {} {}", file.display(), metadata.len(), modified.as_nanos()).expect("writing to a string works");
    }
    key
}

fn train(vanilla: &Vanilla, launch: Launch, dir: &Path, cache: &Path) {
    let name = launch.name();
    let fresh = dir.join(format!("{name}.aot.new"));
    let folder = dir.join(format!("{name}-training"));
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap_or_else(|error| panic!("cannot clear {}: {error}", folder.display()));
    }
    fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("cannot create {}: {error}", folder.display()));
    fs::write(folder.join("eula.txt"), TRAINING_EULA).expect("the training folder is writable");
    fs::write(folder.join("server.properties"), TRAINING_PROPERTIES).expect("the training folder is writable");
    let classpath = std::env::join_paths(vanilla.classpath()).expect("classpath entries contain a separator");
    let mut command = Command::new(crate::shelf::java(vanilla));
    command.arg(cache_flag("-XX:AOTCacheOutput=", &fresh));
    if matches!(launch, Launch::Agent) {
        command.args(AGENT_MODULES);
    }
    command.arg("-cp").arg(classpath).args([SERVER_MAIN, "nogui"]);
    let mut child = command
        .current_dir(&folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("cannot start java to train the {name} start: {error}"));
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut lines = Vec::new();
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if line.contains(READY) {
            stdin.write_all(STOP).unwrap_or_else(|error| panic!("cannot stop the training server: {error}"));
        }
        lines.push(line);
    }
    let status = child.wait().unwrap_or_else(|error| panic!("the {name} training run did not finish: {error}"));
    assert!(
        status.success() && fresh.is_file(),
        "training the {name} start failed with {status}: {:?}",
        &lines[lines.len().saturating_sub(SHOWN_LINES)..]
    );
    fs::rename(&fresh, cache).unwrap_or_else(|error| panic!("cannot place {}: {error}", cache.display()));
    fs::remove_dir_all(&folder).unwrap_or_else(|error| panic!("cannot remove {}: {error}", folder.display()));
}
