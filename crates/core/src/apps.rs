//! Finds out which app a sound belongs to. Browsers and meeting apps play from a helper
//! process, and the helper that does it can change at any time.

/// A program that is running, as Windows lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: u32,
    /// Windows gives the id away again after the parent has ended.
    pub parent: u32,
    /// The file name, like `chrome.exe`.
    pub exe: String,
    /// Any clock, the same for all.
    pub started: u64,
}

/// Runs the web pages inside other apps, and no app of its own.
const HELPER_OF_OTHERS: &str = "msedgewebview2.exe";

/// The process of the app itself that `id` works for.
pub fn owner(processes: &[Process], id: u32) -> Option<&Process> {
    let find = |id: u32| processes.iter().find(|process| process.id == id);
    let mut now = find(id)?;
    // Every step goes to an older process, so this ends.
    while let Some(parent) = find(now.parent).filter(|p| p.id != now.id && is_parent(p, now)) {
        now = parent;
    }
    Some(now)
}

fn is_parent(parent: &Process, child: &Process) -> bool {
    parent.started < child.started
        && (parent.exe.eq_ignore_ascii_case(&child.exe)
            || child.exe.eq_ignore_ascii_case(HELPER_OF_OTHERS))
}

/// Every running copy of an app. Their helpers belong to them and are not listed.
pub fn copies<'a>(processes: &'a [Process], exe: &str) -> Vec<&'a Process> {
    processes
        .iter()
        .filter(|process| process.exe.eq_ignore_ascii_case(exe))
        .filter(|process| owner(processes, process.id) == Some(process))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(list: &[(u32, u32, &str)]) -> Vec<Process> {
        list.iter()
            .enumerate()
            .map(|(n, (id, parent, exe))| Process {
                id: *id,
                parent: *parent,
                exe: (*exe).into(),
                started: n as u64,
            })
            .collect()
    }

    #[test]
    fn the_helper_of_a_browser_leads_to_the_browser() {
        let now = running(&[
            (4, 0, "explorer.exe"),
            (10, 4, "chrome.exe"),
            (11, 10, "chrome.exe"),
            (12, 11, "Chrome.exe"),
            (20, 4, "ms-teams.exe"),
            (21, 20, "msedgewebview2.exe"),
            (22, 21, "msedgewebview2.exe"),
            (30, 10, "zoom.exe"),
        ]);
        let owner = |id| owner(&now, id).map(|process| process.id);
        assert_eq!(owner(12), Some(10));
        assert_eq!(owner(22), Some(20));
        // Opened from a link in the browser, but an app of its own.
        assert_eq!(owner(30), Some(30));
        assert_eq!(owner(99), None);
        let copies = |exe| copies(&now, exe).iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(copies("CHROME.EXE"), [10]);
        assert_eq!(copies("spotify.exe"), [0_u32; 0]);
    }

    #[test]
    fn an_id_that_was_given_away_again_is_not_a_parent() {
        // 10 started its helper, ended, and its id went to a newer copy of the same app.
        let now = running(&[(11, 10, "a.exe"), (10, 11, "a.exe"), (5, 5, "a.exe")]);
        let copies: Vec<u32> = copies(&now, "a.exe").iter().map(|p| p.id).collect();
        assert_eq!(copies, [11, 5]);
    }
}
