mod tree;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::agent::{Agent, Meta, Time};

#[cfg(unix)]
fn file_id(info: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (info.dev(), info.ino())
}

#[cfg(not(unix))]
fn file_id(info: &fs::Metadata) -> Option<SystemTime> {
    info.created().ok()
}

const SAMPLE_SIZE: usize = 4096;

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    hash.finish()
}

struct Log {
    info: fs::Metadata,
    header: u64,
    suffix: Option<u64>,
    agent: Agent,
    visible: bool,
    modified: SystemTime,
    offset: u64,
    ordinal: u64,
}

impl Log {
    fn open(info: fs::Metadata, line: &[u8]) -> io::Result<Option<Self>> {
        let modified = info.modified()?;
        let record = serde_json::from_slice(line)?;
        let Some(meta) = Meta::parse(&record, modified.into()) else {
            return Ok(None);
        };
        Ok(Some(Self {
            agent: Agent::new(meta),
            visible: false,
            modified,
            info,
            header: fingerprint(line),
            suffix: None,
            offset: line.len() as u64,
            ordinal: 1,
        }))
    }

    // Sample across record boundaries, excluding any unfinished write.
    fn suffix_fingerprint(&self, reader: &mut BufReader<File>) -> io::Result<Option<u64>> {
        if self.ordinal == 1 {
            return Ok(None); // Only the header has been consumed and is checked separately.
        }
        let start = self.offset.saturating_sub(SAMPLE_SIZE as u64);
        let mut sample = [0; SAMPLE_SIZE];
        let bytes = &mut sample[..(self.offset - start) as usize];
        reader.seek(SeekFrom::Start(start))?;
        reader.read_exact(bytes)?;
        Ok(Some(fingerprint(bytes)))
    }

    fn tail(&mut self, path: &Path) -> io::Result<()> {
        if self.offset >= self.info.len() {
            return Ok(());
        }
        // The path may have been replaced since indexing. Verify the same handle we read.
        let file = File::open(path)?;
        let mut reader = BufReader::new(file);
        let mut buf = Vec::new();
        reader.read_until(b'\n', &mut buf)?;
        if file_id(&reader.get_ref().metadata()?) != file_id(&self.info)
            || fingerprint(&buf) != self.header
        {
            return Err(io::Error::other("log changed during refresh"));
        }
        reader.seek(SeekFrom::Start(self.offset))?;
        let mut reader = reader.take(self.info.len() - self.offset);
        while self.offset < self.info.len() {
            buf.clear();
            reader.read_until(b'\n', &mut buf)?;
            // Keep the offset at the start of an unfinished write.
            if !buf.ends_with(b"\n") {
                break;
            }
            if self.ordinal >= self.agent.meta.skip_to {
                match serde_json::from_slice(&buf) {
                    Ok(record) => self.agent.consume(&record),
                    Err(_) => self.agent.malformed += 1,
                }
            }
            self.ordinal += 1;
            self.offset += buf.len() as u64;
        }
        self.suffix = self.suffix_fingerprint(&mut reader.into_inner())?;
        Ok(())
    }
}

pub struct Store {
    pub root: PathBuf,
    logs: HashMap<PathBuf, Log>,
    pub errors: usize,
    pub warning: Option<String>,
}

pub use tree::Row;

impl Store {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            logs: HashMap::new(),
            errors: 0,
            warning: None,
        }
    }

    fn index(&mut self, path: &Path) -> io::Result<()> {
        let info = fs::metadata(path)?;
        if let Some(log) = self.logs.get(path)
            && file_id(&info) == file_id(&log.info)
            && info.len() == log.info.len()
            && info.modified()? == log.modified
        {
            return Ok(());
        }

        let previous = self.logs.remove(path);
        let file = File::open(path)?;
        let info = file.metadata()?;
        let mut line = Vec::new();
        let mut reader = BufReader::new(file);
        reader.read_until(b'\n', &mut line)?;
        if !line.ends_with(b"\n") {
            return Ok(());
        }
        // Growth can also be a truncate and rewrite in place.
        if let Some(mut log) = previous
            && info.len() > log.info.len()
            && file_id(&info) == file_id(&log.info)
            && fingerprint(&line) == log.header
            && log.suffix_fingerprint(&mut reader)? == log.suffix
        {
            log.modified = info.modified()?;
            log.info = info;
            self.logs.insert(path.to_owned(), log);
        } else if let Some(log) = Log::open(info, &line)? {
            self.logs.insert(path.to_owned(), log);
        }
        Ok(())
    }

    fn scan(&mut self, dir: &Path, seen: &mut HashSet<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let result = entry.and_then(|entry| {
                let path = entry.path();
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    self.scan(&path, seen)?;
                } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "jsonl") {
                    seen.insert(path.clone());
                    self.index(&path)?;
                }
                Ok(())
            });
            if result.is_err() {
                self.errors += 1;
            }
        }
        Ok(())
    }

    pub fn refresh(&mut self, cwd: &Path) {
        self.errors = 0;
        let mut seen = HashSet::new();
        self.warning = self
            .scan(&self.root.clone(), &mut seen)
            .err()
            .map(|e| format!("{} を読めません ({e})", self.root.display()));
        self.logs.retain(|path, _| seen.contains(path));
        // Read bodies only for the selected directory and its descendants in the thread tree.
        let ids = tree::visible_ids(self.logs.values().map(|log| &log.agent.meta), cwd);
        for (path, log) in &mut self.logs {
            log.visible = ids.contains(&log.agent.meta.id);
            if log.visible {
                if log.tail(path).is_err() {
                    self.errors += 1;
                }
                self.errors += log.agent.malformed;
            }
        }
    }

    pub fn directories(&self) -> Vec<PathBuf> {
        let mut dirs: HashMap<&PathBuf, SystemTime> = HashMap::new();
        for log in self.logs.values() {
            dirs.entry(&log.agent.meta.cwd)
                .and_modify(|t| *t = (*t).max(log.modified))
                .or_insert(log.modified);
        }
        let mut dirs: Vec<_> = dirs.into_iter().collect();
        dirs.sort_by_key(|(path, t)| (std::cmp::Reverse(*t), *path));
        dirs.into_iter().map(|(path, _)| path.clone()).collect()
    }

    pub fn tree(&self, active_at: Option<Time>) -> Vec<Row<'_>> {
        let visible = self
            .logs
            .values()
            .filter(|log| log.visible)
            .map(|log| &log.agent);
        tree::rows(visible.collect(), active_at)
    }
}

pub fn age(now: Time, time: Time) -> String {
    let seconds = (now - time).num_seconds().max(0);
    match seconds {
        0..=59 => format!("{seconds}秒前"),
        60..=3599 => format!("{}分前", seconds / 60),
        3600..=86399 => format!("{}時間前", seconds / 3600),
        _ => format!("{}日前", seconds / 86400),
    }
}
