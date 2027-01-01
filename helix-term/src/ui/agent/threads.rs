//! Threads are the conversations that the agent has stored, which can be found and continued. This
//! includes those that were not started in Helix.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use helix_stdx::path::fold_home_dir;
use helix_view::Editor;
use serde::Deserialize;

use super::{last::LastThread, message, open_thread};
use crate::ui::{picker::Injector, Picker, PickerColumn};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    #[serde(rename = "sessionId")]
    pub id: String,
    /// The directory that it was started in.
    pub cwd: PathBuf,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadList {
    pub sessions: Vec<Thread>,
    /// There are more if this is set.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

impl Thread {
    /// The thread that was open in a directory.
    pub fn last(last: LastThread, cwd: PathBuf) -> Self {
        Self {
            id: last.id,
            cwd,
            title: last.title,
            updated_at: None,
        }
    }

    pub fn has_title(&self) -> bool {
        self.title.is_some()
    }

    /// Whether nothing was said in it yet, as far as the title tells. Opencode stores such threads.
    fn is_blank(&self) -> bool {
        let title = self.title.as_deref().unwrap_or_default();
        title.is_empty() || title.starts_with("New session - ")
    }

    /// A single line that says what it is about.
    pub fn title(&self) -> String {
        let title = self.title.as_deref().unwrap_or_default();
        let title = message::shorten_mentions(title, &self.cwd);
        let words: Vec<_> = title.split_whitespace().collect();
        if words.is_empty() {
            return "Untitled".into();
        }
        words.join(" ").replace(char::is_control, "\u{fffd}")
    }

    fn updated_at(&self) -> Option<DateTime<Utc>> {
        let time = DateTime::parse_from_rfc3339(self.updated_at.as_deref()?);
        Some(time.ok()?.to_utc())
    }
}

/// How long ago something was, or the date if that's more than a month.
fn age(time: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - time).num_minutes();
    match minutes {
        ..1 => "now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        1440..2880 => "1 day ago".into(),
        2880..43200 => format!("{} days ago", minutes / 1440),
        _ => time.date_naive().to_string(),
    }
}

/// Brings the threads of the project to the top, and the latest ones within them and the others.
pub fn sort(threads: &mut [Thread], project: &Path) {
    threads.sort_by_key(|thread| {
        let is_other = thread.cwd != project;
        (is_other, std::cmp::Reverse(thread.updated_at()))
    });
}

/// The thread of this directory that was used last.
pub fn latest(mut threads: Vec<Thread>, directory: &Path) -> Option<Thread> {
    threads.retain(|thread| thread.cwd == directory && !thread.is_blank());
    sort(&mut threads, directory);
    threads.into_iter().next()
}

pub struct Data {
    /// The one that is open.
    current: Option<String>,
    now: DateTime<Utc>,
}

pub type ThreadInjector = Injector<Thread, Data>;

/// A picker which gets its items later, and opens the thread that is picked.
pub fn picker(current: Option<String>) -> (Picker<Thread, Data>, ThreadInjector) {
    let columns = [
        PickerColumn::new("thread", |thread: &Thread, data: &Data| {
            let is_current = data.current.as_ref() == Some(&thread.id);
            let mark = if is_current { " *" } else { "" };
            format!("{}{mark}", thread.title()).into()
        }),
        PickerColumn::new("project", |thread: &Thread, _: &Data| {
            fold_home_dir(thread.cwd.as_path())
                .display()
                .to_string()
                .into()
        }),
        PickerColumn::new("updated", |thread: &Thread, data: &Data| {
            let time = thread.updated_at();
            time.map_or_else(String::new, |time| age(time, data.now))
                .into()
        })
        .without_filtering(),
    ];
    let now = DateTime::from(std::time::SystemTime::now());
    let picker = Picker::new(
        columns,
        0,
        [],
        Data { current, now },
        |cx, thread: &Thread, _| {
            let thread = thread.clone();
            cx.jobs
                .after_event
                .push(Box::new(move |editor: &mut Editor, compositor| {
                    open_thread(compositor, editor, thread)
                }));
        },
    );
    let injector = picker.injector();
    (picker, injector)
}

#[cfg(test)]
mod test {
    use super::*;

    fn thread(id: &str, cwd: &str, updated_at: &str) -> Thread {
        Thread {
            id: id.into(),
            cwd: cwd.into(),
            title: None,
            updated_at: Some(updated_at.into()),
        }
    }

    #[test]
    fn order() {
        let mut threads = [
            thread("a", "/other", "2027-01-03T00:00:00Z"),
            thread("b", "/project", "2027-01-01T00:00:00.5Z"),
            thread("c", "/project", "invalid"),
            thread("d", "/project", "2027-01-02T00:00:00+01:00"),
        ];
        sort(&mut threads, Path::new("/project"));
        let ids = threads.each_ref().map(|thread| thread.id.as_str());
        assert_eq!(ids, ["d", "b", "c", "a"]);

        // the ones without a title were only opened
        threads[1].title = Some("Fix it".into());
        threads[3].title = Some("Elsewhere".into());
        threads[0].title = Some("New session - 2027-01-02T00:00:00.000Z".into());
        let latest = latest(threads.into(), Path::new("/project"));
        assert_eq!(latest.unwrap().id, "b");
    }

    #[test]
    fn titles() {
        let mut thread = thread("a", "/project", "");
        assert_eq!(thread.title(), "Untitled");
        thread.title = Some("see [@b.rs](file:///project/a/b.rs)\n  now".into());
        assert_eq!(thread.title(), "see @a/b.rs now");
    }

    #[test]
    fn ages() {
        let time = |text| DateTime::parse_from_rfc3339(text).unwrap().to_utc();
        let now = time("2027-01-31T12:00:00Z");
        for (then, expected) in [
            ("2027-01-31T12:00:30Z", "now"),
            ("2027-01-31T11:15:00Z", "45 min ago"),
            ("2027-01-31T01:00:00Z", "11 h ago"),
            ("2027-01-30T01:00:00Z", "1 day ago"),
            ("2027-01-21T12:00:00Z", "10 days ago"),
            ("2026-12-01T12:00:00Z", "2026-12-01"),
        ] {
            assert_eq!(age(time(then), now), expected);
        }
    }
}
