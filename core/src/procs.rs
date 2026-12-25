//! Which processes to end when a program refuses to close.

use crate::rules;

/// One running process.
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    /// The process that started it. Windows reuses numbers, so this can also point at a stranger.
    pub parent: u32,
    /// Its name without ".exe".
    pub name: String,
}

/// The program `pid` and its helpers, helpers first. A helper is a process below it that runs the same program (a
/// browser has dozens) or that the user blocked by name. Whatever else it started is another program, such as a
/// document opened from a chat app: that one is left alone, with everything below it.
pub fn to_end(pid: u32, all: &[Proc], self_pid: u32, blocked: &[String]) -> Vec<u32> {
    let norm = |p: &Proc| p.name.trim().to_lowercase();
    let may_end = |p: &Proc| p.pid != 0 && p.pid != self_pid && !rules::is_system_safe(&norm(p));
    let Some(target) = all.iter().find(|p| p.pid == pid && may_end(p)) else {
        return Vec::new();
    };
    let program = norm(target);
    let mut out = vec![pid];
    let mut i = 0;
    while i < out.len() {
        let parent = out[i];
        for p in all.iter().filter(|p| p.parent == parent && may_end(p)) {
            let name = norm(p);
            if !out.contains(&p.pid) && (name == program || blocked.contains(&name)) {
                out.push(p.pid);
            }
        }
        i += 1;
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 900;

    fn table(rows: &[(u32, u32, &str)]) -> Vec<Proc> {
        rows.iter()
            .map(|(pid, parent, name)| Proc {
                pid: *pid,
                parent: *parent,
                name: (*name).to_string(),
            })
            .collect()
    }

    #[test]
    fn ends_the_program_and_its_own_helpers_children_first() {
        let t = table(&[
            (10, 1, "Discord"),
            (11, 10, "Discord"),
            (12, 11, "discord"),
            (13, 2, "Discord"), // started by something else
        ]);
        assert_eq!(to_end(10, &t, ME, &[]), [12, 11, 10]);
    }

    #[test]
    fn leaves_other_programs_it_started_alone() {
        let t = table(&[
            (10, 1, "zalo"),
            (20, 10, "WINWORD"),
            (21, 20, "zalo"), // below another program: not a helper of this one
        ]);
        assert_eq!(to_end(10, &t, ME, &[]), [10]);
    }

    #[test]
    fn takes_helpers_the_user_blocked_by_name() {
        let t = table(&[
            (10, 1, "steam"),
            (11, 10, "steamwebhelper"),
            (12, 10, "game"),
        ]);
        let blocked = ["steam".to_string(), "steamwebhelper".to_string()];
        assert_eq!(to_end(10, &t, ME, &blocked), [11, 10]);
    }

    #[test]
    fn never_ends_itself_its_web_views_or_windows() {
        let t = table(&[
            (10, 1, "chat"),
            (ME, 10, "disturbless"),
            (901, ME, "msedgewebview2"),
            (30, 10, "explorer"),
        ]);
        // even when their names are on the list
        let blocked = ["disturbless", "msedgewebview2", "explorer"].map(str::to_string);
        assert_eq!(to_end(10, &t, ME, &blocked), [10]);
        assert_eq!(to_end(ME, &t, ME, &blocked), [0u32; 0]);
        assert_eq!(to_end(30, &t, ME, &blocked), [0u32; 0]);
    }

    #[test]
    fn a_program_that_is_already_gone_ends_nothing() {
        assert_eq!(to_end(10, &table(&[(11, 10, "chat")]), ME, &[]), [0u32; 0]);
    }

    #[test]
    fn a_loop_in_the_parent_numbers_does_not_hang() {
        let t = table(&[(10, 11, "chat"), (11, 10, "chat")]);
        assert_eq!(to_end(10, &t, ME, &[]), [11, 10]);
    }
}
