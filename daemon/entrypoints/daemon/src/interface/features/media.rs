use async_trait::async_trait;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_engine::service::{
    media::MediaKind,
    work::{IoScope, WorkClass, WorkPools, WorkPriorityPool},
};
use omnius_pxna_interface::{apis, models, types::ByteArray};

use crate::{
    interface::error::{ApiError, ApiStatus},
    interface::{ApiServer, session::Claims},
    prelude::*,
};

mod media_info;
mod route;

pub use media_info::*;
pub use route::*;

#[allow(unused_variables)]
#[async_trait]
impl apis::media::Media for ApiServer {
    type Claims = Claims;

    async fn get_media_info(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetMediaInfoPathParams,
        query_params: &models::GetMediaInfoQueryParams,
    ) -> std::result::Result<apis::media::GetMediaInfoResponse, ()> {
        // 再生と情報パネルが開いた 1 件の情報なので、ユーザーが待っているものとして数える。
        // occupy は枠を使わずに下位の段を保留するだけで、probe 自体は従来どおり Foreground の枠で走る。
        let _waiting = media_info_pool(&self.state.pools, &query_params.path).occupy(WorkClass::Interactive);
        let result = async {
            let source = self.state.mutation.source(&path_params.library_id, &query_params.path, false, false).await?;
            Ok::<_, Error>(MediaInfoModel::from(self.state.media_info.probe(&source, IoScope::detached(WorkClass::Foreground)).await?))
        }
        .await;
        Ok(match result {
            Ok(info) => apis::media::GetMediaInfoResponse::Status200_MediaInformationOfAnImageOrAVideo(models::MediaInfoResponse::new(info.0)),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn get_image_socket(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::media::GetImageSocketResponse, ()> {
        // 外側のルータの手書きの route が先に処理するため、この実装は呼ばれない。
        let error = ApiError::new(
            ApiStatus::InternalServerError,
            models::ErrorKind::InternalServerError,
            Some("served by a hand-written route".to_string()),
        );
        Ok(apis::media::GetImageSocketResponse::Status500_InternalServerError(error.body))
    }

    async fn create_video_session(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::CreateVideoSessionPathParams,
        body: &models::VideoSessionCreateRequest,
    ) -> std::result::Result<apis::media::CreateVideoSessionResponse, ()> {
        Ok(match self.state.videos.create(&path_params.library_id, &body.path).await {
            Ok(info) => apis::media::CreateVideoSessionResponse::Status201_VideoSessionCreated(models::VideoSessionResponse::new(models::VideoSession::new(
                info.id,
                info.library_id,
                info.path,
                info.playlist_url,
                info.duration_secs,
            ))),
            Err(error) => ApiError::from(error).into(),
        })
    }
    async fn delete_video_session(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::DeleteVideoSessionPathParams,
    ) -> std::result::Result<apis::media::DeleteVideoSessionResponse, ()> {
        Ok(match self.state.videos.close(&path_params.library_id, &path_params.session_id).await {
            Ok(()) => apis::media::DeleteVideoSessionResponse::Status204_VideoSessionEnded,
            Err(error) => ApiError::from(error).into(),
        })
    }
    async fn get_video_playlist(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetVideoPlaylistPathParams,
    ) -> std::result::Result<apis::media::GetVideoPlaylistResponse, ()> {
        Ok(match self.state.videos.playlist(&path_params.library_id, &path_params.session_id).await {
            Ok(playlist) => apis::media::GetVideoPlaylistResponse::Status200_VODPlaylist(playlist),
            Err(error) => ApiError::from(error).into(),
        })
    }
    async fn get_video_segment(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetVideoSegmentPathParams,
    ) -> std::result::Result<apis::media::GetVideoSegmentResponse, ()> {
        let result = async {
            let index = VideoSessionRoute::index(&path_params.segment_name)?;
            let mut reader = self.state.videos.segment(&path_params.library_id, &path_params.session_id, index).await?;
            let mut bytes = Vec::new();
            tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut bytes).await?;
            Ok::<_, Error>(bytes)
        }
        .await;
        Ok(match result {
            Ok(bytes) => apis::media::GetVideoSegmentResponse::Status200_MPEGTransportStreamSegment(ByteArray(bytes)),
            Err(error) => ApiError::from(error).into(),
        })
    }
}

impl From<ApiError> for apis::media::CreateVideoSessionResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::media::DeleteVideoSessionResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            ApiStatus::Gone => Self::Status410_TheVideoSessionWasEndedToMakeWayForANewerOne(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::media::GetMediaInfoResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::media::GetVideoPlaylistResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            ApiStatus::Gone => Self::Status410_TheVideoSessionWasEndedToMakeWayForANewerOne(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::media::GetVideoSegmentResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            ApiStatus::Gone => Self::Status410_TheVideoSessionWasEndedToMakeWayForANewerOne(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

/// A video, and a file with an unknown extension that ffprobe reads as a video, count in the video pool; an image counts in the image process pool.
// omnius-lint:allow(free-fn) Pure pool choice for the media info handler, with no owning type
fn media_info_pool<'a>(pools: &'a WorkPools, path: &str) -> &'a WorkPriorityPool {
    if uses_video_pool(MediaKind::of_name(path)) {
        &pools.process_video
    } else {
        &pools.process_image
    }
}

// omnius-lint:allow(free-fn) Pure kind check for media_info_pool, with no owning type
fn uses_video_pool(kind: Option<MediaKind>) -> bool {
    matches!(kind, Some(MediaKind::Video) | None)
}

#[cfg(test)]
mod tests {
    use http::StatusCode;
    use serde_json::json;
    use testresult::TestResult;

    use omnius_pxna_engine::service::storage::ArchiveOptions;

    use crate::interface::test_support::*;

    use super::*;

    #[test]
    fn videos_and_unknown_files_are_probed_on_the_video_budget() {
        assert!(uses_video_pool(MediaKind::of_name("a/clip.MP4")));
        assert!(uses_video_pool(MediaKind::of_name("a/clip.unknown")));
        assert!(!uses_video_pool(MediaKind::of_name("a/photo.heic")));
        assert!(!uses_video_pool(MediaKind::of_name("a/photo.png")));
    }

    fn ffmpeg_has_encoder(encoder: &str) -> bool {
        std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).lines().any(|line| line.split_whitespace().nth(1) == Some(encoder)))
            .unwrap_or(false)
    }

    fn write_webm(path: &std::path::Path, encoder: &str) -> TestResult {
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=160x90:rate=10",
                "-c:v",
                encoder,
                "-b:v",
                "200k",
            ])
            .arg(path)
            .status()?;
        assert!(status.success(), "ffmpeg failed to create a {encoder} video");
        Ok(())
    }

    #[tokio::test]
    async fn the_media_info_of_an_image_has_no_video() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let root = &fixture.server.state.conf.libraries[0].path;
        image::RgbaImage::new(40, 20).save(root.join("pic.png"))?;
        let router = router(&fixture);
        let uri = "/api/v1/libraries/photos/entries/media?path=/pic.png";
        assert_eq!(send(&router, Method::GET, uri, &[], None).await?.status, StatusCode::UNAUTHORIZED);
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        let bearer = bearer(&setup)?;
        let info = send(&router, Method::GET, uri, &[("authorization", bearer.as_str())], None).await?;
        assert_eq!(info.status, StatusCode::OK);
        let media = &info.body["mediaInfo"];
        assert_eq!(media["kind"], "image");
        assert_eq!(media["image"]["contentType"], "image/png");
        assert_eq!((media["image"]["width"].as_u64(), media["image"]["height"].as_u64()), (Some(40), Some(20)));
        assert_eq!(media["image"]["shooting"], json!({}), "an image without Exif has no shooting information");
        assert!(media.get("video").is_none(), "an image has no video");
        assert!(media["image"]["shooting"].get("latitude").is_none());

        std::fs::write(root.join("broken.png"), b"not an image")?;
        let broken = send(
            &router,
            Method::GET,
            "/api/v1/libraries/photos/entries/media?path=/broken.png",
            &[("authorization", bearer.as_str())],
            None,
        )
        .await?;
        assert_eq!((broken.status, broken.body["code"].as_str()), (StatusCode::BAD_REQUEST, Some("UnsupportedType")));
        Ok(())
    }

    #[tokio::test]
    async fn a_video_session_is_served_and_closed_over_http() -> TestResult {
        let available = ["ffmpeg", "ffprobe"]
            .iter()
            .all(|program| std::process::Command::new(program).arg("-version").output().is_ok_and(|output| output.status.success()));
        if !available {
            assert!(std::env::var_os("PXNA_REQUIRE_FFMPEG").is_none());
            return Ok(());
        }
        let fixture = fixture(ArchiveOptions::default()).await?;
        let root = &fixture.server.state.conf.libraries[0].path;
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=160x90:rate=10",
                "-c:v",
                "mpeg4",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(root.join("clip.mp4"))
            .status()?;
        assert!(status.success());
        let router = router(&fixture);
        let no_auth = send(&router, Method::GET, "/api/v1/libraries/photos/entries/media?path=/clip.mp4", &[], None).await?;
        assert_eq!(no_auth.status, StatusCode::UNAUTHORIZED);
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        let bearer = bearer(&setup)?;
        let headers = &[("authorization", bearer.as_str())];
        let info = send(&router, Method::GET, "/api/v1/libraries/photos/entries/media?path=/clip.mp4", headers, None).await?;
        assert_eq!(info.status, StatusCode::OK);
        assert_eq!(info.body["mediaInfo"]["kind"], "video");
        assert_eq!(info.body["mediaInfo"]["video"]["videoCodec"], "mpeg4");
        assert!(info.body["mediaInfo"].get("image").is_none(), "a video has no image");
        let created = send(&router, Method::POST, "/api/v1/libraries/photos/video/sessions", headers, Some(json!({"path":"/clip.mp4"}))).await?;
        assert_eq!(created.status, StatusCode::CREATED);
        let id = created.body["session"]["id"].as_str().ok_or("no id")?;
        let url = created.body["session"]["playlistUrl"].as_str().ok_or("no playlist")?;
        assert_eq!(send(&router, Method::GET, url, &[], None).await?.status, StatusCode::UNAUTHORIZED);
        let playlist = send(&router, Method::GET, url, headers, None).await?;
        assert_eq!(playlist.status, StatusCode::OK);
        assert_eq!(playlist.header("content-type"), Some("application/vnd.apple.mpegurl"));
        assert!(playlist.bytes.starts_with(b"#EXTM3U"));
        let segment_url = format!("/api/v1/libraries/photos/video/sessions/{id}/segments/0.ts");
        let segment = send(&router, Method::GET, &segment_url, headers, None).await?;
        assert_eq!(segment.status, StatusCode::OK);
        assert_eq!(segment.header("content-type"), Some("video/mp2t"));
        assert_eq!(segment.bytes[0], 0x47);
        assert_eq!(segment.header("content-length"), Some(segment.bytes.len().to_string().as_str()));
        let wrong_scope = segment_url.replace("/photos/", "/other/");
        assert_eq!(send(&router, Method::GET, &wrong_scope, headers, None).await?.status, StatusCode::NOT_FOUND);
        let invalid = segment_url.replace("/0.ts", "/0.png");
        assert_eq!(send(&router, Method::GET, &invalid, headers, None).await?.status, StatusCode::BAD_REQUEST);
        // A new session ends the oldest at the limit of one; the ended session is gone, and an unknown one is not found.
        let newer = send(&router, Method::POST, "/api/v1/libraries/photos/video/sessions", headers, Some(json!({"path":"/clip.mp4"}))).await?;
        assert_eq!(newer.status, StatusCode::CREATED);
        let close_url = format!("/api/v1/libraries/photos/video/sessions/{id}");
        for (method, ended) in [(Method::GET, url.to_string()), (Method::GET, segment_url.clone()), (Method::DELETE, close_url.clone())] {
            let response = send(&router, method, &ended, headers, None).await?;
            assert_eq!(response.status, StatusCode::GONE, "{ended}");
            assert_eq!(response.body["code"], "SessionEvicted", "{ended}");
        }
        let unknown = url.replace(id, "vid_unknown");
        let response = send(&router, Method::GET, &unknown, headers, None).await?;
        assert_eq!((response.status, response.body["code"].as_str()), (StatusCode::NOT_FOUND, Some("NotFound")));
        let newer_id = newer.body["session"]["id"].as_str().ok_or("no id")?;
        let newer_close = format!("/api/v1/libraries/photos/video/sessions/{newer_id}");
        let newer_url = newer.body["session"]["playlistUrl"].as_str().ok_or("no playlist")?;
        assert_eq!(send(&router, Method::DELETE, &newer_close, headers, None).await?.status, StatusCode::NO_CONTENT);
        assert_eq!(
            send(&router, Method::GET, newer_url, headers, None).await?.status,
            StatusCode::NOT_FOUND,
            "a closed session is not evicted"
        );
        Ok(())
    }

    #[tokio::test]
    async fn vp8_and_vp9_webm_are_read_and_vp9_is_played() -> TestResult {
        let available = ["ffmpeg", "ffprobe"]
            .iter()
            .all(|program| std::process::Command::new(program).arg("-version").output().is_ok_and(|output| output.status.success()));
        if !available {
            assert!(std::env::var_os("PXNA_REQUIRE_FFMPEG").is_none());
            return Ok(());
        }
        let fixture = fixture(ArchiveOptions::default()).await?;
        let root = &fixture.server.state.conf.libraries[0].path;
        let router = router(&fixture);
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        let bearer = bearer(&setup)?;
        let headers = &[("authorization", bearer.as_str())];
        for (encoder, codec) in [("libvpx-vp9", "vp9"), ("libvpx", "vp8")] {
            if !ffmpeg_has_encoder(encoder) {
                eprintln!("skipped: this ffmpeg build has no {encoder} encoder");
                continue;
            }
            let name = format!("{codec}.webm");
            write_webm(&root.join(&name), encoder)?;
            let info = send(&router, Method::GET, &format!("/api/v1/libraries/photos/entries/media?path=/{name}"), headers, None).await?;
            assert_eq!(info.status, StatusCode::OK, "{codec}");
            assert_eq!(info.body["mediaInfo"]["video"]["videoCodec"], codec);
            assert_eq!(info.body["mediaInfo"]["video"]["durationSecs"].as_f64(), Some(2.0), "{codec}");
            if codec != "vp9" {
                continue;
            }
            let created = send(
                &router,
                Method::POST,
                "/api/v1/libraries/photos/video/sessions",
                headers,
                Some(json!({"path": "/vp9.webm"})),
            )
            .await?;
            assert_eq!(created.status, StatusCode::CREATED);
            let id = created.body["session"]["id"].as_str().ok_or("no id")?;
            let url = created.body["session"]["playlistUrl"].as_str().ok_or("no playlist")?;
            let playlist = send(&router, Method::GET, url, headers, None).await?;
            assert_eq!(playlist.status, StatusCode::OK);
            assert!(playlist.bytes.starts_with(b"#EXTM3U"));
            let segment_url = format!("/api/v1/libraries/photos/video/sessions/{id}/segments/0.ts");
            let segment = send(&router, Method::GET, &segment_url, headers, None).await?;
            assert_eq!(segment.status, StatusCode::OK);
            assert_eq!(segment.bytes[0], 0x47);
            let close_url = format!("/api/v1/libraries/photos/video/sessions/{id}");
            assert_eq!(send(&router, Method::DELETE, &close_url, headers, None).await?.status, StatusCode::NO_CONTENT);
        }
        Ok(())
    }
}
