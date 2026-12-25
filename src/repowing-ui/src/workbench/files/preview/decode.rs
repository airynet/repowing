use super::*;
use av1oxide::avif::{AvifDecodeConfig, AvifPrepared};
use image::{
    AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};
use resvg::{tiny_skia, usvg};
use std::io::Cursor;

const MAX_SIDE: u32 = 8192;
const MAX_FRAMES: usize = 256;
const MAX_BYTES: usize = 128 * 1024 * 1024;

fn check_size(width: u32, height: u32, budget: u64) -> AppResult<()> {
    if !(1..=MAX_SIDE).contains(&width)
        || !(1..=MAX_SIDE).contains(&height)
        || u64::from(width) * u64::from(height) > budget
    {
        return Err(AppError::new("图片尺寸超限", format!("{width} × {height}")));
    }
    Ok(())
}

fn invalid(error: impl std::fmt::Display) -> AppError {
    AppError::new("图片损坏或尺寸超限", error.to_string())
}

impl Picture {
    pub(in crate::workbench::files) fn load(bytes: Vec<u8>, path: &str) -> AppResult<Self> {
        Self::decode(bytes, path, MAX_PIXELS, true)
    }

    // Inline illustrations use only the first frame and share one pixel budget.
    pub(super) fn read(root: &Path, path: &str, budget: u64) -> AppResult<Self> {
        Self::decode(git::read_file_preview(root, path)?, path, budget, false)
    }

    fn decode(bytes: Vec<u8>, path: &str, budget: u64, animate: bool) -> AppResult<Self> {
        match extension(path).as_str() {
            "svg" => return Self::svg(std::str::from_utf8(&bytes).map_err(invalid)?, budget),
            "avif" => return Self::avif(bytes, budget),
            _ => {}
        }
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(MAX_BYTES as u64);
        let format = ImageFormat::from_path(path).map_err(invalid)?;
        if animate && format == ImageFormat::Gif {
            let decoder = GifDecoder::new(Cursor::new(bytes)).map_err(invalid)?;
            return Self::animation(decoder, limits, budget);
        }
        if animate && format == ImageFormat::WebP {
            let decoder = WebPDecoder::new(Cursor::new(&bytes)).map_err(invalid)?;
            if decoder.has_animation() {
                return Self::animation(decoder, limits, budget);
            }
        }
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(invalid)?;
        let (width, height) = decoder.dimensions();
        check_size(width, height, budget)?;
        let orientation = decoder.orientation().map_err(invalid)?;
        let mut decoded = DynamicImage::from_decoder(decoder).map_err(invalid)?;
        decoded.apply_orientation(orientation);
        Ok(Self::from_pixels(decoded.into_rgba8()))
    }

    fn animation<'a>(
        mut decoder: impl ImageDecoder + AnimationDecoder<'a>,
        limits: Limits,
        budget: u64,
    ) -> AppResult<Self> {
        decoder.set_limits(limits).map_err(invalid)?;
        let (width, height) = decoder.dimensions();
        check_size(width, height, budget)?;
        let capacity = (budget / (u64::from(width) * u64::from(height))).min(MAX_FRAMES as u64);
        let mut frames = Vec::new();
        for frame in decoder.into_frames() {
            if frames.len() == capacity as usize {
                frames.truncate(1);
                return Ok(Self::from_frames(frames, true));
            }
            frames.push(frame.map_err(invalid)?);
        }
        if frames.is_empty() {
            return Err(invalid("图片没有可显示的帧"));
        }
        Ok(Self::from_frames(frames, false))
    }

    fn avif(bytes: Vec<u8>, budget: u64) -> AppResult<Self> {
        let config = AvifDecodeConfig {
            n_threads: 1,
            max_pixels: budget,
            allocation_limit: Some(MAX_BYTES),
            ..Default::default()
        };
        let prepared = AvifPrepared::from_vec(bytes, &config).map_err(invalid)?;
        check_size(prepared.info().width, prepared.info().height, budget)?;
        let rgba = prepared
            .decode_with(&config)
            .and_then(|image| image.to_rgba8())
            .map_err(invalid)?;
        let pixels = image::RgbaImage::from_raw(rgba.width, rgba.height, rgba.pixels)
            .ok_or_else(|| invalid("无法读取 AVIF 像素"))?;
        Ok(Self::from_pixels(pixels))
    }

    pub(super) fn svg(source: &str, budget: u64) -> AppResult<Self> {
        // An SVG must not open arbitrary paths or recursively decode embedded images.
        let mut options = usvg::Options {
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        };
        if source.contains("<text") || source.contains(":text") {
            options.fontdb = SYSTEM_FONTS.clone();
        }
        let tree = usvg::Tree::from_str(source, &options)
            .map_err(|error| AppError::new("无法解析 SVG", error.to_string()))?;
        let size = tree.size().to_int_size();
        let (width, height) = (size.width(), size.height());
        check_size(width, height, budget)?;
        let mut pixmap =
            tiny_skia::Pixmap::new(width, height).ok_or_else(|| invalid("无法创建 SVG 画布"))?;
        resvg::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let pixels = image::RgbaImage::from_raw(width, height, pixmap.take_demultiplied())
            .ok_or_else(|| invalid("无法读取 SVG 像素"))?;
        Ok(Self::from_pixels(pixels))
    }

    pub(in crate::workbench::files) fn from_pixels(pixels: image::RgbaImage) -> Self {
        Self::from_frames(vec![Frame::new(pixels)], false)
    }

    fn from_frames(mut frames: Vec<Frame>, limited: bool) -> Self {
        let (width, height) = frames[0].buffer().dimensions();
        for frame in &mut frames {
            for pixel in frame.buffer_mut().pixels_mut() {
                pixel.0.swap(0, 2); // GPUI expects BGRA.
            }
        }
        Self {
            image: Arc::new(RenderImage::new(frames)),
            width,
            height,
            limited,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_FRAMES, MAX_PIXELS, Markdown, Picture};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage, codecs::gif::GifEncoder};
    use std::io::Cursor;

    #[test]
    fn avif_checks_size_and_decodes_color() {
        // 8 × 8 red square encoded with ravif. The desktop only needs a decoder.
        let bytes = STANDARD.decode("AAAAGGZ0eXBhdmlmAAAAAG1pZjFtaWFmAAAA0m1ldGEAAAAAAAAAIWhkbHIAAAAAAAAAAHBpY3QAAAAAAAAAAAAAAAAAAAAADnBpdG0AAAAAAAEAAAAeaWxvYwAAAABEAAABAAEAAAABAAAA8gAAAC4AAAAjaWluZgAAAAAAAQAAABVpbmZlAgAAAAABAABhdjAxAAAAAFZpcHJwAAAAOGlwY28AAAAUaXNwZQAAAAAAAAAIAAAACAAAAAxhdjFDgT8AAAAAABBwaXhpAAAAAAMICAgAAAAWaXBtYQAAAAAAAAABAAEDAYIDAAAANm1kYXQSAAoIP8i/IQENBtAyIGWCL0MnE/zAACAAEAAAAAAAAAAABiaJWoy5NlD+ijbw").unwrap();
        let picture = Picture::avif(bytes.clone(), 64).unwrap();
        assert_eq!((picture.width, picture.height), (8, 8));
        let pixel = picture.image.as_bytes(0).unwrap();
        assert!(pixel[0] < 5 && pixel[1] < 5 && pixel[2] > 250 && pixel[3] == 255);
        assert!(Picture::avif(bytes, 63).is_err());
        assert!(Picture::avif(vec![1, 2, 3], 64).is_err());
    }

    #[test]
    fn svg_rejects_nested_images_and_retains_transparency() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("external.png");
        RgbaImage::from_pixel(1, 1, Rgba([0, 255, 0, 255]))
            .save(&file)
            .unwrap();
        let png = STANDARD.encode(std::fs::read(&file).unwrap());
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="3" height="1">
            <rect width="1" height="1" opacity="0.5" fill="red"/>
            <image x="1" href="{}" width="1" height="1"/>
            <image x="2" href="data:image/png;base64,{png}" width="1" height="1"/>
        </svg>"#,
            file.display()
        );
        let picture = Picture::svg(&svg, 3).unwrap();
        let bytes = picture.image.as_bytes(0).unwrap();
        assert_eq!(&bytes[..3], &[0, 0, 255]);
        assert!((127..=128).contains(&bytes[3]));
        assert_eq!(&bytes[4..], &[0; 8]);
        assert!(Picture::svg(&svg, 2).is_err());
        assert!(Picture::svg(&svg.replace("width=\"3\"", "width=\"8193\""), MAX_PIXELS).is_err());
        assert!(Picture::svg("<svg", MAX_PIXELS).is_err());

        for name in ["logo.svg", "unused.svg"] {
            std::fs::write(tmp.path().join(name), &svg).unwrap();
        }
        let doc = Markdown::read(
            tmp.path(),
            "README.md",
            "![图标][ABC]\n\n[abc]: logo.svg\n[unused]: unused.svg",
        );
        assert_eq!(doc.images.len(), 1);
        assert_eq!(doc.images["logo.svg"].as_bytes(0).unwrap(), bytes);
    }

    fn gif(count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let frames = (0..count).map(|n| {
            Frame::from_parts(
                RgbaImage::from_pixel(2, 1, Rgba([255, 0, n as u8, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(100 + n as u32 * 10, 1),
            )
        });
        GifEncoder::new(&mut bytes).encode_frames(frames).unwrap();
        bytes
    }

    // Wrap two lossless 2 × 1 WebP images in a RIFF animation container.
    fn webp() -> Vec<u8> {
        fn chunk(buf: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
            buf.extend_from_slice(name);
            buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
            buf.extend_from_slice(data);
            if data.len() % 2 == 1 {
                buf.push(0);
            }
        }
        let mut bytes = b"WEBP".to_vec();
        chunk(&mut bytes, b"VP8X", &[2, 0, 0, 0, 1, 0, 0, 0, 0, 0]);
        chunk(&mut bytes, b"ANIM", &[0; 6]);
        for n in [0, 1] {
            let mut encoded = Cursor::new(Vec::new());
            RgbaImage::from_pixel(2, 1, Rgba([255, 0, n, 255]))
                .write_to(&mut encoded, ImageFormat::WebP)
                .unwrap();
            let mut frame = vec![0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 100 + n * 10, 0, 0, 0];
            frame.extend_from_slice(&encoded.into_inner()[12..]);
            chunk(&mut bytes, b"ANMF", &frame);
        }
        let mut result = Vec::new();
        chunk(&mut result, b"RIFF", &bytes);
        result
    }

    #[test]
    fn reduced_motion_only_reports_paused_for_playable_animations() {
        for (name, bytes) in [("demo.gif", gif(2)), ("demo.webp", webp())] {
            let picture = Picture::decode(bytes.clone(), name, 4, true).unwrap();
            let normal = picture.description(false);
            assert!(normal.contains("2 帧") && !normal.contains("暂停"));
            assert!(picture.description(true).contains("已暂停（减少动态效果）"));
            assert_eq!(picture.description(false), normal);
            let fallback = Picture::decode(bytes.clone(), name, 3, true).unwrap();
            assert_eq!(fallback.description(true), "动图超限，仅显示首帧");
            let inline = Picture::decode(bytes, name, 4, false).unwrap();
            assert_eq!(inline.description(true), "静态预览");
        }
    }

    #[test]
    fn gif_and_webp_preserve_frame_order_delays_and_respect_limits() {
        for (name, bytes) in [("demo.gif", gif(2)), ("demo.webp", webp())] {
            let picture = Picture::decode(bytes.clone(), name, 4, true).unwrap();
            assert_eq!(picture.image.frame_count(), 2);
            assert!(!picture.limited);
            for n in [0, 1] {
                assert_eq!(
                    &picture.image.as_bytes(n).unwrap()[..4],
                    &[n as u8, 0, 255, 255]
                );
                assert_eq!(
                    picture.image.delay(n).numer_denom_ms(),
                    (100 + n as u32 * 10, 1)
                );
            }
            let inline = Picture::decode(bytes.clone(), name, 4, false).unwrap();
            assert_eq!(inline.image.frame_count(), 1);
            assert!(!inline.limited);
            let fallback = Picture::decode(bytes, name, 3, true).unwrap();
            assert_eq!(fallback.image.frame_count(), 1);
            assert!(fallback.limited);
            assert_eq!(fallback.image.as_bytes(0), picture.image.as_bytes(0));
        }
        let many = Picture::decode(gif(MAX_FRAMES + 1), "many.gif", MAX_PIXELS, true).unwrap();
        assert_eq!(many.image.frame_count(), 1);
        assert!(many.limited);
    }
}
