use std::{fs::File, io::BufReader, path::Path};

use exif::{In, Reader, Tag, Value};
use image::{ImageDecoder as _, ImageReader, metadata::Orientation};

use crate::prelude::*;

/// 画像の形式、寸法、撮影情報。位置情報は読まない。
#[derive(Debug, Clone, PartialEq)]
pub struct ImageInfo {
    /// 拡張子から決めた MIME type。
    pub content_type: String,
    /// `image` crate で読む形式は、EXIF の向きを反映した後の幅と高さ。ffmpeg で読む形式は、符号化されたままの幅と高さ。
    pub width: u32,
    pub height: u32,
    /// 保存された画像を、表示のために反時計回りに回す角度（0、90、180、270 度）。`width` と `height` には反映していない。
    /// ffmpeg で読む形式だけが、0 以外になりうる。
    pub rotation: u16,
    /// Whether the image has an auxiliary alpha image: true when ffprobe returns an Alpha stream group that has the primary image,
    /// or a tile of the primary Tile Grid, as a member, or a gray video stream that stands on its own and has the size of the primary image or of one of its tiles.
    pub has_alpha: bool,
    pub exif: ImageExif,
}

/// Exif から読む撮影情報。Exif を持たない、または読めない項目は `None` にする。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageExif {
    /// 撮影日時。タイムゾーンを持たない `YYYY-MM-DDTHH:MM:SS` で表す。
    pub taken_at: Option<String>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub focal_length_mm: Option<f64>,
    pub f_number: Option<f64>,
    pub exposure_time_secs: Option<f64>,
    pub iso: Option<u32>,
}

/// 画像の file から寸法と撮影情報を読む。
///
/// どちらも file を読み続けるので、非同期の呼び出し元は blocking worker 上で呼ぶ。
pub struct ImageInspector;

impl ImageInspector {
    /// `image` crate で読める画像の寸法を、ヘッダだけから得る。向きが縦横を入れ替えるときは入れ替える。
    pub fn read_size(path: &Path) -> Result<(u32, u32)> {
        let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
        let (width, height) = decoder.dimensions();
        let swaps_axes = matches!(
            decoder.orientation()?,
            Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH
        );
        Ok(if swaps_axes { (height, width) } else { (width, height) })
    }

    /// 撮影情報を読む。Exif を持たない形式や壊れた Exif は、エラーにせず空で返す。
    pub fn read_exif(path: &Path) -> ImageExif {
        let Ok(file) = File::open(path) else {
            return ImageExif::default();
        };
        let Ok(exif) = Reader::new().read_from_container(&mut BufReader::new(file)) else {
            return ImageExif::default();
        };
        let field = |tag| exif.get_field(tag, In::PRIMARY).map(|field| &field.value);
        ImageExif {
            taken_at: field(Tag::DateTimeOriginal).and_then(Self::ascii).and_then(|value| Self::iso_datetime(&value)),
            camera_make: field(Tag::Make).and_then(Self::ascii),
            camera_model: field(Tag::Model).and_then(Self::ascii),
            lens_model: field(Tag::LensModel).and_then(Self::ascii),
            focal_length_mm: field(Tag::FocalLength).and_then(Self::rational),
            f_number: field(Tag::FNumber).and_then(Self::rational),
            exposure_time_secs: field(Tag::ExposureTime).and_then(Self::rational),
            iso: field(Tag::PhotographicSensitivity).and_then(|value| value.get_uint(0)),
        }
    }

    fn ascii(value: &Value) -> Option<String> {
        let Value::Ascii(lines) = value else {
            return None;
        };
        let text = String::from_utf8_lossy(lines.first()?).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    fn rational(value: &Value) -> Option<f64> {
        let Value::Rational(values) = value else {
            return None;
        };
        let value = values.first()?;
        (value.denom != 0).then(|| value.to_f64()).filter(|value| value.is_finite())
    }

    /// Exif の `YYYY:MM:DD HH:MM:SS` を `YYYY-MM-DDTHH:MM:SS` へ直す。形が違えば `None` にする。
    fn iso_datetime(value: &str) -> Option<String> {
        let (date, time) = value.split_once(' ')?;
        let valid = |part: &str, lengths: &[usize]| {
            let fields: Vec<&str> = part.split(':').collect();
            fields.len() == lengths.len()
                && fields
                    .iter()
                    .zip(lengths)
                    .all(|(field, length)| field.len() == *length && field.bytes().all(|byte| byte.is_ascii_digit()))
        };
        (valid(date, &[4, 2, 2]) && valid(time, &[2, 2, 2])).then(|| format!("{}T{time}", date.replace(':', "-")))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use image::{DynamicImage, ImageEncoder as _, codecs::jpeg::JpegEncoder};
    use testresult::TestResult;

    use super::*;

    /// Makes a JPEG with the given Exif fields. ASCII fields are passed as strings and rational fields as (numerator, denominator).
    fn jpeg_with_exif(width: u32, height: u32, orientation: u16, ascii: &[(u16, &str)], rationals: &[(u16, (u32, u32))], iso: Option<u16>) -> TestResult<Vec<u8>> {
        let mut jpeg = Vec::new();
        JpegEncoder::new(&mut jpeg).write_image(
            DynamicImage::ImageRgb8(image::RgbImage::new(width, height)).as_bytes(),
            width,
            height,
            image::ExtendedColorType::Rgb8,
        )?;

        // A little-endian TIFF. IFD0 holds the orientation, Make, and Model, and the Exif IFD holds the rest.
        struct Entry {
            tag: u16,
            kind: u16,
            count: u32,
            data: Vec<u8>,
        }
        let mut ifd0 = vec![Entry {
            tag: 0x0112,
            kind: 3,
            count: 1,
            data: orientation.to_le_bytes().to_vec(),
        }];
        let mut exif_ifd = Vec::new();
        for (tag, text) in ascii {
            let mut data = text.as_bytes().to_vec();
            data.push(0);
            let entry = Entry {
                tag: *tag,
                kind: 2,
                count: data.len() as u32,
                data,
            };
            if matches!(tag, 0x010f | 0x0110) { ifd0.push(entry) } else { exif_ifd.push(entry) }
        }
        for (tag, (num, denom)) in rationals {
            let mut data = num.to_le_bytes().to_vec();
            data.extend_from_slice(&denom.to_le_bytes());
            exif_ifd.push(Entry {
                tag: *tag,
                kind: 5,
                count: 1,
                data,
            });
        }
        if let Some(iso) = iso {
            exif_ifd.push(Entry {
                tag: 0x8827,
                kind: 3,
                count: 1,
                data: iso.to_le_bytes().to_vec(),
            });
        }
        ifd0.sort_by_key(|entry| entry.tag);
        exif_ifd.sort_by_key(|entry| entry.tag);
        // Adds the pointer to the Exif IFD to IFD0. Its value is filled in later.
        ifd0.push(Entry {
            tag: 0x8769,
            kind: 4,
            count: 1,
            data: vec![0; 4],
        });

        let ifd_len = |entries: &[Entry]| 2 + entries.len() * 12 + 4;
        let overflow = |entries: &[Entry]| {
            entries
                .iter()
                .filter(|entry| entry.data.len() > 4)
                .map(|entry| entry.data.len() + entry.data.len() % 2)
                .sum::<usize>()
        };
        let ifd0_start = 8usize;
        let exif_start = ifd0_start + ifd_len(&ifd0) + overflow(&ifd0);
        ifd0.last_mut().ok_or("empty ifd")?.data = (exif_start as u32).to_le_bytes().to_vec();

        let mut tiff = vec![0x49, 0x49, 0x2a, 0x00, 8, 0, 0, 0];
        for (entries, start) in [(&ifd0, ifd0_start), (&exif_ifd, exif_start)] {
            assert_eq!(tiff.len(), start);
            let mut offset = start + ifd_len(entries);
            let mut table = (entries.len() as u16).to_le_bytes().to_vec();
            let mut extra = Vec::new();
            for entry in entries {
                table.extend_from_slice(&entry.tag.to_le_bytes());
                table.extend_from_slice(&entry.kind.to_le_bytes());
                table.extend_from_slice(&entry.count.to_le_bytes());
                if entry.data.len() <= 4 {
                    let mut inline = entry.data.clone();
                    inline.resize(4, 0);
                    table.extend_from_slice(&inline);
                } else {
                    table.extend_from_slice(&(offset as u32).to_le_bytes());
                    extra.extend_from_slice(&entry.data);
                    if entry.data.len() % 2 == 1 {
                        extra.push(0);
                    }
                    offset += entry.data.len() + entry.data.len() % 2;
                }
            }
            table.extend_from_slice(&[0; 4]);
            tiff.extend_from_slice(&table);
            tiff.extend_from_slice(&extra);
        }

        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut output = jpeg[..2].to_vec();
        output.extend_from_slice(&[0xff, 0xe1]);
        output.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        output.extend_from_slice(&app1);
        output.extend_from_slice(&jpeg[2..]);
        Ok(output)
    }

    fn write(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> TestResult<std::path::PathBuf> {
        let path = dir.path().join(name);
        std::fs::File::create(&path)?.write_all(bytes)?;
        Ok(path)
    }

    #[test]
    fn reads_the_shooting_information_from_exif() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bytes = jpeg_with_exif(
            40,
            20,
            1,
            &[(0x010f, "ACME"), (0x0110, "Camera One"), (0xa434, "Lens 50mm"), (0x9003, "2024:05:01 12:34:56")],
            &[(0x920a, (500, 10)), (0x829d, (28, 10)), (0x829a, (1, 250))],
            Some(400),
        )?;
        let path = write(&dir, "a.jpg", &bytes)?;

        assert_eq!(ImageInspector::read_size(&path)?, (40, 20));
        assert_eq!(
            ImageInspector::read_exif(&path),
            ImageExif {
                taken_at: Some("2024-05-01T12:34:56".to_string()),
                camera_make: Some("ACME".to_string()),
                camera_model: Some("Camera One".to_string()),
                lens_model: Some("Lens 50mm".to_string()),
                focal_length_mm: Some(50.0),
                f_number: Some(2.8),
                exposure_time_secs: Some(0.004),
                iso: Some(400),
            }
        );
        Ok(())
    }

    #[test]
    fn swaps_the_size_when_the_orientation_turns_the_image() -> TestResult {
        let dir = tempfile::tempdir()?;
        for (orientation, expected) in [(1, (40, 20)), (3, (40, 20)), (6, (20, 40)), (8, (20, 40))] {
            let path = write(&dir, "a.jpg", &jpeg_with_exif(40, 20, orientation, &[], &[], None)?)?;
            assert_eq!(ImageInspector::read_size(&path)?, expected, "orientation {orientation}");
        }
        Ok(())
    }

    #[test]
    fn a_malformed_datetime_is_dropped() {
        assert_eq!(ImageInspector::iso_datetime("2024:05:01 12:34:56"), Some("2024-05-01T12:34:56".to_string()));
        for value in ["", "2024-05-01 12:34:56", "2024:05:01", "2024:05:01 12:34", "xxxx:05:01 12:34:56"] {
            assert_eq!(ImageInspector::iso_datetime(value), None, "{value}");
        }
    }
}
