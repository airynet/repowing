mod fonts;

use super::*;
use hayro::{
    RenderCache,
    hayro_interpret::util::TransformExt,
    hayro_syntax::{LoadPdfError, Pdf},
    kurbo::Affine,
    vello_cpu::{self, Pixmap, RenderContext, color::palette::css::WHITE, peniko::ImageAlphaType},
};
use preview::Picture;
use std::sync::Arc;

#[cfg(test)]
impl Tab {
    pub(in crate::workbench) fn pdf_image(
        &self,
        cx: &App,
    ) -> (String, std::sync::Weak<RenderImage>) {
        let Mode::Pdf(view) = &self.mode else {
            panic!("expected a PDF preview")
        };
        let picture = view
            .picture
            .as_ref()
            .expect("expected rendered page")
            .read(cx);
        (view.status(), Arc::downgrade(&picture.image))
    }
}

pub(super) struct Viewer {
    document: Arc<Pdf>,
    page: usize,
    actual: bool,
    missing_font: bool,
    picture: Option<Entity<Picture>>,
    task: Option<Task<()>>,
    error: Option<String>,
}

impl Viewer {
    pub(super) fn open(bytes: Vec<u8>) -> AppResult<Self> {
        let pdf = std::panic::catch_unwind(|| Pdf::new(bytes))
            .map_err(|_| AppError::new("无法解析 PDF", ""))?
            .map_err(|error| {
                AppError::new(
                    match error {
                        LoadPdfError::Decryption(_) => "PDF 已加密，无法预览",
                        LoadPdfError::Invalid => "PDF 损坏或格式无效",
                    },
                    error.to_string(),
                )
            })?;
        if pdf.pages().is_empty() {
            return Err(AppError::new("PDF 没有可显示的页面", ""));
        }
        Ok(Self {
            document: Arc::new(pdf),
            page: 0,
            actual: false,
            missing_font: false,
            picture: None,
            task: None,
            error: None,
        })
    }

    pub(super) fn restore(&mut self, previous: &Self) {
        self.page = previous.page.min(self.document.pages().len() - 1);
        self.actual = previous.actual;
    }

    pub(super) fn request(&mut self, tab: EntityId, cx: &mut Context<Workbench>) {
        let document = self.document.clone();
        let page = self.page;
        self.error = None;
        self.missing_font = false;
        self.picture = None;
        let render = cx.background_executor().spawn(async move {
            // Malformed content streams should not unwind through the GPUI executor.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render_page(&document, page)
            }))
            .unwrap_or_else(|_| Err("无法渲染此页".into()))
        });
        // A tab owns its continuation. Closing, reloading or replacing it drops
        // the task. Page turns don't hold the Git lock or block other tabs.
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = render.await;
            let _ = this.update(cx, |s, cx| {
                let Some(Tab {
                    mode: Mode::Pdf(view),
                    ..
                }) = s
                    .tabs
                    .items
                    .iter_mut()
                    .find(|item| item.editor.entity_id() == tab)
                else {
                    return;
                };
                if view.page != page {
                    return;
                }
                view.task = None;
                match result {
                    Ok((picture, missing_font)) => {
                        view.missing_font = missing_font;
                        view.picture = Some(cx.new(|cx| {
                            cx.on_release(|p: &mut Picture, cx| {
                                cx.drop_image(p.image.clone(), None)
                            })
                            .detach();
                            picture
                        }))
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn status(&self) -> String {
        format!(
            "PDF 只读    ·    第 {} / {} 页    ·    {}{}",
            self.page + 1,
            self.document.pages().len(),
            if self.actual {
                "原始尺寸"
            } else {
                "适应窗口"
            },
            if self.missing_font {
                "    ·    缺少中日韩字体，部分文字可能无法显示"
            } else {
                ""
            }
        )
    }

    pub(super) fn header(
        &self,
        mut row: Div,
        tab: &Tab,
        busy: bool,
        cx: &mut Context<Workbench>,
    ) -> Div {
        let total = self.document.pages().len();
        let file = tab.path.clone();
        for (id, label, target, end) in [
            (
                "pdf-prev",
                "上一页",
                self.page.saturating_sub(1),
                self.page == 0,
            ),
            ("pdf-next", "下一页", self.page + 1, self.page + 1 >= total),
        ] {
            row = row.child(
                ui::button(id)
                    .small()
                    .label(label)
                    .disabled(busy || end || self.task.is_some())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(tab) = s.tabs.current_mut()
                            && let Mode::Pdf(view) = &mut tab.mode
                            && target < view.document.pages().len()
                        {
                            view.page = target;
                            view.request(tab.editor.entity_id(), cx);
                            cx.notify();
                        }
                    })),
            );
        }
        row.child(
            ui::button("pdf-size")
                .small()
                .label(if self.actual {
                    "适应窗口"
                } else {
                    "原始尺寸"
                })
                .disabled(busy || self.picture.is_none())
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(Tab {
                        mode: Mode::Pdf(view),
                        ..
                    }) = s.tabs.current_mut()
                    {
                        view.actual = !view.actual;
                        cx.notify();
                    }
                })),
        )
        .child(
            ui::button("pdf-hex")
                .small()
                .label("HEX")
                .disabled(busy)
                .on_click(
                    cx.listener(move |s, _, w, cx| s.load_file(file.clone(), Some(0), w, cx)),
                ),
        )
    }

    pub(super) fn panel(&self, cx: &App) -> AnyElement {
        let content = if let Some(image) = &self.picture {
            image.read(cx).panel(self.actual)
        } else {
            div()
                .p_3()
                .child(
                    self.error
                        .clone()
                        .unwrap_or_else(|| format!("正在渲染第 {} 页…", self.page + 1)),
                )
                .into_any_element()
        };
        div()
            .id("pdf-preview")
            .test_support()
            .size_full()
            .overflow_hidden()
            .child(content)
            .into_any_element()
    }
}

fn render_page(document: &Pdf, index: usize) -> Result<(Picture, bool), String> {
    let page = document.pages().get(index).ok_or("PDF 页码无效")?;
    let (width, height) = page.render_dimensions();
    // Page dimensions are in user space. Match the PDF.js viewport and
    // round the bitmap up without stretching the page to whole pixels.
    let unit = page
        .raw()
        .get::<f64>(b"UserUnit")
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(1.0);
    const MAX_EDGE: f64 = 2000.0;
    let scale = (MAX_EDGE / f64::from(width.max(height))).min(2.0 * unit);
    let dimensions = [width, height].map(|side| f64::from(side) * scale);
    if !dimensions.into_iter().all(|n| n.is_finite() && n > 0.0) {
        return Err("PDF 页面尺寸无效".into());
    }
    let [width, height] = dimensions.map(|n| n.ceil().min(MAX_EDGE) as u16);
    let mut context = RenderContext::new(width, height);
    let fonts = fonts::PageFonts::new(&preview::SYSTEM_FONTS);
    hayro::render_into(
        page,
        &RenderCache::new(),
        &fonts.settings,
        // PDF.js draws glyph outlines at fractional PDF coordinates. Both
        // hinting and Hayro's bitmap cache round the baseline independently.
        // Keep the outline cache and let the rasterizer position each glyph.
        &hayro::RenderSettings {
            hinting: false,
            glyph_caching: false,
            ..Default::default()
        },
        &mut context,
        Affine::scale(scale) * page.initial_transform(true).to_kurbo(),
    );
    context.flush();
    let mut pixmap = Pixmap::new(width, height);
    context.render_with(
        &mut pixmap,
        &mut vello_cpu::Resources::default(),
        vello_cpu::RasterizerSettings {
            target_init: vello_cpu::TargetInit::Clear(WHITE),
            ..Default::default()
        },
    );
    let pixels = image::RgbaImage::from_raw(
        pixmap.width().into(),
        pixmap.height().into(),
        pixmap.take_rgba8(ImageAlphaType::Alpha),
    )
    .ok_or("无法读取 PDF 页面像素")?;
    Ok((Picture::from_pixels(pixels), fonts.missing()))
}
