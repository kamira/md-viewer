//! Runs an external drawing tool in a scratch directory, with a time limit.

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::DiagramError;

const MAX_STDERR_CHARS: usize = 2000;
const MAX_STDOUT_BYTES: usize = 32 * 1024 * 1024;
/// How long output may still arrive once the tool has exited.
const PIPE_GRACE: Duration = Duration::from_millis(500);

pub struct ToolOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub success: bool,
}

/// Runs the tool in a scratch directory of its own.
///
/// A tool that exits with a non-zero code is `Failed` with its stderr, so
/// `success` is true in every `Ok`. Writing more than 32 MiB is `Failed` too.
pub fn run_tool(
    cmd: Command,
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<ToolOutput, DiagramError> {
    let dir = tempfile::TempDir::new().map_err(failed)?;
    let output = run_tool_in(cmd, dir.path(), stdin, timeout)?;
    if !output.success {
        return Err(DiagramError::Failed {
            message: output.stderr,
        });
    }
    Ok(output)
}

/// [`run_tool`] in a directory the caller keeps. A non-zero exit code is `Ok`
/// with `success` false, so that the caller can read stdout and any log; `stderr`
/// then holds the exit code if the tool wrote nothing there.
pub fn run_tool_in(
    mut cmd: Command,
    dir: &Path,
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<ToolOutput, DiagramError> {
    cmd.current_dir(dir)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let deadline = Instant::now() + timeout;
    let timed_out = DiagramError::Timeout {
        secs: timeout.as_secs(),
    };
    let (mut child, tree) = Tree::spawn(&mut cmd).map_err(failed)?;

    // Each pipe has its own thread, so a full one cannot stall the others.
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), stdin) {
        let input = input.to_vec();
        // A tool may exit without reading all of its input.
        thread::spawn(move || pipe.write_all(&input));
    }
    let stdout = drain(child.stdout.take(), MAX_STDOUT_BYTES);
    // No character takes more than four bytes.
    let stderr = drain(child.stderr.take(), 4 * MAX_STDERR_CHARS);
    let too_large = DiagramError::Failed {
        message: "輸出過大".into(),
    };

    let status = loop {
        if stdout.overflowed() {
            tree.kill(&mut child);
            return Err(too_large);
        }
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        if Instant::now() >= deadline {
            tree.kill(&mut child);
            return Err(timed_out);
        }
        thread::sleep(Duration::from_millis(10));
    };

    // A process the tool started may still hold a pipe open, so the end of the
    // output is not waited for past a short grace.
    let grace = Instant::now() + PIPE_GRACE;
    stdout.wait_until(grace);
    stderr.wait_until(grace);
    if stdout.overflowed() {
        return Err(too_large);
    }
    let mut stderr: String = String::from_utf8_lossy(&stderr.take())
        .chars()
        .take(MAX_STDERR_CHARS)
        .collect();

    if !status.success() && stderr.trim().is_empty() {
        // No code means a signal ended the tool.
        stderr = format!("工具結束碼 {}", status.code().unwrap_or(-1));
    }
    Ok(ToolOutput {
        stdout: stdout.take(),
        stderr,
        success: status.success(),
    })
}

fn failed(error: io::Error) -> DiagramError {
    DiagramError::Failed {
        message: error.to_string(),
    }
}

/// What a reader thread has collected from one pipe.
struct Drain {
    kept: Arc<Mutex<Vec<u8>>>,
    overflowed: Arc<AtomicBool>,
    done: Receiver<()>,
}

impl Drain {
    fn overflowed(&self) -> bool {
        self.overflowed.load(Ordering::Relaxed)
    }

    /// Waits for the end of the pipe, giving up at `deadline`.
    fn wait_until(&self, deadline: Instant) {
        let left = deadline.saturating_duration_since(Instant::now());
        let _ = self.done.recv_timeout(left);
    }

    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.kept.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Reads `pipe` to its end, keeping the first `keep` bytes.
fn drain(pipe: Option<impl Read + Send + 'static>, keep: usize) -> Drain {
    let (sender, done) = mpsc::channel();
    let kept = Arc::new(Mutex::new(Vec::new()));
    let overflowed = Arc::new(AtomicBool::new(false));
    let (buffer, overflow) = (kept.clone(), overflowed.clone());
    thread::spawn(move || {
        if let Some(mut pipe) = pipe {
            let mut chunk = [0; 8192];
            let mut room = keep;
            loop {
                let read = match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    // What was read before an error is still worth reporting.
                    Err(_) => break,
                };
                let fits = read.min(room);
                room -= fits;
                buffer
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend_from_slice(&chunk[..fits]);
                if fits < read {
                    overflow.store(true, Ordering::Relaxed);
                }
            }
        }
        let _ = sender.send(());
    });
    Drain {
        kept,
        overflowed,
        done,
    }
}

/// A started tool together with every process it starts.
struct Tree {
    #[cfg(windows)]
    job: job::Job,
}

impl Tree {
    fn spawn(cmd: &mut Command) -> io::Result<(Child, Tree)> {
        #[cfg(windows)]
        {
            let (child, job) = job::spawn(cmd)?;
            Ok((child, Tree { job }))
        }
        #[cfg(not(windows))]
        Ok((cmd.spawn()?, Tree {}))
    }

    /// Kills the tool and, on Windows, whatever it started.
    fn kill(&self, child: &mut Child) {
        #[cfg(windows)]
        self.job.terminate();
        // Both fail only if the process has already exited.
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A job object holds a process and all its descendants, even orphaned ones, and
/// ends them together. Walking the tree (`taskkill /T`) does neither: it ends a
/// child first, and the parent that was waiting for it runs on.
#[cfg(windows)]
mod job {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JobObjectBasicAccountingInformation, QueryInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    };

    pub struct Job(OwnedHandle);

    /// Starts `cmd` suspended, so that it is in the job before it can start
    /// anything of its own.
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Job)> {
        let job = Job::new()?;
        let mut child = cmd
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn()?;
        if let Err(error) = job.admit(&child).and_then(|()| resume(child.id())) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((child, job))
    }

    impl Job {
        fn new() -> io::Result<Job> {
            // SAFETY: no security attributes and no name.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: a new handle that nothing else owns.
            Ok(Job(unsafe { OwnedHandle::from_raw_handle(job) }))
        }

        fn handle(&self) -> HANDLE {
            self.0.as_raw_handle()
        }

        fn admit(&self, child: &Child) -> io::Result<()> {
            // SAFETY: both handles are open for the whole call.
            check(unsafe { AssignProcessToJobObject(self.handle(), child.as_raw_handle()) })
        }

        /// Ends every process in the job and waits, briefly, until none is left.
        pub fn terminate(&self) {
            // SAFETY: the job handle is open.
            unsafe { TerminateJobObject(self.handle(), 1) };
            let give_up = Instant::now() + Duration::from_secs(2);
            while self.active() > 0 && Instant::now() < give_up {
                thread::sleep(Duration::from_millis(5));
            }
        }

        /// How many processes are still running; 0 if that cannot be told.
        fn active(&self) -> u32 {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: `info` is the structure this class fills, of this size.
            let read = unsafe {
                QueryInformationJobObject(
                    self.handle(),
                    JobObjectBasicAccountingInformation,
                    (&raw mut info).cast(),
                    size_of_val(&info) as u32,
                    std::ptr::null_mut(),
                )
            };
            if read == 0 { 0 } else { info.ActiveProcesses }
        }
    }

    /// Lets a process started with `CREATE_SUSPENDED` run. `std` does not hand
    /// out the handle of its first thread, so it is found in a snapshot.
    fn resume(process: u32) -> io::Result<()> {
        // SAFETY: the flag asks for all threads; the process id is ignored.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new handle that nothing else owns.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        // SAFETY: the snapshot is open and `entry` states its own size.
        let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
        while more != 0 {
            if entry.th32OwnerProcessID == process {
                // SAFETY: plain values; a failure gives a null handle.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if thread.is_null() {
                    return Err(io::Error::last_os_error());
                }
                // SAFETY: a new handle that nothing else owns.
                let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
                // SAFETY: the thread handle is open.
                if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            // SAFETY: as for `Thread32First`.
            more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
        }
        Err(io::Error::other("the tool has no thread to resume"))
    }

    fn check(succeeded: i32) -> io::Result<()> {
        if succeeded == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::time::Instant;

    fn cmd(line: &str) -> Command {
        let mut cmd = Command::new("cmd");
        cmd.arg("/C").raw_arg(line);
        cmd
    }

    fn failure(line: &str) -> DiagramError {
        match run_tool(cmd(line), None, Duration::from_secs(20)) {
            Ok(_) => panic!("{line} succeeded"),
            Err(error) => error,
        }
    }

    #[test]
    fn run_tool_times_out() {
        let started = Instant::now();
        let result = run_tool(cmd("ping -n 5 127.0.0.1"), None, Duration::from_secs(1));
        assert_eq!(result.err(), Some(DiagramError::Timeout { secs: 1 }));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    /// Writes `marker` some four seconds after it starts.
    fn late_writer(dir: &std::path::Path) -> std::path::PathBuf {
        let marker = dir.join("survived");
        let script = "@ping -n 5 127.0.0.1 >nul\r\n@echo x> \"%~dp0survived\"\r\n";
        std::fs::write(dir.join("late.cmd"), script).unwrap();
        marker
    }

    /// Runs `line` past a one second limit, then waits out the late writer.
    fn time_out_and_wait(line: &str) {
        let result = run_tool(cmd(line), None, Duration::from_secs(1));
        assert!(matches!(result, Err(DiagramError::Timeout { .. })));
        std::thread::sleep(Duration::from_secs(5));
    }

    #[test]
    fn run_tool_timeout_kills_grandchildren() {
        let dir = tempfile::tempdir().unwrap();
        let marker = late_writer(dir.path());
        let script = dir.path().join("late.cmd");
        time_out_and_wait(&format!("cmd /C \"{}\"", script.display()));
        assert!(!marker.exists(), "a grandchild outlived the timeout");
    }

    /// The process between the tool and the writer is gone by the time limit, so
    /// a walk over parent process ids cannot reach the writer.
    #[test]
    fn run_tool_timeout_kills_orphaned_grandchildren() {
        let dir = tempfile::tempdir().unwrap();
        let marker = late_writer(dir.path());
        let middle = "@start /b cmd /C \"%~dp0late.cmd\"\r\n";
        std::fs::write(dir.path().join("middle.cmd"), middle).unwrap();
        let tool = "@cmd /C \"%~dp0middle.cmd\"\r\n@ping -n 20 127.0.0.1 >nul\r\n";
        std::fs::write(dir.path().join("tool.cmd"), tool).unwrap();
        time_out_and_wait(&format!("\"{}\"", dir.path().join("tool.cmd").display()));
        assert!(!marker.exists(), "an orphan outlived the timeout");
    }

    #[test]
    fn run_tool_reports_nonzero_exit() {
        assert!(matches!(failure("exit 3"), DiagramError::Failed { .. }));
    }

    #[test]
    fn run_tool_failure_message_is_stderr() {
        let DiagramError::Failed { message } = failure("echo boom>&2 & exit 1") else {
            panic!("not Failed");
        };
        assert_eq!(message.trim(), "boom");
    }

    #[test]
    fn run_tool_keeps_at_most_2000_stderr_characters() {
        let line = "(for /L %i in (1,1,300) do @echo 0123456789>&2) & exit 1";
        let DiagramError::Failed { message } = failure(line) else {
            panic!("not Failed");
        };
        assert_eq!(message.chars().count(), 2000);
    }

    #[test]
    fn run_tool_in_keeps_the_directory_and_stdout_of_a_failing_tool() {
        let dir = tempfile::tempdir().unwrap();
        let line = "echo oops& echo x> log & exit 1";
        let out = run_tool_in(cmd(line), dir.path(), None, Duration::from_secs(20)).unwrap();
        assert!(!out.success);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "oops");
        assert!(dir.path().join("log").exists());
    }

    #[test]
    fn run_tool_reports_a_program_that_cannot_start() {
        let missing = Command::new("md-viewer-no-such-tool");
        let result = run_tool(missing, None, Duration::from_secs(5));
        assert!(matches!(result, Err(DiagramError::Failed { .. })));
    }

    #[test]
    fn run_tool_feeds_stdin_and_returns_stdout() {
        // Larger than a pipe buffer, so writing and reading must overlap.
        let input = "line\r\n".repeat(50_000);
        let out = run_tool(
            cmd("findstr ."),
            Some(input.as_bytes()),
            Duration::from_secs(20),
        )
        .unwrap();
        assert!(out.success);
        assert_eq!(out.stdout, input.as_bytes());
    }

    #[test]
    fn run_tool_works_in_a_scratch_directory_it_removes() {
        let out = run_tool(cmd("cd"), None, Duration::from_secs(20)).unwrap();
        let dir = std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        assert_ne!(dir, std::env::current_dir().unwrap());
        assert!(!dir.exists(), "{} was left behind", dir.display());
    }

    #[test]
    fn run_tool_does_not_wait_for_a_grandchild_holding_the_pipes() {
        let started = Instant::now();
        let out = run_tool(
            cmd("echo drawn& start /b ping -n 5 127.0.0.1"),
            None,
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("drawn"));
        assert!(started.elapsed() < Duration::from_millis(1800));
    }

    fn type_file_of(len: usize) -> Result<ToolOutput, DiagramError> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("big");
        std::fs::write(&file, vec![b'a'; len]).unwrap();
        let line = format!("type \"{}\"", file.display());
        run_tool(cmd(&line), None, Duration::from_secs(60))
    }

    #[test]
    fn run_tool_returns_output_up_to_32_mib() {
        let out = type_file_of(32 * 1024 * 1024).unwrap();
        assert_eq!(out.stdout.len(), 32 * 1024 * 1024);
    }

    #[test]
    fn run_tool_rejects_more_than_32_mib_of_output() {
        assert_eq!(
            type_file_of(32 * 1024 * 1024 + 1).err(),
            Some(DiagramError::Failed {
                message: "輸出過大".into()
            })
        );
    }

    #[test]
    fn run_tool_reports_the_exit_code_when_stderr_is_empty() {
        assert_eq!(
            failure("exit 3"),
            DiagramError::Failed {
                message: "工具結束碼 3".into()
            }
        );
    }
}
