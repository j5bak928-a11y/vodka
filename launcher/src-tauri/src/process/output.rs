use super::*;

pub(super) fn read_lines(stream: impl Read, source: &'static str, output: mpsc::SyncSender<Line>) {
    let mut reader = BufReader::new(stream);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        const LIMIT: u64 = 16 * 1024;
        match (&mut reader).take(LIMIT).read_until(b'\n', &mut bytes) {
            Ok(0) => break,
            Ok(_) => {
                if bytes.len() == LIMIT as usize && bytes.last() != Some(&b'\n') {
                    // Drain a single oversized record without parsing its suffix as evidence.
                    if reader.skip_until(b'\n').is_err() {
                        break;
                    }
                    bytes.extend_from_slice(b" [truncated]");
                }
                let text = String::from_utf8_lossy(&bytes)
                    .trim_end_matches(['\n', '\r'])
                    .to_owned();
                if output.send(Line { source, text }).is_err() {
                    break;
                }
            }
            Err(error) => {
                let _ = output.send(Line {
                    source,
                    text: format!("Reading process output: {error}"),
                });
                break;
            }
        }
    }
}

/// launcher.log only ever grew. Rotate it once it passes this size.
pub(super) const LOG_LIMIT: u64 = 16 * 1024 * 1024;

/// Open launcher.log for a new operation. Past `limit`, the previous log
/// becomes launcher.1.log, replacing the older copy. Rotation is best effort:
/// when another program holds either file, lines keep going to launcher.log
/// rather than failing the launch. Only a log that cannot be opened is an error.
pub(super) fn open_log(logs: &Path, limit: u64) -> std::io::Result<File> {
    let path = logs.join("launcher.log");
    if fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() > limit) {
        let _ = fs::rename(&path, logs.join("launcher.1.log"));
    }
    OpenOptions::new().create(true).append(true).open(path)
}

/// The exact bytes the per-line writes produced: `[source] text` and a newline.
pub(super) fn log_text(lines: &[Line]) -> String {
    let mut text = String::new();
    for line in lines {
        text.push('[');
        text.push_str(line.source);
        text.push_str("] ");
        text.push_str(&line.text);
        text.push('\n');
    }
    text
}

pub(crate) struct Output {
    pub(super) installation: crate::instance::Installation,
    pub(super) app: AppHandle,
    pub(super) log: File,
    pub(super) status: Status,
    pub(super) history: Arc<Mutex<crate::diagnostics::History>>,
}

impl Output {
    pub(crate) fn message(&mut self, message: impl Into<String>) {
        self.status.message = message.into();
        let _ = self.app.emit("process-status", &self.status);
    }

    pub(super) fn lines(&mut self, lines: &[Line]) {
        // One write per batch of up to 256 lines instead of one per line.
        let _ = self.log.write_all(log_text(lines).as_bytes());
        let events: Vec<_> = lines
            .iter()
            .map(|line| {
                crate::diagnostics::LogEvent::new(line, self.status.kind, self.status.failed)
            })
            .collect();
        self.history
            .lock()
            .unwrap()
            .record(&events, self.status.crash.as_ref());
        let _ = self.app.emit("process-log", &events);
    }

    pub(crate) fn note(&mut self, text: impl Into<String>) {
        self.lines(&[Line {
            source: "launcher",
            text: text.into(),
        }]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(source: &'static str, text: &str) -> Line {
        Line {
            source,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_batch_writes_the_same_bytes_as_one_write_per_line() {
        let lines = [
            line("stdout", "first"),
            line("stderr", ""),
            line("launcher", "ü [x] 100%"),
        ];
        let mut expected = Vec::new();
        for line in &lines {
            writeln!(expected, "[{}] {}", line.source, line.text).unwrap();
        }
        assert_eq!(log_text(&lines).as_bytes(), expected);
        assert_eq!(log_text(&[]), "");
    }

    #[test]
    fn the_log_rotates_only_past_the_limit_and_keeps_one_previous_copy() {
        let temp = tempfile::tempdir().unwrap();
        let logs = temp.path();
        let current = logs.join("launcher.log");
        let previous = logs.join("launcher.1.log");

        let mut log = open_log(logs, 8).unwrap();
        log.write_all(b"12345678").unwrap();
        drop(log);
        // At the limit: keep appending.
        open_log(logs, 8).unwrap().write_all(b"9").unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"123456789");
        assert!(!previous.exists());

        // Past the limit: start fresh and keep the old log.
        open_log(logs, 8).unwrap().write_all(b"new").unwrap();
        assert_eq!(fs::read(&previous).unwrap(), b"123456789");
        assert_eq!(fs::read(&current).unwrap(), b"new");

        // A second rotation replaces the older copy.
        fs::write(&current, b"0123456789").unwrap();
        open_log(logs, 8).unwrap();
        assert_eq!(fs::read(&previous).unwrap(), b"0123456789");
        assert_eq!(fs::read(&current).unwrap(), b"");
    }

    #[test]
    fn a_failed_rotation_keeps_logging_instead_of_failing_the_launch() {
        let temp = tempfile::tempdir().unwrap();
        let logs = temp.path();
        let current = logs.join("launcher.log");
        fs::write(&current, b"0123456789").unwrap();
        // The rename cannot replace a directory, like a file another program holds.
        fs::create_dir(logs.join("launcher.1.log")).unwrap();
        fs::write(logs.join("launcher.1.log").join("keep"), b"").unwrap();
        open_log(logs, 8).unwrap().write_all(b"!").unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"0123456789!");
        assert!(logs.join("launcher.1.log").join("keep").exists());

        // Only a log that cannot be opened at all is an error.
        let blocked = logs.join("blocked");
        fs::create_dir_all(blocked.join("launcher.log")).unwrap();
        assert!(open_log(&blocked, 8).is_err());
    }
}
