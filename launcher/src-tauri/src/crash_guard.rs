//! The opt-in crash-loop guard. Off by default (`Config::crash_guard`).
//!
//! While it is on, the launcher remembers the settings of the last Play
//! session that worked. After two crashes in a row that a settings change
//! could explain, the crash card offers to switch to those settings as a new
//! profile. It only offers: nothing changes until the player asks for it.
//!
//! While it is off, nothing is written. Crashes are only counted in memory,
//! so the crash card can suggest turning the guard on.
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    config::{Config, LaunchOptions, SettingsProfile, keep_unreadable, saved_json},
    profiles,
    settings::{self, Values},
};

pub(crate) const FILE: &str = "launcher-known-good.json";
const MAX_BYTES: u64 = 512 * 1024;
const FORMAT: u32 = 1;
/// Crashes in a row before the crash card makes an offer.
pub(crate) const OFFER_AFTER: u32 = 2;
/// A session this long worked, however it ended.
pub(crate) const WORKED_AFTER: Duration = Duration::from_secs(15 * 60);
/// A normal quit this soon may be the game closing itself, not the player.
pub(crate) const QUIT_AFTER: Duration = Duration::from_secs(2 * 60);
/// Crash card IDs (`process/crash.rs`) that point at the game files, the
/// install or Direct3D setup. Different settings cannot fix these.
const NOT_SETTINGS: &[&str] = &[
    "game-build",
    "malformed-image",
    "load-image",
    "import",
    "http-init",
    "archive",
    "agility",
    "d3d12",
];

/// The settings a Play session used, in the form a profile stores them:
/// launch options without machine-local choices, and the launcher-managed
/// keys of `settings.ini`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    launch: LaunchOptions,
    settings: Values,
}

impl Snapshot {
    pub(crate) fn of(config: &Config) -> Self {
        let data = &config.paths.data_dir;
        Self {
            launch: config.launch.portable(),
            // The same keys a profile switch stores. Without a data folder
            // there is no settings.ini, like the Default profile.
            settings: if data.is_absolute() {
                settings::load(data).unwrap_or_default()
            } else {
                Values::new()
            },
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct KnownGood {
    /// When that session started, in seconds since 1970.
    started: u64,
    /// The launcher (and runtime) release it ran on.
    version: String,
    /// The mods that were enabled, by name.
    mods: Vec<String>,
    snapshot: Snapshot,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    format: u32,
    known_good: Option<KnownGood>,
    crashes: u32,
}

fn load(base: &Path) -> Saved {
    let path = base.join(FILE);
    let read = || -> Option<Saved> {
        let file = fs::File::open(&path).ok()?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_BYTES + 1), &mut bytes).ok()?;
        if bytes.len() as u64 > MAX_BYTES {
            return None;
        }
        serde_json::from_str(saved_json(std::str::from_utf8(&bytes).ok()?)).ok()
    };
    read().unwrap_or_default()
}

fn store(base: &Path, saved: &Saved) -> Result<()> {
    let path = base.join(FILE);
    let bytes = serde_json::to_vec_pretty(saved)?;
    let staged = settings::stage_write(&path, &bytes)?;
    // Never replace a file the guard cannot read without keeping a copy.
    let mut checked = false;
    settings::persist_staged(staged, &path, || {
        if !checked {
            checked = true;
            // Judge the file as `load` does: one past the limit is not read.
            keep_unreadable(&path, |json| {
                json.len() as u64 <= MAX_BYTES && serde_json::from_str::<Saved>(json).is_ok()
            });
        }
        Ok(())
    })
}

/// How a Play session ended, as far as the guard is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// These settings worked: keep them and reset the count.
    Worked,
    /// A crash that different settings could explain.
    Crashed,
    /// Says nothing about the settings: a stop, a quick quit, a launch
    /// error or a crash in the game files or the install.
    Neutral,
}

pub(crate) fn outcome(ran: Duration, quit: bool, stopped: bool, crash: Option<&str>) -> Outcome {
    if ran >= WORKED_AFTER || (quit && !stopped && ran >= QUIT_AFTER) {
        Outcome::Worked
    } else if stopped {
        Outcome::Neutral
    } else {
        match crash {
            Some(id) if !NOT_SETTINGS.contains(&id) => Outcome::Crashed,
            _ => Outcome::Neutral,
        }
    }
}

/// One setting that differs between the settings that worked and the ones
/// that crashed. An empty value is the default.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Change {
    key: String,
    worked: String,
    crashed: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Since {
    /// When the session that worked started, in seconds since 1970.
    started: u64,
    /// The release then and now, when they differ.
    version: Option<(String, String)>,
    mods_added: Vec<String>,
    mods_removed: Vec<String>,
}

/// What the crash card shows after repeated crashes. The text is in the window.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub(crate) enum Offer {
    /// The guard is off: offer to turn it on.
    TurnOn { crashes: u32 },
    /// The guard is on, but no session has worked since.
    NothingSaved { crashes: u32 },
    /// These settings differ from the ones that worked.
    Restore {
        crashes: u32,
        since: Since,
        changes: Vec<Change>,
    },
    /// The settings are the ones that worked: restoring cannot help.
    Unchanged { crashes: u32, since: Since },
}

fn changes(worked: &Snapshot, crashed: &Snapshot) -> Vec<Change> {
    let text = |value: Option<&serde_json::Value>| match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    };
    let fields = |launch: &LaunchOptions| match serde_json::to_value(launch) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let (before, after) = (fields(&worked.launch), fields(&crashed.launch));
    let mut list: Vec<Change> = before
        .keys()
        .chain(after.keys().filter(|key| !before.contains_key(*key)))
        .filter(|key| before.get(*key) != after.get(*key))
        .map(|key| Change {
            key: key.clone(),
            worked: text(before.get(key)),
            crashed: text(after.get(key)),
        })
        .collect();
    let keys: std::collections::BTreeSet<_> = worked
        .settings
        .keys()
        .chain(crashed.settings.keys())
        .collect();
    list.extend(keys.into_iter().filter_map(|key| {
        let (worked, crashed) = (worked.settings.get(key), crashed.settings.get(key));
        (worked != crashed).then(|| Change {
            key: key.clone(),
            worked: worked.cloned().unwrap_or_default(),
            crashed: crashed.cloned().unwrap_or_default(),
        })
    }));
    list
}

fn since(good: &KnownGood, version: &str, mods: &[String]) -> Since {
    Since {
        started: good.started,
        version: (good.version != version).then(|| (good.version.clone(), version.to_owned())),
        mods_added: mods.iter().filter(|m| !good.mods.contains(m)).cloned().collect(),
        mods_removed: good.mods.iter().filter(|m| !mods.contains(m)).cloned().collect(),
    }
}

/// A Play session as the guard sees it: the settings it started with.
pub(crate) struct Session {
    pub(crate) started: u64,
    pub(crate) snapshot: Snapshot,
}

impl Session {
    pub(crate) fn start(config: &Config) -> Self {
        Self {
            started: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_secs()),
            snapshot: Snapshot::of(config),
        }
    }
}

/// Crashes counted while the guard is off. Never written to disk.
#[derive(Clone, Default)]
pub(crate) struct Memory(Arc<Mutex<u32>>);

/// Records how a session ended and returns what the crash card should offer.
/// `mods` lists the enabled mods; it is only called when the answer needs it.
pub(crate) fn finish(
    base: &Path,
    enabled: bool,
    memory: &Memory,
    session: &Session,
    outcome: Outcome,
    version: &str,
    mods: impl Fn() -> Vec<String>,
) -> Result<Option<Offer>> {
    let mut count = memory.0.lock().unwrap_or_else(|e| e.into_inner());
    match outcome {
        Outcome::Worked => *count = 0,
        Outcome::Crashed => *count = count.saturating_add(1),
        Outcome::Neutral => {}
    }
    if !enabled {
        return Ok((outcome == Outcome::Crashed && *count >= OFFER_AFTER)
            .then_some(Offer::TurnOn { crashes: *count }));
    }
    drop(count);
    let mut saved = load(base);
    match outcome {
        Outcome::Neutral => return Ok(None),
        Outcome::Worked => {
            saved.known_good = Some(KnownGood {
                started: session.started,
                version: version.to_owned(),
                mods: mods(),
                snapshot: session.snapshot.clone(),
            });
            saved.crashes = 0;
        }
        Outcome::Crashed => saved.crashes = saved.crashes.saturating_add(1),
    }
    saved.format = FORMAT;
    store(base, &saved).context("Saving the crash guard's settings")?;
    if outcome != Outcome::Crashed || saved.crashes < OFFER_AFTER {
        return Ok(None);
    }
    let crashes = saved.crashes;
    let Some(good) = &saved.known_good else {
        return Ok(Some(Offer::NothingSaved { crashes }));
    };
    let since = since(good, version, &mods());
    let changes = changes(&good.snapshot, &session.snapshot);
    Ok(Some(if changes.is_empty() {
        Offer::Unchanged { crashes, since }
    } else {
        Offer::Restore {
            crashes,
            since,
            changes,
        }
    }))
}

/// Switches to the saved settings as a new profile named `name` (made
/// unique like an import). The previous profile is kept, so switching back
/// is an ordinary profile selection. Clears the count, so the offer goes.
pub(crate) fn restore(base: &Path, config: Config, name: &str) -> Result<(Config, Values)> {
    let mut saved = load(base);
    let good = saved
        .known_good
        .clone()
        .context("crash-guard-nothing-saved")?;
    let profile = SettingsProfile {
        launch: good.snapshot.launch,
        settings: good.snapshot.settings,
    };
    let result = profiles::edit(base, config, profiles::Action::Restore(name.to_owned(), Box::new(profile)))?;
    saved.crashes = 0;
    // The switch already happened. A count that stays only repeats the offer.
    let _ = store(base, &saved);
    Ok(result)
}

/// One line for the copied diagnostics report: no settings, no paths.
pub(crate) fn report_line(base: &Path, enabled: bool) -> String {
    if !enabled {
        return "Crash guard: off".to_owned();
    }
    let saved = load(base);
    format!(
        "Crash guard: on, crashes in a row {}, settings saved {}",
        saved.crashes,
        if saved.known_good.is_some() { "yes" } else { "no" }
    )
}

#[cfg(test)]
mod tests;
