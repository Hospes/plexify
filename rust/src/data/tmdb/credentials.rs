//! Credentials for the TMDB API and where they came from (Kotlin: `TmdbCredentials`).

use std::fmt;
use std::sync::LazyLock;

use crate::data::{ErrorKind, MetadataError};
use crate::kotlin::pattern::KotlinRegex;
use crate::kotlin::text;

const MASK: &str = "***";

static API_KEY_PARAM: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r##"(api_key=)[^&\s'"#]+"##, true));
static BEARER: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r#"(Bearer\s+)[^\s'",]+"#, true));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Passed by the user with a flag or an environment variable.
    User,
    /// Baked into the binary at build time; shared by every user of a release.
    BuiltIn,
}

impl Source {
    /// The Kotlin enum constant's name: "USER", "BUILT_IN".
    pub fn name(self) -> &'static str {
        match self {
            Source::User => "USER",
            Source::BuiltIn => "BUILT_IN",
        }
    }
}

/// Either value authenticates; the read access token is preferred when both are present.
#[derive(Clone, PartialEq, Eq)]
pub struct TmdbCredentials {
    pub api_key: Option<String>,
    pub access_token: Option<String>,
    pub source: Source,
}

impl TmdbCredentials {
    fn is_present(&self) -> bool {
        self.api_key.is_some() || self.access_token.is_some()
    }

    /// The user's credentials win as a set: a user key is never mixed with the built-in token, so a wrong user key
    /// fails as the user's own problem instead of half-working on the shared credentials. `None` when neither source
    /// has anything.
    pub fn resolve(
        user_api_key: Option<&str>,
        user_access_token: Option<&str>,
        built_in_api_key: &str,
        built_in_access_token: &str,
    ) -> Option<TmdbCredentials> {
        let user = TmdbCredentials {
            api_key: non_blank(user_api_key),
            access_token: non_blank(user_access_token),
            source: Source::User,
        };
        if user.is_present() {
            return Some(user);
        }
        let built_in = TmdbCredentials {
            api_key: non_blank(Some(built_in_api_key)),
            access_token: non_blank(Some(built_in_access_token)),
            source: Source::BuiltIn,
        };
        built_in.is_present().then_some(built_in)
    }

    /// [text] with every credential masked: this run's key and token wherever they appear, plus any `api_key=` query
    /// value or Bearer token.
    pub fn redact(&self, text: &str) -> String {
        let mut redacted = text.to_string();
        for secret in [&self.api_key, &self.access_token].into_iter().flatten() {
            if !secret.is_empty() {
                redacted = redacted.replace(secret.as_str(), MASK);
            }
        }
        let redacted =
            API_KEY_PARAM.replace_with(&redacted, |found| format!("{}{MASK}", found.group(1)));
        BEARER.replace_with(&redacted, |found| format!("{}{MASK}", found.group(1)))
    }

    /// [error] itself when neither its message nor its cause carries a credential, so callers can still tell its
    /// kind; otherwise retold as [`ErrorKind::Redacted`] with the message masked (Kotlin: `redact(error)`).
    pub fn redact_error(&self, error: MetadataError) -> MetadataError {
        let leaks = |text: &str| self.redact(text) != text;
        if !leaks(error.message()) && !error.cause().is_some_and(leaks) {
            return error;
        }
        let redacted = MetadataError::new(ErrorKind::Redacted, self.redact(error.message()));
        match error.cause() {
            Some(cause) => redacted.with_cause(self.redact(cause)),
            None => redacted,
        }
    }
}

impl fmt::Debug for TmdbCredentials {
    /// Never prints the secrets themselves.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mask = |value: &Option<String>| if value.is_some() { MASK } else { "none" };
        write!(
            f,
            "TmdbCredentials(source={}, apiKey={}, accessToken={})",
            self.source.name(),
            mask(&self.api_key),
            mask(&self.access_token)
        )
    }
}

fn non_blank(value: Option<&str>) -> Option<String> {
    value
        .map(text::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// TMDB answered 401 (Kotlin: `TmdbCredentialsRejectedException`).
pub fn credentials_rejected(source: Source) -> MetadataError {
    let whose = match source {
        Source::User => "supplied",
        Source::BuiltIn => "built-in",
    };
    MetadataError::new(
        ErrorKind::CredentialsRejected,
        format!("TMDB rejected the {whose} credentials (HTTP 401)"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(value: &str) -> TmdbCredentials {
        TmdbCredentials {
            api_key: Some(value.to_string()),
            access_token: None,
            source: Source::User,
        }
    }

    #[test]
    fn the_user_set_wins_as_a_whole_and_blank_values_count_as_none() {
        let user = TmdbCredentials::resolve(Some(" key "), None, "built-in-key", "built-in-token")
            .unwrap();
        assert_eq!(
            (user.api_key.as_deref(), user.access_token, user.source),
            (Some("key"), None, Source::User)
        );

        let built_in = TmdbCredentials::resolve(Some("\u{3000}"), Some(""), "", "token").unwrap();
        assert_eq!(
            (
                built_in.api_key,
                built_in.access_token.as_deref(),
                built_in.source
            ),
            (None, Some("token"), Source::BuiltIn)
        );
        assert_eq!(TmdbCredentials::resolve(None, None, " ", ""), None);
    }

    #[test]
    fn secrets_and_credential_patterns_are_masked() {
        let credentials = key("s3cret");
        assert_eq!(
            credentials.redact("GET /3/search?query=x&API_KEY=other#f s3cret, bearer  abc,d"),
            "GET /3/search?query=x&API_KEY=***#f ***, bearer  ***,d"
        );
        assert_eq!(
            format!("{credentials:?}"),
            "TmdbCredentials(source=USER, apiKey=***, accessToken=none)"
        );
    }

    #[test]
    fn an_error_is_retold_only_when_it_carries_a_credential() {
        let credentials = key("s3cret");
        let plain = MetadataError::new(ErrorKind::IllegalState, "HTTP 500 searching for 'x'");
        assert_eq!(credentials.redact_error(plain.clone()), plain);

        let leaking = MetadataError::new(ErrorKind::IllegalState, "could not be read")
            .with_cause("url?api_key=s3cret");
        let redacted = credentials.redact_error(leaking);
        assert_eq!(
            (redacted.kind(), redacted.message(), redacted.cause()),
            (
                ErrorKind::Redacted,
                "could not be read",
                Some("url?api_key=***")
            )
        );
    }
}
