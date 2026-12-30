//! The process runner: spawn an external program, watch it until it
//! exits or is killed, and report everything it said.
//!
//! The child runs with null stdin, piped stdout and stderr and
//! `kill_on_drop(true)`. On the hard timeout or when `stop_when`
//! matches a completed output line it is killed with `SIGKILL` —
//! `UZDoom` ignores `SIGTERM` while it shows an error window — and
//! then waited for, so no zombie stays. Both pipes are merged in
//! arrival order into one output, decoded lossily with ANSI escapes
//! (`ESC [ ... letter`) removed and capped at `OUTPUT_CAP` bytes: a
//! truncation keeps the first and last halves, separated by the marker
//! line.
//!
//! The runner never holds the session lock and never writes to the
//! server's stdout: the whole observation comes back as a
//! [`RunOutcome`].

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Instant;

use core::time::Duration;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use tokio::io::{AsyncBufReadExt as _, AsyncRead, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::time::timeout;

use crate::error::CyberError;

/// The stop predicate: called on each completed output line; `true`
/// ends the run early and kills the child.
pub(crate) type StopWhen = fn(&str) -> bool;

/// The bytes before and after a CSI sequence: the kept prefix and the
/// bytes the scan resumes with.
type CsiSplit<'bytes> = (&'bytes [u8], &'bytes [u8]);

/// The merged output the runner keeps, in bytes: past it the first
/// half and the last half survive, separated by the marker line.
const OUTPUT_CAP: usize = 256 * 1024;

/// The marker line a capped output carries where bytes were dropped.
pub(crate) const TRUNCATION_MARKER: &str = "... output truncated ...";

/// The tail slack that makes cap trims rare instead of per line.
const TRIM_SLACK: usize = 64 * 1024;

/// The line separator the readers split on.
const LINE_FEED: u8 = b'\n';

/// The `ESC` byte that opens an ANSI escape sequence.
const ESCAPE: u8 = 0x1b;

/// The `[` byte that opens an ANSI CSI sequence.
const CSI_OPEN: u8 = b'[';

/// The first byte that can close an ANSI CSI sequence: `@`.
const CSI_FINAL_FIRST: u8 = 0x40;

/// The last byte that can close an ANSI CSI sequence: `~`.
const CSI_FINAL_LAST: u8 = 0x7e;

/// One external-program run: what to run, where, with what environment
/// and when to stop watching.
#[derive(Debug)]
pub struct RunRequest {
    /// The program to run: the path [`crate::launcher::find_program`]
    /// found.
    pub program: PathBuf,
    /// The program's arguments, in order.
    pub args: Vec<OsString>,
    /// Environment variables added to (or overriding) the inherited
    /// ones.
    pub env: Vec<(String, String)>,
    /// Environment variable names removed from the inherited
    /// environment, e.g. `DISPLAY`.
    pub unset: Vec<String>,
    /// The working directory the program runs in: a
    /// [`crate::launcher::WorkDir`].
    pub dir: PathBuf,
    /// The hard timeout: the child is killed when it runs past it.
    pub timeout: Duration,
    /// When `Some`, the run stops early — the child is killed — as soon
    /// as this returns `true` for a completed output line.
    pub stop_when: Option<StopWhen>,
}

/// What one run observed: the exit code (`None` when the child was
/// killed by a signal), the two stop reasons, the merged output and how
/// long the run took.
#[derive(Debug)]
pub struct RunOutcome {
    /// The child's exit code, `None` when it was killed by a signal.
    pub exit: Option<i32>,
    /// Whether the hard timeout fired and killed the child.
    pub timed_out: bool,
    /// Whether `stop_when` matched a line and killed the child.
    pub stopped: bool,
    /// stdout and stderr merged in arrival order, lossily decoded, with
    /// ANSI escapes removed and capped at `OUTPUT_CAP` bytes.
    pub output: String,
    /// How long the run took, in milliseconds.
    pub elapsed_ms: u64,
}

/// Runs `request` to completion, under its timeout and `stop_when`, and
/// reports what the child said and how it ended.
///
/// The session lock is never held here: callers take the paths they
/// need, drop the session guard, and only then call this — a port can
/// run for the whole timeout.
///
/// # Errors
///
/// [`CyberError::Io`] when the child cannot be spawned or waited for.
#[inline]
pub async fn run(request: RunRequest) -> Result<RunOutcome, CyberError> {
    let started = Instant::now();
    let mut child = spawn(&request)?;
    let stdout = child.stdout.take().ok_or_else(|| missing_pipe("stdout"))?;
    let stderr = child.stderr.take().ok_or_else(|| missing_pipe("stderr"))?;
    let mut drain = Drain::new(stdout, stderr, request.stop_when);
    let drained = timeout(request.timeout, drain.read_all()).await;
    let timed_out = drained.is_err();
    if timed_out || drain.stopped() {
        // `SIGKILL`, not `SIGTERM`: UZDoom ignores SIGTERM while it
        // shows an error window, so only a kill it cannot trap ends it.
        let killed = child.kill().await;
        drop(killed);
    }
    let status = child.wait().await?;
    Ok(RunOutcome {
        exit: status.code(),
        timed_out,
        stopped: drain.stopped(),
        output: drain.finish(),
        elapsed_ms: elapsed_ms(started),
    })
}

/// Builds and spawns the child `request` describes: null stdin, piped
/// stdout and stderr, the request's environment over the inherited one
/// and `kill_on_drop(true)`, so a dropped runner never leaves the port
/// running.
fn spawn(request: &RunRequest) -> Result<Child, CyberError> {
    let mut command = Command::new(&request.program);
    command
        .args(&request.args)
        .current_dir(&request.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for entry in &request.env {
        command.env(&entry.0, &entry.1);
    }
    for name in &request.unset {
        command.env_remove(name);
    }
    command.spawn().map_err(|error| {
        CyberError::Io(format!(
            "cannot launch {}: {error}",
            request.program.display()
        ))
    })
}

/// The refusal for a child whose pipe the runner asked for but cannot
/// hold: both streams are always piped, so this is a server bug.
fn missing_pipe(which: &str) -> CyberError {
    CyberError::Internal(format!(
        "the child's {which} pipe is missing; the runner always pipes both streams"
    ))
}

/// The milliseconds since `started`, saturated at `u64::MAX` on the
/// impossible overflow.
fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The two pipe readers and the capped, stop-watched feed they share.
struct Drain {
    /// The child's stdout pipe.
    out: Pipe<ChildStdout>,
    /// The child's stderr pipe.
    err: Pipe<ChildStderr>,
    /// The capped merged output and the stop flag.
    feed: Feed,
    /// The stop predicate run on every completed line.
    stop_when: Option<StopWhen>,
}

impl Drain {
    /// A drain over the two pipes, feeding a fresh capped output.
    fn new(out: ChildStdout, err: ChildStderr, stop_when: Option<StopWhen>) -> Self {
        Self {
            out: Pipe::new(out),
            err: Pipe::new(err),
            feed: Feed {
                cap: Cap::new(OUTPUT_CAP),
                stopped: false,
            },
            stop_when,
        }
    }

    /// Whether `stop_when` has matched a completed line.
    const fn stopped(&self) -> bool {
        self.feed.stopped
    }

    /// The merged output: the head, the marker line when bytes were
    /// dropped, and the last half of the tail, decoded lossily.
    fn finish(&self) -> String {
        self.feed.cap.finish()
    }

    /// Reads both pipes line by line, merging the lines in arrival
    /// order, until both reach EOF or `stop_when` matches a line.
    ///
    /// Whichever pipe wakes first is drained one line, so neither pipe
    /// can back up while the other is being read; the reads are
    /// cancel-safe, so the `select!` loses nothing when the other pipe
    /// wakes.
    async fn read_all(&mut self) {
        while !(self.feed.stopped || (self.out.done && self.err.done)) {
            tokio::select! {
                read = self.out.reader.read_until(LINE_FEED, &mut self.out.line),
                    if !self.out.done =>
                {
                    Self::finish_read(&mut self.out, &mut self.feed, self.stop_when, read);
                },
                read = self.err.reader.read_until(LINE_FEED, &mut self.err.line),
                    if !self.err.done =>
                {
                    Self::finish_read(&mut self.err, &mut self.feed, self.stop_when, read);
                },
            }
        }
    }

    /// Handles one `read_until` result: a read error ends the pipe, a
    /// completed count feeds the line.
    fn finish_read<R>(
        pipe: &mut Pipe<R>,
        feed: &mut Feed,
        stop_when: Option<StopWhen>,
        read: io::Result<usize>,
    ) {
        match read {
            Ok(count) => Self::consume(pipe, feed, stop_when, count),
            Err(_error) => pipe.done = true,
        }
    }

    /// Feeds the `count` bytes `read_until` reported: zero ends the
    /// pipe, a completed line is ANSI-stripped, fed to the cap and run
    /// through the stop predicate.
    fn consume<R>(pipe: &mut Pipe<R>, feed: &mut Feed, stop_when: Option<StopWhen>, count: usize) {
        if count == 0 {
            pipe.done = true;
            return;
        }
        let raw = core::mem::take(&mut pipe.line);
        let clean = strip_ansi(&raw);
        feed.cap.push_line(&clean);
        let stripped = String::from_utf8_lossy(&clean);
        let line = stripped.trim_end_matches('\n');
        if stop_when.is_some_and(|matches| matches(line)) {
            feed.stopped = true;
        }
    }
}

/// One child pipe read line by line into the shared feed.
struct Pipe<R> {
    /// The buffered reader over the pipe.
    reader: BufReader<R>,
    /// The line being assembled, taken after every line.
    line: Vec<u8>,
    /// Whether the pipe reached EOF or a read error.
    done: bool,
}

impl<R: AsyncRead> Pipe<R> {
    /// A pipe over `reader`, with an empty line buffer.
    fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            line: Vec::new(),
            done: false,
        }
    }
}

/// The merged output state both pipes feed: the capped bytes and the
/// flag `stop_when` sets.
struct Feed {
    /// The capped merged bytes.
    cap: Cap,
    /// Whether `stop_when` has matched a completed line.
    stopped: bool,
}

/// The capped merged output: the first half and the last half of the
/// bytes seen, with a marker line between them once bytes were dropped.
pub(crate) struct Cap {
    /// The bytes kept from the start of the output.
    head: Vec<u8>,
    /// The bytes kept from the end of the output.
    tail: Vec<u8>,
    /// How many bytes the cap has dropped so far.
    dropped: u64,
    /// The byte budget the head and the tail share.
    budget: usize,
}

impl Cap {
    /// A fresh cap over a `budget` byte budget.
    pub(crate) const fn new(limit: usize) -> Self {
        Self {
            head: Vec::new(),
            tail: Vec::new(),
            dropped: 0,
            budget: limit,
        }
    }

    /// Appends one line's bytes: the head fills first, then the tail
    /// takes over, trimming itself back to the trim point and counting
    /// everything dropped.
    pub(crate) fn push_line(&mut self, bytes: &[u8]) {
        if self.head.len() < self.half() {
            self.head.extend_from_slice(bytes);
            return;
        }
        self.tail.extend_from_slice(bytes);
        if self.tail.len() > self.trim_point() {
            self.trim_tail();
        }
    }

    /// The merged output: the head, the marker line when bytes were
    /// dropped, and the last half of the tail, decoded lossily.
    pub(crate) fn finish(&self) -> String {
        let mut out = Vec::new();
        out.extend_from_slice(&self.head);
        if self.dropped > 0 || self.tail.len() > self.half() {
            out.extend_from_slice(TRUNCATION_MARKER.as_bytes());
            out.push(b'\n');
        }
        let keep_from = self.tail.len().saturating_sub(self.half());
        let kept = self
            .tail
            .split_at_checked(keep_from)
            .map_or(self.tail.as_slice(), |(_, rest)| rest);
        out.extend_from_slice(kept);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Half the byte budget: the size the head and the tail each keep.
    fn half(&self) -> usize {
        self.budget.checked_div(2).unwrap_or(0)
    }

    /// The tail length that triggers a trim: the half plus the slack
    /// that makes trims rare instead of per line.
    fn trim_point(&self) -> usize {
        self.half()
            .saturating_add(self.budget.checked_div(2).unwrap_or(0).min(TRIM_SLACK))
    }

    /// Drops the oldest tail bytes past the trim point, counting them.
    fn trim_tail(&mut self) {
        let keep_from = self.tail.len().saturating_sub(self.trim_point());
        let mut front = core::mem::take(&mut self.tail);
        self.tail = front.split_off(keep_from);
        self.dropped = self.dropped.saturating_add(to_u64(keep_from));
    }
}

/// The byte count as `u64`, saturated on the impossible overflow.
fn to_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

/// The bytes with every complete `ESC [ ... letter` sequence removed,
/// the bytes around them kept: lines are stripped as they complete, so
/// a sequence is always whole inside one line.
pub(crate) fn strip_ansi(bytes: &[u8]) -> Vec<u8> {
    let mut clean = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((kept, after)) = split_at_csi(rest) {
        clean.extend_from_slice(kept);
        rest = after;
    }
    clean.extend_from_slice(rest);
    clean
}

/// Splits `rest` at the first complete `ESC [ ... letter` sequence:
/// the bytes before the sequence and the bytes after its final byte.
/// `None` when `rest` holds no complete sequence.
pub(crate) fn split_at_csi(rest: &[u8]) -> Option<CsiSplit<'_>> {
    let escape_at = rest.iter().position(|byte| *byte == ESCAPE)?;
    let (before, escaped) = rest.split_at_checked(escape_at)?;
    let (escape, after_escape) = escaped.split_first()?;
    if *escape != ESCAPE {
        return None;
    }
    let (open, opened) = after_escape.split_first()?;
    if *open != CSI_OPEN {
        return None;
    }
    let mut cursor = opened;
    while let Some((byte, tail)) = cursor.split_first() {
        if is_csi_param(*byte) {
            cursor = tail;
        } else if (CSI_FINAL_FIRST..=CSI_FINAL_LAST).contains(byte) {
            return Some((before, tail));
        } else {
            return None;
        }
    }
    None
}

/// Whether `byte` is a byte an ANSI CSI sequence may hold before its
/// final byte: the `0x20..=0x3f` intermediates and parameters.
fn is_csi_param(byte: u8) -> bool {
    (0x20..=0x3f).contains(&byte)
}
