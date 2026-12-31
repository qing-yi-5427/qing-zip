//! The receiving endpoint chooses the operation. The two wire layouts are
//! disjoint, and neither carries an executable action in a path slot.
use super::super::{queue_from, startup_mode, Origin, StartupMode, QUICK_KEEP};
use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Channel {
    Open,
    Keep,
}

impl Channel {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Keep => "quick-keep",
        }
    }

    pub(super) fn window(self) -> &'static str {
        match self {
            Self::Open => "工作台",
            Self::Keep => "一键解压窗口",
        }
    }
}

// Keep the existing ordinary-open wire format. A compact request omits
// both argv[0] and the verb. Even an empty selection must reach the original
// validation so the user sees why no work was started.
#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Request {
    Open { cwd: PathBuf, args: Vec<String> },
    Keep { cwd: PathBuf, paths: Vec<String> },
}

impl Request {
    pub(super) fn new(cwd: PathBuf, mut args: Vec<String>) -> Result<Self, String> {
        let mode = startup_mode(&args);
        if !matches!(mode, StartupMode::Open | StartupMode::QuickExtractKeep) {
            return Err("该右键操作不能转交。".into());
        }
        // An invalid option retains its position for mixed-selection notices.
        // Don't let a later command-like argument become the first path.
        for value in &mut args {
            if value.starts_with('-') {
                value.clear();
            }
        }
        Ok(match mode {
            StartupMode::QuickExtractKeep => Self::Keep {
                cwd,
                paths: args.split_off(2),
            },
            _ => Self::Open { cwd, args },
        })
    }

    pub(super) fn check(&self) -> io::Result<Channel> {
        let (channel, cwd, items) = match self {
            Self::Open { cwd, args } if !args.is_empty() => (Channel::Open, cwd, args),
            Self::Keep { cwd, paths } => (Channel::Keep, cwd, paths),
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        if !cwd.is_absolute()
            || cwd.as_os_str().as_encoded_bytes().contains(&0)
            || items
                .iter()
                .any(|value| value.starts_with('-') || value.contains('\0'))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(channel)
    }

    pub(super) fn decode(channel: Channel, packet: &[u8]) -> io::Result<Self> {
        let request: Self = serde_json::from_slice(packet)?;
        if request.check()? != channel {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(request)
    }

    pub(super) fn enqueue(self, origin: Origin) -> Option<String> {
        match self {
            Self::Open { cwd, args } => queue_from(args, &cwd, origin),
            Self::Keep { cwd, paths } => {
                // Reconstruct the *local* verb. Reuse the same selection cap,
                // source validation and fixed destination as a local launch.
                let mut args = Vec::with_capacity(2 + paths.len());
                args.push(String::new());
                args.push(QUICK_KEEP.into());
                args.extend(paths);
                queue_from(args, &cwd, origin)
            }
        }
    }
}
