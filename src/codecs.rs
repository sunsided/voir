//! The only format registry. Decoding and encoding are independent capabilities.
//! A future plugin host can register adapters here without changing the viewer or workers.
use crate::imaging::{self, ExportFormat, Loaded, Pixels};
use std::{
    io::{Seek, Write},
    path::Path,
};
pub trait WriteSeek: Write + Seek {}
impl<T: Write + Seek> WriteSeek for T {}

#[derive(Clone, Copy)]
pub struct ExportOptions {
    pub quality: u8,
    pub optimize: bool,
}
impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            quality: 90,
            optimize: true,
        }
    }
}
pub type Preview<'a> = Option<&'a dyn Fn(image::DynamicImage)>;
pub type Decode = fn(&Path, Preview<'_>) -> Result<Loaded, String>;
pub type Encode = fn(&mut dyn WriteSeek, &Pixels, ExportOptions) -> Result<(), String>;
#[derive(Clone, Copy)]
pub struct Codec {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
    pub decode: Option<Decode>,
    pub encode: Option<Encode>,
    pub quality: bool,
    pub optimize: bool,
}
impl Codec {
    pub fn extension(self) -> &'static str {
        self.extensions[0]
    }
}
macro_rules! standard {
    ($name:literal, [$($ext:literal),+], $format:ident, $quality:literal, $optimize:literal) => {
        Codec { name: $name, extensions: &[$($ext),+], decode: Some(imaging::load_standard), encode: Some(|out,p,o| imaging::encode(out,p,ExportFormat::$format,o)), quality: $quality, optimize: $optimize }
    };
    ($name:literal, [$($ext:literal),+]) => {
        Codec { name: $name, extensions: &[$($ext),+], decode: Some(imaging::load_standard), encode: None, quality: false, optimize: false }
    };
}
/// A decode-only codec for an indexed format from [`crate::retro`].
macro_rules! retro {
    ($name:literal, [$($ext:literal),+], $decode:path) => {
        Codec { name: $name, extensions: &[$($ext),+], decode: Some($decode), encode: None, quality: false, optimize: false }
    };
}
pub const BUILTINS: &[Codec] = &[
    standard!("PNG", ["png"], Png, false, true),
    standard!("JPEG", ["jpg", "jpeg", "jpe"], Jpeg, true, false),
    standard!("WebP", ["webp"], Webp, false, false),
    Codec {
        name: "AVIF",
        extensions: &["avif"],
        decode: Some(imaging::load_avif),
        encode: Some(|out, p, o| imaging::encode(out, p, ExportFormat::Avif, o)),
        quality: true,
        optimize: true,
    },
    Codec {
        name: "JPEG XL",
        extensions: &["jxl"],
        decode: Some(imaging::load_jxl),
        encode: None,
        quality: false,
        optimize: false,
    },
    Codec {
        name: "Camera RAW",
        extensions: &["nef", "nrw", "dng", "arw", "cr2"],
        decode: Some(imaging::load_raw),
        encode: None,
        quality: false,
        optimize: false,
    },
    Codec {
        name: "Photoshop",
        extensions: &["psd", "psb"],
        decode: Some(imaging::load_psd),
        encode: None,
        quality: false,
        optimize: false,
    },
    Codec {
        name: "Insta360",
        extensions: &["insp"],
        decode: Some(imaging::load_insp),
        encode: None,
        quality: false,
        optimize: false,
    },
    standard!("TIFF", ["tiff", "tif"], Tiff, false, false),
    standard!("BMP", ["bmp"], Bmp, false, false),
    standard!("GIF", ["gif"], Gif, false, false),
    standard!("QOI", ["qoi"], Qoi, false, false),
    standard!("TGA", ["tga"], Tga, false, false),
    retro!("PCX", ["pcx"], crate::retro::pcx::load),
    retro!(
        "IFF picture",
        ["lbm", "ilbm", "iff"],
        crate::retro::iff::load
    ),
    retro!("Das Stundenglas", ["bld"], crate::retro::stundenglas::load),
    retro!("Koala Painter", ["koa", "kla"], crate::retro::koala::load),
    standard!("Radiance HDR", ["hdr"]),
    standard!("OpenEXR", ["exr"]),
    standard!("ICO", ["ico"]),
    standard!("Netpbm", ["pnm", "pbm", "pgm", "ppm", "pam"]),
    standard!("DDS", ["dds"]),
    standard!("Farbfeld", ["ff"]),
];

pub struct Registry {
    codecs: Vec<Codec>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            codecs: BUILTINS.to_vec(),
        }
    }
}
impl Registry {
    pub fn codecs(&self) -> &[Codec] {
        &self.codecs
    }
    pub fn register(&mut self, codec: Codec) -> Result<(), String> {
        if codec.name.is_empty()
            || codec.extensions.is_empty()
            || (codec.decode.is_none() && codec.encode.is_none())
        {
            return Err("A codec needs a name, extensions and at least one capability".into());
        }
        if self.codecs.iter().any(|c| c.name == codec.name) {
            return Err("Duplicate codec name".into());
        }
        for (i, ext) in codec.extensions.iter().enumerate() {
            if ext.is_empty()
                || !ext.bytes().all(|c| c.is_ascii_alphanumeric())
                || codec.extensions[..i]
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(ext))
            {
                return Err("Invalid or duplicate extension".into());
            }
            for existing in &self.codecs {
                if existing
                    .extensions
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(ext))
                    && ((existing.decode.is_some() && codec.decode.is_some())
                        || (existing.encode.is_some() && codec.encode.is_some()))
                {
                    return Err(format!("Overlapping codec capability for .{ext}"));
                }
            }
        }
        self.codecs.push(codec);
        Ok(())
    }
    pub fn decoder(&self, path: &Path) -> Option<Decode> {
        let ext = path.extension()?.to_str()?;
        self.codecs
            .iter()
            .find(|c| {
                c.decode.is_some() && c.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
            })
            .and_then(|c| c.decode)
    }
    pub fn supports(&self, path: &Path) -> bool {
        self.decoder(path).is_some()
    }
    pub fn load(&self, path: &Path) -> Result<Loaded, String> {
        self.load_with_preview(path, None)
    }
    pub fn load_with_preview(&self, path: &Path, preview: Preview<'_>) -> Result<Loaded, String> {
        // image-rs also sniffs common formats for explicitly opened extensionless files.
        self.decoder(path).unwrap_or(imaging::load_standard)(path, preview)
    }
    pub fn extensions(&self) -> Vec<&'static str> {
        self.codecs
            .iter()
            .filter(|c| c.decode.is_some())
            .flat_map(|c| c.extensions.iter().copied())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adding_a_codec_updates_discovery_and_dispatch() {
        let mut registry = Registry::default();
        registry
            .register(Codec {
                name: "Example",
                extensions: &["custom"],
                decode: Some(|_, _| Err("custom decoder reached".into())),
                encode: None,
                quality: false,
                optimize: false,
            })
            .unwrap();
        assert!(registry.supports(Path::new("x.CUSTOM")));
        assert!(registry.extensions().contains(&"custom"));
        assert_eq!(
            registry.load(Path::new("x.custom")).err().unwrap(),
            "custom decoder reached"
        );
        assert!(registry.register(BUILTINS[0]).is_err());
    }
}
