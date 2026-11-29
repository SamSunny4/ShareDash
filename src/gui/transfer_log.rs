use chrono::Utc;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FILES: usize = 8;
static QUEUE: OnceLock<Option<mpsc::SyncSender<Value>>> = OnceLock::new();
static SKIPPED: AtomicU64 = AtomicU64::new(0);

pub(super) fn directory() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir).join("ShareDash").join("logs")
}

fn new_file(dir: &Path) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let name = format!("transfer-{}-{}.jsonl", Utc::now().format("%Y%m%dT%H%M%S%.6fZ"), std::process::id());
    let file = File::create(dir.join(name))?;
    let mut files: Vec<_> = fs::read_dir(dir)?.flatten().map(|e| e.path())
        .filter(|path| path.file_name().and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("transfer-") && s.ends_with(".jsonl"))).collect();
    files.sort();
    for old in files.iter().take(files.len().saturating_sub(MAX_FILES)) {
        let _ = fs::remove_file(old);
    }
    Ok(file)
}

pub(super) fn record(event: &'static str, details: Value) {
    let tx = QUEUE.get_or_init(|| {
        let dir = directory();
        let mut file = new_file(&dir).map_err(|e| tracing::warn!("Could not create transfer log: {e}")).ok()?;
        let (tx, rx) = mpsc::sync_channel::<Value>(2048);
        std::thread::Builder::new().name("transfer-log".into()).spawn(move || {
            let mut size = 0u64;
            for mut entry in rx {
                let skipped = SKIPPED.swap(0, Ordering::Relaxed);
                if skipped > 0 { entry["skipped_events"] = json!(skipped); }
                let mut line = entry.to_string();
                line.push('\n');
                if size >= MAX_BYTES {
                    match new_file(&dir) {
                        Ok(next) => { file = next; size = 0; }
                        Err(e) => { tracing::warn!("Could not rotate transfer log: {e}"); break; }
                    }
                }
                if let Err(e) = file.write_all(line.as_bytes()) {
                    tracing::warn!("Could not write transfer log: {e}");
                    break;
                }
                size += line.len() as u64;
            }
        }).ok()?;
        Some(tx)
    });
    if let Some(tx) = tx {
        let entry = json!({"utc": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "event": event, "details": details});
        if tx.try_send(entry).is_err() { SKIPPED.fetch_add(1, Ordering::Relaxed); }
    }
}
