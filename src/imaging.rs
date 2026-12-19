use crate::{codecs::Preview, metadata::Metadata};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops};
use rayon::prelude::*;
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
    sync::Arc,
};

pub const MAX_PIXELS: u64 = 128 * 1024 * 1024;
#[derive(Debug)]
pub struct Pixels {
    pub image: RgbaImage,
    pub has_alpha: bool,
    pub histogram: [[u64; 256]; 3],
}
impl Pixels {
    pub fn new(image: RgbaImage) -> Self {
        let (histogram, has_alpha) = image
            .as_raw()
            .par_chunks(4 * 65536)
            .map(|chunk| {
                let mut bins = [[0u64; 256]; 3];
                let mut transparent = false;
                for p in chunk.as_chunks::<4>().0 {
                    transparent |= p[3] != 255;
                    for c in 0..3 {
                        bins[c][p[c] as usize] += 1;
                    }
                }
                (bins, transparent)
            })
            .reduce(
                || ([[0; 256]; 3], false),
                |(mut a, ta), (b, tb)| {
                    for c in 0..3 {
                        for i in 0..256 {
                            a[c][i] += b[c][i];
                        }
                    }
                    (a, ta || tb)
                },
            );
        Self {
            image,
            histogram,
            has_alpha,
        }
    }
}
pub struct Loaded {
    pub pixels: Arc<Pixels>,
    pub metadata: Metadata,
    /// The palette indices behind [`Self::pixels`], for formats that store them.
    pub indexed: Option<Arc<crate::retro::Indexed>>,
}

/// The frames of an animated image, each the whole canvas with earlier frames composited.
pub struct Animation {
    pub frames: Vec<image::Frame>,
    /// Whether any frame has a transparent pixel.
    pub has_alpha: bool,
}

/// Decodes every frame of an animated GIF, WebP or PNG; `None` for any other image, or once
/// `wanted` turns false, which it is asked between frames.
///
/// # Errors
///
/// Returns a message when a frame does not decode, or when the frames together would take more
/// memory than one image may.
// shortcut: frames ignore EXIF orientation, which animated WebPs practically never carry; apply it per frame if one does.
pub fn animation(path: &Path, wanted: &dyn Fn() -> bool) -> Result<Option<Animation>, String> {
    use image::{
        AnimationDecoder, ImageFormat,
        codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    };
    let error = |e: image::ImageError| e.to_string();
    let reader = ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let format = reader.format();
    let reader = reader.into_inner();
    let frames = match format {
        Some(ImageFormat::Gif) => GifDecoder::new(reader).map_err(error)?.into_frames(),
        Some(ImageFormat::WebP) => {
            let decoder = WebPDecoder::new(reader).map_err(error)?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            decoder.into_frames()
        }
        Some(ImageFormat::Png) => {
            let decoder = PngDecoder::new(reader).map_err(error)?;
            if !decoder.is_apng().map_err(error)? {
                return Ok(None);
            }
            decoder.apng().map_err(error)?.into_frames()
        }
        _ => return Ok(None),
    };
    let mut budget = MAX_PIXELS * 8;
    let mut collected = Vec::new();
    for frame in frames {
        if !wanted() {
            return Ok(None);
        }
        let frame = frame.map_err(error)?;
        let (w, h) = frame.buffer().dimensions();
        budget = budget
            .checked_sub(u64::from(w) * u64::from(h) * 4)
            .ok_or("The animation is too large to play")?;
        collected.push(frame);
    }
    if collected.len() < 2 {
        return Ok(None);
    }
    let has_alpha = collected
        .iter()
        .any(|f| f.buffer().pixels().any(|p| p[3] != 255));
    Ok(Some(Animation {
        frames: collected,
        has_alpha,
    }))
}

fn from_decoder(
    mut decoder: impl ImageDecoder,
    format: &str,
    mime: &str,
    preview: Preview<'_>,
) -> Result<Loaded, String> {
    let (w, h) = decoder.dimensions();
    validate_size(w, h)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    decoder.set_limits(limits).map_err(|e| e.to_string())?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut metadata = Metadata::new(
        format,
        mime,
        w,
        h,
        format!("{:?}", decoder.original_color_type()),
    );
    match decoder.exif_metadata() {
        Ok(Some(raw)) => {
            if let Some(exif) = metadata.read_exif(raw)
                && let Some(show) = preview
                && w.max(h) > 1024
                && let Some(mut thumb) = jpeg_thumbnail(&exif)
            {
                thumb.apply_orientation(orientation);
                show(thumb);
            }
        }
        Err(e) => metadata.warning = Some(e.to_string()),
        Ok(None) => {}
    }
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    Ok(Loaded {
        pixels: Arc::new(Pixels::new(image.into_rgba8())),
        metadata,
        indexed: None,
    })
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    crate::codecs::Registry::default().load(path)
}
pub fn load_standard(path: &Path, preview: Preview<'_>) -> Result<Loaded, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let format = reader.format().ok_or("Unknown image format")?;
    let mut loaded = from_decoder(
        reader.into_decoder().map_err(|e| e.to_string())?,
        &format!("{format:?}").to_uppercase(),
        format.to_mime_type(),
        preview,
    )?;
    // `image` hides PNG text chunks, so read the header again. Text metadata is best-effort.
    // shortcut: read_info stops at the first IDAT, so text chunks after image data are missed; scan the whole file if a generator writes them there.
    if format == image::ImageFormat::Png
        && let Ok(png) = File::open(path)
            .map_err(png::DecodingError::from)
            .and_then(|file| png::Decoder::new(BufReader::new(file)).read_info())
    {
        loaded.metadata.read_png_text(png.info());
    }
    Ok(loaded)
}
pub fn load_jxl(path: &Path, preview: Preview<'_>) -> Result<Loaded, String> {
    from_decoder(
        jxl_oxide::integration::JxlDecoder::new(BufReader::new(
            File::open(path).map_err(|e| e.to_string())?,
        ))
        .map_err(|e| e.to_string())?,
        "JPEG XL",
        "image/jxl",
        preview,
    )
}
fn jpeg_thumbnail(exif: &exif::Exif) -> Option<DynamicImage> {
    let get = |tag| exif.get_field(tag, exif::In::THUMBNAIL)?.value.get_uint(0);
    let offset = get(exif::Tag::JPEGInterchangeFormat)? as usize;
    let length = get(exif::Tag::JPEGInterchangeFormatLength)? as usize;
    let bytes = exif.buf().get(offset..offset.checked_add(length)?)?;
    decode_thumbnail(bytes)
}

fn decode_thumbnail(bytes: &[u8]) -> Option<DynamicImage> {
    let decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    if w.max(h) > 1024 {
        return None;
    }
    DynamicImage::from_decoder(decoder).ok()
}

fn read_encoded(path: &Path, format: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    const LIMIT: u64 = 256 * 1024 * 1024;
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err(format!("{format} exceeds the 256 MiB encoded input limit"));
    }
    Ok(bytes)
}

pub fn load_insp(path: &Path, preview: Preview<'_>) -> Result<Loaded, String> {
    let bytes = read_encoded(path, "INSP")?;
    let decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes))
        .map_err(|e| format!("Invalid INSP image: {e}"))?;
    let mut loaded = from_decoder(decoder, "INSP", "image/jpeg", preview)?;
    let (w, h) = loaded.pixels.image.dimensions();
    loaded.metadata.lenses = crate::insta::DualFisheye::read(&bytes, w, h);
    Ok(loaded)
}

pub fn load_psd(path: &Path, preview: Preview<'_>) -> Result<Loaded, String> {
    use rust_motion_psd::{PsdFile, resources::ids};

    let psd = PsdFile::from_bytes(&read_encoded(path, "Photoshop")?)
        .map_err(|e| format!("Cannot read Photoshop document: {e}"))?;
    let header = &psd.header;
    validate_size(header.width, header.height)?;
    let plane_bytes = header.row_bytes() as u64 * u64::from(header.height);
    if plane_bytes * u64::from(header.channels) > MAX_PIXELS * 8 {
        return Err("Photoshop composite exceeds the 1 GiB decoded channel limit".into());
    }
    if psd.has_real_merged_data() == Some(false) {
        return Err("No saved composite. Save the document with Maximize Compatibility enabled in Photoshop.".into());
    }
    // Resource 1036 has a 28-byte thumbnail header followed by JPEG data.
    if let Some(show) = preview
        && let Some(resource) = psd.resource(ids::THUMBNAIL)
        && let Some(image) = resource.data.get(28..).and_then(decode_thumbnail)
    {
        show(image);
    }
    let mut metadata = Metadata::new(
        if header.version.is_psb() {
            "PSB"
        } else {
            "PSD"
        },
        "image/vnd.adobe.photoshop",
        header.width,
        header.height,
        format!("{:?} · {} bit", header.color_mode, header.depth),
    );
    if let Some(exif) = psd.resource(ids::EXIF) {
        metadata.read_exif(exif.data.clone());
    }
    let composite = psd
        .composite_rgba8()
        .map_err(|e| format!("Cannot decode Photoshop composite: {e}"))?;
    let image = RgbaImage::from_raw(composite.width, composite.height, composite.data)
        .ok_or("Invalid Photoshop composite size")?;
    Ok(Loaded {
        pixels: Arc::new(Pixels::new(image)),
        metadata,
        indexed: None,
    })
}

pub fn load_raw(path: &Path, preview: Preview<'_>) -> Result<Loaded, String> {
    use rawler::{imgop::develop::RawDevelop, rawsource::RawSource};
    // Share one bounded read between the camera decoder and TIFF/EXIF reader.
    let bytes = read_encoded(path, "RAW")?;
    let orientation = Orientation::from_exif_chunk(&bytes).unwrap_or(Orientation::NoTransforms);
    let data = Arc::new(bytes);
    let source = RawSource::new_from_shared_vec(data.clone()).with_path(path);
    let decoder = rawler::get_decoder(&source).map_err(|e| e.to_string())?;
    let params = Default::default();
    // A dummy decode reads sensor dimensions without allocating the mosaic.
    let info = decoder
        .raw_image(&source, &params, true)
        .map_err(|e| e.to_string())?;
    validate_size(info.width as u32, info.height as u32)?;
    if let Some(show) = preview
        && let Ok(Some(mut image)) = decoder.preview_image(&source, &params)
        && validate_size(image.width(), image.height()).is_ok()
    {
        if image.width().max(image.height()) > 1024 {
            image = image.thumbnail(1024, 1024);
        }
        image.apply_orientation(orientation);
        show(image);
    }
    drop(info);
    let raw = decoder
        .raw_image(&source, &params, false)
        .map_err(|e| e.to_string())?;
    drop(decoder);
    drop(source);
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "dng" => "image/x-adobe-dng",
        "cr2" => "image/x-canon-cr2",
        "arw" => "image/x-sony-arw",
        "nrw" => "image/x-nikon-nrw",
        _ => "image/x-nikon-nef",
    };
    let mut metadata = Metadata::new(
        &ext.to_ascii_uppercase(),
        mime,
        raw.width as u32,
        raw.height as u32,
        "Camera RAW".into(),
    );
    if ext == "dng" && raw.model.starts_with("Insta360") {
        metadata.lenses = crate::insta::DualFisheye::read(&data, metadata.width, metadata.height);
    }
    metadata.read_exif(Arc::unwrap_or_clone(data));
    let developed = RawDevelop::default()
        .develop_intermediate(&raw)
        .map_err(|e| e.to_string())?;
    drop(raw);
    let dim = developed.dim();
    validate_size(dim.w as u32, dim.h as u32)?;
    // The usual camera output is already gamma-corrected RGB. Convert it
    // directly to the display format without a second float copy and RGB16 buffer.
    let mut image = match developed {
        rawler::imgop::develop::Intermediate::ThreeColor(rgb) => {
            let mut out = RgbaImage::new(dim.w as u32, dim.h as u32);
            out.par_chunks_exact_mut(4)
                .zip_eq(rgb.data.par_iter())
                .for_each(|(dst, src)| {
                    let [r, g, b] = src.map(|v| (v * 255. + 0.5) as u8);
                    dst.copy_from_slice(&[r, g, b, 255]);
                });
            DynamicImage::ImageRgba8(out)
        }
        other => other
            .to_dynamic_image()
            .ok_or("Invalid developed RAW image")?,
    };
    image.apply_orientation(orientation);
    Ok(Loaded {
        pixels: Arc::new(Pixels::new(image.into_rgba8())),
        metadata,
        indexed: None,
    })
}

pub fn load_avif(path: &Path, _: Preview<'_>) -> Result<Loaded, String> {
    let data = read_encoded(path, "AVIF")?;
    // Validate AV1 sequence dimensions before rav1d can allocate its frame buffers.
    let parsed = avif_parse::read_avif(&mut data.as_slice()).map_err(|e| e.to_string())?;
    let header = parsed.primary_item_metadata().map_err(|e| e.to_string())?;
    validate_size(header.max_frame_width.get(), header.max_frame_height.get())?;
    if let Some(alpha) = parsed.alpha_item_metadata().map_err(|e| e.to_string())? {
        validate_size(alpha.max_frame_width.get(), alpha.max_frame_height.get())?;
    }
    let alpha = parsed.alpha_item.is_some();
    drop(parsed);
    let decoded = avif_decode::Decoder::from_avif(&data)
        .and_then(|d| d.to_image())
        .map_err(|e| e.to_string())?;
    macro_rules! convert {
        ($img:expr, $pixel:expr) => {{
            let img = $img;
            let (w, h) = (
                u32::try_from(img.width()).map_err(|e| e.to_string())?,
                u32::try_from(img.height()).map_err(|e| e.to_string())?,
            );
            validate_size(w, h)?;
            let mut out = RgbaImage::new(w, h);
            for (to, p) in out.pixels_mut().zip(img.pixels()) {
                *to = image::Rgba(($pixel)(p));
            }
            out
        }};
    }
    let image = match decoded {
        avif_decode::Image::Rgb8(i) => convert!(i, |p: rgb::RGB8| [p.r, p.g, p.b, 255]),
        avif_decode::Image::Rgba8(i) => convert!(i, |p: rgb::RGBA8| [p.r, p.g, p.b, p.a]),
        avif_decode::Image::Rgb16(i) => convert!(i, |p: rgb::RGB16| [
            (p.r >> 8) as u8,
            (p.g >> 8) as u8,
            (p.b >> 8) as u8,
            255
        ]),
        avif_decode::Image::Rgba16(i) => convert!(i, |p: rgb::RGBA16| [
            (p.r >> 8) as u8,
            (p.g >> 8) as u8,
            (p.b >> 8) as u8,
            (p.a >> 8) as u8
        ]),
        avif_decode::Image::Gray8(i) => {
            convert!(i, |p: rgb::Gray<u8>| [p.value(), p.value(), p.value(), 255])
        }
        avif_decode::Image::Gray16(i) => convert!(i, |p: rgb::Gray<u16>| [
            (p.value() >> 8) as u8,
            (p.value() >> 8) as u8,
            (p.value() >> 8) as u8,
            255
        ]),
    };
    let channels = if header.monochrome { "Gray" } else { "YUV" };
    let mut metadata = Metadata::new(
        "AVIF",
        "image/avif",
        image.width(),
        image.height(),
        format!(
            "{channels}{} · {} bit",
            if alpha { " + alpha" } else { "" },
            header.bit_depth
        ),
    );
    metadata.warning = Some("EXIF reading is unavailable for AVIF.".into());
    Ok(Loaded {
        pixels: Arc::new(Pixels::new(image)),
        metadata,
        indexed: None,
    })
}

pub fn validate_size(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        Err("Dimensions must be positive and at most 128 megapixels".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub enum Edit {
    FlipH,
    FlipV,
    Left,
    Right,
    Resize(u32, u32),
    Crop(u32, u32, u32, u32),
    Grayscale,
    Invert,
    Brightness(i32),
    Contrast(f32),
    /// Tone curves, compiled; applied as one edit and one undo step.
    Curves(Arc<crate::curves::Mapping>),
}
pub fn edit(source: &RgbaImage, op: Edit) -> Result<Arc<Pixels>, String> {
    let image = match op {
        Edit::FlipH => imageops::flip_horizontal(source),
        Edit::FlipV => imageops::flip_vertical(source),
        Edit::Left => imageops::rotate270(source),
        Edit::Right => imageops::rotate90(source),
        Edit::Resize(w, h) => {
            validate_size(w, h)?;
            imageops::resize(source, w, h, imageops::FilterType::Lanczos3)
        }
        Edit::Crop(x, y, w, h) => {
            validate_size(w, h)?;
            if x.checked_add(w).is_none_or(|v| v > source.width())
                || y.checked_add(h).is_none_or(|v| v > source.height())
            {
                return Err("Crop lies outside the image".into());
            }
            imageops::crop_imm(source, x, y, w, h).to_image()
        }
        Edit::Grayscale => DynamicImage::ImageRgba8(source.clone())
            .grayscale()
            .to_rgba8(),
        Edit::Invert => {
            let mut out = source.clone();
            imageops::invert(&mut out);
            out
        }
        Edit::Brightness(v) => imageops::brighten(source, v),
        Edit::Contrast(v) => imageops::contrast(source, v),
        Edit::Curves(mapping) => mapping.apply(source),
    };
    Ok(Arc::new(Pixels::new(image)))
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ExportFormat {
    Png,
    Jpeg,
    Webp,
    Avif,
    Tiff,
    Bmp,
    Gif,
    Qoi,
    Tga,
}
impl ExportFormat {
    fn image_format(self) -> image::ImageFormat {
        match self {
            Self::Png => image::ImageFormat::Png,
            Self::Jpeg => image::ImageFormat::Jpeg,
            Self::Webp => image::ImageFormat::WebP,
            Self::Avif => image::ImageFormat::Avif,
            Self::Tiff => image::ImageFormat::Tiff,
            Self::Bmp => image::ImageFormat::Bmp,
            Self::Gif => image::ImageFormat::Gif,
            Self::Qoi => image::ImageFormat::Qoi,
            Self::Tga => image::ImageFormat::Tga,
        }
    }
}

/// Encode beside the destination, flush, then atomically replace it. A failed encode never truncates the original.
pub fn save(
    path: &Path,
    pixels: &Pixels,
    codec: crate::codecs::Codec,
    options: crate::codecs::ExportOptions,
    overwrite: bool,
) -> Result<(), String> {
    let encoder = codec.encode.ok_or("This format is read-only")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    {
        let mut out = BufWriter::new(temp.as_file_mut());
        encoder(&mut out, pixels, options)?;
        out.flush().map_err(|e| e.to_string())?;
    }
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    if overwrite {
        temp.persist(path).map_err(|e| e.error.to_string())?;
    } else {
        temp.persist_noclobber(path)
            .map_err(|e| e.error.to_string())?;
    }
    Ok(())
}

/// Encodes `rgb` as a baseline JPEG with Huffman tables fitted to the image, about 5 % smaller
/// than the default encoder at the same quality.
///
/// Progressive encoding is left off: with this encoder it made photos larger, not smaller.
/// Decoding these files needs zune-jpeg 0.5.16 or later, which reads the non-interleaved scans
/// the encoder writes for them; the round-trip test guards that.
fn optimized_jpeg(
    out: &mut dyn std::io::Write,
    rgb: &image::RgbImage,
    quality: u8,
) -> Result<(), String> {
    let too_large = || {
        format!(
            "JPEG allows at most 65535 × 65535 pixels, not {} × {}",
            rgb.width(),
            rgb.height()
        )
    };
    let width = u16::try_from(rgb.width()).map_err(|_| too_large())?;
    let height = u16::try_from(rgb.height()).map_err(|_| too_large())?;
    let mut encoder = jpeg_encoder::Encoder::new(out, quality);
    encoder.set_optimized_huffman_tables(true);
    encoder
        .encode(rgb.as_raw(), width, height, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| e.to_string())
}

/// After how long [`optimized_png`] starts no new trial for a smaller PNG. A 24 MP image needs
/// about 9 s on 4 cores in total.
const PNG_OPTIMIZE_TIME: std::time::Duration = std::time::Duration::from_secs(15);

/// Encodes `img` as the smallest PNG oxipng finds at its default level: it reduces the image to
/// grayscale, a palette or no alpha channel where that loses nothing, tries the row filters and
/// compresses with libdeflate.
///
/// No new trials start after [`PNG_OPTIMIZE_TIME`], and the best PNG found by then is kept. A
/// trial already running finishes first, so the limit is a soft one: on the largest images a
/// save can take noticeably longer. oxipng also works on its own copy of the pixels plus
/// candidate buffers, so it needs a few times the image's size in memory while it runs.
fn optimized_png(img: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let raw = oxipng::RawImage::new(
        img.width(),
        img.height(),
        oxipng::ColorType::RGBA,
        oxipng::BitDepth::Eight,
        img.as_raw().clone(),
    )
    .map_err(|e| e.to_string())?;
    let options = oxipng::Options {
        timeout: Some(PNG_OPTIMIZE_TIME),
        ..oxipng::Options::from_preset(2)
    };
    raw.create_optimized_png(&options)
        .map_err(|e| e.to_string())
}

pub(crate) fn encode(
    out: &mut dyn crate::codecs::WriteSeek,
    pixels: &Pixels,
    format: ExportFormat,
    options: crate::codecs::ExportOptions,
) -> Result<(), String> {
    let img = &pixels.image;
    let quality = options.quality;
    let optimize = options.optimize;
    match format {
        ExportFormat::Jpeg => {
            let mut rgb = image::RgbImage::new(img.width(), img.height());
            for (dst, src) in rgb.pixels_mut().zip(img.pixels()) {
                let a = u32::from(src[3]);
                *dst = image::Rgb(std::array::from_fn(|c| {
                    ((u32::from(src[c]) * a + 255 * (255 - a) + 127) / 255) as u8
                }));
            }
            if optimize {
                optimized_jpeg(&mut *out, &rgb, quality)?;
            } else {
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut *out, quality)
                    .encode_image(&rgb)
                    .map_err(|e| e.to_string())?;
            }
        }
        ExportFormat::Png if optimize => {
            out.write_all(&optimized_png(img)?)
                .map_err(|e| e.to_string())?;
        }
        ExportFormat::Png => {
            use image::ImageEncoder;
            image::codecs::png::PngEncoder::new_with_quality(
                &mut *out,
                if optimize {
                    image::codecs::png::CompressionType::Best
                } else {
                    image::codecs::png::CompressionType::Fast
                },
                image::codecs::png::FilterType::Adaptive,
            )
            .write_image(
                img.as_raw(),
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| e.to_string())?;
        }
        ExportFormat::Avif => {
            use image::ImageEncoder;
            image::codecs::avif::AvifEncoder::new_with_speed_quality(
                &mut *out,
                if optimize { 3 } else { 8 },
                quality,
            )
            .write_image(
                img.as_raw(),
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| e.to_string())?;
        }
        _ => DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut *out, format.image_format())
            .map_err(|e| e.to_string())?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animated_gifs_keep_every_frame_until_unwanted_and_stills_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blink.gif");
        let frames = [[255, 0, 0, 255], [0, 0, 0, 0]].map(|color| {
            image::Frame::from_parts(
                RgbaImage::from_pixel(2, 2, image::Rgba(color)),
                0,
                0,
                image::Delay::from_numer_denom_ms(50, 1),
            )
        });
        image::codecs::gif::GifEncoder::new(File::create(&path).unwrap())
            .encode_frames(frames)
            .unwrap();
        let frames = animation(&path, &|| true).unwrap().unwrap();
        assert_eq!(frames.frames.len(), 2);
        assert!(frames.has_alpha);
        assert!(animation(&path, &|| false).unwrap().is_none());

        let still = dir.path().join("still.png");
        RgbaImage::new(2, 2).save(&still).unwrap();
        assert!(animation(&still, &|| true).unwrap().is_none());
    }

    /// `pixels` encoded as `format` with `optimize` on or off.
    fn encoded(pixels: &Pixels, format: ExportFormat, optimize: bool) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let options = crate::codecs::ExportOptions {
            quality: 85,
            optimize,
        };
        encode(&mut out, pixels, format, options).unwrap();
        out.into_inner()
    }

    #[test]
    fn optimized_png_is_lossless_and_smaller() {
        // Opaque and few colors, so oxipng can drop the alpha channel and use a palette.
        let img = RgbaImage::from_fn(96, 64, |x, y| {
            image::Rgba([(x / 8 * 20) as u8, (y / 8 * 30) as u8, 90, 255])
        });
        let pixels = Pixels::new(img.clone());
        let fast = encoded(&pixels, ExportFormat::Png, false);
        let small = encoded(&pixels, ExportFormat::Png, true);
        assert!(
            small.len() < fast.len(),
            "{} >= {}",
            small.len(),
            fast.len()
        );
        let decoded = image::load_from_memory(&small).unwrap().to_rgba8();
        assert_eq!(decoded, img);
    }

    #[test]
    fn optimized_jpeg_decodes_right_and_is_smaller() {
        // This gradient is encoded with non-interleaved 4:2:0 scans, which zune-jpeg before
        // 0.5.16 decoded with a green tint.
        let img = RgbaImage::from_fn(128, 96, |x, y| {
            image::Rgba([(x * 2) as u8, (y * 2) as u8, ((x + y) % 256) as u8, 255])
        });
        let pixels = Pixels::new(img.clone());
        let plain = encoded(&pixels, ExportFormat::Jpeg, false);
        let small = encoded(&pixels, ExportFormat::Jpeg, true);
        assert!(
            small.len() < plain.len(),
            "{} >= {}",
            small.len(),
            plain.len()
        );
        let decoded = image::load_from_memory(&small).unwrap().to_rgb8();
        for (x, y) in [(0, 0), (100, 50), (127, 95)] {
            let [r, g, b, _] = img.get_pixel(x, y).0;
            let got = decoded.get_pixel(x, y).0;
            let close = got.iter().zip([r, g, b]).all(|(a, b)| a.abs_diff(b) <= 8);
            assert!(close, "({x}, {y}): {got:?}, want {:?}", [r, g, b]);
        }
    }

    #[test]
    fn edits_and_histogram_preserve_pixels() {
        let img = RgbaImage::from_fn(3, 2, |x, y| image::Rgba([(x + y * 3) as u8, 0, 0, 255]));
        let right = edit(&img, Edit::Right).unwrap();
        assert_eq!(right.image.dimensions(), (2, 3));
        assert_eq!(edit(&right.image, Edit::Left).unwrap().image, img);
        assert_eq!(right.histogram[0].iter().sum::<u64>(), 6);
        assert!(edit(&img, Edit::Crop(2, 1, 2, 1)).is_err());
        assert!(validate_size(u32::MAX, u32::MAX).is_err());
    }
    #[test]
    fn export_roundtrip_and_failed_export_preserves_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image.png");
        let pixels = Pixels::new(RgbaImage::from_pixel(3, 2, image::Rgba([5, 10, 15, 255])));
        save(
            &path,
            &pixels,
            crate::codecs::BUILTINS[0],
            crate::codecs::ExportOptions::default(),
            true,
        )
        .unwrap();
        assert_eq!(load(&path).unwrap().pixels.image, pixels.image);
        let before = std::fs::read(&path).unwrap();
        let oversized = Pixels::new(RgbaImage::new(65536, 1));
        assert!(
            save(
                &path,
                &oversized,
                crate::codecs::BUILTINS[1],
                crate::codecs::ExportOptions::default(),
                true,
            )
            .is_err()
        );
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}
