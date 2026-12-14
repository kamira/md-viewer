//! Runs an external drawing tool in a scratch directory, with a time limit.

use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use super::DiagramError;

const MAX_STDERR_CHARS: usize = 2000;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct ToolOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub success: bool,
}

/// A tool that exits with a non-zero code is `Failed` with its stderr, so
/// `success` is true in every `Ok`.
pub fn run_tool(
    mut cmd: Command,
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<ToolOutput, DiagramError> {
    let dir = tempfile::TempDir::new().map_err(failed)?;
    cmd.current_dir(dir.path())
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let deadline = Instant::now() + timeout;
    let timed_out = DiagramError::Timeout {
        secs: timeout.as_secs(),
    };
    let mut child = cmd.spawn().map_err(failed)?;

    // Each pipe has its own thread, so a full one cannot stall the others.
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), stdin) {
        let input = input.to_vec();
        // A tool may exit without reading all of its input.
        thread::spawn(move || pipe.write_all(&input));
    }
    let stdout = drain(child.stdout.take(), u64::MAX);
    // No character takes more than four bytes.
    let stderr = drain(child.stderr.take(), 4 * MAX_STDERR_CHARS as u64);

    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        if Instant::now() >= deadline {
            kill(&mut child);
            return Err(timed_out);
        }
        thread::sleep(Duration::from_millis(10));
    };

    // A process the tool started may still hold a pipe open.
    let receive = |pipe: &Receiver<Vec<u8>>| {
        pipe.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| timed_out.clone())
    };
    let stdout = receive(&stdout)?;
    let stderr: String = String::from_utf8_lossy(&receive(&stderr)?)
        .chars()
        .take(MAX_STDERR_CHARS)
        .collect();

    if !status.success() {
        return Err(DiagramError::Failed { message: stderr });
    }
    Ok(ToolOutput {
        stdout,
        stderr,
        success: true,
    })
}

fn failed(error: io::Error) -> DiagramError {
    DiagramError::Failed {
        message: error.to_string(),
    }
}

/// Reads `pipe` to its end, keeping the first `keep` bytes.
fn drain(pipe: Option<impl Read + Send + 'static>, keep: u64) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut pipe) = pipe {
            // What was read before an error is still worth reporting.
            let _ = pipe.by_ref().take(keep).read_to_end(&mut kept);
            let _ = io::copy(&mut pipe, &mut io::sink());
        }
        let _ = sender.send(kept);
    });
    receiver
}

/// Kills the tool and, on Windows, whatever it started.
fn kill(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // `Child::kill` ends one process. taskkill walks the tree, which it can
        // only do while the parent is still alive.
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let _ = Command::new(std::path::Path::new(&system).join(r"System32\taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    // Both fail only if the process has already exited.
    let _ = child.kill();
    let _ = child.wait();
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

    #[test]
    fn run_tool_timeout_kills_grandchildren() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("survived");
        let line = format!(
            "cmd /C \"ping -n 3 127.0.0.1 >nul & echo x> {}\"",
            marker.display()
        );
        let result = run_tool(cmd(&line), None, Duration::from_secs(1));
        assert!(matches!(result, Err(DiagramError::Timeout { .. })));
        std::thread::sleep(Duration::from_secs(3));
        assert!(!marker.exists(), "a grandchild outlived the timeout");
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
}
