mod decode;

use super::*;
use gpui_kit::component::text::TextView;
use markdown::mdast::Node;
use resvg::usvg::fontdb::Database;
use std::sync::{Arc, LazyLock};

// Only SVG text and unembedded CJK fonts need to enumerate the host's fonts.
pub(super) static SYSTEM_FONTS: LazyLock<Arc<Database>> = LazyLock::new(|| {
    let mut fonts = Database::new();
    fonts.load_system_fonts();
    Arc::new(fonts)
});

// Limit both the decoded surface and the total set of illustrations per document.
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_IMAGES: usize = 8;

pub(super) fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase()
}

pub(super) fn raster(path: &str) -> bool {
    raster_extension(&extension(path))
}

fn raster_extension(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "avif"
    )
}

pub(super) fn inline(ext: &str) -> bool {
    matches!(ext, "md" | "markdown" | "mdx" | "svg")
}

pub(super) fn supported(ext: &str) -> bool {
    inline(ext) || ext == "pdf" || raster_extension(ext)
}

pub(super) fn default_method(ext: &str) -> OpenMethod {
    if matches!(ext, "md" | "markdown" | "pdf") || raster_extension(ext) {
        OpenMethod::Preview
    } else {
        OpenMethod::Editor
    }
}

pub(super) struct Picture {
    pub image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
    limited: bool,
}

impl Picture {
    pub(super) fn description(&self, reduce_motion: bool) -> String {
        if self.limited {
            "动图超限，仅显示首帧".into()
        } else if self.image.frame_count() > 1 {
            let mut label = format!("动图    ·    {} 帧", self.image.frame_count());
            if reduce_motion {
                label.push_str("    ·    已暂停（减少动态效果）");
            }
            label
        } else {
            "静态预览".into()
        }
    }

    pub(super) fn panel(&self, actual: bool) -> AnyElement {
        let image = self.image.clone();
        let id = ("picture", image.id.0);
        let container = div()
            .id("image-preview")
            .test_support()
            .size_full()
            .overflow_hidden();
        if actual {
            container
                .overflow_scroll()
                .child(
                    img(image)
                        .id(id)
                        .flex_none()
                        .w(px(self.width as f32))
                        .h(px(self.height as f32)),
                )
                .into_any_element()
        } else {
            // Bound the image by the viewport, independent of its intrinsic ratio.
            // The ID also lets GPUI advance animation frames in active windows.
            container
                .p_3()
                .child(
                    div().relative().size_full().child(
                        img(image)
                            .id(id)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::ScaleDown),
                    ),
                )
                .into_any_element()
        }
    }
}

// Resolve URLs as repository-relative paths, never as system paths or network resources.
// The shared service also rejects symlinks, Git metadata and nested repositories.
fn local_image(file: &str, url: &str) -> Option<String> {
    let raw = url.split(['?', '#']).next()?;
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    if decoded.starts_with('/')
        || decoded.contains([':', '\\'])
        || decoded.chars().any(char::is_control)
    {
        return None;
    }
    let mut parts: Vec<_> = file.split('/').collect();
    parts.pop()?;
    for component in decoded.split('/') {
        match component {
            ".." => {
                parts.pop()?;
            }
            "" | "." => {}
            name if name.eq_ignore_ascii_case(".git") => return None,
            name => parts.push(name),
        }
    }
    let path = parts.join("/");
    (raster(&path) || extension(&path) == "svg").then_some(path)
}

#[derive(Default)]
pub(super) struct Markdown {
    images: Arc<HashMap<String, Arc<RenderImage>>>,
}

impl Markdown {
    pub(super) fn read(root: &Path, file: &str, source: &str) -> Self {
        if !source.contains("![") {
            return Self::default();
        }
        let Ok(tree) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) else {
            return Self::default();
        };
        let mut definitions = HashMap::new();
        let mut illustrations = Vec::new();
        let mut nodes = vec![&tree];
        while let Some(node) = nodes.pop() {
            match node {
                Node::Definition(def) => {
                    definitions.entry(&def.identifier).or_insert(&def.url);
                }
                Node::Image(_) | Node::ImageReference(_) => illustrations.push(node),
                _ => {}
            }
            if let Some(children) = node.children() {
                nodes.extend(children.iter().rev());
            }
        }
        let mut remaining = MAX_PIXELS;
        let mut attempted = std::collections::HashSet::new();
        let mut images = HashMap::new();
        for node in illustrations {
            if attempted.len() >= MAX_IMAGES || remaining == 0 {
                break;
            }
            let url = match node {
                Node::Image(image) => Some(&image.url),
                Node::ImageReference(image) => definitions.get(&image.identifier).copied(),
                _ => None,
            };
            if let Some(url) = url
                && let Some(path) = local_image(file, url)
                && attempted.insert(url)
                && let Ok(picture) = Picture::read(root, &path, remaining)
            {
                remaining -= u64::from(picture.width) * u64::from(picture.height);
                images.insert(url.clone(), picture.image);
            }
        }
        Self {
            images: Arc::new(images),
        }
    }

    pub(super) fn panel(&self, tab: &Tab, cx: &App) -> AnyElement {
        let images = self.images.clone();
        div()
            .id("markdown-preview")
            .test_support()
            .size_full()
            .overflow_hidden()
            .px_4()
            .py_2()
            .child(
                TextView::markdown(
                    ("markdown", tab.editor.entity_id()),
                    tab.editor.read(cx).value(),
                )
                .size_full()
                .selectable(true)
                .scrollable(true)
                .on_link_click(|_, _, _, cx| cx.stop_propagation())
                .image_source(move |uri| {
                    images
                        .get(uri.as_str())
                        .cloned()
                        .map(ImageSource::Render)
                        .unwrap_or_else(|| {
                            ImageSource::Custom(Arc::new(|_, _| {
                                Some(Err(ImageCacheError::Asset("图片不可用".into())))
                            }))
                        })
                }),
            )
            .into_any_element()
    }
}

pub(super) enum Inline {
    Markdown(Markdown),
    Svg(Picture),
}

impl Inline {
    pub(super) fn read(root: &Path, file: &str, source: &str) -> AppResult<Self> {
        match extension(file).as_str() {
            "svg" => Picture::svg(source, MAX_PIXELS).map(Self::Svg),
            "md" | "markdown" | "mdx" => Ok(Self::Markdown(Markdown::read(root, file, source))),
            _ => Err(AppError::new("此文件不支持预览", file)),
        }
    }

    pub(super) fn attach(self, cx: &mut Context<Workbench>) -> Entity<Self> {
        cx.new(|cx| {
            cx.on_release(|doc: &mut Self, cx| match doc {
                Self::Svg(picture) => cx.drop_image(picture.image.clone(), None),
                Self::Markdown(doc) => {
                    for image in doc.images.values() {
                        cx.drop_image(image.clone(), None);
                    }
                }
            })
            .detach();
            self
        })
    }

    pub(super) fn panel(&self, tab: &Tab, cx: &App) -> AnyElement {
        match self {
            Self::Markdown(doc) => doc.panel(tab, cx),
            Self::Svg(picture) => picture.panel(false),
        }
    }
}

impl Workbench {
    pub(super) fn toggle_preview(
        &mut self,
        remember: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view_load = None;
        let Some(tab) = self.tabs.current_mut() else {
            return;
        };
        if tab.inline.take().is_some() {
            if remember {
                let path = tab.path.clone();
                self.remember_open_method(&path, OpenMethod::Editor, cx);
            }
            cx.notify();
            return;
        }
        let path = tab.path.clone();
        let editor = tab.editor.clone();
        let source = editor.read(cx).value();
        let expected = source.clone();
        self.load(
            "正在准备预览…",
            w,
            cx,
            move |root| Inline::read(root, &path, &source),
            move |s, doc, _, cx| {
                if editor.read(cx).is_composing() || editor.read(cx).value() != expected {
                    return;
                }
                if let Some(tab) = s.tabs.items.iter_mut().find(|t| t.editor == editor) {
                    tab.inline = Some(doc.attach(cx));
                    if remember {
                        let path = tab.path.clone();
                        s.remember_open_method(&path, OpenMethod::Preview, cx);
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_IMAGES, Markdown, Picture, local_image};

    #[test]
    fn markdown_images_are_local_bounded_and_bgra() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let file = "docs/README.md";
        for unsafe_url in [
            "https://example.invalid/test.png",
            "file:///c:/test.png",
            "//host/test.png",
            "data:image/png;base64,AAAA",
            "C:%5cfoo.png",
            "%2Ftest.png",
            "..%2f../test.png",
            "../.GiT/test.png",
            "../test.txt",
            "x%00.png",
        ] {
            assert_eq!(local_image(file, unsafe_url), None, "{unsafe_url}");
        }
        image::RgbImage::from_pixel(3, 2, image::Rgb([1, 2, 3]))
            .save(root.join("图 片.png"))
            .unwrap();
        let url = "../图%20片.png?rev=1#test";
        let doc = Markdown::read(
            root,
            file,
            &format!("![配图]({url})\n![外部](https://example.invalid/x.png)"),
        );
        assert_eq!(doc.images.len(), 1);
        assert_eq!(&doc.images[url].as_bytes(0).unwrap()[..4], &[3, 2, 1, 255]);
        assert!(Picture::read(root, "图 片.png", 5).is_err());
        let many = (0..12)
            .map(|n| format!("![图](../图%20片.png?{n})\n"))
            .collect::<String>();
        assert_eq!(Markdown::read(root, file, &many).images.len(), MAX_IMAGES);
    }
}
