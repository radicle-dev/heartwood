//! System OpenSSH client version.

use std::process::Command;

/// OpenSSH release, independent of the portable patch level.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u16,
    minor: u16,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Minimum required OpenSSH version.
pub const VERSION_REQUIRED: Version = Version { major: 9, minor: 5 };

#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    #[error("error retrieving OpenSSH version: {0}")]
    Io(#[from] std::io::Error),
    #[error("ssh -V failed: {0}")]
    Failed(String),
    #[error("malformed OpenSSH version string")]
    Malformed,
}

impl std::str::FromStr for Version {
    type Err = VersionError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        use VersionError::Malformed;

        let release = input.strip_prefix("OpenSSH_").ok_or(Malformed)?;
        let release = release.strip_prefix("for_Windows_").unwrap_or(release);
        let release = release
            .split([',', ' ', '\r', '\n'])
            .next()
            .ok_or(Malformed)?;
        let (major, minor) = release.split_once('.').ok_or(Malformed)?;
        let minor = match minor.split_once('p') {
            Some((minor, patch)) => {
                patch.parse::<u16>().map_err(|_| Malformed)?;
                minor
            }
            None => minor,
        };
        Ok(Self {
            major: major.parse().map_err(|_| Malformed)?,
            minor: minor.parse().map_err(|_| Malformed)?,
        })
    }
}

/// Return the full version banner for diagnostics.
pub fn version_string() -> Result<String, VersionError> {
    let mut command = Command::new("ssh");
    command.arg("-V");

    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        radicle_windows::process::creation_flags::CREATE_NO_WINDOW.0,
    );

    let output = command.output()?;
    // Unlike Git, OpenSSH prints its version on stderr.
    let banner = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if !output.status.success() {
        return Err(VersionError::Failed(banner));
    }
    Ok(banner)
}

/// Get the system's OpenSSH version.
pub fn version() -> Result<Version, VersionError> {
    version_string()?.parse()
}
