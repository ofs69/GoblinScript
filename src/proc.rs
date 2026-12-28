//! The processes around the window: the ones the goblins start, and the
//! console the app was or was not started from.
//!
//! The exe is a console program, because half its life is a command in
//! somebody's terminal. Opened from a desktop it is a window instead, and two
//! things about a console program show there: every `ffmpeg` it starts would
//! flash a console of its own, and Windows hands the exe itself a console
//! nobody asked for. Both are answered here, once.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// The app is a window with no console behind it.
static WINDOWED: AtomicBool = AtomicBool::new(false);

/// A tool to run. Behind a window it gets no console of its own; from a
/// terminal it keeps the terminal's, which is what lets yt-dlp draw its own
/// progress there.
pub fn command(tool: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(tool);
    #[cfg(windows)]
    if WINDOWED.load(Ordering::Relaxed) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// A tool and everything it starts, stopped together. Killing the tool alone
/// leaves the rest running: a packed yt-dlp is a launcher with the real one
/// under it, and that one starts ffmpeg.
///
/// On Windows they also end with this process, however it ends.
pub struct Family {
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
    #[cfg(not(windows))]
    group: rustix::process::Pid,
}

impl Family {
    /// Start `c` as the first of its family.
    pub fn spawn(mut c: Command) -> std::io::Result<(std::process::Child, Family)> {
        #[cfg(windows)]
        {
            use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
            use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
            let job = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0) };
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            unsafe {
                SetInformationJobObject(
                    HANDLE(job.as_raw_handle()),
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as *const _,
                    std::mem::size_of_val(&limits) as u32,
                )?;
            }
            let mut child = c.spawn()?;
            // whatever it starts from here on is born into the job
            if let Err(e) = unsafe { AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle())) } {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.into());
            }
            Ok((child, Family { job }))
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::process::CommandExt;
            let child = c.process_group(0).spawn()?;
            let group = rustix::process::Pid::from_child(&child);
            Ok((child, Family { group }))
        }
    }

    /// Stop all of them where they are. Never blocks.
    pub fn kill(&self) {
        #[cfg(windows)]
        unsafe {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::{Foundation::HANDLE, System::JobObjects::TerminateJobObject};
            let _ = TerminateJobObject(HANDLE(self.job.as_raw_handle()), 1);
        }
        #[cfg(not(windows))]
        let _ = rustix::process::kill_process_group(self.group, rustix::process::Signal::KILL);
    }
}

/// What a tool writes, given `feed` to read. It is stopped where it is, as a
/// [`Cancelled`](crate::cancel::Cancelled), once nobody wants it any more: a
/// picture of a large video can take seconds, and whoever asked may have moved
/// on after one.
pub fn output_while(mut c: Command, feed: Option<Vec<u8>>, wanted: &dyn Fn() -> bool) -> anyhow::Result<Vec<u8>> {
    c.stdin(if feed.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (mut child, family) = Family::spawn(c)?;
    // more than a pipe holds goes either way, so both ends have a hand of
    // their own
    let mut from = child.stdout.take().expect("piped");
    let read = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = from.read_to_end(&mut out);
        out
    });
    let write = child.stdin.take().zip(feed).map(|(mut to, px)| {
        std::thread::spawn(move || {
            let _ = to.write_all(&px);
        })
    });
    let mut gone = false;
    while !read.is_finished() {
        if !gone && !wanted() {
            gone = true;
            // A launcher can leave the real ffmpeg holding the pipe open.
            family.kill();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = child.wait();
    if let Some(w) = write {
        let _ = w.join();
    }
    anyhow::ensure!(!gone, crate::cancel::Cancelled);
    Ok(read.join().unwrap_or_default())
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
    fn FreeConsole() -> i32;
    fn AllocConsole() -> i32;
    fn GetStdHandle(which: u32) -> isize;
}

/// How many processes share this console: 0 without one, 1 when Windows made
/// it for this process alone, more when a shell was there first.
#[cfg(windows)]
fn console_sharers() -> u32 {
    let mut ids = [0u32; 4];
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) }
}

/// Was the app opened from a desktop rather than typed into a terminal? True
/// where the console is ours alone (or absent), which is what a double-click
/// and a file dropped on the exe look like. Always false off Windows: a
/// desktop there leaves no such mark, and guessing would take a command away
/// from a script.
pub fn from_desktop() -> bool {
    #[cfg(windows)]
    {
        console_sharers() <= 1
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The console window closes the moment this process ends, so the last line on
/// it needs holding.
pub fn owns_console() -> bool {
    #[cfg(windows)]
    {
        console_sharers() == 1
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// A run that talks needs somewhere to talk. Started from a desktop shortcut
/// with options on it, the exe is given no console (build.rs says why) and
/// opens one here; a client that gave it pipes is left alone.
pub fn need_console() {
    #[cfg(windows)]
    {
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        if console_sharers() == 0 && unsafe { GetStdHandle(STD_OUTPUT_HANDLE) } == 0 {
            unsafe { AllocConsole() };
        }
    }
}

/// From here on the app is a window. A console that Windows opened just for us
/// goes away; a terminal the user typed into is theirs and stays.
pub fn become_window() {
    #[cfg(windows)]
    {
        if owns_console() {
            unsafe { FreeConsole() };
        }
        WINDOWED.store(console_sharers() == 0, Ordering::Relaxed);
    }
    #[cfg(not(windows))]
    WINDOWED.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A minute of ffmpeg ends as soon as nobody wants it, and says that it was
    /// stopped rather than that it failed.
    #[test]
    fn a_tool_nobody_waits_for_is_stopped() {
        let run = |s: &str| {
            // Exercise a launcher even when ffmpeg is installed directly.
            #[cfg(windows)]
            let mut c = {
                let mut launcher = command("cmd.exe");
                launcher.args(["/d", "/c", "ffmpeg"]);
                launcher
            };
            #[cfg(not(windows))]
            let mut c = command("ffmpeg");
            c.args(["-loglevel", "error", "-re", "-f", "lavfi", "-i", &format!("color=s=16x16:r=10:d={s}")])
                .args(["-pix_fmt", "gray", "-f", "rawvideo", "-"]);
            c
        };
        let t = Instant::now();
        let e = output_while(run("60"), None, &|| t.elapsed() < Duration::from_millis(400)).unwrap_err();
        assert!(crate::cancel::is_cancel(&e), "{e:#}");
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        assert_eq!(output_while(run("0.2"), None, &|| true).unwrap().len(), 2 * 256);
    }
}
