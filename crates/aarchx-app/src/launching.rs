//! Starting programs, what is said when one ends, and stopping them.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::DefinedClass;
use objc2::rc::Retained;
use objc2_app_kit::{NSControlStateValueOn, NSDocumentController};
use objc2_foundation::{
    NSArray, NSData, NSDate, NSDateFormatter, NSFileHandle, NSMutableDictionary, NSProcessInfo, NSString, NSTask,
    NSTaskTerminationReason, NSURL,
};

use crate::delegate::AppDelegate;
use crate::dispatch::{MainOnly, on_main, on_main_after};
use crate::locate::{find_ocerz, rosetta_cache_present, wine_prefix};
use crate::macho::{Kind, program_kind};
use crate::ns::{create_dir, dir_of, display_name, home, is_executable, join, ns, path_ext};
use crate::run::{End, Item, Launch, Run, log_ends_with};

const WINEPREFIX: &str = "WINEPREFIX";

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn array_of(list: &[String]) -> Retained<NSArray<NSString>> {
    let list: Vec<_> = list.iter().map(|s| ns(s)).collect();
    NSArray::from_retained_slice(&list)
}

/// The app's own environment with one variable set.
fn environment_with(name: &str, value: &str) -> Retained<NSMutableDictionary<NSString, NSString>> {
    let all = NSMutableDictionary::dictionaryWithDictionary(&NSProcessInfo::processInfo().environment());
    all.insert(&*ns(name), &*ns(value));
    all
}

impl AppDelegate {
    pub fn run_item(&self, item: &Rc<Item>, native: bool, fex: bool) {
        if let Some(run) = self.run_path(&item.path, native, fex) {
            *item.run.borrow_mut() = Some(run);
        }
        self.ui().grid.reloadData();
    }

    pub fn run_path(&self, path: &str, force_native: bool, force_fex: bool) -> Option<Rc<Run>> {
        let name = display_name(path);
        let Some(ocerz) = find_ocerz() else {
            self.tell(
                "ocerz was not found",
                "Install AArchX in Terminal with\ncurl -fsSL https://mont127.github.io/AArchX/install.sh | sh\nand run \
                 the program again.",
            );
            return None;
        };
        let kind = match program_kind(path) {
            Ok(kind) => kind,
            Err(why) => {
                self.tell(&format!("{name} cannot run under AArchX"), why);
                return None;
            }
        };
        if kind == Kind::Windows {
            return self.run_windows(path, name, ocerz);
        }

        let ui = self.ui();
        let mut native = force_native || ui.native_box.state() == NSControlStateValueOn;
        let mut reason = None;
        if kind == Kind::I386 {
            native = true;
            reason = Some("32-bit");
        } else if !native && !rosetta_cache_present() {
            native = true;
            reason = Some("no Rosetta");
        }
        let fex = kind == Kind::Intel && (force_fex || ui.fex_box.state() == NSControlStateValueOn);
        let mut args = Vec::new();
        if native {
            args.push("-native");
        }
        if fex {
            args.push("-fex");
        }
        args.extend(["--", path]);
        let native_mode = match reason {
            Some(reason) => Some(format!("native, {reason}")),
            None => native.then(|| "native".to_string()),
        };
        let mode = match native_mode {
            Some(mode) if fex => Some(format!("{mode}, FEX")),
            None if fex => Some("FEX".to_string()),
            mode => mode,
        };
        let run = self.launch(Launch {
            path: path.to_string(),
            name,
            ocerz,
            args: strings(&args),
            env: None,
            cwd: home(),
            mode,
            wine: None,
        });
        // Native mode refuses a program it cannot bind before any of it has run, and cache mode can run it then.
        if native && kind == Kind::Intel && rosetta_cache_present() {
            let again: &[&str] = if fex { &["-fex", "--", path] } else { &["--", path] };
            *run.fallback.borrow_mut() = Some(strings(again));
        }
        Some(run)
    }

    /// Wine runs in cache mode, in the program's own folder, with the chosen build.
    fn run_windows(&self, path: &str, name: String, ocerz: String) -> Option<Rc<Run>> {
        let Some(build) = self.chosen_wine() else {
            self.tell(
                "No Wine was found",
                "Windows programs run through Wine. Install Wine Stable or Wine Staging from winehq.org, or \
                 MacNdCheese, which also runs Windows games under AArchX, and run the program again.",
            );
            return None;
        };
        if !rosetta_cache_present() {
            self.tell(
                "Windows programs need Rosetta installed",
                "Wine runs in cache mode, which reads Apple's x86-64 shared cache from Rosetta's package. Install it in \
                 Terminal with\nsoftwareupdate --install-rosetta --agree-to-license",
            );
            return None;
        }
        let prefix = wine_prefix();
        create_dir(&dir_of(&prefix), true);
        let args = if path_ext(path).to_lowercase() == "msi" {
            strings(&["--", &build.wine, "msiexec", "/i", path])
        } else {
            strings(&["--", &build.wine, path])
        };
        Some(self.launch(Launch {
            path: path.to_string(),
            name,
            ocerz,
            args,
            env: Some((WINEPREFIX, prefix)),
            cwd: dir_of(path),
            mode: Some(build.name),
            wine: Some(build.wine),
        }))
    }

    fn launch(&self, launch: Launch) -> Rc<Run> {
        let logs = join(&home(), "Library/Logs/AArchX");
        create_dir(&logs, true);
        let format = NSDateFormatter::new();
        format.setDateFormat(Some(&ns("yyyy-MM-dd HH.mm.ss")));
        let started = NSDate::date();
        let log = join(
            &logs,
            &format!(
                "{} {}.log",
                launch.name.replace('/', "-"),
                format.stringFromDate(&started)
            ),
        );
        let env = launch.env.as_ref().map_or(String::new(), |(k, v)| format!("{k}={v} "));
        let head = format!("{env}{} {}\n\n", launch.ocerz, launch.args.join(" "));
        let _ = std::fs::write(&log, "");
        let out = NSFileHandle::fileHandleForWritingAtPath(&ns(&log));
        if let Some(out) = &out {
            let _ = out.writeData_error(&NSData::with_bytes(head.as_bytes()));
        }

        let task = NSTask::new();
        task.setExecutableURL(Some(&NSURL::fileURLWithPath(&ns(&launch.ocerz))));
        task.setArguments(Some(&array_of(&launch.args)));
        if let Some((name, value)) = &launch.env {
            task.setEnvironment(Some(&environment_with(name, value)));
        }
        task.setCurrentDirectoryURL(Some(&NSURL::fileURLWithPath(&ns(&launch.cwd))));
        // SAFETY: file handles are among the things a task's streams may be.
        unsafe {
            if let Some(out) = &out {
                task.setStandardOutput(Some(out));
                task.setStandardError(Some(out));
            }
            task.setStandardInput(Some(&NSFileHandle::fileHandleWithNullDevice()));
        }
        let run = Rc::new(Run {
            launch,
            log,
            started,
            status: RefCell::new(String::new()),
            task: RefCell::new(None),
            fallback: RefCell::new(None),
        });
        // The handler runs on a thread of its own and names the run by its log, whose name no other run has.
        let log = run.log.clone();
        let ended = RcBlock::new(move |task: NonNull<NSTask>| {
            // SAFETY: the task that ended, alive for the length of this call.
            let task = unsafe { task.as_ref() };
            let status = task.terminationStatus();
            let end = if task.terminationReason() == NSTaskTerminationReason::UncaughtSignal {
                End::Signal(status)
            } else {
                End::Exit(status)
            };
            let log = log.clone();
            on_main(move || AppDelegate::shared().run_ended(&log, end));
        });
        // SAFETY: the handler only reads the task and hands plain values to the main thread.
        unsafe { task.setTerminationHandler(Some(&ended)) };
        let running = match &run.launch.mode {
            Some(mode) => format!("Running ({mode})"),
            None => "Running".to_string(),
        };
        *run.status.borrow_mut() = match task.launchAndReturnError() {
            Err(e) => format!("Could not start: {}", e.localizedDescription()),
            Ok(()) => {
                *run.task.borrow_mut() = Some(task);
                running
            }
        };
        if let Some(out) = out {
            let _ = out.closeAndReturnError();
        }
        self.ivars().runs.borrow_mut().insert(0, Rc::clone(&run));
        self.ui().table.reloadData();
        NSDocumentController::sharedDocumentController(objc2::MainThreadOnly::mtm(self))
            .noteNewRecentDocumentURL(&NSURL::fileURLWithPath(&ns(&run.launch.path)));
        run
    }

    fn run_ended(&self, log: &str, end: End) {
        let run = self.ivars().runs.borrow().iter().find(|r| r.log == log).cloned();
        let Some(run) = run else { return };
        let native = run.launch.args.iter().any(|a| a == "-native");
        let gave_up = |code: i32, line: &str| {
            native && matches!(end, End::Exit(status) if status == code) && log_ends_with(&run.log, line)
        };
        let refused = gave_up(71, "unresolved imports, which no virtual library exports");
        let stopped = gave_up(72, " not implemented");
        let how = match end {
            End::Signal(signal) => format!("Stopped by signal {signal}"),
            End::Exit(0) => "Exited".to_string(),
            End::Exit(_) if refused => "Native mode cannot run it yet".to_string(),
            End::Exit(_) if stopped => "Stopped at a call native mode cannot make yet".to_string(),
            End::Exit(code) => format!("Exited with code {code}"),
        };
        let fallback = run.fallback.borrow().clone();
        *run.task.borrow_mut() = None;
        *run.status.borrow_mut() = match (&run.launch.mode, &fallback) {
            (_, Some(_)) if refused => format!("{how}; started it in cache mode"),
            (_, Some(_)) if stopped => format!("{how}; untick Native to run it in cache mode"),
            (Some(mode), _) if !refused && !stopped => format!("{how} ({mode})"),
            _ => how,
        };
        if let Some(args) = fallback.filter(|_| refused) {
            // Nothing of the program ran: it starts again in cache mode, and its tile follows the new run.
            let again = self.launch(Launch {
                args,
                mode: Some("cache mode, after native mode could not".to_string()),
                ..run.launch.clone()
            });
            for item in self.ivars().items.borrow().iter() {
                let mut latest = item.run.borrow_mut();
                if latest.as_ref().is_some_and(|r| Rc::ptr_eq(r, &run)) {
                    *latest = Some(Rc::clone(&again));
                }
            }
        }
        self.ui().table.reloadData();
        self.ui().grid.reloadData();
    }

    /// SIGTERM first, as quitting would, and the prefix's wineserver for a Windows program, which ends every Wine
    /// process in that prefix; SIGKILL if ocerz is still there 5 s later.
    pub fn stop_run(&self, run: &Run) {
        let Some(task) = run.running_task() else { return };
        task.terminate();
        if let (Some(wine), Some((WINEPREFIX, prefix))) = (&run.launch.wine, &run.launch.env) {
            let server = join(&dir_of(wine), "wineserver");
            if let Some(ocerz) = find_ocerz().filter(|_| is_executable(&server)) {
                let kill = NSTask::new();
                kill.setExecutableURL(Some(&NSURL::fileURLWithPath(&ns(&ocerz))));
                kill.setArguments(Some(&array_of(&strings(&["--", &server, "-k"]))));
                kill.setEnvironment(Some(&environment_with(WINEPREFIX, prefix)));
                let null = NSFileHandle::fileHandleWithNullDevice();
                // SAFETY: file handles are among the things a task's streams may be.
                unsafe {
                    kill.setStandardOutput(Some(&null));
                    kill.setStandardError(Some(&null));
                }
                let _ = kill.launchAndReturnError();
            }
        }
        let task = MainOnly(task);
        on_main_after(5, move || {
            let task = { task }.0;
            if task.isRunning() {
                // SAFETY: a process of this app's own, still running.
                unsafe { libc::kill(task.processIdentifier(), libc::SIGKILL) };
            }
        });
    }
}
