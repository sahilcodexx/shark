//! Real-time Linux inotify watcher for auto-refreshing open directories.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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
                    if rc > 0 && (pfd.revents & libc::POLLIN) != 0 {
                        // Drain all queued events.
                        loop {
                            let n = unsafe {
                                libc::read(fd, buf.as_mut_ptr().cast(), buf.len())
                            };
                            if n <= 0 {
                                break;
                            }
                            if pending_since.is_none() {
                                pending_since = Some(Instant::now());
                            }
                        }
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
