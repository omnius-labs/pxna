# ffprobe 9.1 Pairs a HEIF Image With Its Alpha in an Alpha Stream Group and Reports the Rotation of a Tile Grid on the Group

**Source: Literature only** (FFmpeg source at tag `n9.1` / 2026-12-04)

One item of [knowledge.md](../knowledge.md).

## Fact

In ffmpeg 9.1, the HEIF reader marks an item as alpha when the type in its `auxC` property contains `urn:mpeg:hevc:2015:auxid:1` or `urn:mpeg:mpegB:cicp:systems:auxiliary:alpha`.
For each such item that an `auxl` reference ties to a base image, it makes a stream group of type `Alpha (Split color and alpha channels)` whose members are the base image and the alpha image.
Each member is a stream, or a stream group when the image is a tile grid.
When the base or the alpha has neither, it makes no group and logs a warning.

`ffprobe -show_streams -show_stream_groups -of json` prints an Alpha group with its `index` and `type`, an empty `components` list, its member streams in `streams`, and its member groups in `stream_groups` with their `index` and `type`.
The member streams are therefore listed in a group, although they are neither tiles nor `dependent`.

The rotation (Display Matrix) of a `Tile Grid` is printed in the `side_data_list` of the group itself.
The group's `components` entry still has the assembled `width` and `height`, but no `side_data_list`.
The Display Matrix keeps the `side_data_type` of `Display Matrix` and a `rotation` in degrees.

This holds for ffmpeg 9.1.
ffprobe 9.0.2 prints no Alpha group and prints the rotation of a `Tile Grid` on its component ([ffprobe and HEIC auxiliary images](./ffprobe-heic-auxiliary-images.md), [ffmpeg and HEIF tile grids](./ffmpeg-heif-tile-grid.md)).

We did not run ffprobe 9.1.
We did not check whether `tests/fixtures/alpha-grid.heic` gets an Alpha group whose members are two Tile Grids, or no group because its alpha is neither a stream nor a group.
We also did not check AVIF.

## Evidence

The source read was the tag `n9.1` of https://github.com/FFmpeg/FFmpeg.

- `mov_read_auxc` in https://github.com/FFmpeg/FFmpeg/blob/n9.1/libavformat/mov.c#L9447 sets `is_alpha` from the two `auxC` types, and `mov_parse_heif_layered_video_auxl_alpha` at https://github.com/FFmpeg/FFmpeg/blob/n9.1/libavformat/mov.c#L11777 makes the `AV_STREAM_GROUP_PARAMS_ALPHA` group. Both came in https://github.com/FFmpeg/FFmpeg/commit/5c83e281e66c3274c6e868dc4ae4268cebf68d65.
- https://github.com/FFmpeg/FFmpeg/commit/fc5fab9a87553b26aa49791d27e660818d5dde1c moved the rotation and the ICC profile of a tile grid from the `Tile Grid` parameters to the group's `coded_side_data`.
- `show_stream_group` in https://github.com/FFmpeg/FFmpeg/blob/n9.1/fftools/ffprobe.c#L2514 prints the group's `coded_side_data` as its `side_data_list` (line 2567), then the member groups and the member streams. `print_tile_grid_params` at line 2290 prints `width` and `height` and no side data, and `print_stream_group_params` at line 2496 prints no component for an Alpha group.
- In ffmpeg 9.0.2, `print_tile_grid_params` at https://github.com/FFmpeg/FFmpeg/blob/n9.0.2/fftools/ffprobe.c#L2158 prints the side data inside the component (line 2178).

The macOS run of `daemon-test` that installed Homebrew's ffmpeg 9.1 fits this reading: the media info of `grid-rot90.heic` had a rotation of 0 instead of 90, and `alpha.heic` was not sent to heif-dec, so its transparent half came out opaque (https://github.com/omnius-labs/pxna/actions/runs/47255513925/job/144781725808).

## Implication

This is why `has_alpha` in [image.rs](../../daemon/modules/engine/src/core/media/image.rs#L247) takes an Alpha group that has the primary image as a member for alpha, while a member of any other Alpha group is grouped and is not alpha ([Thumbnail Design §10.1](../design/thumbnail.md#read-heif-and-avif-as-ppm-and-use-heif-dec-for-alpha)).
It is also why `tile_grid_size` in [image.rs](../../daemon/modules/engine/src/core/media/image.rs#L217) reads the rotation from the group as well as from the component ([Video Playback Design §3](../design/video.md#3-media-info)).
The tests at [image.rs](../../daemon/modules/engine/src/core/media/image.rs#L579) and [image.rs](../../daemon/modules/engine/src/core/media/image.rs#L591) write the shapes above as read from the source.
The Docker image and the Linux and Windows CI runners use ffmpeg 9.0.2, and the macOS CI runner uses Homebrew's ffmpeg, so both shapes are in use.
