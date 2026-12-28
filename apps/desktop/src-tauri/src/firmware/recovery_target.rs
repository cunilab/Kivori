use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::FlashFailure;
use crate::device::discovery::{default_allowlist, filter_candidates, PortCandidate};
use crate::{device::serial::enumerate_checked, uf2::bootloader_drives};

/// A recovery question is only safe while the same attachment is the only candidate.
#[derive(Debug, Clone)]
pub(crate) enum RecoveryTarget {
    Drive {
        path: PathBuf,
        attachment: Attachment,
    },
    Port {
        port: PortCandidate,
        attachment: Attachment,
    },
}

impl RecoveryTarget {
    pub(super) fn detect(
        ports: &[PortCandidate],
        drives: &[PathBuf],
    ) -> Result<Self, FlashFailure> {
        let ports = filter_candidates(ports, default_allowlist());
        match (ports.as_slice(), drives) {
            ([], [path]) => Attachment::drive(path)
                .map(|attachment| Self::Drive {
                    path: path.clone(),
                    attachment,
                })
                .ok_or(FlashFailure::RecoveryChanged),
            ([port], []) => Attachment::port(Path::new(&port.port_name))
                .map(|attachment| Self::Port {
                    port: (*port).clone(),
                    attachment,
                })
                .ok_or(FlashFailure::RecoveryChanged),
            ([], []) => Err(FlashFailure::NoDownloadMode),
            _ => Err(FlashFailure::Unknown),
        }
    }

    pub(crate) fn scan() -> Result<Self, FlashFailure> {
        let drives = bootloader_drives();
        let ports = enumerate_checked().map_err(|_| FlashFailure::Unknown)?;
        Self::detect(&ports, &drives)
    }

    pub(super) fn matches(&self, current: &Self) -> bool {
        match (self, current) {
            (
                Self::Drive { path, attachment },
                Self::Drive {
                    path: current,
                    attachment: current_attachment,
                },
            ) => path == current && attachment.matches(current_attachment),
            (
                Self::Port { port, attachment },
                Self::Port {
                    port: current,
                    attachment: current_attachment,
                },
            ) => port == current && attachment.matches(current_attachment),
            _ => false,
        }
    }

    pub(super) fn verify(&self) -> Result<(), FlashFailure> {
        match Self::scan() {
            Ok(current) if self.matches(&current) => Ok(()),
            _ => Err(FlashFailure::RecoveryChanged),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Attachment {
    key: OsString,
    // Holding the file keeps its Linux mount ID allocated even if the mount is removed.
    #[cfg(target_os = "linux")]
    _mount: Option<std::sync::Arc<std::fs::File>>,
    #[cfg(target_os = "macos")]
    mount: Option<std::sync::Arc<macos::MountWatch>>,
}

impl Attachment {
    fn new(key: OsString) -> Self {
        Self {
            key,
            #[cfg(target_os = "linux")]
            _mount: None,
            #[cfg(target_os = "macos")]
            mount: None,
        }
    }

    #[cfg(windows)]
    pub(super) fn drive(path: &Path) -> Option<Self> {
        Self::port(Path::new(path.components().next()?.as_os_str()))
    }

    #[cfg(windows)]
    fn port(path: &Path) -> Option<Self> {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::QueryDosDeviceW};

        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut target = [0; 1024];
        // SAFETY: `name` is NUL-terminated and `target` is a writable buffer.
        let len = unsafe { QueryDosDeviceW(PCWSTR(name.as_ptr()), Some(&mut target)) };
        let end = target.iter().position(|&ch| ch == 0)?;
        // The first string is the current NT device object, even when its drive letter is reused.
        (len != 0 && end != 0).then(|| Self::new(OsString::from_wide(&target[..end])))
    }

    #[cfg(unix)]
    fn port(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;

        let meta = path.metadata().ok()?;
        Some(Self::new(
            format!(
                "{}:{}:{}:{}",
                meta.dev(),
                meta.ino(),
                meta.ctime(),
                meta.ctime_nsec()
            )
            .into(),
        ))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn drive(path: &Path) -> Option<Self> {
        use std::os::fd::AsRawFd;

        let file = std::fs::File::open(path.join("INFO_UF2.TXT")).ok()?;
        let info =
            std::fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd())).ok()?;
        let mount_id = info.lines().find_map(|line| line.strip_prefix("mnt_id:"))?;
        let mut attachment = Self::new(mount_id.trim().into());
        attachment._mount = Some(std::sync::Arc::new(file));
        Some(attachment)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn drive(path: &Path) -> Option<Self> {
        let path = path.join("INFO_UF2.TXT");
        let mut attachment = Self::port(&path)?;
        attachment.mount = Some(std::sync::Arc::new(macos::MountWatch::open(&path)?));
        Some(attachment)
    }

    pub(super) fn matches(&self, current: &Self) -> bool {
        #[cfg(target_os = "macos")]
        if self
            .mount
            .as_ref()
            .is_some_and(|watch| !watch.is_attached())
        {
            return false;
        }
        self.key == current.key
    }

    #[cfg(test)]
    pub(super) fn test_attachment(key: &str) -> Self {
        Self::new(key.into())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::fs::File;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Debug)]
    pub(super) struct MountWatch {
        _file: File,
        events: OwnedFd,
        revoked: AtomicBool,
    }

    impl MountWatch {
        pub(super) fn open(path: &Path) -> Option<Self> {
            let file = File::open(path).ok()?;
            // SAFETY: kqueue takes no arguments and returns an owned descriptor on success.
            let fd = unsafe { libc::kqueue() };
            if fd < 0 {
                return None;
            }
            // SAFETY: `fd` is the new descriptor from kqueue. The event lives through kevent.
            let events = unsafe { OwnedFd::from_raw_fd(fd) };
            let change = libc::kevent {
                ident: usize::try_from(file.as_raw_fd()).ok()?,
                filter: libc::EVFILT_VNODE,
                flags: libc::EV_ADD,
                fflags: libc::NOTE_REVOKE | libc::NOTE_DELETE,
                data: 0,
                udata: null_mut(),
            };
            let result = unsafe { libc::kevent(fd, &change, 1, null_mut(), 0, null()) };
            (result == 0).then(|| Self {
                _file: file,
                events,
                revoked: AtomicBool::new(false),
            })
        }

        pub(super) fn is_attached(&self) -> bool {
            // A zero timeout only drains an already queued revoke (such as an unmount).
            let timeout = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let mut event = std::mem::MaybeUninit::uninit();
            // SAFETY: `events` is live, `event` has space for one event, and `timeout` is valid.
            let result = unsafe {
                libc::kevent(
                    self.events.as_raw_fd(),
                    null(),
                    0,
                    event.as_mut_ptr(),
                    1,
                    &timeout,
                )
            };
            if result != 0 {
                self.revoked.store(true, Ordering::Relaxed);
            }
            !self.revoked.load(Ordering::Relaxed)
        }
    }
}
