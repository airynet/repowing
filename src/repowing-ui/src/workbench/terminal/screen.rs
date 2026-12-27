use super::*;
use std::fmt::Write;
use vt100::{Color, Screen};

pub(super) fn metrics(cx: &App) -> (f32, f32) {
    // Consolas advances about 0.55 em. Round up slightly to avoid clipping
    // the last column. Share line height between rendering and PTY sizing.
    let size = f32::from(cx.theme().mono_font_size);
    #[cfg(target_os = "macos")]
    return (size + 5., size * 0.603); // Menlo at the selected point size.
    #[cfg(not(target_os = "macos"))]
    (size + 5., size * 7.2 / 13.)
}

#[derive(Default)]
pub(super) struct Replies(pub String);

impl vt100::Callbacks for Replies {
    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        prefix: Option<u8>,
        intermediate: Option<u8>,
        params: &[&[u16]],
        command: char,
    ) {
        // ConPTY and PSReadLine ask for the cursor position. Never echo an
        // arbitrary escape string, clipboard request or title into stdin.
        if intermediate.is_some() {
            return;
        }
        match (prefix, command, params) {
            (None, 'n', [[5]]) => self.0.push_str("\x1b[0n"),
            (None | Some(b'?'), 'n', [[6]]) => {
                let (row, col) = screen.cursor_position();
                let marker = if prefix.is_some() { "?" } else { "" };
                let _ = write!(self.0, "\x1b[{marker}{};{}R", row + 1, col + 1);
            }
            (None, 'c', [[0]]) => self.0.push_str("\x1b[?1;2c"),
            (Some(b'>'), 'c', [[0]]) => self.0.push_str("\x1b[>0;276;0c"),
            _ => {}
        }
    }
}

pub(super) fn parser() -> vt100::Parser<Replies> {
    vt100::Parser::new_with_callbacks(
        8.try_into().unwrap(),
        80.try_into().unwrap(),
        3000,
        Replies::default(),
    )
}

fn color(value: Color, default: Hsla) -> Hsla {
    const BASE: [u32; 16] = [
        0x171717, 0xcd3131, 0x0d8b49, 0xb19221, 0x3774d3, 0xbc3fbc, 0x169da6, 0xc5c5c5, 0x767676,
        0xf14c4c, 0x23d18b, 0xf5f543, 0x569cff, 0xd670d6, 0x29b8db, 0xf2f2f2,
    ];
    let rgb_value = match value {
        Color::Default => return default,
        Color::Idx(n @ 0..=15) => BASE[n as usize],
        Color::Idx(n @ 16..=231) => {
            let n = u32::from(n - 16);
            let channel = |c| if c == 0 { 0 } else { 55 + 40 * c };
            channel(n / 36) << 16 | channel(n / 6 % 6) << 8 | channel(n % 6)
        }
        Color::Idx(n) => (8 + 10 * u32::from(n - 232)) * 0x010101,
        Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
    };
    rgb(rgb_value).into()
}

fn luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

// PowerShell's bright yellow and green assume a dark background. Keep the
// requested hue and change lightness only when the text would be hard to read.
fn readable(mut fg: Hsla, bg: Hsla) -> Hsla {
    let y = luminance(bg) + 0.05;
    let step = if y > 0.229 { -0.04 } else { 0.04 };
    for _ in 0..26 {
        let x = luminance(fg) + 0.05;
        if x.max(y) / x.min(y) >= 4.5 {
            break;
        }
        fg.l = (fg.l + step).clamp(0., 1.);
    }
    fg
}

fn style(cell: &vt100::Cell, fg: Hsla, bg: Hsla) -> HighlightStyle {
    let mut fg = color(cell.fgcolor(), fg);
    let mut bg = color(cell.bgcolor(), bg);
    if cell.inverse() {
        std::mem::swap(&mut fg, &mut bg);
    }
    HighlightStyle {
        color: Some(fg),
        background_color: Some(bg),
        font_weight: cell.bold().then_some(FontWeight::BOLD),
        font_style: cell.italic().then_some(FontStyle::Italic),
        underline: cell.underline().then(|| UnderlineStyle {
            thickness: px(1.),
            ..Default::default()
        }),
        fade_out: cell.dim().then_some(0.35),
        ..Default::default()
    }
}

type Cell = (u16, u16);

#[derive(Default)]
pub(super) struct Selection {
    anchor: Cell,
    end: Cell,
    dragging: bool,
}

impl Selection {
    pub(super) fn finish(&mut self) {
        self.dragging = false;
    }

    pub(super) fn active(&self) -> bool {
        self.anchor != self.end
    }

    fn range(&self) -> std::ops::Range<Cell> {
        self.anchor.min(self.end)..self.anchor.max(self.end)
    }

    fn text(&self, screen: &Screen) -> String {
        let range = self.range();
        screen.contents_between(range.start.0, range.start.1, range.end.0, range.end.1)
    }
}

// Convert the shaped text's UTF-8 offset to a VT column without splitting
// either a wide cell or a base character with combining marks.
fn column(screen: &Screen, row: u16, mut byte: usize) -> u16 {
    let cols = screen.size().1.get();
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let len = cell.contents().len().max(1);
        if byte < len {
            return col;
        }
        byte -= len;
    }
    cols
}

// Merge adjacent equal attributes into a single text run. GPUI text ranges
// count UTF-8 bytes, while VT columns count a CJK glyph twice.
fn line(
    screen: &Screen,
    row: u16,
    fg: Hsla,
    bg: Hsla,
    selection: &Selection,
) -> (String, Vec<(std::ops::Range<usize>, HighlightStyle)>) {
    let range = selection.range();
    let mut text = String::new();
    let mut spans: Vec<(std::ops::Range<usize>, HighlightStyle)> = vec![];
    for col in 0..screen.size().1.get() {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let start = text.len();
        text.push_str(if cell.has_contents() {
            cell.contents()
        } else {
            " "
        });
        let mut style = style(cell, fg, bg);
        if range.contains(&(row, col)) {
            style.background_color = Some(rgb(0x245ca1).into());
            style.color = Some(rgb(0xffffff).into());
            style.fade_out = None;
        }
        if let Some((range, prev)) = spans.last_mut()
            && *prev == style
        {
            range.end = text.len();
        } else {
            spans.push((start..text.len(), style));
        }
    }
    for (_, style) in &mut spans {
        if let (Some(color), Some(background)) = (style.color, style.background_color)
            && (color != fg || background != bg)
        {
            style.color = Some(readable(color, background));
        }
    }
    (text, spans)
}

impl Console {
    pub(super) fn copy_selection(&self, cx: &mut App) {
        let text = self.selection.text(self.vt.screen());
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn rows(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let screen = self.vt.screen();
        (0..screen.size().0.get())
            .map(|row| {
                let (text, spans) = line(
                    screen,
                    row,
                    cx.theme().foreground,
                    cx.theme().background,
                    &self.selection,
                );
                let text = StyledText::new(text).with_highlights(spans);
                let layout = text.layout().clone();
                let at = move |s: &Self, position| {
                    let byte = layout.index_for_position(position).unwrap_or_else(|i| i);
                    let screen = s.vt.screen();
                    let mut col = column(screen, row, byte);
                    if let Some(cell) = screen.cell(row, col)
                        && let Some(left) = layout.position_for_index(byte)
                        && let Some(right) =
                            layout.position_for_index(byte + cell.contents().len().max(1))
                        && position.x > (left.x + right.x) / 2.
                    {
                        col += if cell.is_wide() { 2 } else { 1 };
                    }
                    (row, col.min(screen.size().1.get()))
                };
                let start = at.clone();
                div()
                    .flex_none()
                    .w_full()
                    .h(px(metrics(cx).0))
                    .whitespace_nowrap()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            let anchor = start(s, e.position);
                            s.selection = Selection {
                                anchor,
                                end: anchor,
                                dragging: true,
                            };
                            w.focus(&s.screen_focus, cx);
                            w.prevent_default();
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                        if s.selection.dragging && e.pressed_button == Some(MouseButton::Left) {
                            let end = at(s, e.position);
                            if s.selection.end != end {
                                s.selection.end = end;
                                cx.notify();
                            }
                        }
                    }))
                    .child(text)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{line, luminance, parser, readable, rgb};

    #[test]
    fn terminal_selection_respects_wide_cells_reverse_drag_and_soft_wrap() {
        use super::{Selection, column};
        let mut vt = parser();
        vt.set_size(4.try_into().unwrap(), 6.try_into().unwrap());
        vt.process("A中文Bcd\r\nend".as_bytes());
        let screen = vt.screen();
        assert_eq!(column(screen, 0, 1), 1);
        assert_eq!(column(screen, 0, 4), 3);
        assert_eq!(column(screen, 0, 7), 5);
        let mut selection = Selection {
            anchor: (2, 2),
            end: (0, 1),
            dragging: false,
        };
        assert_eq!(selection.text(screen), "中文Bcd\nen");
        selection.anchor = (0, 3);
        assert_eq!(selection.text(screen), "中");
    }

    #[test]
    fn ansi_colors_contrast_with_both_windows_themes() {
        for background in [0xffffff, 0x1e1e1e] {
            let bg = rgb(background).into();
            for foreground in [0xffff00, 0x00ff00, 0x0000ff, 0x808080, 0xffffff, 0] {
                let color = readable(rgb(foreground).into(), bg);
                let (x, y) = (luminance(color) + 0.05, luminance(bg) + 0.05);
                assert!(x.max(y) / x.min(y) >= 4.5);
            }
        }
    }

    #[test]
    fn fragmented_ansi_and_wide_glyphs_reply_only_to_device_queries() {
        let mut vt = parser();
        for byte in
            "中\x1b[31mA\x1b[0m\x1b[6n\x1b[?6n\x1b[5n\x1b[c\x1b[>c\x1b]52;c;YWJj\x07".bytes()
        {
            vt.process(&[byte]);
        }
        assert_eq!(
            vt.callbacks().0,
            "\x1b[1;4R\x1b[?1;4R\x1b[0n\x1b[?1;2c\x1b[>0;276;0c"
        );
        let (text, runs) = line(
            vt.screen(),
            0,
            rgb(0xffffff).into(),
            rgb(0).into(),
            &Default::default(),
        );
        assert_eq!(text.trim_end(), "中A");
        assert_eq!(runs[0].0, 0..3);
        assert_eq!(runs[1].0, 3..4);
        assert_eq!(
            runs[1].1.color,
            Some(readable(rgb(0xcd3131).into(), rgb(0).into()))
        );
        vt.process(b"\r\x1b[Kdone");
        assert_eq!(vt.screen().contents(), "done");
    }
}
