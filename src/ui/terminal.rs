//! Docked command drawer (`F4`) synced to the active folder, with no extra crates.
use super::*;
use crate::ui::text_field::TextField;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

const MAX_LINES: usize = 500;

pub(super) struct TerminalDrawer {
    pub open: bool,
    pub focused: bool,
    pub cwd: PathBuf,
    epoch: usize,
    lines: Vec<String>,
    input: TextField,
    history: Vec<String>,
    history_idx: Option<usize>,
    running_pid: Option<i32>,
    scroll: gpui::ScrollHandle,
}

impl Default for TerminalDrawer {
    fn default() -> Self {
        Self {
            open: false,
            focused: false,
            cwd: dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")),
            epoch: 0,
            lines: Vec::new(),
            input: TextField::new(""),
            history: Vec::new(),
            history_idx: None,
            running_pid: None,
            scroll: gpui::ScrollHandle::new(),
        }
    }
}

impl Drop for TerminalDrawer {
    fn drop(&mut self) {
        if let Some(pid) = self.running_pid.take() {
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
        }
    }
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.peek() == Some(&'\\')) {
                            if c == '\x1b' {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
            continue;
        }
        if ch != '\r' {
            out.push(ch);
        }
    }
    out
}

impl MainWindow {
    pub(super) fn toggle_terminal_drawer(&mut self, cx: &mut Context<Self>) {
        self.terminal.open = !self.terminal.open;
        if self.terminal.open {
            self.terminal.epoch = self.terminal.epoch.wrapping_add(1);
            self.terminal.focused = true;
            if self.current_path.is_dir() {
                self.terminal.cwd = self.current_path.clone();
            }
        } else {
            self.terminal.focused = false;
        }
        cx.notify();
    }

    pub(super) fn stop_terminal_command(&mut self, cx: &mut Context<Self>) {
        if let Some(pid) = self.terminal.running_pid.take() {
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
            self.push_terminal_line("^C".into());
            cx.notify();
        }
    }

    fn push_terminal_line(&mut self, line: String) {
        self.terminal.lines.push(strip_ansi(&line));
        if self.terminal.lines.len() > MAX_LINES {
            let overflow = self.terminal.lines.len() - MAX_LINES;
            self.terminal.lines.drain(0..overflow);
        }
        self.terminal.scroll.scroll_to_bottom();
    }

    fn run_terminal_command(&mut self, raw: String, cx: &mut Context<Self>) {
        let cmd = raw.trim().to_string();
        if cmd.is_empty() {
            return;
        }
        if self.terminal.history.last() != Some(&cmd) {
            self.terminal.history.push(cmd.clone());
        }
        self.terminal.history_idx = None;
        self.terminal.input.set_text("");

        let prompt = format!("{} $ {}", self.terminal.cwd.display(), cmd);
        self.push_terminal_line(prompt);

        if cmd == "clear" {
            self.terminal.lines.clear();
            cx.notify();
            return;
        }
        if cmd == "cd" || cmd.starts_with("cd ") {
            let arg = cmd.strip_prefix("cd").unwrap_or("").trim();
            let target = if arg.is_empty() || arg == "~" {
                dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
            } else if let Some(rest) = arg.strip_prefix("~/") {
                dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")).join(rest)
            } else {
                let p = PathBuf::from(arg);
                if p.is_absolute() {
                    p
                } else {
                    self.terminal.cwd.join(p)
                }
            };
            match std::fs::canonicalize(&target) {
                Ok(dir) if dir.is_dir() => {
                    self.terminal.cwd = dir.clone();
                    self.navigate_to(dir, cx);
                }
                Ok(_) => self.push_terminal_line(format!("cd: not a directory: {arg}")),
                Err(err) => self.push_terminal_line(format!("cd: {arg}: {err}")),
            }
            cx.notify();
            return;
        }

        if self.terminal.running_pid.is_some() {
            self.push_terminal_line("A command is already running. Press Ctrl+C or Stop first.".into());
            cx.notify();
            return;
        }

        let cwd = self.terminal.cwd.clone();
        let (tx, rx) = async_channel::unbounded::<Option<String>>();
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(&cmd)
            .current_dir(&cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(err) => {
                self.push_terminal_line(format!("Failed to start shell: {err}"));
                cx.notify();
                return;
            }
        };
        let pid = child.id() as i32;
        self.terminal.running_pid = Some(pid);

        if let Some(stdout) = child.stdout.take() {
            let tx_out = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let _ = tx_out.send_blocking(Some(line));
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let tx_err = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let _ = tx_err.send_blocking(Some(line));
                }
            });
        }
        std::thread::spawn(move || {
            let status = child.wait();
            if let Ok(status) = status
                && !status.success()
                && let Some(code) = status.code()
            {
                let _ = tx.send_blocking(Some(format!("[exit {code}]")));
            }
            let _ = tx.send_blocking(None);
        });

        cx.spawn(async move |view, cx| {
            while let Ok(msg) = rx.recv().await {
                let done = view
                    .update(cx, |this, cx| {
                        match msg {
                            Some(line) => this.push_terminal_line(line),
                            None => {
                                if this.terminal.running_pid == Some(pid) {
                                    this.terminal.running_pid = None;
                                }
                                this.refresh(cx);
                                cx.notify();
                                return true;
                            }
                        }
                        cx.notify();
                        false
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn terminal_handle_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = ev.keystroke.key.as_str();
        let modifiers = ev.keystroke.modifiers;
        if key == "f4" {
            self.toggle_terminal_drawer(cx);
            return true;
        }
        if !self.terminal.open || !self.terminal.focused {
            return false;
        }
        if key == "escape" {
            self.terminal.focused = false;
            cx.notify();
            return true;
        }
        if modifiers.control && key == "c" && self.terminal.running_pid.is_some() {
            self.stop_terminal_command(cx);
            return true;
        }
        if modifiers.control && key == "l" {
            self.terminal.lines.clear();
            cx.notify();
            return true;
        }
        match key {
            "enter" => {
                let text = self.terminal.input.text.clone();
                self.run_terminal_command(text, cx);
                true
            }
            "up" => {
                if !self.terminal.history.is_empty() {
                    let next = match self.terminal.history_idx {
                        Some(0) => 0,
                        Some(idx) => idx - 1,
                        None => self.terminal.history.len() - 1,
                    };
                    self.terminal.history_idx = Some(next);
                    let cmd = self.terminal.history[next].clone();
                    self.terminal.input.set_text(cmd);
                    cx.notify();
                }
                true
            }
            "down" => {
                if let Some(idx) = self.terminal.history_idx {
                    if idx + 1 < self.terminal.history.len() {
                        let next = idx + 1;
                        self.terminal.history_idx = Some(next);
                        let cmd = self.terminal.history[next].clone();
                        self.terminal.input.set_text(cmd);
                    } else {
                        self.terminal.history_idx = None;
                        self.terminal.input.set_text("");
                    }
                    cx.notify();
                }
                true
            }
            _ => {
                let mut to_copy = None;
                let handled = self.terminal.input.handle_key(
                    key,
                    ev.keystroke.key_char.as_deref(),
                    modifiers,
                    || cx.read_from_clipboard().and_then(|item| item.text()),
                    |text| to_copy = Some(text),
                );
                if let Some(text) = to_copy {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
                if handled {
                    cx.notify();
                }
                handled
            }
        }
    }

    pub(super) fn render_terminal_drawer(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.terminal.open {
            return None;
        }
        let running = self.terminal.running_pid.is_some();
        let bg = if theme.is_dark {
            gpui::rgba(0x111319e8)
        } else {
            gpui::rgba(0xf4f5f7ec)
        };
        let epoch = self.terminal.epoch;
        Some(
            div()
                .id("terminal-drawer")
                .flex_shrink_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(theme.surface_border)
                .bg(bg)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.terminal.focused = true;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .px_3()
                        .border_b_1()
                        .border_color(theme.surface_border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon("nav-terminal", 13.).text_color(theme.text_muted))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child(format!("Terminal · {}", self.terminal.cwd.display())),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    theme_button("term-sync", ButtonLook::Ghost, theme)
                                        .h(px(22.))
                                        .px_2()
                                        .text_size(px(11.))
                                        .child("Sync")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.current_path.is_dir() {
                                                this.terminal.cwd = this.current_path.clone();
                                                cx.notify();
                                            }
                                        })),
                                )
                                .when(running, |row| {
                                    row.child(
                                        theme_button("term-stop", ButtonLook::Destructive, theme)
                                            .h(px(22.))
                                            .px_2()
                                            .text_size(px(11.))
                                            .child("Stop")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.stop_terminal_command(cx);
                                            })),
                                    )
                                })
                                .child(
                                    theme_button("term-clear", ButtonLook::Ghost, theme)
                                        .h(px(22.))
                                        .px_2()
                                        .text_size(px(11.))
                                        .child("Clear")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.terminal.lines.clear();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    icon_button("term-close", "cancel-01", false, true)
                                        .size(px(22.))
                                        .aria_label("Close terminal drawer")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.terminal.open = false;
                                            this.terminal.focused = false;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("terminal-output")
                        .track_scroll(&self.terminal.scroll)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .py_2()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .font_family("monospace")
                        .text_size(px(12.))
                        .text_color(theme.text_primary)
                        .when(self.terminal.lines.is_empty(), |col| {
                            col.child(
                                div()
                                    .text_color(theme.text_muted)
                                    .child("Type a command and press Enter. F4 toggles this drawer."),
                            )
                        })
                        .children(self.terminal.lines.iter().map(|line| {
                            div()
                                .text_color(if line.starts_with("[exit ") {
                                    gpui::rgb(0xff453a).into()
                                } else {
                                    theme.text_primary
                                })
                                .child(line.clone())
                        })),
                )
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .px_3()
                        .border_t_1()
                        .border_color(if self.terminal.focused {
                            theme.accent
                        } else {
                            theme.surface_border
                        })
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_family("monospace")
                        .child(div().text_size(px(12.)).text_color(theme.accent).child("$"))
                        .child(
                            div().flex_1().min_w_0().child(
                                self.terminal
                                    .input
                                    .render_contents("Run shell command…", 12., theme),
                            ),
                        ),
                )
                .with_animation(
                    ("terminal-drawer-enter", epoch),
                    crate::ui::spring::SPRING_SILKY.into_animation(280),
                    |drawer, progress| {
                        drawer
                            .h(px((210. * progress).clamp(1., 224.)))
                            .opacity(progress.clamp(0., 1.))
                    },
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::strip_ansi;

    #[test]
    fn strips_ansi_color_codes() {
        assert_eq!(strip_ansi("\x1b[32mok\x1b[0m\r"), "ok");
    }
}
