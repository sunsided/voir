//! Source properties survive edits. Preserve IFD identity even when tag names repeat.
use exif::{Field, Value};
use serde::Serialize;
use serde_json::{Value as Json, json};

#[derive(Default, Serialize)]
pub struct Metadata {
    pub format: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub color: String,
    pub byte_order: Option<&'static str>,
    pub tags: Vec<Tag>,
    pub warning: Option<String>,
    #[serde(skip)]
    pub location: Option<Location>,
    #[serde(skip)]
    pub lenses: Option<crate::insta::DualFisheye>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
}

impl Location {
    fn read(exif: &exif::Exif) -> Option<Self> {
        use exif::Tag;
        let coordinate = |tag, reference, positive, negative, limit| {
            let Value::Rational(parts) = &exif.get_field(tag, exif::In::PRIMARY)?.value else {
                return None;
            };
            let [degrees, minutes, seconds] = parts.as_slice() else {
                return None;
            };
            let (minutes, seconds) = (minutes.to_f64(), seconds.to_f64());
            let angle = degrees.to_f64() + minutes / 60. + seconds / 3600.;
            if !angle.is_finite() || minutes >= 60. || seconds >= 60. || angle > limit {
                return None;
            }
            let Value::Ascii(directions) = &exif.get_field(reference, exif::In::PRIMARY)?.value
            else {
                return None;
            };
            match directions.first()?.as_slice() {
                [d] if *d == positive => Some(angle),
                [d] if *d == negative => Some(-angle),
                _ => None,
            }
        };
        Some(Self {
            latitude: coordinate(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'N', b'S', 90.)?,
            longitude: coordinate(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'E', b'W', 180.)?,
        })
    }
}

const PNG_TEXT: &str = "PNG TEXT";

#[derive(Serialize)]
pub struct Tag {
    pub name: String,
    pub group: String,
    pub ifd: u16,
    pub id: String,
    pub data_type: &'static str,
    pub display: String,
    pub raw: Json,
    #[serde(skip)]
    pub description: Option<String>,
}

impl Metadata {
    pub fn new(format: &str, mime: &str, width: u32, height: u32, color: String) -> Self {
        Self {
            format: format.into(),
            mime: mime.into(),
            width,
            height,
            color,
            ..Self::default()
        }
    }

    pub fn read_exif(&mut self, data: Vec<u8>) -> Option<exif::Exif> {
        match exif::Reader::new().read_raw(data) {
            Ok(exif) => {
                self.byte_order = Some(if exif.little_endian() {
                    "Little endian"
                } else {
                    "Big endian"
                });
                self.location = Location::read(&exif);
                self.tags = exif.fields().map(|field| Tag::new(field, &exif)).collect();
                self.tags
                    .sort_by(|a, b| (a.ifd, &a.group, &a.id).cmp(&(b.ifd, &b.group, &b.id)));
                Some(exif)
            }
            Err(error) => {
                self.warning = Some(error.to_string());
                None
            }
        }
    }

    /// Appends PNG text chunks, such as generator prompts and workflows, after any EXIF tags.
    /// PNG keywords like `Software` or `Copyright` intentionally also answer [`Self::primary`].
    pub fn read_png_text(&mut self, info: &png::Info) {
        let latin1 = info
            .uncompressed_latin1_text
            .iter()
            .map(|c| ("tEXt", c.keyword.clone(), Ok(c.text.clone())));
        let compressed = info.compressed_latin1_text.iter().map(|c| {
            let mut c = c.clone();
            (
                "zTXt",
                c.keyword.clone(),
                c.decompress_text().and_then(|()| c.get_text()),
            )
        });
        let utf8 = info.utf8_text.iter().map(|c| {
            let mut c = c.clone();
            (
                "iTXt",
                c.keyword.clone(),
                c.decompress_text().and_then(|()| c.get_text()),
            )
        });
        for (chunk, keyword, text) in latin1.chain(compressed).chain(utf8) {
            match text {
                Ok(text) => self.tags.push(Tag::text(chunk, keyword, text)),
                Err(error) => self.warning = Some(format!("PNG {chunk} chunk {keyword}: {error}")),
            }
        }
    }

    /// Names the generator when the tags show the image was made by an AI image model.
    /// Only well-known generator signatures count; a plain prompt-like comment does not.
    pub fn generator(&self) -> Option<&'static str> {
        self.tags.iter().find_map(|tag| {
            let sd_parameters =
                || tag.display.contains("Steps: ") && tag.display.contains("Sampler: ");
            match tag.name.as_str() {
                "prompt"
                    if tag
                        .raw
                        .as_object()?
                        .values()
                        .any(|n| n.get("class_type").is_some()) =>
                {
                    Some("ComfyUI")
                }
                "workflow" if tag.raw.get("nodes").is_some() => Some("ComfyUI"),
                "parameters" | "UserComment" if sd_parameters() => Some("Stable Diffusion WebUI"),
                "invokeai_metadata" | "invokeai_graph" | "sd-metadata" => Some("InvokeAI"),
                "Software" if tag.display.starts_with("NovelAI") => Some("NovelAI"),
                _ => None,
            }
        })
    }

    pub fn primary(&self, name: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|t| t.ifd == 0 && t.name == name)
            .map(|t| t.display.as_str())
    }
}

impl Tag {
    fn new(field: &Field, exif: &exif::Exif) -> Self {
        let (data_type, raw) = raw_value(&field.value);
        let display = if raw.is_object() && raw.get("omitted").is_some() {
            format!("{} elements · payload omitted", raw["omitted"])
        } else {
            field
                .display_value()
                .with_unit(exif)
                .to_string()
                .trim_matches('"')
                .to_owned()
        };
        Self {
            name: field.tag.to_string(),
            group: format!("{:?}", field.tag.context()).to_uppercase(),
            ifd: field.ifd_num.0,
            id: format!("0x{:04X}", field.tag.number()),
            data_type,
            display,
            raw,
            description: field.tag.description().map(str::to_owned),
        }
    }
    /// A PNG text chunk. JSON payloads (e.g. ComfyUI `prompt` and `workflow`) stay structured in `raw`.
    fn text(chunk: &'static str, keyword: String, text: String) -> Self {
        let (data_type, raw) = structured(&text);
        Self {
            raw,
            name: keyword,
            group: PNG_TEXT.into(),
            ifd: 0,
            id: chunk.into(),
            data_type,
            display: text,
            description: Some(format!("PNG {chunk} text chunk")),
        }
    }

    /// Inspector section heading. PNG text chunks live outside any IFD.
    pub fn section(&self) -> String {
        if self.group == PNG_TEXT {
            self.group.clone()
        } else {
            format!("{}   /   IFD {}", self.group, self.ifd)
        }
    }

    pub fn is_png_text(&self) -> bool {
        self.group == PNG_TEXT
    }

    /// A JSON or YAML payload the inspector can show as a tree.
    pub fn is_structured(&self) -> bool {
        matches!(self.data_type, "JSON" | "YAML" | "NOVA")
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || [
                &self.name,
                &self.group,
                &self.id,
                self.data_type,
                &self.display,
            ]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
            || self.raw.to_string().to_lowercase().contains(query)
    }
}

/// Parses JSON, YAML, then NOVA, keeping only documents that are a mapping or sequence.
/// Anything else stays text, since YAML and NOVA read almost any line as a scalar string.
/// NOVA's `@nova` directive is invalid YAML, so such documents fall through to NOVA; a plain
/// `key: value` NOVA document is labelled YAML, with the same tree.
fn structured(text: &str) -> (&'static str, Json) {
    let tree = |value: Json| (value.is_object() || value.is_array()).then_some(value);
    if let Some(json) = serde_json::from_str(text).ok().and_then(tree) {
        ("JSON", json)
    } else if let Some(yaml) = serde_yaml_ng::from_str(text).ok().and_then(tree) {
        ("YAML", yaml)
    } else if let Some(nova) = novafile::serde::from_str(text).ok().and_then(tree) {
        ("NOVA", nova)
    } else {
        ("TEXT", Json::String(text.to_owned()))
    }
}

// Limit expansion of maker notes and embedded binary data. Rational pairs stay exact.
fn raw_value(value: &Value) -> (&'static str, Json) {
    fn array<T: Serialize>(v: &[T]) -> Json {
        if v.len() > 256 {
            json!({"omitted": v.len()})
        } else {
            json!(v)
        }
    }
    macro_rules! fractions {
        ($v:expr) => {
            if $v.len() > 256 { json!({"omitted": $v.len()}) }
            else { Json::Array($v.iter().map(|r| json!([r.num, r.denom])).collect()) }
        }
    }
    match value {
        Value::Byte(v) => ("BYTE", array(v)),
        Value::Ascii(v) => (
            "ASCII",
            if v.iter().map(Vec::len).sum::<usize>() > 4096 || v.len() > 256 {
                json!({"omitted":v.len()})
            } else {
                Json::Array(
                    v.iter()
                        .map(|s| json!(String::from_utf8_lossy(s)))
                        .collect(),
                )
            },
        ),
        Value::Short(v) => ("SHORT", array(v)),
        Value::Long(v) => ("LONG", array(v)),
        Value::Rational(v) => ("RATIONAL", fractions!(v)),
        Value::SByte(v) => ("SBYTE", array(v)),
        Value::Undefined(v, _) => ("UNDEFINED", array(v)),
        Value::SShort(v) => ("SSHORT", array(v)),
        Value::SLong(v) => ("SLONG", array(v)),
        Value::SRational(v) => ("SRATIONAL", fractions!(v)),
        Value::Float(v) => ("FLOAT", array(v)),
        Value::Double(v) => ("DOUBLE", array(v)),
        Value::Unknown(kind, count, offset) => (
            "UNKNOWN",
            json!({"type":kind,"count":count,"offset":offset}),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{In, Tag, experimental::Writer};

    fn gps(lat: (u32, u32), hemisphere: u8) -> Option<Location> {
        let fields = [
            (Tag::GPSLatitudeRef, Value::Ascii(vec![vec![hemisphere]])),
            (
                Tag::GPSLatitude,
                Value::Rational(vec![lat.into(), (30, 1).into(), (0, 1).into()]),
            ),
            (Tag::GPSLongitudeRef, Value::Ascii(vec![b"W".to_vec()])),
            (
                Tag::GPSLongitude,
                Value::Rational(vec![(73, 1).into(), (0, 1).into(), (45, 1).into()]),
            ),
        ]
        .map(|(tag, value)| Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        });
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut data = std::io::Cursor::new(Vec::new());
        writer.write(&mut data, true).unwrap();
        let mut metadata = Metadata::default();
        metadata.read_exif(data.into_inner());
        metadata.location
    }

    #[test]
    fn png_text_chunks_become_tags() {
        let workflow = format!(r#"{{"nodes": [{}]}}"#, "1, ".repeat(5000) + "1");
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Grayscale);
        encoder
            .add_text_chunk("workflow".into(), workflow.clone())
            .unwrap();
        encoder
            .add_ztxt_chunk("Software".into(), "ComfyUI".into())
            .unwrap();
        encoder
            .add_itxt_chunk("parameters".into(), "猫, 4k".into())
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[0]).unwrap();
        writer.finish().unwrap();

        let reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut metadata = Metadata::default();
        metadata.read_png_text(reader.info());

        let names: Vec<_> = metadata
            .tags
            .iter()
            .map(|t| (t.id.as_str(), t.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("tEXt", "workflow"),
                ("zTXt", "Software"),
                ("iTXt", "parameters")
            ]
        );
        let workflow_tag = &metadata.tags[0];
        assert_eq!(
            workflow_tag.display, workflow,
            "long payloads are kept whole"
        );
        assert_eq!(workflow_tag.raw["nodes"].as_array().unwrap().len(), 5001);
        assert_eq!(workflow_tag.section(), "PNG TEXT");
        assert_eq!(metadata.tags[2].raw, "猫, 4k");
        assert_eq!(metadata.primary("Software"), Some("ComfyUI"));
        assert!(metadata.warning.is_none());
    }

    fn text_tags(chunks: &[(&str, &str)]) -> Metadata {
        let mut metadata = Metadata::default();
        for (keyword, text) in chunks {
            metadata
                .tags
                .push(super::Tag::text("tEXt", (*keyword).into(), (*text).into()));
        }
        metadata
    }

    #[test]
    fn text_payloads_are_typed_as_json_yaml_or_text() {
        let metadata = text_tags(&[
            ("a", r#"{"steps": 20}"#),
            ("b", "model: flux\nloras:\n  - detail\n"),
            (
                "c",
                "a cat\nNegative prompt: blurry\nSteps: 20, Sampler: Euler",
            ),
            ("d", "42"),
            ("e", "@nova 0.1\nid: api\nstatus: !Failed(oom)\n"),
        ]);
        let types: Vec<_> = metadata.tags.iter().map(|t| t.data_type).collect();
        assert_eq!(types, ["JSON", "YAML", "TEXT", "TEXT", "NOVA"]);
        assert_eq!(metadata.tags[4].raw["status"]["Failed"], "oom");
        assert_eq!(metadata.tags[1].raw["loras"][0], "detail");
        assert_eq!(metadata.tags[3].raw, "42");
    }

    #[test]
    fn generator_comes_from_known_signatures_only() {
        let comfy = text_tags(&[(
            "prompt",
            r#"{"3": {"class_type": "KSampler", "inputs": {}}}"#,
        )]);
        assert_eq!(comfy.generator(), Some("ComfyUI"));
        let webui = text_tags(&[(
            "parameters",
            "a cat\nSteps: 20, Sampler: Euler a, CFG scale: 7",
        )]);
        assert_eq!(webui.generator(), Some("Stable Diffusion WebUI"));
        assert_eq!(
            text_tags(&[("Software", "NovelAI")]).generator(),
            Some("NovelAI")
        );
        let plain = text_tags(&[
            ("prompt", "a cat"),
            ("Comment", "Steps: 2"),
            ("Software", "GIMP"),
        ]);
        assert_eq!(plain.generator(), None);
    }

    #[test]
    fn gps_requires_valid_dms_and_hemispheres() {
        assert_eq!(
            gps((22, 1), b'S'),
            Some(Location {
                latitude: -22.5,
                longitude: -73.0125
            })
        );
        assert_eq!(gps((90, 1), b'N'), None);
        assert_eq!(gps((0, 0), b'N'), None);
        assert_eq!(gps((45, 1), b'W'), None);
    }
}
