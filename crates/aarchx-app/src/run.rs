//! One run of one program, what the Activity list shows, and a program in the library with its latest run.

use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2_app_kit::NSImage;
use objc2_foundation::{NSDate, NSTask};

use crate::macho::Kind;

/// What a run starts.
#[derive(Clone)]
pub struct Launch {
    pub path: String,
    pub name: String,
    pub ocerz: String,
    pub args: Vec<String>,
    /// What is added to the environment the app has itself.
    pub env: Option<(&'static str, String)>,
    pub cwd: String,
    pub mode: Option<String>,
    pub wine: Option<String>,
}

pub struct Run {
    pub launch: Launch,
    pub log: String,
    pub started: Retained<NSDate>,
    pub status: RefCell<String>,
    pub task: RefCell<Option<Retained<NSTask>>>,
    /// For a run in native mode that has cache mode to fall back on: the arguments of that second run.
    pub fallback: RefCell<Option<Vec<String>>>,
}

impl Run {
    pub fn running_task(&self) -> Option<Retained<NSTask>> {
        self.task.borrow().clone().filter(|t| t.isRunning())
    }

    pub fn is_running(&self) -> bool {
        self.running_task().is_some()
    }
}

/// How a run's process ended.
#[derive(Clone, Copy)]
pub enum End {
    Exit(i32),
    Signal(i32),
}

/// A program in the library, and its latest run.
pub struct Item {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub icon: Retained<NSImage>,
    pub run: RefCell<Option<Rc<Run>>>,
}

impl Item {
    pub fn is_running(&self) -> bool {
        self.run.borrow().as_ref().is_some_and(|r| r.is_running())
    }
}

/// Whether the end of a run's log holds a line of ocerz's own.  An exit code alone does not say that native mode gave
/// up: 71 and 72 are also what a program may exit with by itself.
pub fn log_ends_with(log: &str, line: &str) -> bool {
    const TAIL: u64 = 8192;
    let tail = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(log)?;
        let size = f.seek(SeekFrom::End(0))?;
        f.seek(SeekFrom::Start(size.saturating_sub(TAIL)))?;
        let mut tail = Vec::new();
        f.read_to_end(&mut tail)?;
        Ok(tail)
    };
    tail().is_ok_and(|t| std::str::from_utf8(&t).is_ok_and(|t| t.contains(line)))
}
