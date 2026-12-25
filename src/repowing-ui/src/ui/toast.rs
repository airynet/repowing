use super::*;
use gpui_kit::component::{TITLE_BAR_HEIGHT, h_flex, tooltip::Tooltip, v_flex};

const LIFETIME: Duration = Duration::from_secs(3);
const WIDTH: Pixels = px(360.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info,
    Success,
    Warning,
    Error,
}

/// Per-window queue. Errors can arrive from callbacks that don't have a
/// Window or App reference. The stack owns its timers independently of Git.
pub struct Toasts {
    sender: async_channel::Sender<(Kind, SharedString)>,
    layer: Entity<Stack>,
}

impl Toasts {
    pub fn new(cx: &mut App) -> Self {
        let (sender, receiver) = async_channel::unbounded();
        let layer = cx.new(|cx: &mut Context<Stack>| {
            cx.spawn(async move |view, cx| {
                while let Ok((kind, message)) = receiver.recv().await {
                    if view.update(cx, |s, cx| s.push(kind, message, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            Stack::default()
        });
        Self { sender, layer }
    }

    pub fn show(&self, kind: Kind, message: &str) {
        if !message.trim().is_empty() {
            let _ = self
                .sender
                .try_send((kind, message.trim().to_owned().into()));
        }
    }

    pub fn layer(&self, bottom: Pixels) -> impl IntoElement + use<> {
        // Stay above dialogs without covering the terminal input or status bar.
        deferred(
            div()
                .absolute()
                .inset_0()
                .top(TITLE_BAR_HEIGHT)
                .bottom(bottom)
                .overflow_hidden()
                .child(self.layer.clone()),
        )
        .with_priority(30)
    }
}

struct Toast {
    id: usize,
    kind: Kind,
    message: SharedString,
    _expiry: Task<()>,
}

#[derive(Default)]
struct Stack {
    next_id: usize,
    items: Vec<Toast>,
}

impl Stack {
    fn push(&mut self, kind: Kind, message: SharedString, cx: &mut Context<Self>) {
        self.next_id += 1;
        let id = self.next_id;
        let timer = cx.background_executor().timer(LIFETIME);
        let expiry = cx.spawn(async move |view, cx| {
            timer.await;
            let _ = view.update(cx, |stack, cx| stack.dismiss(id, cx));
        });
        self.items.push(Toast {
            id,
            kind,
            message,
            _expiry: expiry,
        });
        cx.notify();
    }

    fn dismiss(&mut self, id: usize, cx: &mut Context<Self>) {
        self.items.retain(|t| t.id != id);
        cx.notify();
    }

    fn card(toast: &Toast, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (icon, color) = match toast.kind {
            Kind::Info => (IconName::Info, cx.theme().info),
            Kind::Success => (IconName::CircleCheck, cx.theme().success),
            Kind::Warning => (IconName::TriangleAlert, cx.theme().warning),
            Kind::Error => (IconName::CircleX, cx.theme().danger),
        };
        let id = toast.id;
        let text = toast.message.clone();
        let card = h_flex()
            .id(("toast", id))
            .test_support()
            .role(Role::Alert)
            .aria_label(text.clone())
            .w_full()
            .flex_none()
            .gap(SPACE)
            .p(INSET)
            .occlude()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(RADIUS)
            .shadow(floating_shadow())
            .child(Icon::new(icon).size(PADDING).text_color(color))
            .child(
                div()
                    .id("toast-body")
                    .flex_1()
                    .min_w_0()
                    .line_height(px(20.))
                    .line_clamp(3)
                    .tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx))
                    .child(toast.message.clone()),
            )
            .child(
                close_button(("toast-close", id), "关闭提醒")
                    .tab_stop(false)
                    .on_click(cx.listener(move |stack, _, _, cx| {
                        cx.stop_propagation();
                        stack.dismiss(id, cx);
                    })),
            );
        // Keep the card above the reserved area for the entire slide. Growing
        // its slot pushes older messages up without moving the bottom edge.
        v_flex()
            .w_full()
            .relative()
            .justify_end()
            .flex_none()
            .child(card)
            .with_animation(("toast-enter", id), Animation::new(MOTION), |slot, t| {
                let progress = 1. - (1. - t).powi(3);
                slot.left(-(WIDTH + PADDING) * (1. - progress))
                    .opacity(progress)
                    .mt(SPACE * progress)
                    .max_h(px(96.) * progress)
            })
    }
}

impl Render for Stack {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .absolute()
            .left(PADDING)
            .bottom(INSET)
            .w(WIDTH)
            .children(self.items.iter().map(|t| Self::card(t, cx)))
    }
}
