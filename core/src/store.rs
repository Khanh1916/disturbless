//! JSON persistence. A save reaches the disk before it takes the place of the old file, so a power cut cannot leave
//! half a file, and a second copy is kept next to it. A file that cannot be used is moved aside, never written over.
//! The data keeps the same JSON shape as the Electron version, so existing data keeps working.

use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

pub const POPULAR_SITES: [&str; 9] = [
    "youtube.com",
    "facebook.com",
    "tiktok.com",
    "instagram.com",
    "twitter.com",
    "x.com",
    "reddit.com",
    "netflix.com",
    "twitch.tv",
];

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn default_profiles() -> Value {
    json!([
        {
            "id": new_id(), "name": "Học sâu 50/10", "mode": "apps", "workMin": 50, "breakMin": 10, "rounds": 2,
            "appMode": "allow",
            "allowedApps": ["chrome", "msedge", "firefox", "winword", "excel", "powerpnt", "onenote",
                "acrord32", "notepad", "code", "obsidian", "notion", "anki", "zotero", "claude"],
            "blockedApps": [], "blockedSites": POPULAR_SITES
        },
        {
            "id": new_id(), "name": "Pomodoro 25/5", "mode": "apps", "workMin": 25, "breakMin": 5, "rounds": 4,
            "appMode": "block", "allowedApps": [],
            "blockedApps": ["discord", "steam", "spotify", "telegram", "zalo"], "blockedSites": POPULAR_SITES
        },
        {
            "id": new_id(), "name": "Khoá toàn màn hình 30 phút", "mode": "fullscreen", "workMin": 30, "breakMin": 0,
            "rounds": 1, "appMode": "off", "allowedApps": [], "blockedApps": [], "blockedSites": []
        }
    ])
}

fn defaults() -> Map<String, Value> {
    let Value::Object(m) = json!({
        "profiles": default_profiles(),
        "settings": { "strictness": "normal", "autostart": false, "persona": "bff", "voice": true, "cheerEverySec": 240, "introSeen": false },
        "lastPlan": null,
        "history": [],
        "active": null
    }) else {
        unreachable!()
    };
    m
}

/// The saved data in `file`. Another program may be holding it for a moment (a virus scan, a backup): wait a second.
fn read(file: &Path) -> io::Result<Map<String, Value>> {
    let mut tries = 0;
    let text = loop {
        match fs::read_to_string(file) {
            Ok(text) => break text,
            Err(e)
                if tries < 10
                    && !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidData) =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    };
    // some editors put an invisible mark at the start
    match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(raw)) => Ok(raw),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

/// What came of a data file that could not be used when the app started.
#[derive(Clone, Debug)]
pub struct Damage {
    /// The second copy took its place. Otherwise the app started over with the defaults.
    pub restored: bool,
    /// Where the unusable file is now.
    pub kept_as: PathBuf,
}

pub struct Store {
    file: PathBuf,
    pub data: Map<String, Value>,
    pub damage: Option<Damage>,
    /// The file on disk is the unusable one and could not be moved aside yet.
    in_the_way: bool,
}

impl Store {
    pub fn open(file: impl Into<PathBuf>) -> Self {
        let mut store = Self {
            file: file.into(),
            data: defaults(),
            damage: None,
            in_the_way: false,
        };
        match read(&store.file) {
            Ok(saved) => store.fill(saved),
            Err(e) if e.kind() == ErrorKind::NotFound => {} // first run
            Err(_) => {
                let copy = read(&store.copy_path());
                store.damage = Some(Damage {
                    restored: copy.is_ok(),
                    kept_as: store.file.clone(),
                });
                store.in_the_way = true;
                if let Ok(saved) = copy {
                    store.fill(saved);
                }
                let _ = store.save();
            }
        }
        store
    }

    /// Put saved data over the defaults (settings one by one, so new ones keep their default).
    fn fill(&mut self, saved: Map<String, Value>) {
        for (k, v) in saved {
            if k == "settings" {
                if let Value::Object(over) = v {
                    self.settings_mut().extend(over);
                }
            } else {
                self.data.insert(k, v);
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    fn copy_path(&self) -> PathBuf {
        self.file.with_extension("backup.json")
    }

    pub fn save(&mut self) -> io::Result<()> {
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        if self.in_the_way {
            let when = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let aside = self.file.with_extension(format!("damaged-{when}.json"));
            match fs::rename(&self.file, &aside) {
                Ok(()) => {
                    if let Some(d) = &mut self.damage {
                        d.kept_as = aside;
                    }
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e), // still held by someone: write nothing, try again at the next save
            }
            self.in_the_way = false;
        }
        let tmp = self.file.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&Value::Object(self.data.clone()))
            .map_err(io::Error::other)?;
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, &self.file)?;
        let _ = fs::write(self.copy_path(), text); // a spare: the save itself is done
        Ok(())
    }

    pub fn settings(&self) -> &Map<String, Value> {
        self.data["settings"]
            .as_object()
            .expect("settings is an object")
    }

    pub fn settings_mut(&mut self) -> &mut Map<String, Value> {
        self.data
            .get_mut("settings")
            .and_then(Value::as_object_mut)
            .expect("settings is an object")
    }

    pub fn array_mut(&mut self, key: &str) -> &mut Vec<Value> {
        let slot = self
            .data
            .entry(key.to_string())
            .or_insert_with(|| json!([]));
        if !slot.is_array() {
            *slot = json!([]);
        }
        slot.as_array_mut().expect("just made an array")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("disturbless-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d.join("disturbless.json")
    }

    #[test]
    fn first_run_gives_defaults_and_save_round_trips() {
        let f = temp("a");
        let mut s = Store::open(&f);
        assert_eq!(s.data["profiles"].as_array().unwrap().len(), 3);
        assert_eq!(s.settings()["strictness"], "normal");
        s.settings_mut().insert("strictness".into(), json!("hard"));
        s.array_mut("history").push(json!({ "id": "x" }));
        s.save().unwrap();
        assert!(
            !f.with_extension("json.tmp").exists(),
            "temp file is renamed away"
        );
        assert_eq!(
            fs::read(&f).unwrap(),
            fs::read(f.with_extension("backup.json")).unwrap(),
            "the second copy is the same"
        );
        let again = Store::open(&f);
        assert_eq!(again.settings()["strictness"], "hard");
        assert_eq!(
            again.settings()["voice"],
            true,
            "missing settings keep their defaults"
        );
        assert_eq!(again.data["history"][0]["id"], "x");
        let _ = fs::remove_dir_all(f.parent().unwrap());
    }

    /// Files put aside next to `f`.
    fn aside(f: &Path) -> Vec<PathBuf> {
        fs::read_dir(f.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains(".damaged-"))
            .collect()
    }

    #[test]
    fn a_damaged_file_is_replaced_by_the_second_copy_and_kept() {
        // cut short, emptied, and filled with zeros by a power cut; not an object; not text at all
        for (i, bad) in [&b"{ not json"[..], b"", b"\0\0\0\0", b"[1]", b"\xff\xfe{"]
            .into_iter()
            .enumerate()
        {
            let f = temp(&format!("b{i}"));
            let mut s = Store::open(&f);
            s.array_mut("history").push(json!({ "id": "x" }));
            s.save().unwrap();
            fs::write(&f, bad).unwrap();

            let s = Store::open(&f);
            assert_eq!(s.data["history"][0]["id"], "x");
            let d = s.damage.clone().unwrap();
            assert!(d.restored);
            assert_eq!(aside(&f), std::slice::from_ref(&d.kept_as));
            assert_eq!(fs::read(&d.kept_as).unwrap(), bad);

            let again = Store::open(&f);
            assert!(again.damage.is_none(), "the file is whole again");
            assert_eq!(again.data["history"][0]["id"], "x");
            let _ = fs::remove_dir_all(f.parent().unwrap());
        }
    }

    #[test]
    fn a_damaged_file_without_a_copy_gives_defaults_and_is_kept() {
        let f = temp("d");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, "{ not json").unwrap();
        let mut s = Store::open(&f);
        assert_eq!(s.data["profiles"].as_array().unwrap().len(), 3);
        s.save().unwrap();
        s.save().unwrap();
        let d = s.damage.clone().unwrap();
        assert!(!d.restored);
        assert_eq!(
            aside(&f),
            std::slice::from_ref(&d.kept_as),
            "moved aside once"
        );
        assert_eq!(fs::read(&d.kept_as).unwrap(), b"{ not json");
        let _ = fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    #[cfg(windows)]
    fn a_file_held_by_another_program_is_never_written_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = temp("e");
        let mut s = Store::open(&f);
        s.array_mut("history").push(json!({ "id": "x" }));
        s.save().unwrap();
        let bytes = fs::read(&f).unwrap();
        fs::remove_file(f.with_extension("backup.json")).unwrap();

        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&f)
            .unwrap();
        let mut s = Store::open(&f);
        assert!(s.save().is_err(), "nothing is written while it is held");
        drop(held);
        assert_eq!(fs::read(&f).unwrap(), bytes);
        s.save().unwrap();
        assert_eq!(fs::read(&s.damage.unwrap().kept_as).unwrap(), bytes);
        let _ = fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn a_byte_order_mark_does_not_count_as_damage() {
        let f = temp("f");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, "\u{feff}{\"history\":[{\"id\":\"x\"}]}").unwrap();
        let s = Store::open(&f);
        assert!(s.damage.is_none());
        assert_eq!(s.data["history"][0]["id"], "x");
        let _ = fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn reads_data_written_by_the_electron_version() {
        let f = temp("c");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, r#"{"settings":{"strictness":"easy","introSeen":true},"history":[{"completed":true}],"active":null,"lastPlan":null,"profiles":[]}"#).unwrap();
        let s = Store::open(&f);
        assert_eq!(s.settings()["strictness"], "easy");
        assert_eq!(s.settings()["cheerEverySec"], 240);
        assert_eq!(s.data["profiles"].as_array().unwrap().len(), 0);
        let _ = fs::remove_dir_all(f.parent().unwrap());
    }
}
