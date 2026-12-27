use base64::{engine::general_purpose::STANDARD, Engine};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
#[cfg(windows)]
use repowing_core::process_job::ProcessJob;
use repowing_core::{
    git,
    model::{AppError, AppResult, TerminalReferences},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
};

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TerminalEvent {
    Data { data: Vec<u8> },
    Ready { cwd: String },
    Busy,
    Exit { code: u32 },
    Error { message: String },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub shell: String,
}

struct Session {
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    cwd: Mutex<PathBuf>,
    closing: AtomicBool,
    #[cfg(windows)]
    job: ProcessJob,
}

impl Session {
    fn stop(&self) {
        if self.closing.swap(true, Ordering::SeqCst) {
            return;
        }
        #[cfg(windows)]
        self.job.terminate();
        #[cfg(target_os = "macos")]
        if let Some(group) = self
            .master
            .lock()
            .ok()
            .and_then(|m| m.as_ref()?.process_group_leader())
            .filter(|group| *group > 1)
        {
            // SAFETY: only signal the foreground group of our own PTY.
            // Interactive shells run foreground jobs in a separate process group.
            unsafe {
                libc::killpg(group, libc::SIGHUP);
            }
        }
        if let Ok(mut killer) = self.killer.lock() {
            let _ = killer.kill();
        }
        if let Ok(mut writer) = self.writer.lock() {
            writer.take();
        }
        if let Ok(mut master) = self.master.lock() {
            master.take();
        }
    }
}

#[derive(Clone, Default)]
pub struct TerminalState {
    sessions: Arc<Mutex<HashMap<String, Arc<Session>>>>,
}

pub fn terminal_error(error: impl std::fmt::Display) -> AppError {
    AppError::new("命令行操作失败", error.to_string())
}

impl TerminalState {
    fn session(&self, id: &str) -> AppResult<Arc<Session>> {
        self.sessions
            .lock()
            .map_err(terminal_error)?
            .get(id)
            .cloned()
            .ok_or_else(|| AppError::new("命令行会话已关闭", "请重新打开命令行"))
    }
    pub fn close(&self, id: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            if let Some(session) = sessions.remove(id) {
                session.stop();
            }
        }
    }
    pub fn shutdown(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            for (_, session) in sessions.drain() {
                session.stop();
            }
        }
    }
    pub fn write(&self, id: &str, data: &str) -> AppResult<()> {
        let session = self.session(id)?;
        let mut writer = session.writer.lock().map_err(terminal_error)?;
        let writer = writer
            .as_mut()
            .ok_or_else(|| terminal_error("会话已关闭"))?;
        writer.write_all(data.as_bytes()).map_err(terminal_error)?;
        writer.flush().map_err(terminal_error)
    }
    pub fn start(
        &self,
        path: &str,
        id: &str,
        columns: u16,
        rows: u16,
        send: Arc<dyn Fn(TerminalEvent) -> bool + Send + Sync>,
    ) -> AppResult<TerminalInfo> {
        if id.is_empty()
            || id.len() > 80
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(AppError::new("命令行会话标识无效", ""));
        }
        let root = git::root(path)?;
        let pair = native_pty_system()
            .openpty(pty_size(columns, rows))
            .map_err(terminal_error)?;
        let (command, shell) = shell_command(&root, id);
        let mut reader = pair.master.try_clone_reader().map_err(terminal_error)?;
        let writer = pair.master.take_writer().map_err(terminal_error)?;
        let mut child = pair.slave.spawn_command(command).map_err(terminal_error)?;
        drop(pair.slave);
        #[cfg(windows)]
        let job = match child
            .as_raw_handle()
            .ok_or_else(|| terminal_error("无法绑定命令行进程"))
            .and_then(|process| {
                // SAFETY: portable-pty owns the live process handle until child
                // is dropped. Job assignment borrows it only for this call.
                let handle = unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(process) };
                ProcessJob::new(handle).map_err(terminal_error)
            }) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let session = Arc::new(Session {
            master: Mutex::new(Some(pair.master)),
            writer: Mutex::new(Some(writer)),
            killer: Mutex::new(child.clone_killer()),
            cwd: Mutex::new(root),
            closing: AtomicBool::new(false),
            #[cfg(windows)]
            job,
        });
        {
            let mut sessions = self.sessions.lock().map_err(terminal_error)?;
            if sessions.contains_key(id) {
                session.stop();
                return Err(AppError::new("命令行会话已存在", id));
            }
            sessions.insert(id.to_owned(), session.clone());
        }
        let state = self.clone();
        let id = id.to_owned();
        let reading_session = session.clone();
        let reading_send = send.clone();
        let reading_id = id.clone();
        let reading_state = state.clone();
        let reading = thread::spawn(move || {
            let session = reading_session;
            let send = reading_send;
            let mut markers = ShellMarkers::new(&reading_id);
            let mut buffer = [0u8; 8192];
            let mut connected = true;
            loop {
                let count = match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Err(error) => {
                        if !session.closing.load(Ordering::SeqCst)
                            && error.kind() != std::io::ErrorKind::BrokenPipe
                        {
                            send(TerminalEvent::Error {
                                message: error.to_string(),
                            });
                        }
                        break;
                    }
                    Ok(count) => count,
                };
                for event in markers.feed(&buffer[..count]) {
                    if let TerminalEvent::Ready { cwd } = &event {
                        if let Ok(mut current) = session.cwd.lock() {
                            *current = PathBuf::from(cwd);
                        }
                    }
                    if connected && !send(event) {
                        connected = false;
                        let state = reading_state.clone();
                        let id = reading_id.clone();
                        thread::spawn(move || state.close(&id));
                    }
                }
            }
            if !markers.pending.is_empty() {
                send(TerminalEvent::Data {
                    data: markers.pending,
                });
            }
            if !session.closing.load(Ordering::SeqCst) {
                thread::spawn(move || reading_state.close(&reading_id));
            }
        });
        thread::spawn(move || {
            let code = child.wait().map(|status| status.exit_code()).unwrap_or(1);
            session.stop();
            let _ = reading.join();
            if let Ok(mut sessions) = state.sessions.lock() {
                sessions.remove(&id);
            }
            send(TerminalEvent::Exit { code });
        });
        Ok(TerminalInfo { shell })
    }
}

fn pty_size(columns: u16, rows: u16) -> PtySize {
    PtySize {
        cols: columns.clamp(10, 500),
        rows: rows.clamp(2, 200),
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[cfg(target_os = "macos")]
fn mac_shell_path() -> Option<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    // Both candidates live on the sealed system volume.
    static SHELL: std::sync::OnceLock<Option<&str>> = std::sync::OnceLock::new();
    *SHELL.get_or_init(|| {
        ["/bin/zsh", "/bin/bash"].into_iter().find(|path| {
            std::fs::metadata(path)
                .is_ok_and(|f| f.is_file() && f.permissions().mode() & 0o111 != 0)
        })
    })
}

pub fn shell_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        mac_shell_path().is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn shell_name() -> &'static str {
    #[cfg(windows)]
    {
        "PowerShell"
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        if mac_shell_path() == Some("/bin/zsh") {
            return "Zsh";
        }
        "Bash"
    }
}

#[cfg(target_os = "macos")]
fn mac_shell(root: &Path, id: &str, zsh: bool) -> (CommandBuilder, String) {
    let shell = if zsh { "/bin/zsh" } else { "/bin/bash" };
    let mut command = CommandBuilder::new(shell);
    command.cwd(root);
    command.env("TERM", "xterm-256color");
    command.env("PS2", "... ");
    command.env("HISTFILE", "/dev/null");
    // Encode the working directory inside the child. Never interpolate a
    // repository name into a shell command or execute the user's rc files.
    let marker = format!(
        r#"printf '\033]777;repowing;{id};ready;%s\007' "$(printf %s "$PWD" | /usr/bin/base64 | /usr/bin/tr -d '\n')""#
    );
    if zsh {
        command.args([
            "-dfi",
            "-o",
            "PROMPT_SUBST",
            "+o",
            "ZLE",
            "+o",
            "BANG_HIST",
            "+o",
            "PROMPT_SP",
        ]);
        command.env("PS1", format!("%{{$({marker})%}}> "));
    } else {
        command.args(["--noprofile", "--norc", "-i"]);
        command.env("PS1", "> ");
        command.env("PROMPT_COMMAND", marker);
    }
    if let Some(path) = std::env::var_os("PATH") {
        let mut paths: Vec<_> = std::env::split_paths(&path).collect();
        for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
            let dir = PathBuf::from(dir);
            if dir.is_dir() && !paths.contains(&dir) {
                paths.push(dir);
            }
        }
        if let Ok(path) = std::env::join_paths(paths) {
            command.env("PATH", path);
        }
    }
    (command, shell.into())
}

fn shell_command(root: &std::path::Path, id: &str) -> (CommandBuilder, String) {
    #[cfg(windows)]
    {
        // This setup lives only in the child process; no profile or user configuration is edited.
        let script = format!(
            r#"
$global:__repowingMarker = [string][char]27 + ']777;repowing;{id};'
$global:__repowingEnd = [string][char]7
$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
Import-Module PSReadLine -ErrorAction SilentlyContinue
if (Get-Command Set-PSReadLineOption -ErrorAction SilentlyContinue) {{
  Set-PSReadLineOption -HistorySaveStyle SaveNothing
  try {{ Set-PSReadLineOption -PredictionSource None -ErrorAction Stop }} catch {{}}
  Set-PSReadLineKeyHandler -Key Tab -Function MenuComplete
}}
function global:prompt {{
  $p = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($pwd.ProviderPath))
  [Console]::Write($global:__repowingMarker + 'ready;' + $p + $global:__repowingEnd)
  '> '
}}
if (Get-Module PSReadLine) {{
  function global:PSConsoleHostReadLine {{
    $line = [Microsoft.PowerShell.PSConsoleReadLine]::ReadLine($Host.Runspace, $ExecutionContext)
    [Console]::Write($global:__repowingMarker + 'busy' + $global:__repowingEnd)
    $line
  }}
}}
Clear-Host
"#
        );
        let encoded = STANDARD.encode(
            script
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        // Windows PowerShell is shipped with Windows and does not require an extra shell install.
        let mut command = CommandBuilder::new("powershell.exe");
        command.args(["-NoLogo", "-NoExit", "-EncodedCommand", &encoded]);
        command.cwd(git::display_path(root));
        command.env("TERM", "xterm-256color");
        (command, "Windows PowerShell".to_owned())
    }
    #[cfg(target_os = "macos")]
    {
        mac_shell(root, id, shell_name() == "Zsh")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let shell = "/bin/bash".to_owned();
        let mut command = CommandBuilder::new(&shell);
        command.args(["--noprofile", "--norc", "-i"]);
        command.cwd(root);
        command.env("TERM", "xterm-256color");
        command.env("PS1", "> ");
        command.env("PS2", "... ");
        // Use a controlled interactive Bash so profile code cannot replace prompt integration.
        command.env("PROMPT_COMMAND", format!("printf '\\033]777;repowing;{id};ready;%s\\007' \"$(printf %s \"$PWD\" | base64 | tr -d '\\n')\""));
        (command, shell)
    }
}

struct ShellMarkers {
    prefix: Vec<u8>,
    pending: Vec<u8>,
}
impl ShellMarkers {
    fn new(id: &str) -> Self {
        Self {
            prefix: format!("\x1b]777;repowing;{id};").into_bytes(),
            pending: Vec::new(),
        }
    }
    fn feed(&mut self, bytes: &[u8]) -> Vec<TerminalEvent> {
        self.pending.extend_from_slice(bytes);
        let mut result = Vec::new();
        loop {
            if let Some(start) = self
                .pending
                .windows(self.prefix.len())
                .position(|part| part == self.prefix)
            {
                if start > 0 {
                    result.push(TerminalEvent::Data {
                        data: self.pending.drain(..start).collect(),
                    });
                }
                let end = self.pending.iter().position(|byte| *byte == 7);
                if let Some(end) = end {
                    let payload = String::from_utf8_lossy(&self.pending[self.prefix.len()..end]);
                    if payload == "busy" {
                        result.push(TerminalEvent::Busy);
                    } else if let Some(encoded) = payload.strip_prefix("ready;") {
                        if let Ok(bytes) = STANDARD.decode(encoded) {
                            if let Ok(cwd) = String::from_utf8(bytes) {
                                result.push(TerminalEvent::Ready { cwd });
                            }
                        }
                    }
                    self.pending.drain(..=end);
                } else if self.pending.len() > 32768 {
                    result.push(TerminalEvent::Data {
                        data: self.pending.drain(..1).collect(),
                    });
                } else {
                    break;
                }
            } else {
                let keep = (1..self.prefix.len())
                    .rev()
                    .find(|length| self.pending.ends_with(&self.prefix[..*length]))
                    .unwrap_or(0);
                let count = self.pending.len() - keep;
                if count > 0 {
                    result.push(TerminalEvent::Data {
                        data: self.pending.drain(..count).collect(),
                    });
                }
                break;
            }
        }
        result
    }
}

impl TerminalState {
    pub fn cwd(&self, id: &str) -> AppResult<PathBuf> {
        Ok(self
            .session(id)?
            .cwd
            .lock()
            .map_err(terminal_error)?
            .clone())
    }
    pub fn resize(&self, id: &str, columns: u16, rows: u16) -> AppResult<()> {
        self.session(id)?
            .master
            .lock()
            .map_err(terminal_error)?
            .as_ref()
            .ok_or_else(|| terminal_error("会话已关闭"))?
            .resize(pty_size(columns, rows))
            .map_err(terminal_error)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathCompletion {
    pub name: String,
    pub directory: bool,
}

pub fn path_candidates(cwd: &Path, prefix: &str) -> AppResult<Vec<PathCompletion>> {
    #[cfg(target_os = "macos")]
    let normalized = prefix.to_owned();
    #[cfg(not(target_os = "macos"))]
    let normalized = prefix.replace('\\', "/");
    let (parent, needle) = normalized
        .rfind('/')
        .map(|index| normalized.split_at(index + 1))
        .unwrap_or(("", &normalized));
    let directory = cwd.join(parent);
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(directory)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".git" || !name.to_lowercase().starts_with(&needle.to_lowercase()) {
            continue;
        }
        let directory = entry.file_type()?.is_dir();
        let suffix = if directory { "/" } else { "" };
        entries.push(PathCompletion {
            name: if parent.is_empty() {
                format!("{name}{suffix}")
            } else {
                format!("{parent}{name}{suffix}")
            },
            directory,
        });
    }
    entries.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

#[derive(Serialize)]
pub struct ScriptCompletion {
    pub name: String,
    pub command: String,
}

#[derive(Serialize)]
pub struct TerminalCompletionContext {
    #[serde(flatten)]
    pub references: TerminalReferences,
    pub scripts: Vec<ScriptCompletion>,
    pub warnings: Vec<String>,
}

pub fn package_scripts(cwd: &Path) -> AppResult<Vec<ScriptCompletion>> {
    for directory in cwd.ancestors() {
        let file = match std::fs::File::open(directory.join("package.json")) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(terminal_error(error)),
        };
        let mut text = String::new();
        file.take(1024 * 1024 + 1).read_to_string(&mut text)?;
        if text.len() > 1024 * 1024 {
            return Err(terminal_error("package.json 超过 1 MiB"));
        }
        let value: serde_json::Value =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(terminal_error)?;
        let mut scripts = Vec::new();
        if let Some(entries) = value.get("scripts").and_then(|value| value.as_object()) {
            for (name, command) in entries {
                if let Some(command) = command.as_str() {
                    scripts.push(ScriptCompletion {
                        name: name.clone(),
                        command: command.to_owned(),
                    });
                }
            }
        }
        return Ok(scripts);
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests;
