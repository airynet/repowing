use super::*;
use Shortcut::*;
use gpui_kit::component::{
    WindowExt,
    input::{Replace as EditorReplace, Search},
};

impl Workbench {
    // GPUI resolves editor actions before the ordinary key-down callbacks.
    // Block that resolution for our bindings only. The first capture listener
    // still receives the original KeyDownEvent, including its repeat flag.
    pub(super) fn bind_shortcuts(w: &Window, cx: &mut Context<Self>) -> Subscription {
        let owner = cx.weak_entity();
        let window = w.window_handle();
        cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle() != window
                || event.input_preference == InputPreference::CharacterInput
                || w.has_active_prompt()
                || w.has_active_dialog(cx)
            {
                return;
            }
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if owner.read(cx).popup.read(cx).is_open() {
                return;
            }
            let key = &event.keystroke;
            if key.key == "escape"
                && owner.read(cx).line_history.is_open()
                && !owner.read(cx).file_composing(cx)
            {
                owner.update(cx, |s, cx| s.dismiss_line_history(cx));
                cx.stop_propagation();
                return;
            }
            if key.modifiers == Modifiers::default()
                && matches!(key.key.as_str(), "home" | "end" | "up" | "down")
                && owner.read(cx).tabs.review().is_some()
                && owner.update(cx, |s, cx| {
                    let moved = s
                        .tabs
                        .review()
                        .is_some_and(|r| r.navigate_history_line(&key.key, w, cx));
                    if moved {
                        s.dismiss_line_history(cx);
                    }
                    moved
                })
            {
                cx.stop_propagation();
                return;
            }
            let action = owner.read(cx).shortcut_for(key, w, cx);
            // After a tab or dialog closes, the focused control may be gone.
            // In that case key-down won't reach the workbench's capture handler.
            if matches!(action, Some(Refresh | SaveFile))
                && w.focused(cx).is_none_or(|focus| !focus.is_rendered(w))
            {
                owner.update(cx, |s, cx| {
                    if action == Some(SaveFile) {
                        s.save_file(w, cx);
                    } else {
                        s.refresh(w, cx);
                    }
                });
                cx.stop_propagation();
                return;
            }
            let file = event
                .context_stack
                .iter()
                .any(|c| c.contains("RepowingFile"));
            if (file
                && key.modifiers == Modifiers::secondary_key(cx)
                && (key.key == "f" || (!cfg!(target_os = "macos") && key.key == "h")))
                || (cfg!(target_os = "macos")
                    && file
                    && key.modifiers.platform
                    && key.modifiers.shift
                    && key.key == "f")
                || action.is_some()
            {
                cx.stop_propagation();
            }
        })
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        [
            &self.search,
            &self.filter,
            &self.dir_filter,
            &self.tag_filter,
            &self.local_filter,
            &self.reflog_filter,
        ]
        .iter()
        .any(|i| i.read(cx).is_composing())
            || self
                .repo
                .as_ref()
                .is_some_and(|r| self.editor(r).read(cx).is_composing())
            || self
                .selected
                .as_ref()
                .is_some_and(|d| d.input.read(cx).is_composing())
            || self.file_composing(cx)
            || self
                .tabs
                .review()
                .and_then(|r| r.find.as_ref())
                .is_some_and(|f| f.read(cx).composing(cx))
    }

    fn shortcut_for(&self, key: &Keystroke, w: &Window, cx: &App) -> Option<Shortcut> {
        let action = self.prefs.shortcuts.resolve(key)?;
        if self.terminal_focused(w, cx) && action != OpenTerminal {
            return self.can_handle_terminal(action, w, cx).then_some(action);
        }
        if self.busy.is_some()
            || self.conflict.as_ref().is_some_and(|m| m.composing(cx))
            || self.refresh_required
            || self.composing(cx)
        {
            return None;
        }
        let available = match action {
            OpenRepository => true,
            QuickOpen | Refresh => self.repo.is_some(),
            OpenTerminal => self.repo.is_some() && repowing_terminal::shell_available(),
            Submit => self.can_commit_shortcut(w, cx),
            Find if self.tabs.review().is_some() => true,
            SaveFile => self.tabs.active_draft(),
            Find | Replace => w.context_stack().iter().any(|c| c.contains("RepowingFile")),
            PreviousDiff | NextDiff => self.can_jump(w, cx),
            SelectChanges => self.change_focus.is_focused(w),
            ChildCommit | ParentCommit => {
                self.history_focus.is_focused(w)
                    && self.selected.as_ref().is_some_and(|d| !d.is_stash())
            }
            _ => false,
        };
        available.then_some(action)
    }

    pub(super) fn workbench_shortcut(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.read(cx).is_open()
            || event.prefer_character_input
            || w.has_active_prompt()
            || w.has_active_dialog(cx)
        {
            return;
        }
        let Some(action) = self.shortcut_for(&event.keystroke, w, cx) else {
            return;
        };
        cx.stop_propagation();
        if event.is_held
            && !matches!(
                action,
                PreviousDiff | NextDiff | TerminalPrevious | TerminalNext
            )
        {
            return;
        }
        self.run_shortcut(action, w, cx);
    }

    pub(super) fn run_shortcut(
        &mut self,
        action: Shortcut,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            OpenRepository => self.choose(w, cx),
            QuickOpen => self.quick_open(w, cx),
            Refresh => self.refresh(w, cx),
            OpenTerminal => self.open_terminal(false, w, cx),
            Submit => self.commit(w, cx),
            SaveFile => self.save_file(w, cx),
            Find if self.tabs.search_draft(cx) => {}
            Find if self.tabs.live(cx).is_some()
                && w.context_stack().iter().any(|c| c.contains("RepowingFile")) =>
            {
                w.dispatch_action(Box::new(Search), cx)
            }
            Find if self.tabs.review().is_some() => self.open_diff_find(w, cx),
            Find => w.dispatch_action(Box::new(Search), cx),
            Replace => w.dispatch_action(Box::new(EditorReplace), cx),
            PreviousDiff | NextDiff => self.jump(action == NextDiff, cx),
            SelectChanges => self.select_all_changes(cx),
            ChildCommit | ParentCommit => {
                if let Some(detail) = &self.selected {
                    self.related(detail.commit.hash.clone(), action == ParentCommit, w, cx);
                }
            }
            _ => self.terminal_action(action, w, cx),
        }
    }
}
