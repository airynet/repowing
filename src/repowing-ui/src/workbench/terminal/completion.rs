mod commands;
mod target;

use super::*;
use std::{collections::HashSet, path::Path, time::Duration};
use target::{Target, quote};

struct Suggestion {
    replacement: String,
    description: String,
    range: std::ops::Range<usize>,
    caret: usize,
}

#[derive(Default)]
pub(super) struct Completion {
    line: String,
    caret: usize,
    items: Vec<Suggestion>,
    selected: usize,
    warning: Option<&'static str>,
    task: Option<Task<()>>,
}

impl Completion {
    pub(super) fn pending(&self) -> bool {
        self.task.is_some() || !self.items.is_empty() || self.warning.is_some()
    }

    fn current(&self, input: &InputState) -> bool {
        !self.items.is_empty()
            && !input.is_composing()
            && input.selected_range() == (self.caret..self.caret)
            && input.value().as_str() == self.line
    }
}

fn suggestions(
    backend: &BackendState,
    cwd: &str,
    line: &str,
    caret: usize,
    history: &[String],
) -> (Vec<Suggestion>, Option<&'static str>) {
    let t = Target::new(line, caret);
    let mut warning = None;
    let prefix = t.prefix.to_lowercase().replace('\\', "/");
    let mut items = vec![];
    let mut seen = HashSet::new();
    if !line.trim().is_empty() && line.len() == caret {
        let lower = line.to_lowercase();
        for value in history
            .iter()
            .rev()
            .filter(|v| *v != line && v.to_lowercase().starts_with(&lower))
        {
            if let Some(suffix) = value.get(t.range.start..) {
                seen.insert(suffix.trim_end().to_owned());
            }
            items.push(Suggestion {
                replacement: value.clone(),
                description: "本次会话历史".into(),
                range: 0..caret,
                caret: value.len(),
            });
        }
    }
    let mut add = |name: &str, description: &str, literal: bool, directory: bool| {
        if items.len() >= 500
            || name.chars().any(|c| c.is_control() || "‘’“”".contains(c))
            || !name.to_lowercase().replace('\\', "/").starts_with(&prefix)
        {
            return;
        }
        let mut replacement = if literal {
            quote(name)
        } else {
            name.to_owned()
        };
        if !directory
            && !replacement.ends_with('=')
            && !line[t.range.end..].starts_with(char::is_whitespace)
        {
            replacement.push(' ');
        }
        if replacement == line[t.range.clone()] || !seen.insert(replacement.trim_end().to_owned()) {
            return;
        }
        let caret = t.range.start + replacement.len()
            - usize::from(directory && replacement.ends_with('\''));
        items.push(Suggestion {
            replacement,
            description: description.chars().take(120).collect(),
            range: t.range.clone(),
            caret,
        });
    };
    let words = &t.words;
    let cmd = words.first().map(|s| s.to_lowercase()).unwrap_or_default();
    #[cfg(target_os = "macos")]
    let cmd = cmd.as_str();
    #[cfg(not(target_os = "macos"))]
    let cmd = match cmd.as_str() {
        "cd" => "set-location",
        "dir" | "ls" => "get-childitem",
        "cat" => "get-content",
        other => other,
    };
    let sub = words.get(1).map_or("", String::as_str);
    let last = words.last().map_or("", String::as_str);
    let path_only = words.iter().any(|s| s == "--");
    let reference = matches!(last, "--source" | "-s" | "--onto" | "--set-upstream-to");
    if matches!(
        last,
        "-m" | "--message"
            | "--author"
            | "--since"
            | "--depth"
            | "-b"
            | "-c"
            | "--create"
            | "--initial-branch"
            | "-Filter"
            | "-Pattern"
            | "-Encoding"
            | "-TotalCount"
            | "-Tail"
            | "-PathType"
    ) {
        return (items, None);
    }
    if !path_only && !reference {
        let context = match cmd {
            "git" if words.len() == 1 && prefix.starts_with('-') => "git global".into(),
            "git" if words.len() == 1 => "git".into(),
            "git"
                if matches!(sub, "stash" | "remote" | "worktree")
                    && words.get(2).is_some_and(|arg| !arg.starts_with('-')) =>
            {
                format!("git {sub} {}", words[2])
            }
            "git" => format!("git {sub}"),
            "npm" | "dotnet" if words.len() > 1 => format!("{cmd} options"),
            _ => cmd.to_owned(),
        };
        for &(name, desc) in commands::definitions(&context) {
            add(name, desc, false, false);
        }
    }
    if cmd == "git" && !path_only && words.len() >= 2 {
        let sync = matches!(sub, "fetch" | "push" | "pull");
        let has_remote = words[2..].iter().any(|arg| !arg.starts_with('-'));
        let remotes = sync && !has_remote
            || sub == "remote"
                && words.len() == 3
                && matches!(last, "remove" | "rename" | "set-url" | "show");
        let refs = reference
            || sync && has_remote
            || matches!(
                sub,
                "switch"
                    | "checkout"
                    | "branch"
                    | "merge"
                    | "rebase"
                    | "reset"
                    | "revert"
                    | "cherry-pick"
                    | "show"
                    | "log"
                    | "tag"
                    | "diff"
            );
        if (refs || remotes)
            && let Ok(data) = backend
                .with_repository(cwd, git::terminal_references)
                .inspect_err(|_| warning = Some("无法读取 Git 引用，分支、标签或远程库补全不可用"))
        {
            if remotes {
                for remote in data.remotes {
                    add(&remote, "远程仓库", true, false);
                }
            }
            if refs {
                let tracking =
                    matches!(sub, "switch" | "checkout") && words.iter().any(|s| s == "--track");
                let local = sub == "switch" && !tracking && !words.iter().any(|s| s == "--detach");
                for branch in data.branches {
                    if local && branch.remote || tracking && !branch.remote {
                        continue;
                    }
                    add(
                        &branch.name,
                        if branch.remote {
                            "远程跟踪分支"
                        } else if branch.current {
                            "当前分支"
                        } else {
                            "本地分支"
                        },
                        true,
                        false,
                    );
                }
                if !local && !tracking {
                    for tag in data.tags {
                        add(&tag, "Git 标签", true, false);
                    }
                    add("HEAD", "当前提交", false, false);
                }
            }
        }
    }
    if cmd == "npm"
        && sub == "run"
        && words.len() == 2
        && let Ok(scripts) = repowing_terminal::package_scripts(Path::new(cwd))
            .inspect_err(|_| warning = Some("无法读取 package.json，请检查文件格式和访问权限"))
    {
        for script in scripts {
            add(&script.name, &script.command, true, false);
        }
    }
    let git_dir = cmd == "git" && sub == "-C" && words.len() == 2;
    let dirs =
        cmd == if cfg!(target_os = "macos") {
            "cd"
        } else {
            "set-location"
        } || git_dir
            || cmd == "npm" && last == "--prefix";
    let shell_path = if cfg!(target_os = "macos") {
        matches!(cmd, "ls" | "cat" | "open" | "find" | "grep")
    } else {
        matches!(
            cmd,
            "get-childitem" | "get-content" | "test-path" | "select-string"
        )
    };
    let paths = dirs
        || shell_path
        || cmd == "git"
            && (path_only || matches!(sub, "add" | "restore" | "diff" | "status" | "clean"));
    if paths
        && !reference
        && !prefix.starts_with('-')
        && !prefix.starts_with("//")
        && let Ok(entries) = repowing_terminal::path_candidates(Path::new(cwd), &t.prefix)
            .inspect_err(|_| warning = Some("无法读取目录，请检查路径和访问权限"))
    {
        for entry in entries {
            if dirs && !entry.directory {
                continue;
            }
            add(
                &entry.name,
                if entry.directory { "目录" } else { "文件" },
                true,
                entry.directory,
            );
        }
    }
    (items, warning)
}

impl Console {
    pub(super) fn complete(&mut self, force: bool, cx: &mut Context<Self>) {
        self.completion = Completion::default();
        cx.notify();
        let input = self.input.read(cx);
        let selection = input.selected_range();
        if self.phase != Phase::Ready || !selection.is_empty() || input.is_composing() {
            return;
        }
        let line = input.value().to_string();
        if line.trim().is_empty() && !force {
            return;
        }
        let caret = selection.start;
        let backend = self.backend.clone();
        let cwd = self.cwd.clone();
        let history = self.history.clone();
        let executor = cx.background_executor().clone();
        let work = cx.background_executor().spawn(async move {
            if !force {
                executor.timer(Duration::from_millis(120)).await;
            }
            let items = suggestions(&backend, &cwd, &line, caret, &history);
            (line, items)
        });
        self.completion.task = Some(cx.spawn(async move |this, cx| {
            let (line, (items, warning)) = work.await;
            let _ = this.update(cx, |s, cx| {
                s.completion.task = None;
                let input = s.input.read(cx);
                if s.phase == Phase::Ready
                    && input.value().as_str() == line
                    && input.selected_range() == (caret..caret)
                    && !input.is_composing()
                {
                    s.completion.line = line;
                    s.completion.caret = caret;
                    s.completion.items = items;
                    s.completion.warning = warning;
                    cx.notify();
                }
            });
        }));
    }

    fn accept(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let mut state = std::mem::take(&mut self.completion);
        let Some(choice) = state.items.get(index) else {
            return;
        };
        state
            .line
            .replace_range(choice.range.clone(), &choice.replacement);
        self.recalled = None;
        self.input.update(cx, |input, cx| {
            input.set_value(state.line, w, cx);
            input.set_selected_range(choice.caret..choice.caret, cx);
            input.focus(w, cx);
        });
        cx.notify();
    }

    pub(super) fn warning(&self, cx: &App) -> Option<&'static str> {
        let state = &self.completion;
        let warning = state.warning?;
        let input = self.input.read(cx);
        (!input.is_composing()
            && input.selected_range() == (state.caret..state.caret)
            && input.value().as_str() == state.line)
            .then_some(warning)
    }

    pub(super) fn prediction(&self, cx: &App) -> Option<&str> {
        let state = &self.completion;
        if self.phase != Phase::Ready
            || state.line.is_empty()
            || state.caret != state.line.len()
            || !state.current(self.input.read(cx))
        {
            return None;
        }
        let choice = &state.items[state.selected];
        choice
            .replacement
            .strip_prefix(&state.line[choice.range.clone()])
    }

    pub(super) fn prediction_view(&self, w: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
        let suffix = self.prediction(cx)?;
        if suffix.trim().is_empty() || !self.input.read(cx).focus_handle(cx).is_focused(w) {
            return None;
        }
        let text = SharedString::from(suffix.to_owned());
        let input = self.input.clone();
        // Paint against this frame's caret, so CJK widths, resizing and horizontal
        // scrolling use the same geometry as the editable text.
        Some(
            div()
                .id("terminal-prediction")
                .test_support()
                .absolute()
                .inset_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, w, cx| {
                            let Some(caret) = input.read(cx).prepaint_caret_geometry() else {
                                return;
                            };
                            let bounds = caret.input_bounds();
                            let style = w.text_style();
                            let line = w.text_system().shape_line(
                                text.clone(),
                                style.font_size.to_pixels(w.rem_size()),
                                &[style.to_run(text.len())],
                                None,
                            );
                            let origin = point(
                                caret.cursor_bounds().right(),
                                bounds.center().y - caret.line_height() / 2.,
                            );
                            w.with_content_mask(Some(ContentMask { bounds }), |w| {
                                let _ = line.paint(
                                    origin,
                                    caret.line_height(),
                                    TextAlign::Left,
                                    None,
                                    w,
                                    cx,
                                );
                            });
                        },
                    )
                    .size_full(),
                ),
        )
    }

    pub(super) fn completion_key(
        &mut self,
        action: Shortcut,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Shortcut::*;
        let state = &mut self.completion;
        let count = state.items.len();
        let index = state.selected;
        let current = state.current(self.input.read(cx));
        match action {
            TerminalDismiss => self.completion = Completion::default(),
            TerminalSuggestions => self.complete(true, cx),
            TerminalAccept if !current => self.complete(true, cx),
            TerminalAccept | TerminalAcceptPrediction => self.accept(index, w, cx),
            TerminalPrevious | TerminalNext if !current => {
                self.recall(action == TerminalPrevious, w, cx)
            }
            TerminalPrevious => state.selected = (index + count - 1) % count,
            TerminalNext => state.selected = (index + 1) % count,
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn choices(&self, w: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let state = &self.completion;
        let input = self.input.read(cx);
        if !state.current(input) || !input.focus_handle(cx).is_focused(w) {
            return None;
        }
        let start = state
            .selected
            .saturating_sub(1)
            .min(state.items.len().saturating_sub(3));
        Some(
            v_flex()
                .absolute()
                .left(px(8.))
                .right(px(8.))
                .bottom(px(35.))
                .border_1()
                .rounded(ui::RADIUS)
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .shadow(ui::floating_shadow())
                .text_size(px(12.))
                .children(
                    state
                        .items
                        .iter()
                        .enumerate()
                        .skip(start)
                        .take(3)
                        .map(|(i, item)| {
                            ui::row(h_flex().id(("terminal-choice", i)), i == state.selected, cx)
                                .test_support()
                                .h(px(22.))
                                .w_full()
                                .gap_2()
                                .px_2()
                                .cursor_pointer()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .child(item.replacement.clone()),
                                )
                                .child(
                                    div()
                                        .max_w(relative(0.46))
                                        .text_ellipsis()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(item.description.clone()),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, w, cx| {
                                        w.prevent_default();
                                        s.accept(i, w, cx);
                                        cx.stop_propagation();
                                    }),
                                )
                        }),
                ),
        )
    }
}
