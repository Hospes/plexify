//! The metadata providers (Kotlin: `data/`): what a provider can be asked ([`MetadataProvider`]), how its failures are
//! told apart ([`MetadataError`]), and TMDB, the only one ([`tmdb`]).

pub mod json;
pub mod tmdb;

use std::fmt;

use crate::domain::model::{
    AlternativeTitles, CanonicalMedia, CanonicalSeason, CanonicalShow, EpisodeGroup, ExternalIds,
    MediaId, MediaSearchResult,
};

/// A provider's failure. Kotlin tells them apart by exception class, which [kind](MetadataError::kind) stands for;
/// Plexify prints only the [message](MetadataError::message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataError {
    kind: ErrorKind,
    message: String,
    /// The messages of the causes Kotlin's exception chains, which credentials may appear in (a request URL).
    cause: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The provider has no such record (HTTP 404), e.g. a season it numbers differently. Expected, not an error.
    NotFound,
    /// The provider did not answer in time. Says nothing about whether the record exists.
    Timeout,
    /// The connection to the provider failed (DNS, refused, TLS, …).
    Connection,
    /// Several requests in a row got no answer, so the rest of the run's fail at once.
    Unreachable,
    /// TMDB still refused the request with HTTP 429 after the retries.
    RateLimited,
    /// TMDB answered 401: the credentials are wrong, revoked or expired.
    CredentialsRejected,
    /// The provider can't do this (Kotlin: `UnsupportedOperationException`).
    Unsupported,
    /// Any other failed request: an HTTP error, a body that could not be read (Kotlin: `IllegalStateException`).
    IllegalState,
    /// A call without what it needs, e.g. a show without a TMDB ID (Kotlin: `IllegalArgumentException`).
    IllegalArgument,
    /// A JSON body that doesn't fit what was asked for (Kotlin: Ktor's `JsonConvertException`).
    JsonConvert,
    /// A `Content-Type` Ktor can't parse (Kotlin: Ktor's `BadContentTypeFormatException`).
    BadContentType,
    /// A failure whose message carried a credential, retold with it masked (Kotlin: `TmdbRedactedException`).
    Redacted,
}

impl ErrorKind {
    /// The Kotlin exception class this kind stands for.
    pub fn kotlin_class(self) -> &'static str {
        match self {
            ErrorKind::NotFound => "MetadataNotFoundException",
            ErrorKind::Timeout => "MetadataTimeoutException",
            ErrorKind::Connection => "MetadataConnectionException",
            ErrorKind::Unreachable => "MetadataUnreachableException",
            ErrorKind::RateLimited => "TmdbRateLimitedException",
            ErrorKind::CredentialsRejected => "TmdbCredentialsRejectedException",
            ErrorKind::Unsupported => "UnsupportedOperationException",
            ErrorKind::IllegalState => "IllegalStateException",
            ErrorKind::IllegalArgument => "IllegalArgumentException",
            ErrorKind::JsonConvert => "JsonConvertException",
            ErrorKind::BadContentType => "BadContentTypeFormatException",
            ErrorKind::Redacted => "TmdbRedactedException",
        }
    }
}

impl MetadataError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> MetadataError {
        MetadataError {
            kind,
            message: message.into(),
            cause: None,
        }
    }

    /// With the message of a cause that may name the request (see [`tmdb::TmdbCredentials::redact_error`]).
    pub fn with_cause(mut self, cause: impl Into<String>) -> MetadataError {
        self.cause = Some(cause.into());
        self
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn cause(&self) -> Option<&str> {
        self.cause.as_deref()
    }

    pub fn is(&self, kind: ErrorKind) -> bool {
        self.kind == kind
    }
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MetadataError {}

pub type MetadataResult<T> = Result<T, MetadataError>;

/// A source of movie and show records (Kotlin: `MetadataProvider`). A provider answers what it supports; the rest
/// fails as [`ErrorKind::Unsupported`].
pub trait MetadataProvider {
    fn id(&self) -> &str;

    /// The template placeholders of the IDs it supplies ("tmdbid", "imdbid").
    fn supported_ids(&self) -> &[&str];

    fn search(&self, title: &str, year: Option<&str>) -> MetadataResult<Vec<MediaSearchResult>>;

    /// Movies titled like [title] with a release in [year]: a narrower second search for when [search] misses the
    /// film, e.g. a remake whose namesakes fill the first page. A provider whose [search] already filters by year
    /// returns nothing.
    fn search_movies(&self, _title: &str, _year: &str) -> MetadataResult<Vec<MediaSearchResult>> {
        Ok(Vec::new())
    }

    /// [results], this provider's answer to a search for [title], with the aliases its search results don't carry,
    /// for the results that need them. Each record's aliases come through [cache]. With [with_external_ids], a fetch
    /// also brings the record's external IDs when the same request can, for [cache] to keep. Fails when a lookup
    /// failed and the missing alias may be the match.
    fn with_alternative_titles(
        &self,
        results: Vec<MediaSearchResult>,
        _title: &str,
        _cache: &mut dyn AliasCache,
        _with_external_ids: bool,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        Ok(results)
    }

    /// The movie [id] names, with every title it is known by and its IMDb ID when the provider has them; its match
    /// confidence is 0. Fails as [`ErrorKind::NotFound`] when there is no such movie.
    fn movie(&self, _id: &MediaId) -> MetadataResult<MediaSearchResult> {
        Err(unsupported(format!(
            "movie() not supported by provider '{}'",
            self.id()
        )))
    }

    /// The show [id] names, as [movie](MetadataProvider::movie) does a movie, with the titles its seasons have.
    fn show(&self, _id: &MediaId) -> MetadataResult<MediaSearchResult> {
        Err(unsupported(format!(
            "show() not supported by provider '{}'",
            self.id()
        )))
    }

    fn season(&self, _show: &CanonicalShow, _season: i32) -> MetadataResult<CanonicalSeason> {
        Err(unsupported(format!(
            "season() not supported by provider '{}'",
            self.id()
        )))
    }

    fn episode_groups(&self, _show: &CanonicalShow) -> MetadataResult<Vec<EpisodeGroup>> {
        Err(unsupported(format!(
            "episodeGroups() not supported by provider '{}'",
            self.id()
        )))
    }

    /// Other databases' IDs for a matched movie or show; a field is `None` when the provider knows of none.
    fn external_ids(&self, _media: &CanonicalMedia) -> MetadataResult<ExternalIds> {
        Err(unsupported(format!(
            "externalIds() not supported by provider '{}'",
            self.id()
        )))
    }
}

fn unsupported(message: String) -> MetadataError {
    MetadataError::new(ErrorKind::Unsupported, message)
}

/// Where [`MetadataProvider::with_alternative_titles`] gets a record's aliases: the run's cache, so a record that
/// several searches find has its aliases fetched once. Which results get them, and what a failed fetch means, stays
/// the provider's.
pub trait AliasCache {
    /// The aliases of [result]'s record: the ones kept, else [fetch]'s, kept when it succeeds, with the external IDs
    /// the same request brought. A failed fetch is returned and isn't kept.
    fn get_or_fetch(
        &mut self,
        result: &MediaSearchResult,
        fetch: &mut dyn FnMut() -> MetadataResult<AliasLookup>,
    ) -> MetadataResult<AlternativeTitles>;
}

/// Keeps nothing: every lookup fetches (Kotlin: `AliasCache.NONE`).
pub struct NoAliasCache;

impl AliasCache for NoAliasCache {
    fn get_or_fetch(
        &mut self,
        _result: &MediaSearchResult,
        fetch: &mut dyn FnMut() -> MetadataResult<AliasLookup>,
    ) -> MetadataResult<AlternativeTitles> {
        fetch().map(|lookup| lookup.aliases)
    }
}

/// What a lookup of a record's aliases answered: the aliases, and the record's external IDs when the same request
/// brought them (`None`: not asked, so not known; an [`ExternalIds`] with no IMDb ID: the record has none).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AliasLookup {
    pub aliases: AlternativeTitles,
    pub external_ids: Option<ExternalIds>,
}
