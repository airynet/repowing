//! Application menus. The Kit popup fixes the gutter and item radius internally.
//! Keep padding inside each hit target so the highlight spans the whole surface.
use super::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    base::{A11yDisabledExt, ElementExt},
    component::{Selectable, h_flex, scroll::ScrollableElement, v_flex},
};
use std::{cell::Cell, rc::Rc};

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
type Rect = Rc<Cell<Bounds<Pixels>>>;

#[derive(Default)]
pub struct PopupMenuItem {
    label: SharedString,
    shortcut: Option<SharedString>,
    icon: Option<Icon>,
    disabled: bool,
    checked: Option<bool>,
    danger: bool,
    run: Option<Handler>,
    submenu: Option<PopupMenu>,
    bounds: Rect,
}

impl FluentBuilder for PopupMenuItem {}

impl PopupMenuItem {
    pub fn new(
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            run: Some(Rc::new(run)),
            ..Self::default()
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
    #[cfg(not(target_os = "macos"))]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    #[cfg(not(target_os = "macos"))]
    pub fn shortcut(mut self, text: String) -> Self {
        self.shortcut = Some(text.into());
        self
    }
}

#[derive(Default)]
pub struct PopupMenu {
    entries: Vec<Option<PopupMenuItem>>,
    selected: Option<usize>,
    expanded: bool,
    scroll: ScrollHandle,
    bounds: Rect,
}

impl FluentBuilder for PopupMenu {}

impl PopupMenu {
    pub fn item(mut self, item: PopupMenuItem) -> Self {
        self.entries.push(Some(item));
        self
    }

    pub fn separator(mut self) -> Self {
        if matches!(self.entries.last(), Some(Some(_))) {
            self.entries.push(None);
        }
        self
    }

    pub fn submenu(self, label: impl Into<SharedString>, build: impl FnOnce(Self) -> Self) -> Self {
        self.item(PopupMenuItem {
            label: label.into(),
            submenu: Some(build(Self::default())),
            ..Default::default()
        })
    }

    fn enabled(&self, i: usize) -> bool {
        self.entries
            .get(i)
            .and_then(Option::as_ref)
            .is_some_and(|e| !e.disabled)
    }

    fn step(&mut self, reverse: bool) {
        let n = self.entries.len();
        let start = self
            .selected
            .map_or(if reverse { n.saturating_sub(1) } else { 0 }, |i| {
                if reverse {
                    (i + n - 1) % n
                } else {
                    (i + 1) % n
                }
            });
        self.selected = (0..n)
            .map(|j| {
                if reverse {
                    (start + n - j) % n
                } else {
                    (start + j) % n
                }
            })
            .find(|&i| self.enabled(i));
        if let Some(i) = self.selected {
            self.scroll.scroll_to_item(i);
        }
    }

    fn child(&self) -> Option<(&Self, Bounds<Pixels>)> {
        if !self.expanded {
            return None;
        }
        let item = self.entries.get(self.selected?)?.as_ref()?;
        Some((item.submenu.as_ref()?, item.bounds.get()))
    }

    fn at_mut(&mut self, depth: usize) -> Option<&mut Self> {
        if depth == 0 {
            return Some(self);
        }
        let item = self.entries.get_mut(self.selected?)?.as_mut()?;
        item.submenu.as_mut()?.at_mut(depth - 1)
    }

    fn contains(&self, p: Point<Pixels>) -> bool {
        self.bounds.get().contains(&p) || self.child().is_some_and(|(sub, _)| sub.contains(p))
    }
}

enum Origin {
    Pointer(Point<Pixels>),
    Button(ElementId, Bounds<Pixels>),
}

/// The layer outlives virtual list rows. Only the open menu owns action closures.
pub struct Layer {
    active: Option<(Origin, PopupMenu)>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    depth: usize,
}

impl Layer {
    pub fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        cx.on_blur(&focus, w, |layer, w, cx| layer.close(w, cx))
            .detach();
        cx.observe_window_activation(w, |layer, w, cx| {
            if !w.is_window_active() {
                layer.close(w, cx);
            }
        })
        .detach();
        Self {
            active: None,
            focus,
            previous: None,
            depth: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    fn open(&mut self, origin: Origin, menu: PopupMenu, w: &mut Window, cx: &mut Context<Self>) {
        if menu.entries.is_empty() {
            return;
        }
        if self.active.is_none() {
            self.previous = w.focused(cx);
        }
        self.depth = 0;
        self.active = Some((origin, menu));
        w.focus(&self.focus, cx);
        w.refresh();
        cx.notify();
    }

    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.active.take().is_none() {
            return;
        }
        let previous = self.previous.take();
        if self.focus.is_focused(w) {
            if let Some(previous) = previous.filter(|focus| focus.is_rendered(w)) {
                w.focus(&previous, cx);
            } else {
                w.blur(cx);
            }
        }
        w.refresh();
        cx.notify();
    }

    fn outside(&mut self, event: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some((origin, menu)) = &self.active else {
            return;
        };
        if matches!(origin, Origin::Button(_, rect) if rect.contains(&event.position)) {
            return;
        }
        if !menu.contains(event.position) {
            self.close(w, cx);
        }
    }

    fn hover(&mut self, depth: usize, i: usize, cx: &mut Context<Self>) {
        let Some((_, root)) = self.active.as_mut() else {
            return;
        };
        let Some(menu) = root.at_mut(depth) else {
            return;
        };
        self.depth = depth;
        menu.selected = menu.enabled(i).then_some(i);
        menu.expanded = false;
        if let Some(sub) = menu.at_mut(1) {
            sub.selected = None;
            sub.expanded = false;
            menu.expanded = true;
        }
        cx.notify();
    }

    fn leave(&mut self, depth: usize, i: usize, cx: &mut Context<Self>) {
        // Keep a parent highlighted while the pointer moves into its submenu.
        if let Some((_, root)) = self.active.as_mut()
            && let Some(menu) = root.at_mut(depth)
            && menu.selected == Some(i)
            && !menu.expanded
        {
            menu.selected = None;
            cx.notify();
        }
    }

    fn activate(&mut self, depth: usize, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some((_, root)) = self.active.as_mut() else {
            return;
        };
        let Some(menu) = root.at_mut(depth) else {
            return;
        };
        if !menu.enabled(i) {
            return;
        }
        menu.selected = Some(i);
        if let Some(sub) = menu.at_mut(1) {
            sub.selected = None;
            sub.step(false);
            menu.expanded = true;
            self.depth = depth + 1;
            cx.notify();
        } else if let Some(run) = menu.entries[i].as_ref().and_then(|e| e.run.clone()) {
            self.close(w, cx);
            run(w, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some((_, root)) = self.active.as_mut() else {
            return;
        };
        let Some(menu) = root.at_mut(self.depth) else {
            return;
        };
        let key = event.keystroke.key.as_str();
        cx.stop_propagation();
        match key {
            "escape" | "left" if self.depth > 0 => {
                self.depth -= 1;
                if let Some(parent) = root.at_mut(self.depth) {
                    parent.expanded = false;
                }
            }
            "escape" | "tab" => self.close(w, cx),
            "up" | "down" | "home" | "end" => {
                menu.expanded = false;
                if matches!(key, "home" | "end") {
                    menu.selected = None;
                }
                menu.step(matches!(key, "up" | "end"));
            }
            "right" | "enter" | "space" => {
                if let Some(i) = menu.selected
                    && (key != "right"
                        || menu.entries[i]
                            .as_ref()
                            .is_some_and(|e| e.submenu.is_some()))
                {
                    self.activate(self.depth, i, w, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

impl PopupMenu {
    fn surface(
        &self,
        focus: &FocusHandle,
        depth: usize,
        w: &Window,
        cx: &mut Context<Layer>,
    ) -> impl IntoElement + use<> {
        let bounds = self.bounds.clone();
        let id = if depth == 0 {
            "popup-menu".into()
        } else {
            ElementId::from(("popup-submenu", depth))
        };
        let mut rows = v_flex()
            .id("menu-items")
            .max_h(w.viewport_size().height * 0.72)
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for (i, entry) in self.entries.iter().enumerate() {
            let Some(item) = entry else {
                if i + 1 < self.entries.len() {
                    rows = rows.child(div().flex_none().h(px(1.)).my(GAP).bg(cx.theme().border));
                }
                continue;
            };
            let selected = self.selected == Some(i);
            let color = if item.disabled {
                cx.theme().muted_foreground
            } else if item.danger {
                cx.theme().danger
            } else {
                cx.theme().popover_foreground
            };
            let highlight = if item.danger {
                cx.theme().danger.opacity(0.14)
            } else {
                cx.theme().list_active
            };
            let target = item.bounds.clone();
            let icon = if item.checked == Some(true) {
                Some(Icon::new(IconName::Check))
            } else {
                item.icon.clone()
            };
            rows = rows.child(
                h_flex()
                    .id(i)
                    .test_support()
                    .role(Role::MenuItem)
                    .aria_label(item.label.clone())
                    .aria_selected(selected)
                    .when_some(item.checked, |d, v| {
                        d.aria_toggled(if v {
                            accesskit::Toggled::True
                        } else {
                            accesskit::Toggled::False
                        })
                    })
                    .flex_none()
                    .h(px(28.))
                    .px(INSET)
                    .gap(SPACE)
                    .text_color(color)
                    .when(selected, |d| d.bg(highlight))
                    .when(item.disabled, |d| d.opacity(0.72))
                    .when(item.submenu.is_some(), |d| {
                        d.aria_expanded(selected && self.expanded)
                            .on_prepaint(move |b, _, _| target.set(b))
                    })
                    .on_hover(cx.listener(move |layer, over: &bool, w, cx| {
                        if w.last_input_was_keyboard() {
                            return;
                        }
                        if *over {
                            layer.hover(depth, i, cx);
                        } else {
                            layer.leave(depth, i, cx);
                        }
                    }))
                    .when(!item.disabled, |d| {
                        d.on_click(cx.listener(move |layer, _, w, cx| {
                            cx.stop_propagation();
                            layer.activate(depth, i, w, cx);
                        }))
                    })
                    .child(
                        div()
                            .w(PADDING)
                            .flex_none()
                            .children(icon.map(|icon| icon.small())),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_grow(1.)
                            .text_ellipsis()
                            .child(item.label.clone()),
                    )
                    .when_some(item.shortcut.clone(), |row, hint| {
                        row.child(
                            div()
                                .ml(PADDING)
                                .text_color(cx.theme().muted_foreground)
                                .child(hint),
                        )
                    })
                    .when(item.submenu.is_some(), |row| {
                        row.child(Icon::new(IconName::ChevronRight).small())
                    })
                    .a11y_disabled(item.disabled),
            );
        }
        v_flex()
            .id(id)
            .test_support()
            .role(Role::Menu)
            .min_w(px(172.))
            .max_w(px(480.))
            .py(GAP)
            .rounded(RADIUS)
            .text_size(cx.theme().mono_font_size)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow(floating_shadow())
            .occlude()
            .cursor_default()
            .when(depth == 0, |d| {
                d.track_focus(focus)
                    .on_key_down(cx.listener(Layer::key))
                    .on_mouse_down_out(cx.listener(Layer::outside))
            })
            .on_prepaint(move |b, _, _| bounds.set(b))
            .child(rows)
            .vertical_scrollbar(&self.scroll)
    }
}

impl Render for Layer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut layer = div().absolute().inset_0();
        if let Some((origin, root)) = &self.active {
            let mut position = match origin {
                Origin::Pointer(p) => anchored().position(*p),
                Origin::Button(_, bounds) => anchored()
                    .attach(*bounds, Anchor::BottomLeft)
                    .offset(point(px(0.), GAP)),
            };
            let mut menu = root;
            let mut depth = 0;
            loop {
                let panel = menu.surface(&self.focus, depth, w, cx);
                layer = layer.child(deferred(position.child(panel)).with_priority(3 + depth));
                let Some((sub, bounds)) = menu.child() else {
                    break;
                };
                position = anchored()
                    .attach(bounds, Anchor::TopRight)
                    .offset(point(px(1.), -GAP));
                menu = sub;
                depth += 1;
            }
        }
        layer
    }
}

pub trait ContextMenuExt {
    fn context_menu(
        self,
        layer: &Entity<Layer>,
        build: impl Fn(PopupMenu, &mut Window, &mut App) -> PopupMenu + 'static,
    ) -> Self;
}

impl<T: InteractiveElement> ContextMenuExt for T {
    fn context_menu(
        self,
        layer: &Entity<Layer>,
        build: impl Fn(PopupMenu, &mut Window, &mut App) -> PopupMenu + 'static,
    ) -> Self {
        let layer = layer.clone();
        self.on_mouse_down(MouseButton::Right, move |event, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
            let menu = build(PopupMenu::default(), w, cx);
            layer.update(cx, |state, cx| {
                state.open(Origin::Pointer(event.position), menu, w, cx)
            });
        })
    }
}

pub trait DropdownMenu {
    fn dropdown_menu(
        self,
        layer: &Entity<Layer>,
        cx: &App,
        build: impl Fn(PopupMenu, &mut Window, &mut App) -> PopupMenu + 'static,
    ) -> Div;
}

impl DropdownMenu for Button {
    fn dropdown_menu(
        mut self,
        layer: &Entity<Layer>,
        cx: &App,
        build: impl Fn(PopupMenu, &mut Window, &mut App) -> PopupMenu + 'static,
    ) -> Div {
        let layer = layer.clone();
        let id = self
            .interactivity()
            .element_id
            .clone()
            .expect("buttons have ids");
        let open =
            matches!(&layer.read(cx).active, Some((Origin::Button(current,_),_)) if current == &id);
        let bounds = Rect::default();
        h_flex()
            .flex_none()
            .on_prepaint({
                let bounds = bounds.clone();
                move |b, _, _| bounds.set(b)
            })
            .child(
                self.selected(open)
                    .aria_expanded(open)
                    .on_click(move |_, w, cx| {
                        if open {
                            layer.update(cx, |state, cx| state.close(w, cx));
                            return;
                        }
                        let menu = build(PopupMenu::default(), w, cx);
                        layer.update(cx, |state, cx| {
                            state.open(Origin::Button(id.clone(), bounds.get()), menu, w, cx)
                        });
                    }),
            )
    }
}
