//! The AMD Adrenalin version on the System page. Windows keeps it as
//! `RadeonSoftwareVersion` (e.g. `26.11.2`) under each display adapter's
//! driver key; the user-mode driver version DXGI reports (32.0.x.y) does not
//! say which Adrenalin release it came with. Reading the registry is the
//! platform's job; choosing a version and wording the row are here, so they
//! are tested on every host.

use super::{Check, Status};

/// The oldest Adrenalin release the AMD fixes were tested on. Older ones
/// get a warning, never a block.
pub(crate) const MIN_ADRENALIN: (u32, u32, u32) = (26, 11, 2);

/// `major.minor[.patch]` of an Adrenalin version such as `26.11.2` or
/// `24.12.1.240101`; parts past the third are ignored. `None` for anything
/// else, so a value that is not a version is never compared.
pub(crate) fn parse(raw: &str) -> Option<(u32, u32, u32)> {
    let mut parts = raw.trim().split('.');
    let mut number = || -> Option<Option<u32>> {
        match parts.next() {
            None => Some(None),
            Some(part) if !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) => {
                part.parse().ok().map(Some)
            }
            Some(_) => None,
        }
    };
    let major = number()??;
    let minor = number()??;
    let patch = number()?.unwrap_or(0);
    Some((major, minor, patch))
}

/// The version for the card named `gpu`: of the display adapters' entries
/// (driver description, `RadeonSoftwareVersion`), the newest one described
/// as `gpu`, else the newest of all. Entries that do not parse are skipped.
pub(crate) fn pick<'a>(
    gpu: &str,
    adapters: impl IntoIterator<Item = (Option<&'a str>, &'a str)>,
) -> Option<&'a str> {
    let mut named: Option<((u32, u32, u32), &str)> = None;
    let mut any: Option<((u32, u32, u32), &str)> = None;
    let newer = |best: Option<((u32, u32, u32), &'a str)>, entry: ((u32, u32, u32), &'a str)| match best {
        Some(best) if best.0 >= entry.0 => Some(best),
        _ => Some(entry),
    };
    for (description, version) in adapters {
        let Some(parsed) = parse(version) else { continue };
        let entry = (parsed, version.trim());
        if description.is_some_and(|d| d.trim().eq_ignore_ascii_case(gpu.trim())) {
            named = newer(named, entry);
        }
        any = newer(any, entry);
    }
    named.or(any).map(|(_, version)| version)
}

/// The System row for an AMD card's driver, `None` when its version could
/// not be read (as for an NVIDIA driver that cannot be read).
pub(crate) fn check(version: Option<&str>) -> Option<Check> {
    let raw = version?.trim();
    let parsed = parse(raw)?;
    let title = "AMD driver";
    let (a, b, c) = MIN_ADRENALIN;
    Some(if parsed >= MIN_ADRENALIN {
        Check::new("amd-driver", title, Status::Ok, format!("Adrenalin {raw}."))
    } else {
        Check::new(
            "amd-driver",
            title,
            Status::Warn,
            format!(
                "Adrenalin {raw}. Older than {a}.{b}.{c}, the version AMD cards are tested on: update it, especially if the game or shader preparation crashes in the AMD driver."
            ),
        )
        .fix("Get the latest driver", false, false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_by_their_first_three_numbers() {
        assert_eq!(parse("26.11.2"), Some((26, 11, 2)));
        assert_eq!(parse(" 24.12.1.240101 "), Some((24, 12, 1)));
        assert_eq!(parse("26.11"), Some((26, 11, 0)));
        for bad in ["", "26", "26.", "26.x.1", "v26.11.2", "26.11.2-beta", "26..2", "-1.2.3", "99999999999.1.1"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn versions_compare_by_number_not_text() {
        assert!(parse("26.9.1") < parse("26.11.2"));
        assert!(parse("26.11.10") > parse("26.11.2"));
        assert!(parse("27.1.1") > parse("26.12.3"));
    }

    #[test]
    fn the_shown_card_wins_and_the_newest_entry_breaks_ties() {
        let gpu = "AMD Radeon RX 9060 XT";
        let entries = [
            (Some("AMD Radeon(TM) Graphics"), "26.12.1"),
            (Some("AMD Radeon RX 9060 XT"), "26.11.2"),
            (Some("amd radeon rx 9060 xt "), "26.10.1"),
            (None, "not a version"),
        ];
        assert_eq!(pick(gpu, entries), Some("26.11.2"));
        // No entry describes the card: the newest of all.
        assert_eq!(pick("Some other card", entries), Some("26.12.1"));
        // Only unreadable entries: nothing.
        assert_eq!(pick(gpu, [(Some(gpu), "garbage"), (None, "")]), None);
        assert_eq!(pick(gpu, []), None);
    }

    #[test]
    fn the_row_warns_below_the_minimum_and_offers_the_download() {
        let ok = check(Some("26.11.2")).unwrap();
        assert_eq!((ok.id, ok.status, ok.fix), ("amd-driver", Status::Ok, None));
        assert_eq!(ok.detail, "Adrenalin 26.11.2.");
        let newer = check(Some("27.1.1")).unwrap();
        assert_eq!(newer.status, Status::Ok);

        let old = check(Some(" 25.8.1 ")).unwrap();
        assert_eq!((old.id, old.status, old.fix), ("amd-driver", Status::Warn, Some("Get the latest driver")));
        assert!(old.detail.starts_with("Adrenalin 25.8.1. Older than 26.11.2,"), "{}", old.detail);
        assert!(!old.admin && !old.reboot);
    }

    #[test]
    fn an_unread_or_unreadable_version_shows_no_row() {
        assert!(check(None).is_none());
        assert!(check(Some("unknown")).is_none());
    }
}
