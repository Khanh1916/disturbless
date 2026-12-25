//! Follows a banned browser tab from the moment it is seen until it is time to close it.

use std::time::{Duration, Instant};

/// How long a banned tab may stay after the warning.
pub const GRACE: Duration = Duration::from_millis(4000);
/// Some sites flash "Lan messaged you" in place of their own name. A harmless title this short after a banned one does
/// not mean that the tab is gone.
const FLASH: Duration = Duration::from_millis(3000);
/// If the tab is still there this long after closing it, it could not be closed or was opened again.
const RETRY: Duration = Duration::from_millis(5000);

/// The banned tab in front. The title may change all the time (a new message, the next video): as long as the same
/// browser window shows the same banned name, it is the same tab.
#[derive(Clone, Debug)]
pub struct BannedTab {
    pub window: isize,
    pub pid: u32,
    /// The banned name found in the title.
    pub name: String,
    first: Instant,
    last: Instant,
    closing: Option<Instant>,
}

impl BannedTab {
    pub fn is(&self, window: isize, name: &str) -> bool {
        self.window == window && self.name == name
    }

    /// Take on closing the tab. False when that is already being done, so that Ctrl+W is sent once.
    pub fn claim(&mut self, now: Instant) -> bool {
        let free = self.closing.is_none();
        if free {
            self.closing = Some(now);
        }
        free
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Nothing,
    /// A banned tab that was not there before: warn the user.
    New,
    /// The time is up: close it (the caller has claimed it).
    TimeUp,
}

/// Look at the browser window in front; `name` is the banned name in its title, if any.
pub fn look(
    tab: &mut Option<BannedTab>,
    window: isize,
    pid: u32,
    name: Option<&str>,
    now: Instant,
) -> Seen {
    let Some(name) = name else {
        if !tab
            .as_ref()
            .is_some_and(|t| t.window == window && now.duration_since(t.last) < FLASH)
        {
            *tab = None;
        }
        return Seen::Nothing;
    };
    let Some(t) = tab.as_mut().filter(|t| t.is(window, name)) else {
        *tab = Some(BannedTab {
            window,
            pid,
            name: name.to_string(),
            first: now,
            last: now,
            closing: None,
        });
        return Seen::New;
    };
    t.last = now;
    if t.closing.is_some_and(|at| now.duration_since(at) >= RETRY) {
        *tab = None; // the next look counts it as new
        return Seen::Nothing;
    }
    if now.duration_since(t.first) >= GRACE && t.claim(now) {
        return Seen::TimeUp;
    }
    Seen::Nothing
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Look once a second at window 1 and note what came out ("." nothing, "n" new, "x" time up).
    fn watch(names: &[Option<&str>]) -> String {
        let start = Instant::now();
        let mut tab = None;
        names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let now = start + Duration::from_secs(i as u64);
                match look(&mut tab, 1, 7, *name, now) {
                    Seen::Nothing => '.',
                    Seen::New => 'n',
                    Seen::TimeUp => 'x',
                }
            })
            .collect()
    }

    const YT: Option<&str> = Some("YouTube");

    #[test]
    fn warns_once_then_closes_when_the_time_is_up() {
        assert_eq!(watch(&[None, YT, YT, YT, YT, YT, YT, None]), ".n...x..");
    }

    #[test]
    fn a_title_flashing_a_message_is_the_same_tab() {
        // the harmless title lasts one second, then two; it never closes while that one shows
        assert_eq!(watch(&[YT, None, YT, None, YT, None]), "n...x.");
        assert_eq!(watch(&[YT, YT, None, None, YT, YT]), "n...x.");
        assert_eq!(watch(&[YT, YT, YT, None, None, YT]), "n....x");
    }

    #[test]
    fn leaving_the_tab_ends_it() {
        assert_eq!(watch(&[YT, None, None, None, YT, YT]), "n...n.");
    }

    #[test]
    fn a_tab_that_would_not_close_counts_again() {
        assert_eq!(watch(&[YT; 15]), "n...x.....n...x");
    }

    #[test]
    fn another_site_or_another_window_is_a_new_tab() {
        let fb = Some("Facebook");
        assert_eq!(watch(&[YT, YT, fb, fb, fb, fb, fb]), "n.n...x");

        let now = Instant::now();
        let mut tab = None;
        assert_eq!(look(&mut tab, 1, 7, YT, now), Seen::New);
        assert_eq!(look(&mut tab, 2, 7, YT, now), Seen::New);
        // a harmless title in another window says nothing about flashing
        assert_eq!(look(&mut tab, 1, 7, None, now), Seen::Nothing);
        assert!(tab.is_none());
    }

    #[test]
    fn only_one_gets_to_close_it() {
        let now = Instant::now();
        let mut tab = None;
        look(&mut tab, 1, 7, YT, now);
        assert!(tab.as_mut().unwrap().claim(now));
        assert!(!tab.as_mut().unwrap().claim(now));
        assert_eq!(look(&mut tab, 1, 7, YT, now + GRACE), Seen::Nothing);
    }
}
