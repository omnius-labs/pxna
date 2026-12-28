use serde::Deserialize;

use crate::prelude::*;

/// What ffprobe reads of an image that the daemon decodes with an external process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbedImageInfo {
    /// The width and the height as encoded, without the rotation applied.
    pub width: u32,
    pub height: u32,
    /// The counterclockwise rotation to display the image with: 0, 90, 180, or 270 degrees.
    pub rotation: u16,
    pub has_alpha: bool,
}

/// ffprobe が返す、画像 1 枚分の stream の寸法と回転。ffmpeg で読む形式（HEIC、AVIF など）の寸法に使う。
#[derive(Deserialize)]
pub(super) struct ParsedImageProbe {
    streams: Vec<ParsedImageStream>,
    /// タイルに分けて符号化された画像の、タイルを束ねる group。`-show_stream_groups` を付けたときだけ出力される。
    #[serde(default)]
    stream_groups: Vec<ParsedStreamGroup>,
}

#[derive(Deserialize)]
struct ParsedImageStream {
    index: Option<u32>,
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    #[serde(default)]
    disposition: ParsedDisposition,
    #[serde(default)]
    side_data_list: Vec<ParsedSideData>,
}

/// The dispositions of a stream or a stream group that tell the primary image from the images that only make up or accompany it.
#[derive(Deserialize, Default)]
struct ParsedDisposition {
    #[serde(default)]
    default: u32,
    /// Set on the tiles of a Tile Grid, which are not images on their own.
    #[serde(default)]
    dependent: u32,
}

#[derive(Deserialize)]
struct ParsedStreamGroup {
    index: Option<u32>,
    #[serde(rename = "type")]
    group_type: Option<String>,
    #[serde(default)]
    components: Vec<ParsedTileGrid>,
    #[serde(default)]
    disposition: ParsedDisposition,
    /// The tiles of the group, with their stream index and the size of one tile.
    #[serde(default)]
    streams: Vec<ParsedGroupStream>,
    /// The groups that are members of this group. ffprobe 9.1 puts a Tile Grid here when an Alpha group pairs a tiled image with its alpha.
    #[serde(default)]
    stream_groups: Vec<ParsedMemberGroup>,
    /// ffprobe 9.1 puts the rotation of a Tile Grid here, where 9.0 put it on the component.
    #[serde(default)]
    side_data_list: Vec<ParsedSideData>,
}

impl ParsedStreamGroup {
    /// The group that ffprobe 9.1 makes of an image and its alpha, typed "Alpha (Split color and alpha channels)".
    fn is_alpha(&self) -> bool {
        self.group_type.as_deref().is_some_and(|group_type| group_type.starts_with("Alpha"))
    }
}

#[derive(Deserialize)]
struct ParsedMemberGroup {
    index: Option<u32>,
}

#[derive(Deserialize)]
struct ParsedGroupStream {
    index: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
}

/// Tile Grid の group の component。組み立てた後の画像の幅と高さと、回転を持つ。
#[derive(Deserialize)]
struct ParsedTileGrid {
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default)]
    side_data_list: Vec<ParsedSideData>,
}

#[derive(Deserialize)]
struct ParsedSideData {
    side_data_type: Option<String>,
    rotation: Option<f64>,
}

impl ParsedSideData {
    /// Display Matrix の回転を、反時計回りの 0、90、180、270 度に直す。ないときと、90 の倍数でないときは 0 にする。
    fn display_rotation<'a>(side_data_list: impl IntoIterator<Item = &'a Self>) -> u16 {
        side_data_list
            .into_iter()
            .filter(|side_data| side_data.side_data_type.as_deref() == Some("Display Matrix"))
            .find_map(|side_data| side_data.rotation)
            .filter(|rotation| rotation.is_finite() && rotation % 90.0 == 0.0)
            .map_or(0, |rotation| (rotation as i64).rem_euclid(360) as u16)
    }
}

impl ParsedImageProbe {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice(bytes).map_err(|error| Error::from_error(error, ErrorKind::UnexpectedError).with_internal_message("invalid image information"))
    }

    /// 画像の幅と高さと、回転（反時計回りの 0、90、180、270 度）と、アルファの有無を得る。幅と高さは入れ替えない。
    /// Tile Grid があればその寸法を、なければ最初の映像 stream の寸法を使う。
    pub(super) fn to_info(&self) -> Result<ProbedImageInfo> {
        let (width, height, rotation) = self
            .tile_grid_size()
            .or_else(|| self.first_video_stream_size())
            .filter(|(width, height, _)| *width > 0 && *height > 0)
            .ok_or_else(|| Error::new(ErrorKind::UnsupportedType).with_internal_message("image size is unavailable"))?;
        Ok(ProbedImageInfo {
            width,
            height,
            rotation,
            has_alpha: self.has_alpha(),
        })
    }

    /// The Tile Grid of the primary image: the default one, or the first one when none is marked.
    /// An iPhone HEIC also has a Tile Grid for its HDR gain map, which is not the default.
    fn primary_tile_grid(&self) -> Option<&ParsedStreamGroup> {
        let mut grids = self.stream_groups.iter().filter(|group| group.group_type.as_deref() == Some("Tile Grid"));
        grids.clone().find(|group| group.disposition.default != 0).or_else(|| grids.next())
    }

    /// 主画像の Tile Grid の寸法。タイルの stream はタイル 1 枚の寸法しか持たないので、こちらを優先する。
    /// The rotation is on the component in ffprobe 9.0 and on the group in 9.1.
    fn tile_grid_size(&self) -> Option<(u32, u32, u16)> {
        let group = self.primary_tile_grid()?;
        group.components.iter().find_map(|grid| {
            grid.width
                .zip(grid.height)
                .map(|(width, height)| (width, height, ParsedSideData::display_rotation(grid.side_data_list.iter().chain(&group.side_data_list))))
        })
    }

    fn video_streams(&self) -> impl Iterator<Item = &ParsedImageStream> {
        self.streams.iter().filter(|stream| stream.codec_type.as_deref() == Some("video"))
    }

    fn first_video_stream_size(&self) -> Option<(u32, u32, u16)> {
        self.video_streams().next().and_then(|stream| {
            stream
                .width
                .zip(stream.height)
                .map(|(width, height)| (width, height, ParsedSideData::display_rotation(&stream.side_data_list)))
        })
    }

    /// ffprobe 9.1 names the alpha: it pairs the primary image, a stream or a Tile Grid, with its alpha in an Alpha group.
    /// When the alpha tiles make no grid of their own, it pairs each color tile of the primary grid with its alpha tile instead.
    /// ffprobe 9.0 has no such group, and there an alpha image is a gray video stream that stands on its own and has the size
    /// of the primary image or of one of its tiles.
    ///
    /// A stream that stands on its own is not the primary stream, not `dependent`, and not a member of any stream group.
    /// This leaves out the auxiliary images of an iPhone HEIC: the HDR gain map is a separate Tile Grid of `dependent` tiles,
    /// and the depth map and the segmentation mattes have sizes of their own. They used to be taken for alpha and sent the image to heif-dec.
    /// In ffprobe 9.0, the alpha of a tiled image is tiled like the color but is not grouped, so its streams have the size of a color tile.
    fn has_alpha(&self) -> bool {
        let grouped: Vec<u32> = self.stream_groups.iter().flat_map(|group| &group.streams).filter_map(|stream| stream.index).collect();
        let primary_grid = self.primary_tile_grid();
        let (primary, sizes): (Option<&ParsedImageStream>, Vec<(u32, u32)>) = match primary_grid {
            Some(grid) => (
                None,
                grid.components
                    .iter()
                    .filter_map(|component| component.width.zip(component.height))
                    .chain(grid.streams.iter().filter_map(|tile| tile.width.zip(tile.height)))
                    .collect(),
            ),
            None => {
                let Some(primary) = self.video_streams().find(|stream| stream.disposition.default != 0).or_else(|| self.video_streams().next()) else {
                    return false;
                };
                (Some(primary), primary.width.zip(primary.height).into_iter().collect())
            }
        };
        let pairs_the_primary = |group: &ParsedStreamGroup| match (primary, primary_grid) {
            (Some(primary), _) => primary.index.is_some_and(|index| group.streams.iter().any(|member| member.index == Some(index))),
            (None, Some(grid)) => {
                grid.index.is_some_and(|index| group.stream_groups.iter().any(|member| member.index == Some(index)))
                    || group
                        .streams
                        .iter()
                        .filter_map(|member| member.index)
                        .any(|index| grid.streams.iter().any(|tile| tile.index == Some(index)))
            }
            (None, None) => false,
        };
        if self.stream_groups.iter().any(|group| group.is_alpha() && pairs_the_primary(group)) {
            return true;
        }
        self.video_streams().any(|stream| {
            stream.pix_fmt.as_deref().is_some_and(|pix_fmt| pix_fmt.starts_with("gray"))
                && !primary.is_some_and(|primary| std::ptr::eq(primary, stream))
                && stream.disposition.dependent == 0
                && !stream.index.is_some_and(|index| grouped.contains(&index))
                && stream.width.zip(stream.height).is_some_and(|size| sizes.contains(&size))
        })
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use super::*;

    fn parse(bytes: &[u8]) -> Result<(u32, u32, u16, bool)> {
        let image = ParsedImageProbe::parse(bytes)?.to_info()?;
        Ok((image.width, image.height, image.rotation, image.has_alpha))
    }

    #[test]
    fn an_unreadable_image_probe_output_is_a_server_error() {
        let error = parse(b"not json").unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnexpectedError);
    }

    /// The rotation is in signed degrees, as ffprobe returns it in a Display Matrix.
    fn parse_with_side_data(side_data: &str) -> Result<(u32, u32, u16, bool)> {
        let json = format!(r#"{{"streams":[{{"codec_type":"video","width":64,"height":32,"side_data_list":{side_data}}}]}}"#);
        parse(json.as_bytes())
    }

    #[test]
    fn normalizes_the_display_matrix_rotation_and_takes_an_unusable_one_as_zero() -> TestResult {
        for (value, expected) in [(90, 90), (-90, 270), (180, 180), (-180, 180), (270, 270), (-270, 90), (0, 0), (360, 0)] {
            let side_data = format!(r#"[{{"side_data_type":"Display Matrix","rotation":{value}}}]"#);
            assert_eq!(parse_with_side_data(&side_data)?, (64, 32, expected, false), "rotation {value}");
        }
        assert_eq!(parse_with_side_data(r#"[{"side_data_type":"Display Matrix","rotation":90.0}]"#)?, (64, 32, 90, false));

        for side_data in [
            "[]",
            r#"[{"side_data_type":"Display Matrix"}]"#,
            r#"[{"side_data_type":"Display Matrix","rotation":45}]"#,
            r#"[{"side_data_type":"Display Matrix","rotation":90.5}]"#,
            r#"[{"side_data_type":"Mastering display metadata","rotation":90}]"#,
        ] {
            assert_eq!(parse_with_side_data(side_data)?, (64, 32, 0, false), "{side_data}");
        }
        let without_side_data = br#"{"streams":[{"codec_type":"video","width":64,"height":32}]}"#;
        assert_eq!(parse(without_side_data)?, (64, 32, 0, false));
        Ok(())
    }

    #[test]
    fn a_tile_grid_gives_the_size_of_the_assembled_image() -> TestResult {
        // The shape ffprobe 9.0 returns for a HEIC that encodes 1280×960 in six tiles of 512×512 and turns it by 90 degrees with `irot`.
        let bytes = br#"{"streams":[{"codec_type":"video","width":512,"height":512},{"codec_type":"video","width":512,"height":512}],
            "stream_groups":[{"type":"Tile Grid","components":[{"nb_tiles":6,"coded_width":1536,"coded_height":1024,"width":1280,"height":960,
            "side_data_list":[{"side_data_type":"Display Matrix","rotation":90}]}]}]}"#;
        assert_eq!(parse(bytes)?, (1280, 960, 90, false));

        let other_group = br#"{"streams":[{"codec_type":"video","width":64,"height":32}],"stream_groups":[{"type":"LCEVC","components":[{"width":128,"height":64}]}]}"#;
        assert_eq!(parse(other_group)?, (64, 32, 0, false));
        let no_groups = br#"{"streams":[{"codec_type":"video","width":64,"height":32}],"stream_groups":[]}"#;
        assert_eq!(parse(no_groups)?, (64, 32, 0, false));
        Ok(())
    }

    #[test]
    fn a_gray_video_stream_next_to_a_color_stream_is_an_alpha_image() -> TestResult {
        let untiled = br#"{"streams":[{"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p"},{"codec_type":"video","width":512,"height":512,"pix_fmt":"gray"}]}"#;
        assert_eq!(parse(untiled)?, (512, 512, 0, true));

        // The shape ffprobe 9.0 returns for tests/fixtures/alpha-grid.heic, cut to two of its four tiles: the alpha tiles are not grouped.
        let tiled = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":1,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}},
            {"index":2,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":3,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[{"type":"Tile Grid","disposition":{"default":1,"dependent":0},"components":[{"width":1024,"height":1024}],
            "streams":[{"index":0,"width":512,"height":512},{"index":2,"width":512,"height":512}]}]}"#;
        assert_eq!(parse(tiled)?, (1024, 1024, 0, true));

        let grayscale_only = br#"{"streams":[{"codec_type":"video","width":512,"height":512,"pix_fmt":"gray"}]}"#;
        assert_eq!(parse(grayscale_only)?, (512, 512, 0, false));

        let embedded = br#"{"streams":[{"codec_type":"video","width":512,"height":512,"pix_fmt":"rgba"}]}"#;
        assert_eq!(parse(embedded)?, (512, 512, 0, false));

        let gray_and_gray = br#"{"streams":[{"codec_type":"video","width":512,"height":512,"pix_fmt":"gray"},{"codec_type":"video","width":512,"height":512,"pix_fmt":"gray"}]}"#;
        assert_eq!(parse(gray_and_gray)?, (512, 512, 0, true), "a gray image with a gray alpha");
        Ok(())
    }

    #[test]
    fn ffprobe_9_1_gives_the_rotation_of_a_tile_grid_on_the_group() -> TestResult {
        // The shape of ffprobe 9.1 for tests/fixtures/grid-rot90.heic, cut to two of its six tiles: the Display Matrix moved from the component to the group.
        let bytes = br#"{"streams":[{"index":0,"codec_type":"video","width":512,"height":512},{"index":1,"codec_type":"video","width":512,"height":512}],
            "stream_groups":[{"index":0,"type":"Tile Grid","disposition":{"default":1,"dependent":0},
            "components":[{"nb_tiles":6,"coded_width":1536,"coded_height":1024,"width":1280,"height":960}],
            "side_data_list":[{"side_data_type":"Display Matrix","rotation":90}],"stream_groups":[],
            "streams":[{"index":0,"width":512,"height":512},{"index":1,"width":512,"height":512}]}]}"#;
        assert_eq!(parse(bytes)?, (1280, 960, 90, false));
        Ok(())
    }

    #[test]
    fn ffprobe_9_1_pairs_the_primary_image_with_its_alpha_in_an_alpha_group() -> TestResult {
        // The shape of ffprobe 9.1 for tests/fixtures/alpha.heic: the color stream and the alpha stream are the members of an Alpha group.
        let untiled = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":1,"dependent":0}},
            {"index":1,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[{"index":0,"type":"Alpha (Split color and alpha channels)","disposition":{"default":0,"dependent":0},"components":[],
            "stream_groups":[],"streams":[{"index":0,"width":512,"height":512},{"index":1,"width":512,"height":512}]}]}"#;
        assert_eq!(parse(untiled)?, (512, 512, 0, true));

        // A tiled image whose alpha is a Tile Grid of its own: the Alpha group has the two grids as members, and every tile is grouped.
        let tiled = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":1,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":1}}],
            "stream_groups":[
            {"index":0,"type":"Tile Grid","disposition":{"default":1,"dependent":0},"components":[{"width":1024,"height":1024}],"stream_groups":[],
            "streams":[{"index":0,"width":512,"height":512}]},
            {"index":1,"type":"Tile Grid","disposition":{"default":0,"dependent":0},"components":[{"width":1024,"height":1024}],"stream_groups":[],
            "streams":[{"index":1,"width":512,"height":512}]},
            {"index":2,"type":"Alpha (Split color and alpha channels)","disposition":{"default":0,"dependent":0},"components":[],
            "stream_groups":[{"index":0,"type":"Tile Grid"},{"index":1,"type":"Tile Grid"}],"streams":[]}]}"#;
        assert_eq!(parse(tiled)?, (1024, 1024, 0, true));

        // The shape ffprobe 9.1 returns for tests/fixtures/alpha-grid.heic and alpha-grid.avif, cut to two of their four tiles:
        // each color tile has an Alpha group of its own with its alpha tile, and the alpha tiles make no grid.
        let per_tile = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":1,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}},
            {"index":2,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":3,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[
            {"index":0,"type":"Tile Grid","disposition":{"default":1,"dependent":0},"components":[{"width":1024,"height":1024}],"stream_groups":[],
            "streams":[{"index":0,"width":512,"height":512},{"index":2,"width":512,"height":512}]},
            {"index":1,"type":"Alpha (Split color and alpha channels)","disposition":{"default":0,"dependent":0},"components":[],
            "stream_groups":[],"streams":[{"index":0,"width":512,"height":512},{"index":1,"width":512,"height":512}]},
            {"index":2,"type":"Alpha (Split color and alpha channels)","disposition":{"default":0,"dependent":0},"components":[],
            "stream_groups":[],"streams":[{"index":2,"width":512,"height":512},{"index":3,"width":512,"height":512}]}]}"#;
        assert_eq!(parse(per_tile)?, (1024, 1024, 0, true));

        // An Alpha group of a tile of another grid, such as the HDR gain map, says nothing of the primary image.
        let other_grid_tile = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":1,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":2,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[
            {"index":0,"type":"Tile Grid","disposition":{"default":1,"dependent":0},"components":[{"width":512,"height":512}],"stream_groups":[],
            "streams":[{"index":0,"width":512,"height":512}]},
            {"index":1,"type":"Tile Grid","disposition":{"default":0,"dependent":0},"components":[{"width":512,"height":512}],"stream_groups":[],
            "streams":[{"index":1,"width":512,"height":512}]},
            {"index":2,"type":"Alpha (Split color and alpha channels)","disposition":{"default":0,"dependent":0},"components":[],
            "stream_groups":[],"streams":[{"index":1,"width":512,"height":512},{"index":2,"width":512,"height":512}]}]}"#;
        assert_eq!(parse(other_grid_tile)?, (512, 512, 0, false));

        // An Alpha group of an image other than the primary one, such as the thumbnail, says nothing of the primary image,
        // also when that image has the size of the primary image.
        let same_size = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":1,"dependent":0}},
            {"index":1,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":0}},
            {"index":2,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[{"index":0,"type":"Alpha (Split color and alpha channels)","disposition":{"default":0,"dependent":0},"components":[],
            "stream_groups":[],"streams":[{"index":1,"width":512,"height":512},{"index":2,"width":512,"height":512}]}]}"#;
        assert_eq!(parse(same_size)?, (512, 512, 0, false));
        let thumbnail = br#"{"streams":[
            {"index":0,"codec_type":"video","width":4032,"height":3024,"pix_fmt":"yuvj420p","disposition":{"default":1,"dependent":0}},
            {"index":1,"codec_type":"video","width":320,"height":240,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":0}},
            {"index":2,"codec_type":"video","width":320,"height":240,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[{"index":0,"type":"Alpha (Split color and alpha channels)","disposition":{"default":0,"dependent":0},"components":[],
            "stream_groups":[],"streams":[{"index":1,"width":320,"height":240},{"index":2,"width":320,"height":240}]}]}"#;
        assert_eq!(parse(thumbnail)?, (4032, 3024, 0, false));

        // A Gain Map group pairs the primary image with a gray image too, and is not alpha.
        let gain_map = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"yuvj420p","disposition":{"default":1,"dependent":0}},
            {"index":1,"codec_type":"video","width":256,"height":256,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[{"index":0,"type":"Gain Map (Split base rendition and gain map)","disposition":{"default":0,"dependent":0},
            "components":[{"el_index":1,"width":512,"height":512}],"stream_groups":[],
            "streams":[{"index":0,"width":512,"height":512},{"index":1,"width":256,"height":256}]}]}"#;
        assert_eq!(parse(gain_map)?, (512, 512, 0, false));
        Ok(())
    }

    #[test]
    fn the_auxiliary_images_of_an_iphone_heic_are_not_alpha() -> TestResult {
        // The shape ffprobe 9.0 returns for an iPhone HEIC, cut to two tiles per grid and one segmentation matte.
        // The primary grid and the HDR gain map grid are made of `dependent` tiles, the thumbnail stands alone,
        // and the depth map (768x576) and the mattes (2016x1512) are gray streams of their own sizes.
        let iphone = br#"{"streams":[
            {"index":0,"codec_type":"video","width":640,"height":896,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":1,"codec_type":"video","width":640,"height":896,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":1}},
            {"index":2,"codec_type":"video","width":416,"height":312,"pix_fmt":"yuvj420p","disposition":{"default":0,"dependent":0}},
            {"index":3,"codec_type":"video","width":640,"height":896,"pix_fmt":"gray","disposition":{"default":0,"dependent":1}},
            {"index":4,"codec_type":"video","width":640,"height":896,"pix_fmt":"gray","disposition":{"default":0,"dependent":1}},
            {"index":5,"codec_type":"video","width":768,"height":576,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}},
            {"index":6,"codec_type":"video","width":2016,"height":1512,"pix_fmt":"gray","disposition":{"default":0,"dependent":0}}],
            "stream_groups":[
            {"type":"Tile Grid","disposition":{"default":1,"dependent":0},"components":[{"width":5712,"height":4284}],
            "streams":[{"index":0,"width":640,"height":896},{"index":1,"width":640,"height":896}]},
            {"type":"Tile Grid","disposition":{"default":0,"dependent":0},"components":[{"width":2856,"height":2142}],
            "streams":[{"index":3,"width":640,"height":896},{"index":4,"width":640,"height":896}]}]}"#;
        assert_eq!(parse(iphone)?, (5712, 4284, 0, false));

        // A tiled grayscale image without alpha: every gray stream is a tile of the primary grid.
        let tiled_grayscale = br#"{"streams":[
            {"index":0,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":1}},
            {"index":1,"codec_type":"video","width":512,"height":512,"pix_fmt":"gray","disposition":{"default":0,"dependent":1}}],
            "stream_groups":[{"type":"Tile Grid","disposition":{"default":1,"dependent":0},"components":[{"width":1024,"height":512}],
            "streams":[{"index":0,"width":512,"height":512},{"index":1,"width":512,"height":512}]}]}"#;
        assert_eq!(parse(tiled_grayscale)?, (1024, 512, 0, false));

        // A gray stream of a size of its own next to an untiled image is a depth map or a matte, not alpha.
        let depth = br#"{"streams":[{"codec_type":"video","width":4032,"height":3024,"pix_fmt":"yuvj420p","disposition":{"default":1,"dependent":0}},
            {"codec_type":"video","width":768,"height":576,"pix_fmt":"gray"}]}"#;
        assert_eq!(parse(depth)?, (4032, 3024, 0, false));
        Ok(())
    }
}
