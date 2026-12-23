//! The real transport against the real TMDB. Ignored by default: it needs the network, and the read access token in
//! `TMDB_API_ACCESS_TOKEN`. Run it with `cargo test --test tmdb_live -- --ignored`.

use plexify::data::ErrorKind;
use plexify::data::MetadataProvider;
use plexify::data::tmdb::net::system_transport;
use plexify::data::tmdb::{Source, TmdbCredentials, TmdbHttp, TmdbProvider, TmdbTimeouts};
use plexify::domain::model::CanonicalShow;

fn provider(token: &str, source: Source) -> TmdbProvider {
    let credentials = TmdbCredentials {
        api_key: None,
        access_token: Some(token.to_string()),
        source,
    };
    TmdbProvider::new(TmdbHttp::new(
        credentials,
        TmdbTimeouts::default(),
        system_transport(),
    ))
}

fn token() -> String {
    std::env::var("TMDB_API_ACCESS_TOKEN").expect("TMDB_API_ACCESS_TOKEN is set")
}

#[test]
#[ignore = "needs the network and a TMDB token"]
fn searches_and_lookups_reach_tmdb() {
    let tmdb = provider(&token(), Source::User);
    tmdb.verify_credentials().expect("the token is accepted");

    let found = tmdb.search("Inception", None).expect("the search answers");
    assert!(
        found
            .iter()
            .any(|result| result.common().tmdb_id.as_deref() == Some("27205")),
        "Inception is found"
    );

    let show = CanonicalShow {
        title: "Breaking Bad".to_string(),
        year: Some(2008),
        imdb_id: None,
        tmdb_id: Some("1396".to_string()),
    };
    let season = tmdb.season(&show, 1).expect("the season answers");
    assert_eq!(season.episodes.len(), 7);
    assert_eq!(
        tmdb.season(&show, 99).map_err(|error| error.kind()),
        Err(ErrorKind::NotFound)
    );
}

#[test]
#[ignore = "needs the network"]
fn a_wrong_token_is_rejected() {
    let error = provider("not-a-token", Source::BuiltIn)
        .verify_credentials()
        .expect_err("TMDB refuses it");
    assert_eq!(
        (error.kind(), error.message()),
        (
            ErrorKind::CredentialsRejected,
            "TMDB rejected the built-in credentials (HTTP 401)"
        )
    );
}
