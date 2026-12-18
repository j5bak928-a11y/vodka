use super::*;
use crate::profiles::{Action, edit};

const MIN: Duration = Duration::from_secs(60);
const VERSION: &str = "0.7.7";

fn no_mods() -> Vec<String> {
    Vec::new()
}

/// A player on their own profile "Mine" with a settings.ini in a data folder.
fn player(base: &Path) -> Config {
    let mut config = Config::default();
    config.paths.data_dir = base.join("data");
    let (mut config, _) = edit(base, config, Action::Create("Mine".into())).unwrap();
    config.launch.async_compute = true;
    settings::atomic_write(
        &settings::path(&config.paths.data_dir),
        b"[picture]\nframe_rate = 60\n",
    )
    .unwrap();
    config.save(base).unwrap();
    config
}

fn session(config: &Config) -> Session {
    Session {
        started: 1_766_000_000,
        snapshot: Snapshot::of(config),
    }
}

fn worked(base: &Path, config: &Config, memory: &Memory) {
    let offer = finish(base, true, memory, &session(config), Outcome::Worked, VERSION, no_mods).unwrap();
    assert_eq!(offer, None);
}

fn crash(base: &Path, config: &Config, memory: &Memory) -> Option<Offer> {
    finish(base, true, memory, &session(config), Outcome::Crashed, VERSION, no_mods).unwrap()
}

#[test]
fn sessions_that_worked_crashed_or_say_nothing() {
    use Outcome::*;
    for (ran, quit, stopped, crash, expected) in [
        // A normal quit after two minutes, or any session past 15 minutes.
        (3 * MIN, true, false, None, Worked),
        (15 * MIN, false, false, Some("access"), Worked),
        (40 * MIN, false, true, None, Worked),
        // A quit that soon may be the game closing itself.
        (MIN, true, false, None, Neutral),
        // Stopped from the launcher, even when the game then exits cleanly.
        (5 * MIN, false, true, Some("access"), Neutral),
        (5 * MIN, true, true, None, Neutral),
        // Crashes that different settings could explain.
        (MIN, false, false, Some("access"), Crashed),
        (14 * MIN, false, false, Some("gpu"), Crashed),
        (MIN, false, false, Some("amd-compiler"), Crashed),
        (MIN, false, false, Some("unknown"), Crashed),
        // A failure without a crash card, such as a launch error.
        (MIN, false, false, None, Neutral),
    ] {
        assert_eq!(outcome(ran, quit, stopped, crash), expected, "{ran:?} {quit} {stopped} {crash:?}");
    }
    for id in NOT_SETTINGS {
        assert_eq!(outcome(MIN, false, false, Some(id)), Neutral, "{id}");
    }
}

#[test]
fn while_off_nothing_is_written_and_the_card_offers_to_turn_it_on() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let config = player(base);
    let memory = Memory::default();
    let end = |outcome| {
        finish(base, false, &memory, &session(&config), outcome, VERSION, || -> Vec<String> {
            panic!("mods are not listed while the guard is off")
        })
        .unwrap()
    };
    assert_eq!(end(Outcome::Crashed), None);
    assert_eq!(end(Outcome::Neutral), None);
    assert_eq!(end(Outcome::Crashed), Some(Offer::TurnOn { crashes: 2 }));
    assert_eq!(end(Outcome::Crashed), Some(Offer::TurnOn { crashes: 3 }));
    assert_eq!(end(Outcome::Worked), None);
    assert_eq!(end(Outcome::Crashed), None);
    assert!(!base.join(FILE).exists());
    assert_eq!(report_line(base, false), "Crash guard: off");
}

#[test]
fn the_count_survives_a_restart_and_resets_after_a_session_that_worked() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let config = player(base);
    assert_eq!(crash(base, &config, &Memory::default()), None);
    // A new launcher process starts with a fresh memory.
    assert_eq!(
        crash(base, &config, &Memory::default()),
        Some(Offer::NothingSaved { crashes: 2 })
    );
    assert_eq!(report_line(base, true), "Crash guard: on, crashes in a row 2, settings saved no");
    worked(base, &config, &Memory::default());
    assert_eq!(report_line(base, true), "Crash guard: on, crashes in a row 0, settings saved yes");
    assert_eq!(crash(base, &config, &Memory::default()), None);
    let neutral = finish(base, true, &Memory::default(), &session(&config), Outcome::Neutral, VERSION, no_mods);
    assert_eq!(neutral.unwrap(), None);
    assert_eq!(load(base).crashes, 1);
}

#[test]
fn the_offer_lists_what_changed_since_the_settings_that_worked() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let mut config = player(base);
    let memory = Memory::default();
    let good = Session {
        started: 1_766_000_000,
        snapshot: Snapshot::of(&config),
    };
    let mods = || vec!["Old.asi".to_owned(), "Kept.asi".to_owned()];
    assert_eq!(finish(base, true, &memory, &good, Outcome::Worked, "0.7.6", mods).unwrap(), None);

    config.launch.async_compute = false;
    config.launch.mip_bias = Some(-0.5);
    settings::atomic_write(
        &settings::path(&config.paths.data_dir),
        b"[picture]\nframe_rate = 30\nupscaler = dlss\n",
    )
    .unwrap();
    let now = || vec!["Kept.asi".to_owned(), "New.asi".to_owned()];
    let first = finish(base, true, &memory, &session(&config), Outcome::Crashed, VERSION, || -> Vec<String> {
        panic!("not needed before the second crash")
    });
    assert_eq!(first.unwrap(), None);
    let Some(Offer::Restore { crashes, since, changes }) =
        finish(base, true, &memory, &session(&config), Outcome::Crashed, VERSION, now).unwrap()
    else {
        panic!("expected a restore offer")
    };
    assert_eq!(crashes, 2);
    assert_eq!(since.started, 1_766_000_000);
    assert_eq!(since.version, Some(("0.7.6".to_owned(), VERSION.to_owned())));
    assert_eq!(since.mods_added, ["New.asi"]);
    assert_eq!(since.mods_removed, ["Old.asi"]);
    let change = |key: &str, worked: &str, crashed: &str| Change {
        key: key.into(),
        worked: worked.into(),
        crashed: crashed.into(),
    };
    assert_eq!(
        changes,
        [
            change("asyncCompute", "true", "false"),
            change("mipBias", "", "-0.5"),
            change("frame_rate", "60", "30"),
            change("upscaler", "", "dlss"),
        ]
    );
    // The card's JSON shape, which the window reads.
    let json = serde_json::to_value(Offer::TurnOn { crashes: 2 }).unwrap();
    assert_eq!(json, serde_json::json!({"kind": "turnOn", "crashes": 2}));
}

#[test]
fn identical_settings_offer_no_restore() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let config = player(base);
    let memory = Memory::default();
    worked(base, &config, &memory);
    assert_eq!(crash(base, &config, &memory), None);
    let offer = crash(base, &config, &memory);
    assert!(matches!(offer, Some(Offer::Unchanged { crashes: 2, .. })), "{offer:?}");
}

#[test]
fn machine_local_choices_are_never_saved_or_compared() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let mut config = player(base);
    let memory = Memory::default();
    worked(base, &config, &memory);
    config.launch.game_language = "fr-FR".into();
    config.launch.ultimate_edition = true;
    config.launch.mfg_unlocker = base.join("private.dll");
    crash(base, &config, &memory);
    let offer = crash(base, &config, &memory);
    assert!(matches!(offer, Some(Offer::Unchanged { .. })), "{offer:?}");
    let text = fs::read_to_string(base.join(FILE)).unwrap();
    assert!(!text.contains("private.dll") && !text.contains(&*base.to_string_lossy()));
}

#[test]
fn restore_adds_a_profile_keeps_the_current_one_and_switching_back_is_exact() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let mut config = player(base);
    let memory = Memory::default();
    worked(base, &config, &memory);
    let ini = settings::path(&config.paths.data_dir);
    let good_ini = fs::read(&ini).unwrap();

    // The player changes settings, keeps local choices, and crashes twice.
    config.launch.async_compute = false;
    config.launch.game_language = "fr-FR".into();
    config.crash_guard = true;
    let (mut config, _) = edit(base, config, Action::Rename("Mine".into())).unwrap();
    config.launch.async_compute = false;
    settings::atomic_write(&ini, b"[picture]\nframe_rate = 30\nupscaler = dlss\n").unwrap();
    config.save(base).unwrap();
    let crashed_ini = fs::read(&ini).unwrap();
    crash(base, &config, &memory);
    crash(base, &config, &memory);

    let (restored, values) = restore(base, config.clone(), "Last working 18 Dec").unwrap();
    assert_eq!(restored.active_profile, "Last working 18 Dec");
    assert!(restored.launch.async_compute);
    assert_eq!(restored.launch.game_language, "fr-FR");
    assert!(restored.crash_guard);
    assert_eq!(values["frame_rate"], "60");
    assert_eq!(fs::read(&ini).unwrap(), good_ini);
    assert_eq!(load(base).crashes, 0);
    let mine = &restored.profiles["Mine"];
    assert!(!mine.launch.async_compute);
    assert_eq!(mine.settings["upscaler"], "dlss");

    // A second restore gets its own name instead of replacing the first.
    let (again, _) = restore(base, restored, "Last working 18 Dec").unwrap();
    assert_eq!(again.active_profile, "Last working 18 Dec (2)");

    let (back, values) = edit(base, again, Action::Select("Mine".into())).unwrap();
    assert_eq!(back.active_profile, "Mine");
    assert!(!back.launch.async_compute);
    assert_eq!(values["upscaler"], "dlss");
    assert_eq!(fs::read(&ini).unwrap(), crashed_ini);
}

#[test]
fn restore_needs_saved_settings_and_a_valid_name() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let config = player(base);
    let error = restore(base, config.clone(), "Last working").unwrap_err();
    assert_eq!(error.to_string(), "crash-guard-nothing-saved");
    worked(base, &config, &Memory::default());
    for name in ["", "  ", "a\nb", &"a".repeat(41)] {
        assert_eq!(restore(base, config.clone(), name).unwrap_err().to_string(), "profile-name");
    }
}

#[test]
fn a_restore_that_cannot_save_the_config_leaves_settings_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let mut config = player(base);
    let memory = Memory::default();
    worked(base, &config, &memory);
    let ini = settings::path(&config.paths.data_dir);
    config.launch.async_compute = false;
    settings::atomic_write(&ini, b"[picture]\nframe_rate = 30\n").unwrap();
    crash(base, &config, &memory);
    crash(base, &config, &memory);
    let before = fs::read(&ini).unwrap();
    // launcher-config.json cannot be replaced by a directory's name.
    fs::remove_file(base.join(crate::config::CONFIG_FILE)).unwrap();
    fs::create_dir(base.join(crate::config::CONFIG_FILE)).unwrap();
    assert!(restore(base, config, "Last working").is_err());
    assert_eq!(fs::read(&ini).unwrap(), before);
    assert_eq!(load(base).crashes, 2);
}

#[test]
fn an_unreadable_or_oversized_file_is_kept_and_never_fatal() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let config = player(base);
    fs::write(base.join(FILE), b"{not json").unwrap();
    assert_eq!(load(base), Saved::default());
    assert_eq!(crash(base, &config, &Memory::default()), None);
    assert_eq!(fs::read(base.join(format!("{FILE}.corrupt-1"))).unwrap(), b"{not json");
    assert_eq!(load(base).crashes, 1);

    let big = format!("{{\"crashes\": 7, \"pad\": \"{}\"}}", "x".repeat(MAX_BYTES as usize));
    fs::write(base.join(FILE), &big).unwrap();
    assert_eq!(load(base), Saved::default());
    // The guard never reads past its limit, so it keeps the file before
    // replacing it, though the text parses.
    assert_eq!(crash(base, &config, &Memory::default()), None);
    assert_eq!(load(base).crashes, 1);
    assert_eq!(fs::read_to_string(base.join(format!("{FILE}.corrupt-2"))).unwrap(), big);

    // Byte order marks from a Windows editor still load and are never copied.
    fs::write(base.join(FILE), b"\xef\xbb\xbf\xef\xbb\xbf{\"crashes\": 1}").unwrap();
    assert_eq!(load(base).crashes, 1);
    assert_eq!(
        crash(base, &config, &Memory::default()),
        Some(Offer::NothingSaved { crashes: 2 })
    );
    assert!(!base.join(format!("{FILE}.corrupt-3")).exists());
}

#[test]
fn old_configs_load_with_the_guard_off_and_profiles_never_change_it() {
    let json = serde_json::to_value(Config::default()).unwrap();
    assert_eq!(json["crashGuard"], false);
    let mut old = json.as_object().unwrap().clone();
    old.remove("crashGuard");
    let config: Config = serde_json::from_value(serde_json::Value::Object(old)).unwrap();
    assert!(!config.crash_guard);

    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let mut config = player(base);
    config.crash_guard = true;
    let (config, _) = edit(base, config, Action::Create("Other".into())).unwrap();
    let (config, _) = edit(base, config, Action::Select("Default".into())).unwrap();
    let (config, _) = edit(base, config, Action::Select("Mine".into())).unwrap();
    assert!(config.crash_guard);
    let text = fs::read_to_string(base.join(crate::config::CONFIG_FILE)).unwrap();
    assert!(text.contains("\"crashGuard\": true"));
}

#[test]
fn the_runner_passes_stops_and_crash_ids_through() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let mut config = player(base);
    let runner = crate::process::Runner::default();
    let end = |config: &Config, stopped, crash| {
        runner
            .session_offer(base, config, &session(config), MIN, false, stopped, crash)
            .unwrap()
    };
    // Off: a stop and an install problem are not counted, real crashes are.
    assert_eq!(end(&config, true, Some("access")), None);
    assert_eq!(end(&config, false, Some("game-build")), None);
    assert_eq!(end(&config, false, Some("access")), None);
    assert_eq!(end(&config, false, Some("gpu")), Some(Offer::TurnOn { crashes: 2 }));
    assert!(!base.join(FILE).exists());
    // On: the same session is recorded in the file.
    config.crash_guard = true;
    assert_eq!(end(&config, false, Some("access")), None);
    assert_eq!(load(base).crashes, 1);
    let ok = runner.session_offer(base, &config, &session(&config), 20 * MIN, false, false, None);
    assert_eq!(ok.unwrap(), None);
    assert!(load(base).known_good.is_some());
}
