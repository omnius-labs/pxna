# ffprobe 9.1 Pairs a HEIF Image, or Each of Its Tiles, With Its Alpha in an Alpha Stream Group and Reports the Rotation of a Tile Grid on the Group

**Source: Verified** (ffmpeg n9.1-10-g918444b930 / 2026-12-06)

One item of [knowledge.md](../knowledge.md).

## Fact

In ffmpeg 9.1, the HEIF reader marks an item as alpha when the type in its `auxC` property contains `urn:mpeg:hevc:2015:auxid:1` or `urn:mpeg:mpegB:cicp:systems:auxiliary:alpha`.
For each such item that an `auxl` reference ties to a base image, it makes a stream group of type `Alpha (Split color and alpha channels)` whose members are the base image and the alpha image.
Each member is a stream, or a stream group when the image is a tile grid.
When the base or the alpha has neither, it makes no group and logs a warning.

So the shape follows where the file puts the `auxl` reference.
When the alpha is one image tied to the primary image, there is one Alpha group of the two.
When each alpha tile is tied to a color tile and no alpha grid exists, there is one Alpha group per tile, each with a color tile and its alpha tile; the color tiles are also in the primary `Tile Grid`, and the alpha tiles are in no other group.
When an alpha grid is tied to the color grid, the source makes one Alpha group whose members are the two `Tile Grid` groups; no file of that shape was run.

`ffprobe -show_streams -show_stream_groups -of json` prints an Alpha group with its `index` and `type`, an empty `components` list, its member streams in `streams`, and its member groups in `stream_groups` with their `index` and `type`.
The member streams are therefore listed in a group, although the alpha streams are not `dependent`.

The rotation (Display Matrix) of a `Tile Grid` is printed in the `side_data_list` of the group itself.
The group's `components` entry still has the assembled `width` and `height`, but no `side_data_list`.
The Display Matrix keeps the `side_data_type` of `Display Matrix` and a `rotation` in degrees.

This holds for ffmpeg 9.1.
ffprobe 9.0.2 prints no Alpha group and prints the rotation of a `Tile Grid` on its component ([ffprobe and HEIC auxiliary images](./ffprobe-heic-auxiliary-images.md), [ffmpeg and HEIF tile grids](./ffmpeg-heif-tile-grid.md)).

## Basis

The fixtures are under `daemon/modules/engine/tests/fixtures`.
With the BtbN static build `ffmpeg-n9.1-10-g918444b930-linuxarm64-gpl-9.1` (https://github.com/BtbN/FFmpeg-Builds/releases/tag/autobuild-2026-12-05-12-43) in a Debian trixie arm64 container, the following was run for each file, and the `index`, `width`, `height`, `pix_fmt`, and `disposition` of each stream and the `index`, `type`, `components`, `side_data_list`, and members of each stream group were read from the JSON.

```sh
ffprobe -v warning -show_streams -show_stream_groups -of json "$file"
```

| Fixture | Streams | Stream groups |
| --- | --- | --- |
| `alpha.heic`, `alpha.avif` | 0, color, 512×512; 1, `gray`, 512×512; neither `default` nor `dependent` | One Alpha group of streams 0 and 1 |
| `alpha-grid.heic`, `alpha-grid.avif` | 0, 2, 4, 6, color tiles, 512×512, `dependent`; 1, 3, 5, 7, `gray` tiles, 512×512, not `dependent` | One `Tile Grid` of 1024×1024, `default`, with streams 0, 2, 4, 6; four Alpha groups of streams 0 and 1, 2 and 3, 4 and 5, 6 and 7 |
| `grid-rot90.heic` | 0 to 5, color tiles, 512×512, `dependent` | One `Tile Grid` of 1280×960, `default`, whose `side_data_list` has a Display Matrix with a `rotation` of 90 |

The alpha fixtures printed no warning, so no alpha item was left without a group; `grid.heic` and `grid-rot90.heic` printed only `Ignoring duplicate CLLI/COLL`.

The item references were read from the first `iref` box of each file with a short Python script that walks its entries (type, the item it is from, and the items it is to).
In both `alpha-grid.heic` and `alpha-grid.avif`, the `iref` box has `dimg` from item 1 to items 2, 4, 6, and 8, and `auxl` from items 3, 5, 7, and 9 to items 2, 4, 6, and 8 one by one, so each alpha tile is tied to a color tile and there is no alpha grid item.

The source read was the tag `n9.1` of https://github.com/FFmpeg/FFmpeg, last on 2026-12-06.

- `mov_read_auxc` in https://github.com/FFmpeg/FFmpeg/blob/n9.1/libavformat/mov.c#L9447 sets `is_alpha` from the two `auxC` types. `mov_parse_heif_layered_video` makes a group for every `auxl` reference of an alpha item (line 11996), through `mov_parse_heif_layered_video_auxl_alpha` at https://github.com/FFmpeg/FFmpeg/blob/n9.1/libavformat/mov.c#L11777, which adds each image as a stream or a stream group. Both came in https://github.com/FFmpeg/FFmpeg/commit/5c83e281e66c3274c6e868dc4ae4268cebf68d65.
- https://github.com/FFmpeg/FFmpeg/commit/fc5fab9a87553b26aa49791d27e660818d5dde1c moved the rotation and the ICC profile of a tile grid from the `Tile Grid` parameters to the group's `coded_side_data`.
- `show_stream_group` in https://github.com/FFmpeg/FFmpeg/blob/n9.1/fftools/ffprobe.c#L2514 prints the group's `coded_side_data` as its `side_data_list` (line 2567), then the member groups and the member streams. `print_tile_grid_params` at line 2290 prints `width` and `height` and no side data, and `print_stream_group_params` at line 2496 prints no component for an Alpha group.
- In ffmpeg 9.0.2, `print_tile_grid_params` at https://github.com/FFmpeg/FFmpeg/blob/n9.0.2/fftools/ffprobe.c#L2158 prints the side data inside the component (line 2178).

## Implication

This is why `has_alpha` in [ffprobe/image.rs](../../daemon/modules/engine/src/core/media/ffprobe/image.rs#L172) takes an Alpha group that has the primary image, or a tile of the primary `Tile Grid`, as a member for alpha, while a member of any other Alpha group is grouped and is not alpha ([Thumbnail Design §10.1](../design/thumbnail.md#read-heif-and-avif-as-ppm-and-use-heif-dec-for-alpha)).
It is also why `tile_grid_size` in [ffprobe/image.rs](../../daemon/modules/engine/src/core/media/ffprobe/image.rs#L141) reads the rotation from the group as well as from the component ([Video Playback Design §3](../design/video.md#3-media-info)).
The tests at [ffprobe/image.rs](../../daemon/modules/engine/src/core/media/ffprobe/image.rs#L303) and [ffprobe/image.rs](../../daemon/modules/engine/src/core/media/ffprobe/image.rs#L315) write the shapes above.
The Docker image and the Linux and Windows CI runners use ffmpeg 9.0.2, and the macOS CI runner uses Homebrew's ffmpeg, so both shapes are in use.
