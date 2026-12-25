//! File access limited to a single directory selected by the user.
mod edit;
use crate::{attachments, store::disk::{Dirs, existing, normal}};
use std::{fs::{self, File}, io::Read, os::windows::fs::{MetadataExt, OpenOptionsExt}, path::{Component, Path, PathBuf}};

const MAX_FILES: usize = 512;
const MAX_ENTRIES: usize = 2048;
const MAX_DEPTH: usize = 16;
const MAX_RELATIVE_BYTES: usize = 2048;
const MAX_MATCHES: usize = 64;
const MAX_SEARCH_FILES: usize = 96;
const MAX_SEARCH_BYTES: u64 = 16 * 1024 * 1024;
const BAD_PATH: &str = "請使用工作資料夾內安全的相對路徑。";

type Result<T> = std::result::Result<T, String>;

pub struct Workspace {
    root: PathBuf,
    _grant: DirectoryPins,
}

// A metadata-only Windows handle does not participate in delete sharing.
// Hold read handles for each directory so an ancestor cannot be renamed.
struct DirectoryPins {
    _handles: Vec<File>,
}

impl DirectoryPins {
    fn open(path: &Path) -> Result<Self> {
        let mut dirs = Dirs::new();
        if dirs.walk(path, false)? != path { return Err("找不到指定工作資料夾。".into()); }
        let mut handles = Vec::new();
        for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            let file = File::options().read(true).share_mode(1 | 2)
                .custom_flags(0x00200000 | 0x02000000).open(dir)
                .map_err(|_| "無法鎖定工作資料夾。")?;
            let meta = file.metadata().map_err(|_| "無法確認工作資料夾。")?;
            if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 { return Err(BAD_PATH.into()); }
            handles.push(file);
        }
        verify_spelling(path)?;
        Ok(Self { _handles: handles })
    }
}

impl std::fmt::Debug for Workspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspace").finish_non_exhaustive()
    }
}

pub(crate) fn safe_name(name: &str) -> bool {
    if !normal(name) || name.contains('~') { return false; }
    let name = name.to_ascii_lowercase();
    let stem = name.split('.').next().unwrap_or_default();
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or_default();
    ![".env", ".git", ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".codex", ".claude",
        ".npmrc", ".pypirc", ".netrc", ".git-credentials", ".vault-token", ".envrc"]
        .iter().any(|prefix| name == *prefix || name.strip_prefix(prefix).is_some_and(|tail| tail.starts_with('.')))
        && !name.starts_with(".nexa-edit-")
        && !matches!(stem, "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "credentials"
            | "id_ecdsa_sk" | "id_ed25519_sk" | "credential" | "secrets" | "secret" | "private_key" | "private-key" | "service-account"
            | "service_account")
        && !matches!(ext, "pem" | "key" | "ppk" | "p12" | "pfx" | "kdbx" | "keystore"
            | "lnk" | "url" | "website" | "pif" | "scf" | "library-ms" | "search-ms" | "searchconnector-ms")
}

fn verify_spelling(path: &Path) -> Result<()> {
    // Windows can resolve a component to a different long name through an
    // NTFS short alias. Require the resolved spelling as well as safe syntax.
    let full = fs::canonicalize(path).map_err(|_| "無法確認工作資料夾中的路徑。")?;
    let full = full.to_str().and_then(|s| s.strip_prefix(r"\\?\")).ok_or(BAD_PATH)?;
    let same = Path::new(full).components().zip(path.components())
        .all(|(a,b)| a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy()));
    if !same || Path::new(full).components().count() != path.components().count() { return Err(BAD_PATH.into()); }
    Ok(())
}

fn relative_path(relative: &str) -> Result<PathBuf> {
    if relative.is_empty() || relative.len() > MAX_RELATIVE_BYTES { return Err(BAD_PATH.into()); }
    let mut path = PathBuf::new();
    for (depth, name) in relative.split(['/', '\\']).enumerate() {
        if depth > MAX_DEPTH || !safe_name(name) { return Err(BAD_PATH.into()); }
        path.push(name);
    }
    Ok(path)
}

impl Workspace {
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn open(root: &Path) -> Result<Self> {
        if root.file_name().is_none() || !root.is_absolute() || root.components().any(|c| match c {
            Component::ParentDir => true,
            Component::Normal(name) => !name.to_str().is_some_and(safe_name),
            _ => false,
        }) {
            return Err("請選擇本機固定磁碟上的工作子資料夾，不可授權整個磁碟。".into());
        }
        let grant = DirectoryPins::open(root)?;
        Ok(Self {root: root.to_owned(), _grant: grant})
    }

    pub fn list(&self) -> Result<Vec<String>> {
        Ok(self.inventory()?.0)
    }

    pub(crate) fn inventory(&self) -> Result<(Vec<String>,Vec<String>)> {
        let mut skipped = Vec::new();
        let mut files = Vec::new();
        let mut remaining = MAX_ENTRIES;
        self.walk(&self.root, "", 0, &mut remaining, &mut files, &mut skipped)?;
        files.sort_unstable();
        Ok((files,skipped))
    }

    fn walk(&self, dir: &Path, relative: &str, depth: usize, remaining: &mut usize, files: &mut Vec<String>, skipped:&mut Vec<String>) -> Result<()> {
        let _guards = DirectoryPins::open(dir)?;
        let mut entries = Vec::new();
        for item in fs::read_dir(dir).map_err(|_| "無法列出工作資料夾。")? {
            if *remaining == 0 { skipped.push(format!("./{relative} 尚有未列出項目（掃描上限 2048 個項目）"));break; }
            *remaining -= 1;
            let Ok(item) = item else { skipped.push(format!("./{relative} 有項目無法列出"));continue };
            let Some(name) = item.file_name().to_str().filter(|s| safe_name(s)).map(str::to_owned) else { continue };
            let Ok(meta) = fs::symlink_metadata(item.path()) else { skipped.push(format!("./{relative}/{name} 全檔無法確認"));continue };
            if meta.file_attributes() & 0x400 == 0 { entries.push((name, item.path(), meta)); }
        }
        entries.sort_unstable_by(|a,b| a.0.cmp(&b.0));
        for (name, path, meta) in entries {
            if files.len() == MAX_FILES { skipped.push(format!("./{relative} 還有未列出項目（最多列出 512 檔）"));break; }
            let subpath = if relative.is_empty() { name } else { format!("{relative}/{name}") };
            if subpath.len() > MAX_RELATIVE_BYTES { skipped.push(format!("{subpath} 路徑過長，全部略過"));continue; }
            if meta.is_dir() && depth < MAX_DEPTH && *remaining > 0 {
                // A child may disappear or change during enumeration. Never follow it.
                if self.walk(&path, &subpath, depth + 1, remaining, files,skipped).is_err(){skipped.push(format!("{subpath} 無法列出子目錄"));}
            } else if meta.is_file() && existing(&path, 1).is_ok_and(|f| f.is_some()) && verify_spelling(&path).is_ok() {
                files.push(subpath);
            } else { skipped.push(format!("{subpath} 全部略過（深度、掃描上限或檔案無法安全開啟）")); }
        }
        Ok(())
    }

    fn pin(&self, relative: &str) -> Result<(PathBuf, File, DirectoryPins)> {
        let path = self.root.join(relative_path(relative)?);
        let parent = path.parent().ok_or(BAD_PATH)?;
        let dirs = DirectoryPins::open(parent)?;
        let file = existing(&path, 1)?.ok_or("找不到指定檔案。")?;
        verify_spelling(&path)?;
        Ok((path, file, dirs))
    }

    pub fn read(&self, relative: &str) -> Result<String> {
        let (path, _file, _dirs) = self.pin(relative)?;
        read_text(&path)
    }

    pub(crate) fn read_bytes(&self, relative: &str, limit: usize) -> Result<Vec<u8>> {
        let (_, file, _dirs) = self.pin(relative)?;
        if file.metadata().map_err(|_| "無法讀取檔案大小。")?.len() > limit as u64 {
            return Err("檔案超過讀取大小上限。".into());
        }
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(|_| "讀取檔案失敗。")?;
        if bytes.len() > limit { return Err("檔案超過讀取大小上限。".into()); }
        Ok(bytes)
    }

    /// Distinguish a missing entry from an unsafe or inaccessible path.
    pub(crate) fn probe_file(&self, relative: &str) -> Result<bool> {
        let relative = relative_path(relative)?;
        let mut parts = relative.components().peekable();
        let mut path = self.root.clone();
        let mut pins = Vec::new();
        while let Some(part) = parts.next() {
            path.push(part.as_os_str());
            // Only inspect the immediate child of an already locked directory.
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(_) => return Err("無法確認工作資料夾內的檔案狀態。".into()),
            };
            if meta.file_attributes() & 0x400 != 0 { return Err(BAD_PATH.into()); }
            if parts.peek().is_none() {
                let _file = existing(&path, 1)?.ok_or("檔案狀態已變更，請重試。")?;
                verify_spelling(&path)?;
                return Ok(true);
            }
            if !meta.is_dir() { return Err(BAD_PATH.into()); }
            pins.push(DirectoryPins::open(&path)?);
        }
        Err(BAD_PATH.into())
    }

    pub fn search(&self, query: &str) -> Result<Vec<String>> {
        if query.trim().is_empty() || query.chars().count() > 2048 {
            return Err("請輸入 1 到 2048 字的搜尋內容。".into());
        }
        let terms = terms(query);
        if terms.is_empty() { return Ok(vec![]); }
        let mut files = self.list()?;
        files.sort_by_cached_key(|name| std::cmp::Reverse(score(&name.to_lowercase(), &terms)));
        let mut budget = MAX_SEARCH_BYTES;
        let mut matches = Vec::new();
        for relative in files.into_iter().take(MAX_SEARCH_FILES) {
            let Ok((path, file, _dirs)) = self.pin(&relative) else { continue };
            let Ok(meta) = file.metadata() else { continue };
            if meta.len() > budget || meta.len() > crate::documents::MAX_FILE_BYTES as u64 { continue; }
            budget -= meta.len();
            let Ok(text) = read_text(&path) else { continue };
            for (i,line) in text.lines().enumerate() {
                let lower = line.to_lowercase();
                let rank = score(&lower, &terms);
                if rank == 0 { continue; }
                let offset = terms.iter().find_map(|word| lower.find(word))
                    .map(|byte| lower[..byte].chars().count().saturating_sub(50)).unwrap_or(0);
                let summary: String = line.chars().skip(offset).take(200)
                    .map(|c| if c.is_control() { ' ' } else { c }).collect();
                matches.push((rank, format!("{relative}:{}:{}", i + 1, summary.trim())));
                if matches.len() > MAX_MATCHES * 2 {
                    matches.sort_by(|a,b| b.0.cmp(&a.0));
                    matches.truncate(MAX_MATCHES);
                }
            }
        }
        matches.sort_by(|a,b| b.0.cmp(&a.0));
        Ok(matches.into_iter().take(MAX_MATCHES).map(|(_, line)| line).collect())
    }
}

fn read_text(path: &Path) -> Result<String> {
    let text = attachments::read(path)?;
    if text.lines().any(|line| line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----")
        || line.trim_start().starts_with("PuTTY-User-Key-File-")) {
        return Err("此檔案含私密金鑰，已拒絕讀取。".into());
    }
    Ok(text)
}

fn terms(query: &str) -> Vec<String> {
    let han = |c: char| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}');
    let lowered = query.to_lowercase();
    let mut tokens = Vec::new();
    for chunk in lowered.split(|c: char| !c.is_alphanumeric() && c != '_') {
        for word in chunk.split(han).filter(|s| !s.is_empty()) { tokens.push(word.to_owned()); }
        let chars: Vec<char> = chunk.chars().collect();
        for pair in chars.windows(2).filter(|p| han(p[0]) && han(p[1])) {
            tokens.push(pair.iter().collect());
        }
        if chars.len() == 1 && han(chars[0]) { tokens.push(chunk.to_owned()); }
    }
    let mut seen = std::collections::HashSet::new();
    tokens.into_iter().filter(|word| seen.insert(word.clone())).take(48).collect()
}

fn score(text: &str, terms: &[String]) -> usize {
    terms.iter().filter(|word| text.contains(word.as_str())).count()
}

#[cfg(test)]
mod tests;
