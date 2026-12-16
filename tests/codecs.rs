use voir::{
    codecs::{ExportOptions, Registry},
    imaging::{self, Pixels},
};
#[test]
fn every_exporter_produces_a_loadable_image() {
    let directory = tempfile::tempdir().unwrap();
    let pixels = Pixels::new(image::RgbaImage::from_pixel(
        32,
        24,
        image::Rgba([120, 60, 30, 255]),
    ));
    for codec in Registry::default()
        .codecs()
        .iter()
        .filter(|c| c.encode.is_some())
    {
        let path = directory
            .path()
            .join(format!("roundtrip.{}", codec.extension()));
        imaging::save(&path, &pixels, *codec, ExportOptions::default(), false)
            .unwrap_or_else(|e| panic!("{} encode: {e}", codec.name));
        let result = imaging::load(&path).unwrap_or_else(|e| panic!("{} decode: {e}", codec.name));
        assert_eq!(result.pixels.image.dimensions(), (32, 24), "{}", codec.name);
    }
}
#[test]
fn jpeg_transparency_is_flattened_to_white() {
    let directory = tempfile::tempdir().unwrap();
    let pixels = Pixels::new(image::RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([0, 0, 0, 0]),
    ));
    let path = directory.path().join("alpha.jpg");
    imaging::save(
        &path,
        &pixels,
        voir::codecs::BUILTINS[1],
        ExportOptions::default(),
        false,
    )
    .unwrap();
    let loaded = imaging::load(&path).unwrap();
    assert!(
        loaded.pixels.image.get_pixel(0, 0).0[..3]
            .iter()
            .all(|c| *c >= 250)
    );
}
#[test]
fn opening_in_a_large_folder_requires_only_the_selected_file() {
    let directory = tempfile::tempdir().unwrap();
    for i in 0..10_000 {
        std::fs::write(
            directory.path().join(format!("{i:05}.jpg")),
            b"intentionally invalid neighbor",
        )
        .unwrap();
    }
    let selected = directory.path().join("selected.png");
    image::RgbaImage::new(4, 4).save(&selected).unwrap();
    let backend = voir::worker::Backend::new(|| {});
    backend.scan(1, selected.clone());
    backend.load(1, selected.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let (mut catalog, mut image) = (false, false);
    while !(catalog && image) {
        match backend
            .events
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap()
        {
            voir::worker::Event::Loaded(1, path, Ok(_)) => {
                assert_eq!(path, selected);
                image = true;
            }
            voir::worker::Event::Catalog(1, Ok(paths)) => {
                assert_eq!(paths.len(), 10_001);
                catalog = true;
            }
            _ => panic!("unexpected worker result"),
        }
    }
}

#[test]
fn unconfirmed_export_cannot_replace_a_file_created_after_the_dialog() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("race.png");
    std::fs::write(&path, b"created by another process").unwrap();
    let pixels = Pixels::new(image::RgbaImage::new(1, 1));
    assert!(
        imaging::save(
            &path,
            &pixels,
            voir::codecs::BUILTINS[0],
            ExportOptions::default(),
            false
        )
        .is_err()
    );
    assert_eq!(std::fs::read(path).unwrap(), b"created by another process");
}

#[test]
fn raw_formats_are_discoverable_and_decode_only() {
    let registry = Registry::default();
    for extension in ["NEF", "nrw", "Dng", "Arw", "CR2"] {
        let path = std::path::PathBuf::from(format!("camera.{extension}"));
        assert!(registry.supports(&path));
        assert!(!registry.codecs().iter().any(|codec| {
            codec.encode.is_some()
                && codec
                    .extensions
                    .iter()
                    .any(|ext| ext.eq_ignore_ascii_case(extension))
        }));
    }
}

#[test]
fn jpeg_thumbnail_precedes_full_size_pixels_and_respects_orientation() {
    use exif::{Field, In, Tag, Value, experimental::Writer};
    use image::{ExtendedColorType, ImageEncoder, codecs::jpeg::JpegEncoder};
    let mut thumbnail = Vec::new();
    JpegEncoder::new(&mut thumbnail)
        .write_image(&[150; 24 * 12 * 3], 24, 12, ExtendedColorType::Rgb8)
        .unwrap();
    let mut writer = Writer::new();
    let field = Field {
        tag: Tag::Orientation,
        ifd_num: In::PRIMARY,
        value: Value::Short(vec![6]),
    };
    writer.push_field(&field);
    writer.set_jpeg(&thumbnail, In::THUMBNAIL);
    let mut exif = std::io::Cursor::new(Vec::new());
    writer.write(&mut exif, true).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preview.jpg");
    let mut jpeg = JpegEncoder::new(std::fs::File::create(&path).unwrap());
    jpeg.set_exif_metadata(exif.into_inner()).unwrap();
    jpeg.write_image(&[64; 1056 * 32 * 3], 1056, 32, ExtendedColorType::Rgb8)
        .unwrap();
    let backend = voir::worker::Backend::new(|| {});
    backend.load(42, path);
    let next = || {
        backend
            .events
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
    };
    assert!(matches!(next(),voir::worker::Event::Preview(42,thumb) if thumb.size==[12,24]));
    assert!(
        matches!(next(),voir::worker::Event::Loaded(42,_,Ok(image)) if image.pixels.image.dimensions()==(32,1056))
    );
}

#[test]
fn photoshop_loads_saved_composite_with_transparency_instead_of_one_layer() {
    use rust_motion_psd::{Compression, LayerSpec, PixelData, PsdBuilder};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layers.PSD");
    let registry = Registry::default();
    assert!(registry.supports(&path));
    let codec = registry
        .codecs()
        .iter()
        .find(|c| c.extensions.contains(&"psd"))
        .unwrap();
    assert!(codec.encode.is_none());
    for compression in [
        Compression::Raw,
        Compression::Rle,
        Compression::Zip,
        Compression::ZipPrediction,
    ] {
        let mut psd = PsdBuilder::new(2, 1).compression(compression);
        psd.push_layer(LayerSpec::new(
            "base",
            0,
            0,
            2,
            1,
            PixelData::Rgba8(vec![255, 0, 0, 255, 0, 0, 0, 0]),
        ));
        psd.push_layer(LayerSpec::new(
            "overlay",
            1,
            0,
            1,
            1,
            PixelData::Rgba8(vec![0, 0, 255, 128]),
        ));
        let rgba = vec![255, 0, 0, 255, 0, 0, 255, 128];
        psd.composite(PixelData::Rgba8(rgba.clone()));
        let original = psd.to_bytes().unwrap();
        std::fs::write(&path, &original).unwrap();
        let image = registry.load(&path).unwrap();
        assert_eq!(image.metadata.format, "PSD");
        assert_eq!(image.pixels.image.dimensions(), (2, 1));
        assert_eq!(image.pixels.image.as_raw(), &rgba);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn photoshop_reports_a_missing_composite_and_rejects_truncated_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.psd");
    let bytes = rust_motion_psd::PsdBuilder::new(2, 2).to_bytes().unwrap();
    std::fs::write(&path, &bytes).unwrap();
    assert!(
        imaging::load(&path)
            .err()
            .unwrap()
            .contains("Maximize Compatibility")
    );
    std::fs::write(&path, &bytes[..16]).unwrap();
    assert!(imaging::load(&path).is_err());
}

#[test]
fn spherical_view_is_specific_to_insp_and_preserves_flat_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let jpeg = dir.path().join("flat.jpg");
    let insp = dir.path().join("sphere.INSP");
    image::RgbImage::new(200, 100).save(&jpeg).unwrap();
    std::fs::copy(&jpeg, &insp).unwrap();
    let flat = imaging::load(&jpeg).unwrap();
    let spherical = imaging::load(&insp).unwrap();
    assert!(flat.metadata.lenses.is_none());
    assert!(spherical.metadata.lenses.is_some());
    assert_eq!(spherical.pixels.image, flat.pixels.image);
}
