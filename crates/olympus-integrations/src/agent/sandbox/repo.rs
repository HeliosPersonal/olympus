//! The file requests, confined to the repository.

use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use olympus_domain::agent_contract::{SandboxReply, SandboxRequest};

use super::{MAX_FILE_BYTES, Refusal, refusal};

const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_WRITE_BYTES: usize = 1024 * 1024;
const MAX_READ_LINES: usize = 2_000;
const MAX_MATCHES: usize = 200;
const MAX_PATHS: usize = 1_000;
const MAX_MATCH_CHARS: usize = 500;
const MAX_WALKED: usize = 100_000;

pub(super) fn refused(reason: impl Into<String>) -> SandboxReply {
    SandboxReply::Refused {
        reason: reason.into(),
    }
}

type Answer<T> = Result<T, Refusal>;

pub(super) struct Repository {
    root: PathBuf,
}

fn is_git(name: &std::ffi::OsStr) -> bool {
    name.eq_ignore_ascii_case(".git")
}

fn failed(path: &str) -> impl Fn(std::io::Error) -> Refusal + '_ {
    move |error| refusal(format!("{path}: {}", error.kind()))
}

/// Lines joined, at most `max_lines` of them and 256 KiB.
fn text(lines: impl IntoIterator<Item = String>, max_lines: usize) -> SandboxReply {
    let mut text = String::new();
    let mut truncated = false;
    for (index, line) in lines.into_iter().enumerate() {
        if index == max_lines || text.len() + line.len() + 1 > MAX_TEXT_BYTES {
            truncated = true;
            break;
        }
        text.push_str(&line);
        text.push('\n');
    }
    SandboxReply::Text { text, truncated }
}

impl Repository {
    pub(super) fn open(root: &Path) -> Answer<Self> {
        let root = fs::canonicalize(root).map_err(failed("the repository"))?;
        Ok(Self { root })
    }

    /// The place of a relative path without `..` or `.git`, which resolves inside the repository.
    fn resolve(&self, path: &str) -> Answer<PathBuf> {
        let outside = || refusal(format!("{path}: not a path inside the repository"));
        let mut full = self.root.clone();
        for component in Path::new(path).components() {
            match component {
                Component::Normal(name) if !is_git(name) => full.push(name),
                Component::CurDir => {}
                _ => return Err(outside()),
            }
        }
        // The deepest part that exists decides where a link leads.
        let mut existing = full.as_path();
        while fs::symlink_metadata(existing).is_err() {
            existing = existing.parent().ok_or_else(outside)?;
        }
        let real = fs::canonicalize(existing).map_err(|_| outside())?;
        let inside = real.strip_prefix(&self.root).map_err(|_| outside())?;
        if inside.components().any(|c| is_git(c.as_os_str())) {
            return Err(outside());
        }
        Ok(full)
    }

    /// A regular file of at most `max` bytes. Opening a named pipe would block.
    fn bytes(&self, path: &str, max: u64) -> Answer<Vec<u8>> {
        let full = self.resolve(path)?;
        let meta = fs::metadata(&full).map_err(failed(path))?;
        if !meta.is_file() {
            return Err(refusal(format!("{path}: not a file")));
        }
        let mut content = Vec::new();
        fs::File::open(&full)
            .map_err(failed(path))?
            .take(max.saturating_add(1))
            .read_to_end(&mut content)
            .map_err(failed(path))?;
        if content.len() as u64 > max {
            return Err(refusal(format!("{path}: over the size limit")));
        }
        Ok(content)
    }

    pub(super) fn answer(&self, request: SandboxRequest) -> Answer<SandboxReply> {
        match request {
            SandboxRequest::Read {
                path,
                offset,
                limit,
            } => {
                let content = self.bytes(&path, MAX_FILE_BYTES)?;
                let content = String::from_utf8_lossy(&content);
                let skip = usize::try_from(offset).unwrap_or(usize::MAX);
                let limit = usize::try_from(limit)
                    .map_or(MAX_READ_LINES, |limit| limit.min(MAX_READ_LINES));
                Ok(text(content.lines().skip(skip).map(str::to_owned), limit))
            }
            SandboxRequest::ReadBytes { path, max } => {
                let content = self.bytes(&path, max.min(MAX_FILE_BYTES))?;
                Ok(SandboxReply::Bytes {
                    base64: STANDARD.encode(content),
                })
            }
            SandboxRequest::Grep { pattern, path } => self.grep(&pattern, path.as_deref()),
            SandboxRequest::Glob { pattern } => self.glob(&pattern),
            SandboxRequest::Write { path, content } => {
                self.write(&path, &content)?;
                Ok(SandboxReply::Done)
            }
            SandboxRequest::Edit {
                path,
                old,
                new,
                replace_all,
            } => {
                let content = String::from_utf8(self.bytes(&path, MAX_FILE_BYTES)?)
                    .map_err(|_| refusal(format!("{path}: not a text file")))?;
                let found = if old.is_empty() {
                    0
                } else {
                    content.matches(&old).count()
                };
                if found == 0 {
                    return Err(refusal(format!("{path}: the old text is not in the file")));
                }
                if found > 1 && !replace_all {
                    return Err(refusal(format!(
                        "{path}: the old text is there {found} times"
                    )));
                }
                let length = content.len() as u64 + (found * new.len()) as u64;
                if length > MAX_FILE_BYTES {
                    return Err(refusal(format!("{path}: over the size limit")));
                }
                let full = self.resolve(&path)?;
                fs::write(full, content.replace(&old, &new)).map_err(failed(&path))?;
                Ok(SandboxReply::Done)
            }
            SandboxRequest::Test { .. } | SandboxRequest::Quiesce => {
                Err(refusal("not a file request"))
            }
        }
    }

    fn write(&self, path: &str, content: &str) -> Answer<()> {
        if content.len() > MAX_WRITE_BYTES {
            return Err(refusal(format!("{path}: over 1 MiB")));
        }
        let full = self.resolve(path)?;
        // A link without a target would be written through.
        if fs::symlink_metadata(&full).is_ok_and(|_| !full.is_file()) {
            return Err(refusal(format!("{path}: not a file")));
        }
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(failed(path))?;
        }
        fs::write(full, content).map_err(failed(path))
    }

    /// Every file under `from`, sorted, without links and `.git`. `true` when the walk stopped.
    fn walk(&self, from: PathBuf) -> (Vec<String>, bool) {
        let mut files = Vec::new();
        let mut pending = vec![from];
        let mut seen = 0;
        while let Some(path) = pending.pop() {
            seen += 1;
            if seen > MAX_WALKED {
                return (files, true);
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_file() {
                if let Ok(relative) = path.strip_prefix(&self.root) {
                    files.push(relative.to_string_lossy().into_owned());
                }
            } else if meta.is_dir() {
                let Ok(entries) = fs::read_dir(&path) else {
                    continue;
                };
                let mut entries: Vec<PathBuf> = entries
                    .filter_map(Result::ok)
                    .filter(|entry| !is_git(&entry.file_name()))
                    .map(|entry| entry.path())
                    .collect();
                // Popped from the end.
                entries.sort_unstable_by(|a, b| b.cmp(a));
                pending.append(&mut entries);
            }
        }
        (files, false)
    }

    /// Lines that hold `pattern`, which is plain text.
    fn grep(&self, pattern: &str, path: Option<&str>) -> Answer<SandboxReply> {
        let from = match path {
            Some(path) => self.resolve(path)?,
            None => self.root.clone(),
        };
        let (files, stopped) = self.walk(from);
        let matches = files.iter().flat_map(|name| {
            let content = self
                .bytes(name, MAX_FILE_BYTES)
                .ok()
                .filter(|content| !content.contains(&0))
                .unwrap_or_default();
            String::from_utf8_lossy(&content)
                .lines()
                .enumerate()
                .filter(|(_, line)| line.contains(pattern))
                .take(MAX_MATCHES + 1)
                .map(|(index, line)| {
                    let line: String = line.chars().take(MAX_MATCH_CHARS).collect();
                    format!("{name}:{}:{line}", index + 1)
                })
                .collect::<Vec<_>>()
        });
        Ok(with_stopped(text(matches, MAX_MATCHES), stopped))
    }

    fn glob(&self, pattern: &str) -> Answer<SandboxReply> {
        let pattern: Vec<Vec<char>> = pattern.split('/').map(|p| p.chars().collect()).collect();
        if pattern.len() > 64 {
            return Err(refusal("the pattern is too deep"));
        }
        let (files, stopped) = self.walk(self.root.clone());
        let found = files.into_iter().filter(|file| {
            let parts: Vec<Vec<char>> = file.split('/').map(|p| p.chars().collect()).collect();
            matches_path(&pattern, &parts)
        });
        Ok(with_stopped(text(found, MAX_PATHS), stopped))
    }
}

fn with_stopped(mut reply: SandboxReply, stopped: bool) -> SandboxReply {
    if let SandboxReply::Text { truncated, .. } = &mut reply {
        *truncated |= stopped;
    }
    reply
}

/// `**` stands for any number of directories. Each step keeps the set of reachable lengths, so
/// the work stays bounded for any pattern.
fn matches_path(pattern: &[Vec<char>], path: &[Vec<char>]) -> bool {
    let mut reached = vec![false; path.len() + 1];
    reached[0] = true;
    for segment in pattern {
        let mut next = vec![false; path.len() + 1];
        if segment == &['*', '*'] {
            let mut any = false;
            for (to, from) in next.iter_mut().zip(&reached) {
                any |= from;
                *to = any;
            }
        } else {
            for (index, part) in path.iter().enumerate() {
                next[index + 1] = reached[index] && matches_name(segment, part);
            }
        }
        reached = next;
    }
    reached[path.len()]
}

/// `*` and `?` within one name.
fn matches_name(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, n));
            p += 1;
        } else if pattern.get(p).is_some_and(|&c| c == '?' || c == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((at, taken)) = star {
            p = at + 1;
            n = taken + 1;
            star = Some((at, n));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}
