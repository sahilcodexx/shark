pub mod blur;
pub mod wayland;

pub use blur::BlurEngineStatus;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
pub use wayland::WaylandBlurSession;

/// Top-level platform blur coordinator.
/// Encapsulates native platform integrations behind a safe, clean API.
pub struct PlatformBlurCoordinator {
    session: Option<WaylandBlurSession>,
    fallback_status: BlurEngineStatus,
}

impl PlatformBlurCoordinator {
    /// Attempts to initialize the native blur backend from GPUI window & display handles.
    pub fn try_init<W: HasWindowHandle + HasDisplayHandle>(
        window: &W,
        width: i32,
        height: i32,
    ) -> Self {
        let Ok(display_handle) = window.display_handle() else {
            return Self {
                session: None,
                fallback_status: BlurEngineStatus::SimulatedFallback {
                    reason: "Failed to query raw display handle from GPUI window".into(),
                    compositor: "Unknown".into(),
                },
            };
        };

        let Ok(window_handle) = window.window_handle() else {
            return Self {
                session: None,
                fallback_status: BlurEngineStatus::SimulatedFallback {
                    reason: "Failed to query raw window handle from GPUI window".into(),
                    compositor: "Unknown".into(),
                },
            };
        };

        match (display_handle.as_raw(), window_handle.as_raw()) {
            (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) => {
                log::info!("Detected Wayland platform handles from GPUI window");
                unsafe {
                    match WaylandBlurSession::new(
                        d.display.as_ptr(),
                        w.surface.as_ptr(),
                        width,
                        height,
                    ) {
                        Ok(session) => Self {
                            fallback_status: session.status(),
                            session: Some(session),
                        },
                        Err(err) => {
                            log::warn!("Wayland blur session initialization failed: {err}");
                            Self {
                                session: None,
                                fallback_status: BlurEngineStatus::SimulatedFallback {
                                    reason: err,
                                    compositor: "Wayland".into(),
                                },
                            }
                        }
                    }
                }
            }
            (RawDisplayHandle::Xlib(_), _) | (RawDisplayHandle::Xcb(_), _) => Self {
                session: None,
                fallback_status: BlurEngineStatus::NonWayland {
                    display_server: "X11".into(),
                },
            },
            _ => Self {
                session: None,
                fallback_status: BlurEngineStatus::SimulatedFallback {
                    reason: "Compositor interface unsupported on this platform".into(),
                    compositor: "Non-Wayland Platform".into(),
                },
            },
        }
    }

    pub fn status(&self) -> BlurEngineStatus {
        if let Some(session) = &self.session {
            session.status()
        } else {
            self.fallback_status.clone()
        }
    }

    #[allow(dead_code)]
    pub fn is_native_active(&self) -> bool {
        self.session
            .as_ref()
            .map(|s| s.is_enabled())
            .unwrap_or(false)
    }

    #[allow(dead_code)]
    pub fn set_enabled(&mut self, enabled: bool) {
        if let Some(session) = &mut self.session {
            session.set_enabled(enabled);
        }
    }

    #[allow(dead_code)]
    pub fn update_bounds(&mut self, width: i32, height: i32) {
        if let Some(session) = &mut self.session {
            session.update_bounds(width, height);
        }
    }
}

/// Returns true when Shark is currently registered as the system's default folder handler.
pub fn is_default_file_manager() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-mime")
            .args(["query", "default", "inode/directory"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .is_some_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "shark.desktop")
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Registers Shark as the default folder handler (`inode/directory`) on Linux, or restores
/// `previous` when disabled. Returns the previous handler when enabling so callers can save it.
pub fn set_default_file_manager(
    enable: bool,
    previous: Option<&str>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    {
        let current = std::process::Command::new("xdg-mime")
            .args(["query", "default", "inode/directory"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|s| !s.is_empty());

        if enable {
            let apps_dir = dirs::data_local_dir()
                .ok_or_else(|| "Could not locate user data directory".to_string())?
                .join("applications");
            std::fs::create_dir_all(&apps_dir)
                .map_err(|e| format!("Failed to create applications directory: {e}"))?;
            let exec = std::env::var_os("APPIMAGE")
                .map(std::path::PathBuf::from)
                .or_else(|| std::env::current_exe().ok())
                .map(|p| format!("\"{}\" %f", p.to_string_lossy().replace('"', "\\\"")))
                .unwrap_or_else(|| "shark %f".to_string());
            let desktop = format!(
                "[Desktop Entry]\nType=Application\nName=Shark\nGenericName=File Manager\nComment=Browse and manage files\nExec={exec}\nIcon=shark\nTerminal=false\nCategories=System;FileTools;FileManager;\nMimeType=inode/directory;\nStartupWMClass=shark\n"
            );
            std::fs::write(apps_dir.join("shark.desktop"), desktop)
                .map_err(|e| format!("Failed to write shark.desktop: {e}"))?;
            let status = std::process::Command::new("xdg-mime")
                .args(["default", "shark.desktop", "inode/directory"])
                .status()
                .map_err(|e| format!("xdg-mime failed: {e}"))?;
            if !status.success() {
                return Err("xdg-mime could not set Shark as default file manager".into());
            }
            let prev = current.filter(|s| s != "shark.desktop");
            Ok(prev.or_else(|| previous.map(str::to_owned)))
        } else {
            if let Some(prev) = previous.filter(|s| !s.is_empty() && *s != "shark.desktop") {
                let status = std::process::Command::new("xdg-mime")
                    .args(["default", prev, "inode/directory"])
                    .status()
                    .map_err(|e| format!("xdg-mime failed: {e}"))?;
                if !status.success() {
                    return Err(format!("Could not restore {prev} as default file manager"));
                }
            }
            Ok(None)
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (enable, previous);
        Err("Default file manager registration is not yet supported on this OS".into())
    }
}
