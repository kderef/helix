//! Remembers which agent and threads were open in each directory, for the next time that Helix is
//! used there.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastThread {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
}

/// What was open in a directory.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Last {
    pub agent: String,
    /// The agent that the configuration started with back then.
    pub default_agent: String,
    /// The thread of each agent.
    pub threads: BTreeMap<String, LastThread>,
    /// The agents for which the user wanted a new thread after the last one.
    pub new: BTreeSet<String>,
}

type Directories = BTreeMap<String, Last>;

fn folder() -> PathBuf {
    helix_loader::data_dir().join("agent")
}

fn read_all(folder: &Path) -> io::Result<Directories> {
    match fs::read(folder.join("last.json")) {
        Ok(text) => Ok(serde_json::from_slice(&text)?),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Directories::new()),
        Err(err) => Err(err),
    }
}

fn update_in(folder: &Path, directory: &Path, change: impl FnOnce(&mut Last)) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    // another Helix may do the same right now
    let lock = File::create(folder.join("last.lock"))?;
    lock.lock()?;
    let mut all = read_all(folder).unwrap_or_else(|err| {
        log::warn!("the last threads are lost: {err}");
        Directories::new()
    });
    change(all.entry(directory.to_string_lossy().into()).or_default());
    let new = folder.join("last.json.new");
    let mut file = File::create(&new)?;
    file.write_all(&serde_json::to_vec_pretty(&all)?)?;
    drop(file);
    fs::rename(new, folder.join("last.json"))
}

pub fn read(directory: &Path) -> Option<Last> {
    let all = read_all(&folder());
    let mut all = all
        .inspect_err(|err| log::warn!("unable to read the last threads: {err}"))
        .ok()?;
    all.remove(&*directory.to_string_lossy())
}

pub fn update(directory: &Path, change: impl FnOnce(&mut Last)) {
    if let Err(err) = update_in(&folder(), directory, change) {
        log::warn!("unable to remember the thread: {err}");
    }
}

/// Keeps another Helix from reopening a thread by itself while it's used in this one. Two agents
/// that go on with the same thread would get in each other's way.
pub struct ThreadLock {
    _file: File,
    path: PathBuf,
}

impl ThreadLock {
    fn path(folder: &Path, id: &str) -> PathBuf {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        folder.join(id.replace(|c| !is_plain(c), "_") + ".lock")
    }

    fn take_in(folder: &Path, id: &str) -> io::Result<Option<Self>> {
        let folder = folder.join("open");
        fs::create_dir_all(&folder)?;
        let path = Self::path(&folder, id);
        let file = File::create(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file, path })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) => Err(err),
        }
    }

    /// Returns `None` if another Helix has the thread open.
    pub fn take(id: &str) -> Option<Self> {
        Self::take_in(&folder(), id).unwrap_or_else(|err| {
            log::warn!("unable to lock the thread: {err}");
            None
        })
    }
}

impl Drop for ThreadLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn directories() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("agent");
        assert!(read_all(&folder).unwrap().is_empty());
        for (directory, agent) in [("/a", "x"), ("/b", "y"), ("/a", "z")] {
            update_in(&folder, Path::new(directory), |last| {
                last.agent = agent.into();
                let thread = LastThread {
                    id: agent.into(),
                    title: None,
                };
                last.threads.insert(agent.into(), thread);
            })
            .unwrap();
        }
        let all = read_all(&folder).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all["/a"].agent, "z");
        assert_eq!(all["/a"].threads.len(), 2);

        // a broken file is replaced
        fs::write(folder.join("last.json"), "{").unwrap();
        assert!(read_all(&folder).is_err());
        update_in(&folder, Path::new("/c"), |_| ()).unwrap();
        assert_eq!(read_all(&folder).unwrap().len(), 1);
    }

    #[test]
    fn locks() {
        let folder = tempfile::tempdir().unwrap();
        let take = |id| ThreadLock::take_in(folder.path(), id).unwrap();
        let first = take("../a");
        assert!(first.is_some());
        assert!(take("../a").is_none());
        assert!(take("b").is_some());
        drop(first);
        assert!(take("../a").is_some());
    }
}
