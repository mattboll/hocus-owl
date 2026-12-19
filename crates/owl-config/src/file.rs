use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::Config;

/// The configuration file and the last good configuration read from it.
/// An invalid file is never overwritten: it is reported by its line, and
/// the last good configuration stays in use (foundations.md, section 7).
/// A change is made in the file as it is then, what a person wrote there
/// kept, comments included.
#[derive(Debug)]
pub struct ConfigFile {
    path: PathBuf,
    good: Config,
}

#[derive(Debug)]
pub enum ConfigError {
    Read {
        path: PathBuf,
        error: io::Error,
    },
    /// The file is not a configuration; `line` is 1-based.
    Invalid {
        path: PathBuf,
        line: Option<usize>,
        words: String,
    },
    Write {
        path: PathBuf,
        error: io::Error,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Read { path, error } => {
                write!(f, "cannot read {}: {error}", path.display())
            }
            ConfigError::Invalid {
                path,
                line: Some(line),
                words,
            } => {
                write!(f, "{}, line {line}: {words}", path.display())
            }
            ConfigError::Invalid {
                path,
                line: None,
                words,
            } => write!(f, "{}: {words}", path.display()),
            ConfigError::Write { path, error } => {
                write!(f, "cannot write {}: {error}", path.display())
            }
        }
    }
}

impl std::error::Error for ConfigError {}

impl ConfigFile {
    /// Reads `path`. Without a file, the defaults (no account yet). An
    /// invalid file gives the defaults and says why; it is kept as is.
    pub fn open(path: &Path) -> (ConfigFile, Option<ConfigError>) {
        let mut file = ConfigFile {
            path: path.to_owned(),
            good: Config::default(),
        };
        let problem = file.reload().err();
        (file, problem)
    }

    /// The last good configuration.
    pub fn config(&self) -> &Config {
        &self.good
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the file again (at SIGHUP). On an error, the last good
    /// configuration stays.
    pub fn reload(&mut self) -> Result<(), ConfigError> {
        if let Some((config, _)) = self.read()? {
            self.good = config;
        }
        Ok(())
    }

    /// The file's configuration as it is now, to change: the last good one
    /// when there is no file. Refused while the file is invalid.
    pub fn current(&self) -> Result<Config, ConfigError> {
        Ok(match self.read()? {
            Some((config, _)) => config,
            None => self.good.clone(),
        })
    }

    /// Makes the file say `config`, its comments and layout kept.
    pub fn save(&mut self, config: Config) -> Result<(), ConfigError> {
        let base = self.current()?;
        self.change(&base, config).map(drop)
    }

    /// The change from `base`, the configuration as read before, to `new`,
    /// made in the file as it is now: what a person wrote there since
    /// (another setting, comments, order) stays. Written in place of the
    /// file: a temporary file beside it, synced, renamed over it, the
    /// folder synced. Refused while the file on disk is invalid, which
    /// would be lost. The configuration the file then says.
    pub fn change(&mut self, base: &Config, new: Config) -> Result<Config, ConfigError> {
        let (text, written) = match self.read()? {
            None => new.to_text().map(|text| (text, new)),
            Some((now, text)) => merged(&text, &now, base, new),
        }
        .map_err(|error| ConfigError::Write {
            path: self.path.clone(),
            error: io::Error::other(error),
        })?;
        self.write(&text)?;
        self.good = written.clone();
        Ok(written)
    }

    fn write(&self, text: &str) -> Result<(), ConfigError> {
        let write_error = |error| ConfigError::Write {
            path: self.path.clone(),
            error,
        };
        let dir = self
            .path
            .parent()
            .ok_or_else(|| write_error(io::Error::other("the file names no folder")))?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(write_error)?;
        // tempfile makes it 0600: the file is never readable by others, not
        // even before the rename.
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(write_error)?;
        tmp.write_all(text.as_bytes()).map_err(write_error)?;
        tmp.as_file().sync_all().map_err(write_error)?;
        tmp.persist(&self.path).map_err(|e| write_error(e.error))?;
        File::open(dir)
            .and_then(|d| d.sync_all())
            .map_err(write_error)
    }

    /// The file's configuration and text, `None` when there is no file.
    fn read(&self) -> Result<Option<(Config, String)>, ConfigError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(ConfigError::Read {
                    path: self.path.clone(),
                    error,
                });
            }
        };
        match Config::parse(&text) {
            Ok(config) => Ok(Some((config, text))),
            Err(invalid) => Err(ConfigError::Invalid {
                path: self.path.clone(),
                line: invalid.at.map(|at| text[..at].matches('\n').count() + 1),
                words: invalid.words,
            }),
        }
    }
}

/// The file's `text`, saying `now`, with the change from `base` to `new`
/// made in it, and what it then says. When nobody changed the file since
/// `base`, it must say `new`: were the merge wrong, `new` is written whole,
/// its comments lost rather than a setting.
fn merged(
    text: &str,
    now: &Config,
    base: &Config,
    new: Config,
) -> Result<(String, Config), toml::ser::Error> {
    let new_text = new.to_text()?;
    let merged = crate::merge::merged(text, &base.to_text()?, &new_text)
        .and_then(|merged| Config::parse(&merged).ok().map(|said| (merged, said)));
    Ok(match merged {
        Some((merged, said)) if now != base || said == new => (merged, said),
        _ => (new_text, new),
    })
}
