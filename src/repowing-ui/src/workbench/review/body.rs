use super::*;
use gpui_kit::{base::ElementExt as _, component::diff::DiffGutterMarker};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};

// Diff builds a fresh position index and reapplies every span to the text
// chunks on each draw. Keep it behind a GPUI view boundary so a redraw of
// the surrounding workbench can reuse the already painted rows.
pub(super) struct Body {
    state: Entity<DiffState>,
    split: Option<Arc<files::Snapshot>>,
    owner: WeakEntity<Workbench>,
    staged: Option<bool>,
    editable: bool,
    history: bool,
    cursor: Option<DiffLinePosition>,
    target: Option<DiffLinePosition>,
    changes: Vec<Hunk>,
    hover: Option<usize>,
    wrap: bool,
    hidden: Option<Arc<HashSet<DiffLinePosition>>>,
    commit: Option<Highlights>,
    find: Option<Highlights>,
    _subscription: Subscription,
    #[cfg(test)]
    draws: usize,
}

impl Body {
    fn highlight(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        if self.hover != index {
            self.hover = index;
            cx.notify();
        }
    }
}

fn same<T: ?Sized>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl Review {
    pub(in crate::workbench) fn navigate_history_line(
        &self,
        key: &str,
        w: &Window,
        cx: &mut App,
    ) -> bool {
        let Some(display) = self
            .display
            .as_ref()
            .filter(|d| !self.collapsed && d.state.read(cx).mode() == DiffMode::Split)
        else {
            return false;
        };
        if let Some(snapshot) = &display.snapshot {
            return snapshot.navigate_history_line(key, w, cx);
        }
        let state = display.state.read(cx);
        if !display.state.focus_handle(cx).is_focused(w) {
            return false;
        }
        let Some(cursor) = self
            .body
            .borrow()
            .as_ref()
            .map(|body| body.read(cx))
            .filter(|body| body.history)
            .and_then(|body| body.cursor.clone())
        else {
            return false;
        };
        let Some(file) = state.files().iter().find(|f| f.path() == cursor.path()) else {
            return false;
        };
        let next = {
            let mut lines = file
                .source_lines()
                .map(|(pos, _)| pos)
                .filter(|p| p.side() == DiffSide::Modified);
            match key {
                "home" => lines.next(),
                "end" => lines.last(),
                "up" => lines.take_while(|p| p.line() < cursor.line()).last(),
                "down" => lines.find(|p| p.line() > cursor.line()),
                _ => return false,
            }
        };
        if let Some(pos) = next {
            display.state.update(cx, |state, cx| {
                state.set_selected_lines(Some(single_line(&pos)), cx);
                state.scroll_to_line(pos, cx);
            });
        }
        true
    }

    pub(super) fn body(
        &self,
        display: &Display,
        wrap: bool,
        detail: Option<&commit_search::Detail>,
        draft_elsewhere: bool,
        cx: &mut Context<Workbench>,
    ) -> AnyElement {
        let state = &display.state;
        let split = display.split(cx);
        let commit = self.commit_matches(detail, cx);
        let find = self.find.as_ref().and_then(|f| f.read(cx).highlights());
        let hidden = self.original.as_ref().map(|o| &o.hidden);
        let mut slot = self.body.borrow_mut();
        // Each query, navigation or projection publishes a new immutable snapshot.
        let staged = match self.source {
            Source::Changes(staged, None)
                if !draft_elsewhere && self.data.patch.is_some() && !self.data.truncated =>
            {
                Some(staged)
            }
            _ => None,
        };
        let valid = slot.as_ref().is_some_and(|view| {
            let body = view.read(cx);
            body.staged == staged
                && same(body.split.as_ref(), split)
                && body.wrap == wrap
                && same(body.hidden.as_ref(), hidden)
                && same(body.commit.as_ref(), commit)
                && same(body.find.as_ref(), find)
        });
        if !valid {
            let find = find.cloned();
            if let Some(snapshot) = split {
                snapshot.highlights(
                    commit.map_or(&[], |s| s.as_ref()),
                    find.as_deref().unwrap_or_default(),
                    cx,
                );
            }
            let owner = cx.weak_entity();
            *slot = Some(cx.new(|cx| Body {
                owner,
                staged,
                editable: self.can_edit(),
                history: !self.source.mutable()
                    || (!self.data.truncated && self.data.patch.is_some()),
                cursor: selected_line(state.read(cx)),
                target: self.target.clone(),
                hover: None,
                changes: if staged.is_some() {
                    self.changes.clone()
                } else {
                    Vec::new()
                },
                state: state.clone(),
                split: split.cloned(),
                wrap,
                hidden: hidden.cloned(),
                commit: commit.cloned(),
                find,
                _subscription: cx.observe(state, |body: &mut Body, state, cx| {
                    // A mouse press on a button clears GPUI's text selection.
                    // Keep the active line independent of the selection so its
                    // own history button and panel remain usable.
                    let state = state.read(cx);
                    if state.selected_lines().is_some() {
                        body.cursor = selected_line(state);
                    }
                    cx.notify();
                }),
                #[cfg(test)]
                draws: 0,
            }));
        }
        slot.as_ref()
            .unwrap()
            .clone()
            .cached(StyleRefinement::default().size_full())
            .into_any_element()
    }
}

impl Render for Body {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.draws += 1;
        }
        if let Some(snapshot) = &self.split {
            return snapshot.panel(self.owner.clone(), cx);
        }
        let commit = visible(self.commit.as_ref(), self.hidden.as_deref());
        let find = self.find.as_deref().unwrap_or_default();
        let multiple = self.state.read(cx).files().len() > 1;
        let history = self.history && self.state.read(cx).mode() == DiffMode::Split;
        let mut decorations = Vec::new();
        if let Some(pos) = &self.target {
            decorations.push(
                DiffDecoration::new(single_line(pos))
                    .with_background(cx.theme().link.opacity(0.28)),
            );
        }
        let hovered = self.hover.map(|i| &self.changes[i]);
        if let Some(block) = hovered {
            for (side, range) in [
                (DiffSide::Original, &block.original),
                (DiffSide::Modified, &block.modified),
            ] {
                if !range.is_empty() {
                    decorations.push(
                        DiffDecoration::new(DiffLineRange::new(
                            block.anchor.path().clone(),
                            side,
                            range.start,
                            range.end - 1,
                        ))
                        .with_background(rgba(0x9980ee30)),
                    );
                }
            }
        }
        let diff = Diff::new(&self.state)
            .header_visible(multiple)
            .when(multiple, |d| {
                d.render_header(|file, _, cx| {
                    let path = file.path().clone();
                    h_flex()
                        .px_2()
                        .gap_2()
                        .bg(cx.theme().sidebar)
                        .child(div().min_w_0().text_ellipsis().child(path))
                        .child(controls::counts(file.additions(), file.deletions(), cx))
                })
            })
            .when(self.editable, |d| {
                let text_owner = self.owner.clone();
                let line_owner = self.owner.clone();
                let body = cx.weak_entity();
                d.text_cursor(CursorStyle::IBeam)
                    .on_text_click(move |p, _, w, cx| {
                        if p.position().side() != DiffSide::Modified {
                            return false;
                        }
                        let _ = text_owner.update(cx, |s, cx| {
                            s.focus_review_line(p.position().line(), p.offset(), w, cx)
                        });
                        true
                    })
                    .on_line_click(move |p, _, w, cx| {
                        if p.side() == DiffSide::Modified {
                            let _ = line_owner.update(cx, |s, cx| {
                                s.focus_review_line(p.line(), usize::MAX, w, cx)
                            });
                        } else {
                            let _ = body.update(cx, |body, cx| {
                                body.cursor = None;
                                cx.notify();
                            });
                        }
                    })
            })
            .when(history && !self.editable, |d| {
                let state = self.state.clone();
                d.on_line_click(move |pos, _, w, cx| {
                    w.focus(&state.focus_handle(cx), cx);
                    state.update(cx, |s, cx| s.set_selected_lines(Some(single_line(pos)), cx));
                })
            })
            .decorations(decorations)
            .when(self.hidden.is_some(), |d| {
                d.hunk_separator(DiffHunkSeparator::Simple)
            })
            .soft_wrap(self.wrap)
            .span_highlights(commit.chain(find).cloned());
        let selected = self.cursor.clone().filter(|_| history);
        match self.staged {
            Some(staged) => self.with_block_actions(diff, staged, selected, cx),
            None if history => {
                // Keep the marker lane stable when moving the selection, even
                // in a multi-file patch whose rows are virtualized.
                let marker = selected.clone().or_else(|| {
                    self.state
                        .read(cx)
                        .files()
                        .iter()
                        .flat_map(DiffFile::source_lines)
                        .next()
                        .map(|(p, _)| p)
                });
                let owner = self.owner.clone();
                let state = self.state.clone();
                diff.gutter_markers(marker.map(|p| DiffGutterMarker::new("history", p)))
                    .render_gutter_marker(move |m, w, cx| {
                        div()
                            .size_full()
                            .relative()
                            .when(selected.as_ref() == Some(m.position()), |d| {
                                d.child(history_button(&owner, &state, m.position(), w, cx))
                            })
                    })
                    .into_any_element()
            }
            None => diff.into_any_element(),
        }
    }
}

fn single_line(pos: &DiffLinePosition) -> DiffLineRange {
    DiffLineRange::new(pos.path().clone(), pos.side(), pos.line(), pos.line())
}

fn selected_line(state: &DiffState) -> Option<DiffLinePosition> {
    let range = state.selected_lines()?;
    (range.side() == DiffSide::Modified
        && range.end_side() == DiffSide::Modified
        && range.start() == range.end())
    .then(|| DiffLinePosition::new(range.path().clone(), range.side(), range.start()))
}

fn history_button(
    owner: &WeakEntity<Workbench>,
    state: &Entity<DiffState>,
    pos: &DiffLinePosition,
    w: &Window,
    cx: &App,
) -> impl IntoElement + use<> {
    let digits = pos.line().ilog10() as f32 + 1.;
    let width = w.rem_size() * (1. + digits * 0.7 * f32::from(cx.theme().mono_font_size) / 16.);
    line_history::marker(
        owner.clone(),
        line_history::Target::Patch(state.clone(), pos.clone()),
        cx,
    )
    .absolute()
    .left(-width)
    .w(width)
    .h_full()
    .bg(cx.theme().background)
}

impl Body {
    fn with_block_actions(
        &self,
        diff: Diff,
        staged: bool,
        selected: Option<DiffLinePosition>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Diff virtualizes rows. Its gutter markers give us the positions of
        // the visible changes, including deletions with an empty right cell.
        let markers = self.changes.iter().enumerate().flat_map(|(i, h)| {
            [
                (DiffSide::Original, &h.original),
                (DiffSide::Modified, &h.modified),
            ]
            .into_iter()
            .flat_map(move |(side, lines)| {
                lines.clone().map(move |line| {
                    DiffGutterMarker::new(
                        i,
                        DiffLinePosition::new(h.anchor.path().clone(), side, line),
                    )
                })
            })
        });
        let rows = Rc::new(RefCell::new(HashMap::<usize, Range<Pixels>>::new()));
        let measured = rows.clone();
        let owner = self.owner.clone();
        let state = self.state.clone();
        let diff = diff
            .gutter_markers(
                markers.chain(
                    selected
                        .clone()
                        .map(|pos| DiffGutterMarker::new("history", pos)),
                ),
            )
            .render_gutter_marker(move |marker, w, cx| {
                let measured = measured.clone();
                let id = marker.id().clone();
                div()
                    .id("block-line")
                    .test_support()
                    .size_full()
                    .relative()
                    .when(selected.as_ref() == Some(marker.position()), |d| {
                        d.child(history_button(&owner, &state, marker.position(), w, cx))
                    })
                    .on_prepaint(move |bounds, _, _| {
                        let ElementId::Integer(i) = id else { return };
                        let mut rows = measured.borrow_mut();
                        let range = rows
                            .entry(i as usize)
                            .or_insert(bounds.top()..bounds.bottom());
                        range.start = range.start.min(bounds.top());
                        range.end = range.end.max(bounds.bottom());
                    })
            })
            .when(self.wrap, |d| {
                // Wrapped continuations extend beyond the marker's height.
                // A new row's enter can precede the previous row's leave
                // for the same mouse move. Give the enter priority.
                let entered = Cell::new(None);
                let handle = cx.weak_entity();
                d.on_line_hover(move |position, window, cx| {
                    if position.is_some() {
                        entered.set(Some(window.mouse_position()));
                    } else if entered.take() == Some(window.mouse_position()) {
                        return;
                    }
                    let _ = handle.update(cx, |body, cx| {
                        let hit =
                            position.and_then(|p| body.changes.iter().position(|h| h.contains(p)));
                        body.highlight(hit, cx);
                    });
                })
            });
        let hit_rows = rows.clone();
        div()
            .id("review-blocks")
            .relative()
            .size_full()
            .overflow_hidden()
            .when(!self.wrap, |d| {
                d.on_mouse_move(cx.listener(move |body, e: &MouseMoveEvent, _, cx| {
                    let hit = hit_rows
                        .borrow()
                        .iter()
                        .find_map(|(&i, range)| range.contains(&e.position.y).then_some(i));
                    body.highlight(hit, cx);
                }))
            })
            .on_hover(cx.listener(|body, over, _, cx| {
                if !over {
                    body.highlight(None, cx);
                }
            }))
            .child(diff)
            .when_some(self.hover, |d, index| {
                let block = self.changes[index].block();
                let owner = self.owner.clone();
                d.child(
                    canvas(
                        move |bounds, window, cx| {
                            let top = rows.borrow().get(&index)?.start - bounds.top();
                            let mut controls = div()
                                .size_full()
                                .child(block_buttons(owner, staged, block, top))
                                .into_any_element();
                            controls.prepaint_as_root(
                                bounds.origin,
                                bounds.size.into(),
                                window,
                                cx,
                            );
                            Some(controls)
                        },
                        |_, controls, window, cx| {
                            if let Some(mut controls) = controls {
                                controls.paint(window, cx);
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .into_any_element()
    }
}

pub(super) fn visible<'a>(
    commit: Option<&'a Highlights>,
    hidden: Option<&'a HashSet<DiffLinePosition>>,
) -> impl Iterator<Item = &'a DiffSpanHighlight> {
    commit
        .into_iter()
        .flat_map(|h| h.iter())
        .filter(move |s| !hidden.is_some_and(|h| h.contains(s.position())))
}

#[cfg(test)]
impl Review {
    pub(in crate::workbench) fn body_status(
        &self,
        cx: &App,
    ) -> (EntityId, usize, Vec<std::ops::Range<usize>>) {
        let view = self.body.borrow();
        let view = view.as_ref().unwrap();
        let body = view.read(cx);
        let ranges = visible(body.commit.as_ref(), body.hidden.as_deref())
            .chain(body.find.as_deref().unwrap_or_default())
            .map(|s| s.span())
            .collect();
        (view.entity_id(), body.draws, ranges)
    }

    pub(in crate::workbench) fn diff_state(&self) -> Entity<DiffState> {
        self.display.as_ref().unwrap().state.clone()
    }

    pub(in crate::workbench) fn snapshot(&self, cx: &App) -> Arc<files::Snapshot> {
        self.display.as_ref().unwrap().split(cx).unwrap().clone()
    }
}
