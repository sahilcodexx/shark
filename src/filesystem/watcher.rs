//! Real-time Linux inotify watcher for auto-refreshing open directories.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct FolderWatcher {
    stop: Arc<AtomicBool>,
}

impl FolderWatcher {
    /// Watch `dir` for direct changes and emit debounced notifications on `tx`.
    pub fn watch(dir: &Path, tx: async_channel::Sender<()>) -> Option<Self> {
        let c_path = CString::new(dir.as_os_str().as_bytes()).ok()?;
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let mask = libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_MOVED_FROM
            | libc::IN_MOVED_TO
            | libc::IN_CLOSE_WRITE
            | libc::IN_ATTRIB
            | libc::IN_DELETE_SELF
            | libc::IN_MOVE_SELF;
        let wd = unsafe { libc::inotify_add_watch(fd, c_path.as_ptr(), mask) };
        if wd < 0 {
            unsafe {
                libc::close(fd);
            }
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        std::thread::Builder::new()
            .name("shark-inotify".into())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                let mut pending_since: Option<Instant> = None;
                let debounce = Duration::from_millis(120);
                while !stop_flag.load(Ordering::Relaxed) {
                    let wait_ms = match pending_since {
                        Some(since) => {
                            let elapsed = since.elapsed();
                            if elapsed >= debounce {
                                0
                            } else {
                                (debounce - elapsed).as_millis().min(150) as i32
                            }
                        }
                        None => 150,
                    };
                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
                    let mut watch_ended = false;
                    let mut saw_ignored = false;
                    if rc > 0 && (pfd.revents & libc::POLLIN) != 0 {
                        // Drain all queued events.
                        loop {
                            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                            if n < 0 {
                                if std::io::Error::last_os_error().raw_os_error()
                                    == Some(libc::EINTR)
                                {
                                    continue;
                                }
                                break;
                            }
                            if n == 0 {
                                break;
                            }
                            let bytes_read = n as usize;
                            let header_size = std::mem::size_of::<libc::inotify_event>();
                            let mut offset = 0usize;
                            while offset + header_size <= bytes_read {
                                let ev = unsafe {
                                    std::ptr::read_unaligned(
                                        buf.as_ptr().add(offset).cast::<libc::inotify_event>(),
                                    )
                                };
                                if (ev.mask & libc::IN_IGNORED) != 0 {
                                    saw_ignored = true;
                                }
                                if (ev.mask
                                    & (libc::IN_DELETE_SELF
                                        | libc::IN_MOVE_SELF
                                        | libc::IN_IGNORED))
                                    != 0
                                {
                                    watch_ended = true;
                                }
                                offset = offset
                                    .saturating_add(header_size)
                                    .saturating_add(ev.len as usize);
                            }
                            if pending_since.is_none() {
                                pending_since = Some(Instant::now());
                            }
                        }
                    }
                    if watch_ended {
                        let _ = tx.try_send(());
                        unsafe {
                            if !saw_ignored {
                                libc::inotify_rm_watch(fd, wd);
                            }
                            libc::close(fd);
                        }
                        return;
                    }
                    if let Some(since) = pending_since
                        && since.elapsed() >= debounce
                    {
                        pending_since = None;
                        if tx.try_send(()).is_err() && tx.is_closed() {
                            break;
                        }
                    }
                }
                unsafe {
                    libc::inotify_rm_watch(fd, wd);
                    libc::close(fd);
                }
            })
            .ok()?;
        Some(Self { stop })
    }
}

impl Drop for FolderWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_emits_final_refresh_and_closes_when_directory_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = async_channel::bounded(4);
        let _watcher = FolderWatcher::watch(dir.path(), tx).expect("watch tempdir");

        std::fs::remove_dir_all(dir.path()).unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut got_notification = false;
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(()) => got_notification = true,
                Err(async_channel::TryRecvError::Closed) => break,
                Err(async_channel::TryRecvError::Empty) => {
                    if rx.is_closed() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }

        assert!(got_notification);
        assert!(rx.is_closed());
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}
