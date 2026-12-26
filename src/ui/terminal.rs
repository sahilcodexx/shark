//! Docked command drawer (`F4`) synced to the active folder, with no extra crates.
use super::*;
use crate::ui::text_field::TextField;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;

const MAX_LINES: usize = 500;
const MAX_LINE_CHARS: usize = 4000;
const MAX_LINE_BYTES: usize = MAX_LINE_CHARS * 4;

struct RunningProcess {
    pid: i32,
    active: Arc<AtomicBool>,
}

pub(super) struct TerminalDrawer {
    pub open: bool,
    pub focused: bool,
    pub cwd: PathBuf,
    epoch: usize,
    lines: Vec<String>,
    input: TextField,
    history: Vec<String>,
    history_idx: Option<usize>,
    running: Option<RunningProcess>,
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
            running: None,
            scroll: gpui::ScrollHandle::new(),
        }
    }
}

impl TerminalDrawer {
    fn is_running(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|proc| proc.active.load(Ordering::Acquire))
    }

    fn stop(&mut self) -> bool {
        if let Some(proc) = self.running.take()
            && proc.active.swap(false, Ordering::AcqRel)
        {
            unsafe {
                libc::kill(-proc.pid, libc::SIGTERM);
            }
            return true;
        }
        false
    }
}

impl Drop for TerminalDrawer {
    fn drop(&mut self) {
        self.stop();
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

fn sanitize_terminal_line(line: &str) -> String {
    let mut cleaned = strip_ansi(line);
    if let Some((idx, _)) = cleaned.char_indices().nth(MAX_LINE_CHARS) {
        cleaned.truncate(idx);
        cleaned.push('…');
    }
    cleaned
}

fn bounded_terminal_line(bytes: &[u8], truncated: bool) -> String {
    let mut line = sanitize_terminal_line(&String::from_utf8_lossy(bytes));
    if truncated {
        if let Some((index, _)) = line.char_indices().nth(MAX_LINE_CHARS - 1) {
            line.truncate(index);
        }
        line.push('…');
    }
    line
}

fn forward_terminal_lines<R: BufRead>(
    mut reader: R,
    mut send_line: impl FnMut(String),
) -> std::io::Result<()> {
    let mut bytes = Vec::with_capacity(MAX_LINE_BYTES);
    let mut truncated = false;
    loop {
        let (consumed, has_newline, eof) = {
            let available = reader.fill_buf()?;
            if available.is_empty() {
                (0, false, true)
            } else {
                let newline = available.iter().position(|byte| *byte == b'\n');
                let content_len = newline.unwrap_or(available.len());
                let consumed = newline.map_or(content_len, |index| index + 1);
                let retained = content_len.min(MAX_LINE_BYTES - bytes.len());
                bytes.extend_from_slice(&available[..retained]);
                truncated |= retained < content_len;
                (consumed, newline.is_some(), false)
            }
        };

        if eof {
            if !bytes.is_empty() || truncated {
                send_line(bounded_terminal_line(&bytes, truncated));
            }
            return Ok(());
        }

        reader.consume(consumed);
        if has_newline {
            send_line(bounded_terminal_line(&bytes, truncated));
            bytes.clear();
            truncated = false;
        }
    }
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn resolve_cd_target(cwd: &Path, home: &Path, raw_arg: &str) -> PathBuf {
    let arg = strip_matching_quotes(raw_arg.trim());
    if arg.is_empty() || arg == "~" {
        home.to_path_buf()
    } else if let Some(rest) = arg.strip_prefix("~/") {
        home.join(rest)
    } else {
        let p = PathBuf::from(arg);
        if p.is_absolute() { p } else { cwd.join(p) }
    }
}

fn spawn_terminal_process(
    cmd: &str,
    cwd: &Path,
    tx: async_channel::Sender<Option<String>>,
) -> std::io::Result<RunningProcess> {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(cmd)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    let mut child = command.spawn()?;
    let pid = child.id() as i32;
    let active = Arc::new(AtomicBool::new(true));

    let out_handle: Option<JoinHandle<()>> = child.stdout.take().map(|stdout| {
        let tx_out = tx.clone();
        std::thread::spawn(move || {
            let _ = forward_terminal_lines(BufReader::new(stdout), |line| {
                let _ = tx_out.send_blocking(Some(line));
            });
        })
    });
    let err_handle: Option<JoinHandle<()>> = child.stderr.take().map(|stderr| {
        let tx_err = tx.clone();
        std::thread::spawn(move || {
            let _ = forward_terminal_lines(BufReader::new(stderr), |line| {
                let _ = tx_err.send_blocking(Some(line));
            });
        })
    });

    let wait_active = Arc::clone(&active);
    std::thread::spawn(move || {
        let status = child.wait();
        wait_active.store(false, Ordering::Release);
        if let Some(handle) = out_handle {
            let _ = handle.join();
        }
        if let Some(handle) = err_handle {
            let _ = handle.join();
        }
        if let Ok(status) = status
            && !status.success()
            && let Some(code) = status.code()
        {
            let _ = tx.send_blocking(Some(format!("[exit {code}]")));
        }
        let _ = tx.send_blocking(None);
    });

    Ok(RunningProcess { pid, active })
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
        if self.terminal.stop() {
            self.push_terminal_line("^C".into());
            cx.notify();
        }
    }

    fn push_terminal_line(&mut self, line: String) {
        self.terminal.lines.push(sanitize_terminal_line(&line));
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
            let raw_arg = cmd.strip_prefix("cd").unwrap_or("");
            let arg = strip_matching_quotes(raw_arg.trim());
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
            let target = resolve_cd_target(&self.terminal.cwd, &home, raw_arg);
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

        if self.terminal.is_running() {
            self.push_terminal_line(
                "A command is already running. Press Ctrl+C or Stop first.".into(),
            );
            cx.notify();
            return;
        }

        let cwd = self.terminal.cwd.clone();
        let (tx, rx) = async_channel::unbounded::<Option<String>>();
        let proc = match spawn_terminal_process(&cmd, &cwd, tx) {
            Ok(proc) => proc,
            Err(err) => {
                self.push_terminal_line(format!("Failed to start shell: {err}"));
                cx.notify();
                return;
            }
        };
        let active = Arc::clone(&proc.active);
        self.terminal.running = Some(proc);

        cx.spawn(async move |view, cx| {
            while let Ok(msg) = rx.recv().await {
                let done = view
                    .update(cx, |this, cx| {
                        match msg {
                            Some(line) => this.push_terminal_line(line),
                            None => {
                                if this
                                    .terminal
                                    .running
                                    .as_ref()
                                    .is_some_and(|r| Arc::ptr_eq(&r.active, &active))
                                {
                                    this.terminal.running = None;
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

    pub(super) fn terminal_handle_key(
        &mut self,
        ev: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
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
        if modifiers.control && key == "c" && self.terminal.is_running() {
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
        let running = self.terminal.is_running();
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
                                        .child(format!(
                                            "Terminal · {}",
                                            self.terminal.cwd.display()
                                        )),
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
                                    icon_button("term-close", "cancel-01", false, true, theme)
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
                                div().text_color(theme.text_muted).child(
                                    "Type a command and press Enter. F4 toggles this drawer.",
                                ),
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
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.terminal.input.render_contents(
                                    "Run shell command…",
                                    12.,
                                    theme,
                                )),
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
    use super::{
        MAX_LINE_BYTES, MAX_LINE_CHARS, RunningProcess, TerminalDrawer, forward_terminal_lines,
        resolve_cd_target, sanitize_terminal_line, spawn_terminal_process, strip_ansi,
        strip_matching_quotes,
    };
    use std::path::Path;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn strips_ansi_color_codes() {
        assert_eq!(strip_ansi("\x1b[32mok\x1b[0m\r"), "ok");
    }

    #[test]
    fn cd_strips_matching_quotes_and_resolves_targets() {
        assert_eq!(strip_matching_quotes(r#""my dir""#), "my dir");
        assert_eq!(strip_matching_quotes("'my dir'"), "my dir");
        assert_eq!(strip_matching_quotes(r#""""#), "");
        assert_eq!(strip_matching_quotes("''"), "");
        assert_eq!(strip_matching_quotes(r#"""#), r#"""#);
        assert_eq!(strip_matching_quotes("'"), "'");
        assert_eq!(strip_matching_quotes(r#""unmatched"#), r#""unmatched"#);
        assert_eq!(strip_matching_quotes("unmatched'"), "unmatched'");

        let cwd = Path::new("/work");
        let home = Path::new("/home/tester");
        assert_eq!(resolve_cd_target(cwd, home, r#" "" "#), home);
        assert_eq!(resolve_cd_target(cwd, home, " '' "), home);
        assert_eq!(resolve_cd_target(cwd, home, r#" "~" "#), home);
        assert_eq!(
            resolve_cd_target(cwd, home, r#" "~/sub dir" "#),
            home.join("sub dir")
        );
        assert_eq!(
            resolve_cd_target(cwd, home, " '/abs/path with space' "),
            Path::new("/abs/path with space")
        );
        assert_eq!(
            resolve_cd_target(cwd, home, r#" "rel dir" "#),
            cwd.join("rel dir")
        );
    }

    #[test]
    fn sanitize_terminal_line_truncates_utf8_safely_after_ansi_strip() {
        let exact = format!("\x1b[32m{}\x1b[0m", "a".repeat(MAX_LINE_CHARS));
        let cleaned_exact = sanitize_terminal_line(&exact);
        assert_eq!(cleaned_exact.chars().count(), MAX_LINE_CHARS);
        assert!(!cleaned_exact.ends_with('…'));

        let over_ascii = "x".repeat(MAX_LINE_CHARS + 25);
        let cleaned_ascii = sanitize_terminal_line(&over_ascii);
        assert_eq!(cleaned_ascii.chars().count(), MAX_LINE_CHARS + 1);
        assert!(cleaned_ascii.ends_with('…'));

        let over_emoji = "🦀".repeat(MAX_LINE_CHARS + 10);
        let cleaned_emoji = sanitize_terminal_line(&over_emoji);
        assert_eq!(cleaned_emoji.chars().count(), MAX_LINE_CHARS + 1);
        assert!(cleaned_emoji.ends_with('…'));
        assert_eq!(
            cleaned_emoji
                .chars()
                .take(MAX_LINE_CHARS)
                .filter(|&c| c == '🦀')
                .count(),
            MAX_LINE_CHARS
        );
    }

    #[test]
    fn terminal_reader_bounds_unterminated_output_lines() {
        let mut input = vec![b'x'; MAX_LINE_BYTES * 3];
        input.extend_from_slice(b"\nnext\n");
        let mut lines = Vec::new();

        forward_terminal_lines(std::io::Cursor::new(input), |line| lines.push(line)).unwrap();

        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].chars().count(), MAX_LINE_CHARS);
        assert!(lines[0].ends_with('…'));
        assert_eq!(lines[1], "next");
    }

    #[test]
    fn stop_and_drop_skip_inactive_pid_and_stop_terminates_active_process() {
        // Inactive process: stop() must NOT signal (using sentinel pid -1 would fail/misbehave if signaled).
        let mut inactive = TerminalDrawer::default();
        inactive.running = Some(RunningProcess {
            pid: 999_999_999,
            active: Arc::new(AtomicBool::new(false)),
        });
        assert!(!inactive.is_running());
        assert!(!inactive.stop());
        assert!(inactive.running.is_none());

        // Active process: stop() clears active, stops child, and Drop on another drawer also cleans up.
        let cwd = std::env::current_dir().unwrap();
        let (tx, _rx) = async_channel::unbounded();
        let proc = spawn_terminal_process("sleep 30", &cwd, tx).unwrap();
        let active_flag = Arc::clone(&proc.active);
        let mut drawer = TerminalDrawer::default();
        drawer.running = Some(proc);
        assert!(drawer.is_running());
        assert!(drawer.stop());
        assert!(!drawer.is_running());
        assert!(!active_flag.load(Ordering::Acquire));
        // Second stop / drop is a safe no-op.
        assert!(!drawer.stop());
    }

    #[test]
    fn fast_command_delivers_stdout_and_stderr_before_exit_and_none() {
        let cwd = std::env::current_dir().unwrap();
        for _ in 0..5 {
            let (tx, rx) = async_channel::unbounded();
            let proc = spawn_terminal_process(
                "printf 'out-line\\n'; printf 'err-line\\n' >&2; exit 7",
                &cwd,
                tx,
            )
            .unwrap();
            let active = Arc::clone(&proc.active);

            let mut received = Vec::new();
            while let Ok(Some(line)) = rx.recv_blocking() {
                received.push(line);
            }
            // Wait thread clears `active` before joining readers and sending `None`.
            assert!(!active.load(Ordering::Acquire));
            assert!(
                received.iter().any(|l| l == "out-line"),
                "missing stdout in {received:?}"
            );
            assert!(
                received.iter().any(|l| l == "err-line"),
                "missing stderr in {received:?}"
            );
            assert_eq!(received.last().map(String::as_str), Some("[exit 7]"));
        }
    }
}
