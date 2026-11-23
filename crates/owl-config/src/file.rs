use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::Config;

/// The configuration file and the last good configuration read from it.
/// An invalid file is never overwritten: it is reported by its line, and
/// the last good configuration stays in use (foundations.md, section 7).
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
        if let Some(config) = self.read()? {
            self.good = config;
        }
        Ok(())
    }

    /// Writes `config` in place of the file: a temporary file beside it,
    /// synced, renamed over it, the folder synced. Refused while the file
    /// on disk is invalid, which would be lost.
    pub fn save(&mut self, config: Config) -> Result<(), ConfigError> {
        self.read()?;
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
        tmp.write_all(config.to_text().as_bytes())
            .map_err(write_error)?;
        tmp.as_file().sync_all().map_err(write_error)?;
        tmp.persist(&self.path).map_err(|e| write_error(e.error))?;
        File::open(dir)
            .and_then(|d| d.sync_all())
            .map_err(write_error)?;
        self.good = config;
        Ok(())
    }

    /// The file's configuration, `None` when there is no file.
    fn read(&self) -> Result<Option<Config>, ConfigError> {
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
        Config::parse(&text)
            .map(Some)
            .map_err(|invalid| ConfigError::Invalid {
                path: self.path.clone(),
                line: invalid.at.map(|at| text[..at].matches('\n').count() + 1),
                words: invalid.words,
            })
    }
}
