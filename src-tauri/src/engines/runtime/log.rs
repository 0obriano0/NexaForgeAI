use regex::Regex;
use std::{collections::VecDeque, fs::{self,File,OpenOptions}, io::{BufRead,BufReader,Read,Seek,SeekFrom,Write}, path::{Path,PathBuf},
    sync::{atomic::{AtomicBool,Ordering},Arc,Mutex,OnceLock}, thread, time::{SystemTime,UNIX_EPOCH}};

pub(super) struct Log { dir: PathBuf, lines: Mutex<VecDeque<String>>, rewrite_on_push: AtomicBool }

const MAX_ENTRIES: usize = 180;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_MESSAGE_BYTES: usize = 1400; // 180 timestamped records fit in 256 KiB.

fn remember(lines: &mut VecDeque<String>, line: String) {
    if lines.len() == MAX_ENTRIES { lines.pop_front(); }
    lines.push_back(line);
}

fn restore(path: &Path) -> std::io::Result<VecDeque<String>> {
    let mut file = File::open(path)?;
    let offset = file.metadata()?.len().saturating_sub(MAX_FILE_BYTES);
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes)?;
    let mut lines = VecDeque::new();
    for (index, record) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
        // A tail read can start mid-record, and a crash can leave a partial final write.
        if (index == 0 && offset > 0) || !record.ends_with(b"\n") { continue; }
        let Ok(record) = std::str::from_utf8(record) else { continue };
        let Some((stamp, message)) = record.trim_end_matches(['\r','\n']).strip_prefix('[')
            .and_then(|s| s.split_once("] ")) else { continue };
        if let Ok(stamp) = stamp.parse::<u64>() {
            remember(&mut lines, format!("[{stamp}] {}", sanitize(message)));
        }
    }
    Ok(lines)
}

pub(super) fn sanitize(line: &str) -> String {
    static PRIVATE: OnceLock<Regex> = OnceLock::new();
    static PATH: OnceLock<Regex> = OnceLock::new();
    static KEY: OnceLock<Regex> = OnceLock::new();
    let clean: String = line.chars().filter(|c| !c.is_control()).collect();
    let lower = clean.to_ascii_lowercase();
    if ["prompt", "authorization", "bearer", "password", "secret", "messages", "template", "金鑰", "密鑰", "密碼", "憑證", "令牌", "權杖", "token", "apikey", "api-key", "api_key", "api key", "cookie", "@"].iter().any(|s| lower.contains(s))
        || KEY.get_or_init(|| Regex::new(r#"(?i)(?:key|credential|passwd)["'\s]*[:=]|\b[0-9a-f]{64}\b"#).unwrap()).is_match(&clean) {
        return "已遮蔽敏感日誌。".into();
    }
    let clean = PATH.get_or_init(|| Regex::new(r"(?i)(?:[a-z]:[\\/]|\\\\).*$").unwrap()).replace_all(&clean, "[本機路徑]");
    let clean = PRIVATE.get_or_init(|| Regex::new(r"(?i)(https?://\S+|(?:hf_|sk-|ghp_|github_pat_)[a-z0-9_-]+)").unwrap())
        .replace_all(&clean, "[已遮蔽]");
    let mut end = clean.len().min(MAX_MESSAGE_BYTES);
    while !clean.is_char_boundary(end) { end -= 1; }
    clean[..end].to_owned()
}

impl Log {
    pub fn new(dir: PathBuf) -> Self {
        let lines = restore(&dir.join("llama-server.log")).unwrap_or_default();
        Self { dir, lines: Mutex::new(lines), rewrite_on_push: AtomicBool::new(true) }
    }
    pub fn entries(&self) -> Vec<String> { self.lines.lock().unwrap().iter().cloned().collect() }
    pub fn push(&self, message: &str) {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let line = format!("[{time}] {}", sanitize(message));
        let mut lines = self.lines.lock().unwrap();
        remember(&mut lines, line.clone());
        let path = self.dir.join("llama-server.log");
        let append = !self.rewrite_on_push.load(Ordering::Relaxed)
            && path.metadata().map(|m| m.len() <= MAX_FILE_BYTES - line.len() as u64 - 1).unwrap_or(true);
        let result = fs::create_dir_all(&self.dir).and_then(|_| OpenOptions::new().create(true)
            .write(true).append(append).truncate(!append).open(path)).and_then(|mut f| {
                if append { return writeln!(f,"{line}"); }
                for entry in lines.iter() { writeln!(f,"{entry}")?; }
                Ok(())
            });
        self.rewrite_on_push.store(result.is_err(), Ordering::Relaxed);
        if result.is_err() {
            remember(&mut lines,"無法寫入引擎日誌檔。".into());
        }
    }
}

#[derive(Default)]
pub(super) struct Evidence { pub layers:u32, pub full: bool, pub cuda: bool, pub error: Option<String>, pub private: bool }

impl Evidence {
    fn observe(&mut self, line: &str, log: &Log) {
        let lower = line.to_ascii_lowercase();
        if self.private {
            // Runtime diagnostics may echo request content. Retain the error
            // category, never the raw line once the server has seen a prompt.
            let category = if lower.contains("out of memory") || lower.contains("cudamalloc failed") {
                "引擎回報記憶體配置失敗。"
            } else if lower.contains("cuda error") {
                "引擎回報 CUDA 運算失敗。"
            } else if lower.contains("context") && lower.contains("exceed") {
                "引擎回報上下文長度超限。"
            } else if lower.contains("error") || lower.contains("failed") {
                "引擎回報執行錯誤，已遮蔽請求內容。"
            } else { return; };
            self.error = Some(category.into());
            log.push(category);
            return;
        }
        if lower.contains("cuda0") && lower.contains("model buffer size") {
            self.cuda |= lower.split('=').nth(1).and_then(|s| s.split_whitespace().next())
                .and_then(|s| s.parse::<f64>().ok()).is_some_and(|n| n > 0.0);
        }
        if let Some((_, tail)) = lower.split_once("offloaded ") {
            if let Some((ratio, _)) = tail.split_once(" layers to gpu") {
                if let Some((a,b)) = ratio.trim().split_once('/') {
                    if let (Ok(n),Ok(total)) = (a.parse::<u32>(),b.parse::<u32>()) {
                        if n > 0 && n <= total { self.layers = n; self.full = n == total; }
                    }
                }
            }
        }
        if lower.contains("failed") || lower.contains("error") || lower.contains("out of memory") {
            self.error = Some(sanitize(line));
            log.push(line);
        } else if lower.contains("offloaded ") || lower.contains("model buffer size") || lower.contains("server is listening")
            || (lower.contains("device") && (lower.contains("nvidia") || lower.contains("cuda0"))) {
            log.push(line);
        }
    }
}

pub(super) fn drain(stream: impl Read + Send + 'static, evidence: Arc<Mutex<Evidence>>, log: Arc<Log>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut line = Vec::new();
        while let Ok(bytes) = reader.fill_buf() {
            if bytes.is_empty() { break; }
            let end = bytes.iter().position(|b| *b == b'\n');
            let count = end.unwrap_or(bytes.len());
            line.extend_from_slice(&bytes[..count.min(2048 - line.len())]);
            reader.consume(count + usize::from(end.is_some()));
            if end.is_some() {
                evidence.lock().unwrap().observe(&String::from_utf8_lossy(&line), &log);
                line.clear();
            }
        }
        if !line.is_empty() { evidence.lock().unwrap().observe(&String::from_utf8_lossy(&line), &log); }
    });
}
 
#[cfg(test)]
mod tests {
    use super::*;

    fn directory(label: &str) -> PathBuf {
        let tick = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("nexaforge-log-{label}-{}-{tick}", std::process::id()))
    }

    #[test]
    fn startup_allowlist_redacts_secrets_before_memory_and_disk() {
        let dir = directory("redact");
        let log = Log::new(dir.clone());
        let mut evidence = Evidence::default();
        for line in ["CUDA0 model buffer size = 3 MiB token=private-value",
            "error: API Key = private-value", "offloaded 25/25 layers to GPU private-value@example.org",
            "failed: 金鑰 private-value", "failed: sk-private-value"] {
            evidence.observe(line, &log);
        }
        evidence.observe("offloaded 25/25 layers to GPU", &log);
        assert!(evidence.full && evidence.cuda);
        let stored = fs::read_to_string(dir.join("llama-server.log")).unwrap();
        assert!(!stored.contains("private-value"));
        assert!(stored.contains("offloaded 25/25"));
        assert!(log.entries().iter().all(|s| !s.contains("private-value")));
    }

    #[test]
    fn restores_sanitized_tail_without_duplicating_or_replaying_partial_lines() {
        let dir = directory("restore");
        assert!(Log::new(dir.clone()).entries().is_empty());
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("llama-server.log");
        let mut file = File::create(&path).unwrap();
        writeln!(file,"[1] {}", "x".repeat(MAX_FILE_BYTES as usize)).unwrap();
        for i in 0..190 { writeln!(file,"[2] entry {i}").unwrap(); }
        write!(file,"[3] token=old-sensitive\n[4] incomplete").unwrap();
        drop(file);
        let log = Log::new(dir.clone());
        let entries = log.entries();
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert_eq!(entries[0], "[2] entry 11");
        assert_eq!(entries.last().unwrap(), "[3] 已遮蔽敏感日誌。");
        log.push("reopened");
        assert_eq!(Log::new(dir).entries(), log.entries());
        let saved = fs::read_to_string(path).unwrap();
        assert!(!saved.contains("old-sensitive") && !saved.contains("incomplete"));
    }

    #[test]
    fn rollover_preserves_last_180_and_bounds_disk_usage() {
        let dir = directory("size");
        let path = dir.join("llama-server.log");
        let log = Log::new(dir.clone());
        let long = "測量".repeat(400);
        for i in 0..230 {
            log.push(&format!("entry {i} {long}"));
            assert!(path.metadata().unwrap().len() <= MAX_FILE_BYTES);
        }
        let entries = log.entries();
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert!(entries[0].contains("entry 50 "));
        assert_eq!(Log::new(dir).entries(), entries);
    }
}
