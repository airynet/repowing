mod json;
mod syntax;
#[cfg(test)]
mod tests;

use super::*;
use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity, Rope, RopeExt};
use std::{ops::Range, time::Duration};
use syntax::{Format, LIMIT};

struct Problem {
    selection: Range<usize>,
    marker: Diagnostic,
}

struct Report {
    problems: Vec<Problem>,
    truncated: bool,
}

fn inspect(format: Format, text: &Rope) -> Option<Report> {
    let source = text.to_string();
    let issues = syntax::check(format, &source)?;
    let truncated = issues.len() > LIMIT;
    let problems = issues
        .into_iter()
        .take(LIMIT)
        .map(|issue| {
            let selection = issue.range;
            let offset = selection.start;
            let position = text.offset_to_position(offset);
            // The legacy status bar counts UTF-16 units. GPUI selections use UTF-8
            // bytes and inline markers use scalar columns. Keep the three separate.
            let line_start = text.line_start_offset(position.line as usize);
            let bom =
                usize::from(position.line == 0 && offset > 0 && source.starts_with('\u{feff}'));
            let column =
                text.offset_to_offset_utf16(offset) - text.offset_to_offset_utf16(line_start) + 1
                    - bom;
            let message = format!(
                "第 {} 行，第 {column} 列 · {}",
                position.line + 1,
                issue.message
            );
            // An empty EOF range has no glyph to underline. Mark the preceding
            // character, but keep navigation at the exact insertion point.
            let start = if selection.is_empty() && offset > line_start {
                text.offset_to_position(source.floor_char_boundary(offset - 1))
            } else {
                position
            };
            let marker = Diagnostic::new(start..text.offset_to_position(selection.end), message)
                .with_source(format.name())
                .with_severity(DiagnosticSeverity::Error);
            Problem { selection, marker }
        })
        .collect();
    Some(Report {
        problems,
        truncated,
    })
}

pub(super) struct Checks {
    editor: Entity<EditorState>,
    format: Format,
    task: Option<Task<()>>,
    report: Option<Report>,
    index: usize,
    expanded: bool,
    scroll: ScrollHandle,
}

impl Tab {
    fn checked_format(&self) -> Option<Format> {
        if self.inline.is_some() || !matches!(self.mode, Mode::Text) {
            return None;
        }
        Format::for_file(&self.path)
    }
}

impl Tabs {
    pub(super) fn invalidate_diagnostics(&mut self, id: EntityId, cx: &mut App) -> bool {
        let Some(checks) = self
            .checks
            .take_if(|checks| checks.editor.entity_id() == id)
        else {
            return false;
        };
        // Editing removes GPUI's markers but leaves their floating message
        // alive. Dismiss it before it can intercept clicks over the toolbar.
        checks
            .editor
            .update(cx, |editor, cx| editor.clear_diagnostic_popover(cx));
        true
    }
}

impl Workbench {
    // Synchronize against the visible editor in one place, including refresh,
    // drag, close, repository switches, and toggling SVG preview.
    pub(in crate::workbench) fn sync_diagnostics(&mut self, cx: &mut Context<Self>) {
        let visible = self
            .tabs
            .current()
            .filter(|_| !self.refresh_required)
            .and_then(|tab| {
                tab.checked_format()
                    .map(|format| (tab.editor.clone(), format))
            });
        let old = &mut self.tabs.checks;
        if let (Some((editor, format)), Some(active)) = (&visible, old.as_ref())
            && *editor == active.editor
            && *format == active.format
        {
            return;
        }
        if let Some(previous) = old.take() {
            previous.editor.update(cx, |editor, cx| {
                if let Some(set) = editor.diagnostics_mut() {
                    set.clear();
                }
                editor.clear_diagnostic_popover(cx);
                cx.notify();
            });
        }
        let Some((editor, format)) = visible else {
            return;
        };
        self.tabs.check_revision += 1;
        let revision = self.tabs.check_revision;
        let id = editor.entity_id();
        let text = editor.read(cx).text().clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let report = cx
                .background_executor()
                .spawn(async move {
                    std::panic::catch_unwind(|| inspect(format, &text))
                        .ok()
                        .flatten()
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.tabs.check_revision != revision {
                    return;
                }
                let Some(tab) = s.tabs.current() else { return };
                if tab.editor.entity_id() != id || tab.checked_format() != Some(format) {
                    return;
                }
                let Some(checks) = &mut s.tabs.checks else {
                    return;
                };
                if checks.editor.entity_id() != id || checks.format != format {
                    return;
                }
                checks.task = None;
                checks.editor.update(cx, |editor, cx| {
                    if let Some(set) = editor.diagnostics_mut() {
                        set.clear();
                        if let Some(report) = &report {
                            set.extend(report.problems.iter().map(|p| p.marker.clone()));
                        }
                    }
                    cx.notify();
                });
                checks.report = report;
                cx.notify();
            });
        });
        *old = Some(Checks {
            editor,
            format,
            task: Some(task),
            report: None,
            index: 0,
            expanded: false,
            scroll: ScrollHandle::new(),
        });
    }

    fn jump_to_problem(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(checks) = &mut self.tabs.checks else {
            return;
        };
        let Some(problem) = checks.report.as_ref().and_then(|r| r.problems.get(index)) else {
            return;
        };
        checks.index = index;
        checks.expanded = false;
        checks.editor.update(cx, |editor, cx| {
            editor.set_selected_range(problem.selection.clone(), cx);
            editor.focus(w, cx);
        });
        cx.notify();
    }
}

impl Checks {
    pub(super) fn panel(&self, cx: &mut Context<Workbench>) -> AnyElement {
        let row = h_flex()
            .id("config-diagnostics")
            .test_support()
            .w_full()
            .flex_none()
            .h(px(28.))
            .px_2()
            .gap_1()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .child(self.format.name());
        let Some(report) = self.report.as_ref() else {
            return row
                .child(if self.task.is_some() {
                    div().id("checking-syntax").test_support().child("检查中…")
                } else {
                    div()
                        .id("syntax-unavailable")
                        .test_support()
                        .child("语法检查不可用")
                })
                .into_any_element();
        };
        let count = report.problems.len();
        if count == 0 {
            return row
                .child(
                    Icon::new(IconName::Check)
                        .small()
                        .text_color(cx.theme().success),
                )
                .child(div().id("syntax-ok").test_support().child("语法正常"))
                .into_any_element();
        }
        let current = self.index;
        let label = report.problems[current].marker.message.clone();
        let more = if report.truncated { "+" } else { "" };
        let mut row = row.child(
            div().flex_1().min_w_0().child(
                ui::button("current-problem")
                    .ghost()
                    .xsmall()
                    .tooltip(label.clone())
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .text_color(cx.theme().danger)
                            .child(Icon::new(IconName::CircleX).xsmall())
                            .child(div().flex_1().min_w_0().text_ellipsis().child(label)),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| s.jump_to_problem(current, w, cx))),
            ),
        );
        if count > 1 {
            row = row.child(format!("{} / {count}{more}", current + 1));
            for (id, icon, tip, target) in [
                (
                    "prev-problem",
                    IconName::ChevronUp,
                    "上一个语法错误",
                    (current + count - 1) % count,
                ),
                (
                    "next-problem",
                    IconName::ChevronDown,
                    "下一个语法错误",
                    (current + 1) % count,
                ),
            ] {
                row = row
                    .child(tool(id, icon, tip).on_click(
                        cx.listener(move |s, _, w, cx| s.jump_to_problem(target, w, cx)),
                    ));
            }
        }
        row = row.child(
            ui::button("toggle-problems")
                .xsmall()
                .ghost()
                .label(if self.expanded {
                    "收起"
                } else {
                    "问题列表"
                })
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(checks) = &mut s.tabs.checks {
                        checks.expanded = !checks.expanded;
                        if checks.expanded {
                            checks.scroll.scroll_to_item(checks.index);
                        }
                        cx.notify();
                    }
                })),
        );
        v_flex()
            .flex_none()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(row)
            .when(self.expanded, |panel| {
                panel
                    .child(self.list(report, cx))
                    .child(ui::scrollbar(&self.scroll))
            })
            .into_any_element()
    }

    fn list(&self, report: &Report, cx: &mut Context<Workbench>) -> AnyElement {
        let mut list = v_flex()
            .id(("problems", self.editor.entity_id()))
            .track_scroll(&self.scroll)
            .max_h(px(96.))
            .w_full()
            .pl_2()
            .pr(ui::PADDING)
            .overflow_y_scroll();
        for (i, problem) in report.problems.iter().enumerate() {
            list = list.child(
                ui::button(("problem", i))
                    .ghost()
                    .small()
                    .flex_none()
                    .when(i == self.index, |b| b.bg(cx.theme().accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(problem.marker.message.clone()),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| s.jump_to_problem(i, w, cx))),
            );
        }
        list.into_any_element()
    }
}
