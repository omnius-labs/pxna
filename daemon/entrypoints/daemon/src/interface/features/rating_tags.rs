use async_trait::async_trait;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_engine::{model::Rating, service::media::MediaKind};
use omnius_pxna_interface::{apis, models};

use crate::{
    interface::error::{ApiError, ApiStatus},
    interface::{ApiServer, session::Claims},
    prelude::*,
};

#[allow(unused_variables)]
#[async_trait]
impl apis::ratings_tags::RatingsTags for ApiServer {
    type Claims = Claims;

    async fn get_rating(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetRatingPathParams,
        query_params: &models::GetRatingQueryParams,
    ) -> std::result::Result<apis::ratings_tags::GetRatingResponse, ()> {
        let rating = async {
            let path = self.rating_target(&path_params.library_id, &query_params.path).await?;
            self.state.rating_tags.rating(&claims.user.id, &path_params.library_id, &path).await
        }
        .await;
        Ok(match rating {
            Ok(rating) => apis::ratings_tags::GetRatingResponse::Status200_TheRating(models::RatingResponse::new(Self::rating_to_model(rating))),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn put_rating(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::PutRatingPathParams,
        query_params: &models::PutRatingQueryParams,
        body: &models::PutRatingRequest,
    ) -> std::result::Result<apis::ratings_tags::PutRatingResponse, ()> {
        let saved = async {
            let path = self.rating_target(&path_params.library_id, &query_params.path).await?;
            let rating = Self::rating_from_model(&body.rating);
            self.state.rating_tags.set_rating(&claims.user.id, &path_params.library_id, &path, rating).await?;
            Ok::<_, Error>(rating)
        }
        .await;
        Ok(match saved {
            Ok(rating) => apis::ratings_tags::PutRatingResponse::Status200_TheSavedRating(models::RatingResponse::new(Self::rating_to_model(rating))),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn get_entry_tags(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetEntryTagsPathParams,
        query_params: &models::GetEntryTagsQueryParams,
    ) -> std::result::Result<apis::ratings_tags::GetEntryTagsResponse, ()> {
        let tags = async {
            let path = self.rating_target(&path_params.library_id, &query_params.path).await?;
            self.state.rating_tags.entry_tags(&claims.user.id, &path_params.library_id, &path).await
        }
        .await;
        Ok(match tags {
            Ok(tags) => apis::ratings_tags::GetEntryTagsResponse::Status200_TheTags(models::EntryTagsResponse::new(Self::tags_to_model(tags))),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn put_entry_tags(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::PutEntryTagsPathParams,
        query_params: &models::PutEntryTagsQueryParams,
        body: &models::PutEntryTagsRequest,
    ) -> std::result::Result<apis::ratings_tags::PutEntryTagsResponse, ()> {
        let saved = async {
            let path = self.rating_target(&path_params.library_id, &query_params.path).await?;
            let names = body.tags.iter().map(|tag| tag.0.clone()).collect::<Vec<_>>();
            let tags = self.state.rating_tags.set_entry_tags(&claims.user.id, &path_params.library_id, &path, &names).await?;
            Ok::<_, Error>(tags)
        }
        .await;
        Ok(match saved {
            Ok(tags) => apis::ratings_tags::PutEntryTagsResponse::Status200_TheSavedTags(models::EntryTagsResponse::new(Self::tags_to_model(tags))),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn list_tag_words(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::ratings_tags::ListTagWordsResponse, ()> {
        Ok(match self.state.rating_tags.tags(&claims.user.id).await {
            Ok(tags) => apis::ratings_tags::ListTagWordsResponse::Status200_TheWords(models::TagsResponse::new(Self::tags_to_model(tags))),
            Err(error) => ApiError::from(error).into(),
        })
    }
}

impl ApiServer {
    /// 評価とタグの対象になる Entry を確かめ、保存の key にする Library 相対パスを返す。
    ///
    /// 存在する file で、サムネイルと同じ表で画像か動画と判定できるものに限る。`readonly` の Library と archive の中の path も対象にできる。
    async fn rating_target(&self, library_id: &str, path: &str) -> Result<String> {
        let entry = self.state.library.get_file(library_id, path).await?;
        if MediaKind::of_name(&entry.name).is_none() {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message(format!("only an image or a video can be rated or tagged: {}", entry.name)));
        }
        Ok(entry.path)
    }

    fn rating_to_model(rating: Option<Rating>) -> models::RatingValue {
        match rating {
            Some(Rating::Good) => models::RatingValue::Good,
            Some(Rating::Bad) => models::RatingValue::Bad,
            None => models::RatingValue::None,
        }
    }

    fn rating_from_model(value: &models::RatingValue) -> Option<Rating> {
        match value {
            models::RatingValue::Good => Some(Rating::Good),
            models::RatingValue::Bad => Some(Rating::Bad),
            models::RatingValue::None => None,
        }
    }

    fn tags_to_model(tags: Vec<String>) -> Vec<models::TagName> {
        tags.into_iter().map(models::TagName).collect()
    }
}

impl From<ApiError> for apis::ratings_tags::GetRatingResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::ratings_tags::PutRatingResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::ratings_tags::GetEntryTagsResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::ratings_tags::PutEntryTagsResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::ratings_tags::ListTagWordsResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

#[cfg(test)]
mod tests {
    use http::StatusCode;
    use serde_json::json;
    use testresult::TestResult;

    use omnius_pxna_engine::service::storage::ArchiveOptions;

    use crate::interface::test_support::*;

    use super::*;

    const RATING: &str = "/api/v1/libraries/photos/entries/rating";
    const TAGS: &str = "/api/v1/libraries/photos/entries/tags";

    async fn login(router: &axum::Router) -> TestResult<String> {
        let setup = send(router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        bearer(&setup)
    }

    async fn put(router: &axum::Router, headers: &[(&str, &str)], uri: &str, body: serde_json::Value) -> TestResult {
        assert_eq!(send(router, Method::PUT, uri, headers, Some(body)).await?.status, StatusCode::OK);
        Ok(())
    }

    #[tokio::test]
    async fn rating_is_saved_replaced_and_cleared_for_an_image() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        std::fs::write(fixture._dir.path().join("library").join("p.png"), b"pixel")?;
        let router = router(&fixture);
        let token = login(&router).await?;
        let headers = &[("authorization", token.as_str())];

        let first = send(&router, Method::GET, &format!("{RATING}?path=/p.png"), headers, None).await?;
        assert_eq!((first.status, first.body), (StatusCode::OK, json!({"rating": "none"})));
        for value in ["good", "bad", "none"] {
            let saved = send(&router, Method::PUT, &format!("{RATING}?path=/p.png"), headers, Some(json!({"rating": value}))).await?;
            assert_eq!((saved.status, saved.body), (StatusCode::OK, json!({"rating": value})));
            let read = send(&router, Method::GET, &format!("{RATING}?path=/p.png"), headers, None).await?;
            assert_eq!(read.body, json!({"rating": value}));
        }

        let unknown = send(&router, Method::PUT, &format!("{RATING}?path=/p.png"), headers, Some(json!({"rating": "great"}))).await?;
        assert!(unknown.status.is_client_error(), "{}", unknown.status);
        Ok(())
    }

    #[tokio::test]
    async fn only_an_existing_image_or_video_can_be_rated() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let router = router(&fixture);
        let token = login(&router).await?;
        let headers = &[("authorization", token.as_str())];

        let text = send(&router, Method::PUT, &format!("{RATING}?path=/photos/notes.txt"), headers, Some(json!({"rating": "good"}))).await?;
        assert_eq!(text.status, StatusCode::BAD_REQUEST);
        let missing = send(&router, Method::PUT, &format!("{RATING}?path=/missing.png"), headers, Some(json!({"rating": "good"}))).await?;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        let unread = send(&router, Method::GET, &format!("{RATING}?path=/missing.png"), headers, None).await?;
        assert_eq!(unread.status, StatusCode::NOT_FOUND);
        let unrateable = send(&router, Method::GET, &format!("{RATING}?path=/photos/notes.txt"), headers, None).await?;
        assert_eq!(unrateable.status, StatusCode::BAD_REQUEST);
        let folder = send(&router, Method::PUT, &format!("{RATING}?path=/"), headers, Some(json!({"rating": "good"}))).await?;
        assert_eq!(folder.status, StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[tokio::test]
    async fn a_readonly_library_and_an_archive_entry_accept_ratings_and_tags() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let video = fixture._dir.path().join("videos").join("v.mp4");
        std::fs::write(&video, b"video")?;
        let before = std::fs::metadata(&video)?.modified()?;
        let router = router(&fixture);
        let token = login(&router).await?;
        let headers = &[("authorization", token.as_str())];

        let rated = send(
            &router,
            Method::PUT,
            "/api/v1/libraries/videos/entries/rating?path=/v.mp4",
            headers,
            Some(json!({"rating": "bad"})),
        )
        .await?;
        assert_eq!((rated.status, rated.body), (StatusCode::OK, json!({"rating": "bad"})));
        let tagged = send(
            &router,
            Method::PUT,
            "/api/v1/libraries/videos/entries/tags?path=/v.mp4",
            headers,
            Some(json!({"tags": ["clip"]})),
        )
        .await?;
        assert_eq!((tagged.status, tagged.body), (StatusCode::OK, json!({"tags": ["clip"]})));
        assert_eq!(
            (std::fs::read(&video)?, std::fs::metadata(&video)?.modified()?),
            (b"video".to_vec(), before),
            "the file stays as it was"
        );

        let inner = send(
            &router,
            Method::PUT,
            &format!("{RATING}?path=/photos/a.7z/dir/x.png"),
            headers,
            Some(json!({"rating": "good"})),
        )
        .await?;
        assert_eq!((inner.status, inner.body), (StatusCode::OK, json!({"rating": "good"})));
        let read = send(&router, Method::GET, &format!("{RATING}?path=/photos/a.7z/dir/x.png"), headers, None).await?;
        assert_eq!(read.body, json!({"rating": "good"}));
        Ok(())
    }

    #[tokio::test]
    async fn tags_are_saved_as_a_set_and_their_words_are_listed() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        std::fs::write(fixture._dir.path().join("library").join("p.png"), b"pixel")?;
        let router = router(&fixture);
        let token = login(&router).await?;
        let headers = &[("authorization", token.as_str())];

        let body = json!({"tags": [" trip ", "cat", "trip"]});
        let saved = send(&router, Method::PUT, &format!("{TAGS}?path=/p.png"), headers, Some(body)).await?;
        assert_eq!((saved.status, saved.body), (StatusCode::OK, json!({"tags": ["cat", "trip"]})));
        // The tags belong to the user, so another session of the same user reads them.
        let second = send(&router, Method::POST, "/api/v1/auth/login", &[], credentials("owner", "password1", "bearer")).await?;
        let other = bearer(&second)?;
        let read = send(&router, Method::GET, &format!("{TAGS}?path=/p.png"), &[("authorization", other.as_str())], None).await?;
        assert_eq!(read.body, json!({"tags": ["cat", "trip"]}));
        let words = send(&router, Method::GET, "/api/v1/tags/words", headers, None).await?;
        assert_eq!(words.body, json!({"tags": ["cat", "trip"]}));
        Ok(())
    }

    #[tokio::test]
    async fn refused_tags_are_a_bad_request_and_change_nothing() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        std::fs::write(fixture._dir.path().join("library").join("p.png"), b"pixel")?;
        let router = router(&fixture);
        let token = login(&router).await?;
        let headers = &[("authorization", token.as_str())];
        put(&router, headers, &format!("{TAGS}?path=/p.png"), json!({"tags": ["keep"]})).await?;

        // The engine refuses a blank name. The generated router refuses an oversized array before it reaches the engine.
        let too_many = (0..33).map(|index| format!("t{index}")).collect::<Vec<_>>();
        for (tags, detail) in [(json!(["  "]), None), (json!(too_many), Some("body.tags"))] {
            let refused = send(&router, Method::PUT, &format!("{TAGS}?path=/p.png"), headers, Some(json!({"tags": tags}))).await?;
            assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{tags}");
            match detail {
                Some(detail) => assert!(refused.body["detail"].as_str().is_some_and(|value| value.contains(detail)), "{}", refused.body),
                None => assert!(refused.body.get("detail").is_none(), "{}", refused.body),
            }
        }
        let read = send(&router, Method::GET, &format!("{TAGS}?path=/p.png"), headers, None).await?;
        assert_eq!(read.body, json!({"tags": ["keep"]}));
        Ok(())
    }

    #[tokio::test]
    async fn a_listing_keeps_the_entries_that_match_the_rating_and_tag_conditions() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        for name in ["both.png", "rated.png", "tagged.png"] {
            std::fs::write(fixture._dir.path().join("library").join(name), b"x")?;
        }
        let router = router(&fixture);
        let token = login(&router).await?;
        let headers = &[("authorization", token.as_str())];
        for name in ["both.png", "rated.png"] {
            put(&router, headers, &format!("{RATING}?path=/{name}"), json!({"rating": "good"})).await?;
        }
        for name in ["both.png", "tagged.png"] {
            put(&router, headers, &format!("{TAGS}?path=/{name}"), json!({"tags": ["trip"]})).await?;
        }

        let body = json!({"scope": {"locations": [{"libraryId": "photos", "path": "/"}]}, "filter": {"rating": "good", "tags": ["trip"]}});
        let listed = send(&router, Method::POST, "/api/v1/entries", headers, Some(body)).await?;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
        let items = listed.body["items"].as_array().ok_or("items")?;
        assert_eq!(items.iter().filter_map(|item| item["entry"]["path"].as_str()).collect::<Vec<_>>(), ["/both.png"]);
        assert_eq!(listed.body["page"]["totalCount"], 1);
        Ok(())
    }
}
