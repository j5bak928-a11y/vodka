//! Recording a route, `LARP_INPUT_RECORD=<path>`: from the title's first
//! in-game tick (`crate::world`) on, host pad slot 0's changes are written
//! to the file as an input script (`super::script`) with `w` times, so a
//! route played once with a controller is replayed the same way by
//! `LARP_INPUT_SCRIPT`. The file is made anew; it starts with the start
//! screen's press a replay makes ([`lines::HEADER`]). Keyboard and mouse
//! are not recorded: they do not reach the game through the pad.

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;

use super::{PadState, Source};

mod lines;

/// The host's input, its slot 0 written to the file as it is read.
struct Recording {
    host: Box<dyn Source>,
    file: BufWriter<File>,
    path: PathBuf,
    recorder: lines::Recorder,
    failed: bool,
}

impl Recording {
    fn note(&mut self, pad: Option<PadState>) {
        let Some(at) = crate::world::since() else {
            return;
        };
        if self.failed {
            return;
        }
        let pad = pad.unwrap_or_default();
        let axes = [
            pad.left_trigger,
            pad.right_trigger,
            pad.left_x,
            pad.left_y,
            pad.right_x,
            pad.right_y,
        ];
        let written = self.recorder.observe(at, pad.buttons, axes);
        if written.is_empty() {
            return;
        }
        let result = written
            .iter()
            .try_for_each(|line| writeln!(self.file, "{line}"))
            .and_then(|()| self.file.flush());
        if let Err(e) = result {
            self.failed = true;
            tracing::warn!(path = %self.path.display(), %e, "input record: not written; recording stops");
        }
    }
}

// Every method is the host's: recording only reads slot 0 on its way past.
impl Source for Recording {
    fn pad(&mut self, slot: usize) -> Option<(PadState, u32)> {
        let pad = self.host.pad(slot);
        if slot == 0 {
            self.note(pad.map(|(state, _)| state));
        }
        pad
    }
    fn pad_is_playstation(&self, slot: usize) -> bool {
        self.host.pad_is_playstation(slot)
    }
    fn apply_script(&mut self, slot_zero: &mut Option<PadState>) -> bool {
        self.host.apply_script(slot_zero)
    }
    fn keys(&mut self) -> Vec<super::KeyState> {
        self.host.keys()
    }
    fn focused(&self) -> bool {
        self.host.focused()
    }
    fn rumbler(&self) -> super::Rumbler {
        self.host.rumbler()
    }
}

/// The host's input, recorded to the file `LARP_INPUT_RECORD` names; the
/// host's alone when it is unset or the file cannot be made.
pub(super) fn wrap(host: Box<dyn Source>) -> Box<dyn Source> {
    let Some(path) = std::env::var_os("LARP_INPUT_RECORD").filter(|p| !p.is_empty()) else {
        return host;
    };
    let path = PathBuf::from(path);
    let made = File::create(&path).and_then(|f| {
        let mut file = BufWriter::new(f);
        file.write_all(lines::HEADER.as_bytes())?;
        file.flush()?;
        Ok(file)
    });
    match made {
        Ok(file) => {
            if !crate::world::hooked() {
                tracing::warn!(
                    "input record: this build has no in-game tick hook, so nothing is recorded"
                );
            }
            tracing::info!(path = %path.display(), "input record: pad slot 0 is recorded from the world's first tick");
            Box::new(Recording {
                host,
                file,
                path,
                recorder: lines::Recorder::new(&super::script::BUTTONS),
                failed: false,
            })
        }
        Err(e) => {
            tracing::warn!(path = %path.display(), %e, "input record: file not made, nothing is recorded");
            host
        }
    }
}
