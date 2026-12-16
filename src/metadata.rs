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
