use std::path::{Path, PathBuf};

/// Directory name under the OS dirs: `ytdlpd` in release, `ytdlpd.dev` in debug builds and
/// `ytdlpd.test` in a build made with `YTDLPD_SETUP_KIND=test`, so a trial install meets nothing.
pub fn app_dir_name() -> &'static str {
    if option_env!("YTDLPD_SETUP_KIND") == Some("test") {
        "ytdlpd.test"
    } else if cfg!(debug_assertions) {
        "ytdlpd.dev"
    } else {
        "ytdlpd"
    }
}

/// Where a portable copy keeps everything: <exe folder>/data when a file portable.txt lies
/// beside the exe.
pub fn portable_data(exe_dir: &Path) -> Option<PathBuf> {
    exe_dir
        .join("portable.txt")
        .is_file()
        .then(|| exe_dir.join("data"))
}

/// Resolved application directories.
#[derive(Debug, Clone, PartialEq)]
pub struct Paths {
    /// settings.json
    pub config: PathBuf,
    /// `ytdlpd.db`, `tools/`, `python-site/`, `cookies/`, `logs/`
    pub data: PathBuf,
    /// tool downloads, `yt-dlp/`, thumbnails
    pub cache: PathBuf,
}

impl Paths {
    /// OS defaults, or `<over>/{config,data,cache}` when `--data-dir` is given.
    pub fn resolve(data_dir_override: Option<&Path>) -> Paths {
        if let Some(o) = data_dir_override {
            return Paths {
                config: o.join("config"),
                data: o.join("data"),
                cache: o.join("cache"),
            };
        }
        let name = app_dir_name();
        let data = dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(name);
        Paths {
            config: dirs::config_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join(name),
            // Windows keeps the cache under the data dir (`%LOCALAPPDATA%\ytdlpd\cache`).
            cache: if cfg!(windows) {
                data.join("cache")
            } else {
                dirs::cache_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join(name)
            },
            data,
        }
    }
    /// `<config>/settings.json`
    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }
    /// `<data>/ytdlpd.db`
    pub fn db_file(&self) -> PathBuf {
        self.data.join("ytdlpd.db")
    }
    /// `<data>/logs`
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }
    /// Creates all directories.
    pub fn ensure(&self) -> std::io::Result<()> {
        [&self.config, &self.data, &self.cache]
            .into_iter()
            .chain([&self.logs()])
            .try_for_each(std::fs::create_dir_all)
    }
    /// Creates all directories and proves a file can be written in each: an existing folder
    /// passes creation even when nothing can be written into it.
    pub fn probe(&self) -> std::io::Result<()> {
        self.ensure()?;
        [&self.config, &self.data, &self.cache, &self.logs()]
            .into_iter()
            .try_for_each(|folder| {
                let file = folder.join(format!(".write-{}", std::process::id()));
                std::fs::File::create(&file)?;
                std::fs::remove_file(&file)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_only_with_the_marker_file() {
        let exe = tempfile::tempdir().unwrap();
        assert_eq!(portable_data(exe.path()), None);
        std::fs::create_dir(exe.path().join("portable.txt")).unwrap();
        assert_eq!(portable_data(exe.path()), None);
        std::fs::remove_dir(exe.path().join("portable.txt")).unwrap();
        std::fs::write(exe.path().join("portable.txt"), "").unwrap();
        assert_eq!(portable_data(exe.path()), Some(exe.path().join("data")));
    }

    #[test]
    fn probe_writes_or_says_it_cannot() {
        let dir = tempfile::tempdir().unwrap();
        let good = Paths::resolve(Some(&dir.path().join("data")));
        good.probe().unwrap();
        assert!(good.logs().is_dir());
        assert_eq!(std::fs::read_dir(&good.config).unwrap().count(), 0);
        // a file where the folder has to be: nothing can be written there
        std::fs::write(dir.path().join("taken"), "").unwrap();
        assert!(
            Paths::resolve(Some(&dir.path().join("taken")))
                .probe()
                .is_err()
        );
    }

    #[test]
    fn override_and_default() {
        let p = Paths::resolve(Some(Path::new("/x")));
        assert_eq!(p.db_file(), Path::new("/x/data/ytdlpd.db"));
        assert_eq!(p.settings_file(), Path::new("/x/config/settings.json"));
        let d = Paths::resolve(None);
        assert!(d.data.ends_with(app_dir_name()) && d.config.ends_with(app_dir_name()));
        assert_eq!(app_dir_name(), "ytdlpd.dev"); // tests run in debug
    }
}
