//! The TMDB client against the recording: `testdata/tmdb/expected.json` has scenarios of calls to the provider and the
//! metadata service, with the answers a fake TMDB gave each request. Here the same answers come in the same order, and
//! each call must send the same requests, wait as long before its retries, return the same result or error, and log the
//! same lines.

mod support;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use plexify::data::tmdb::{
    HttpRequest, HttpResponse, Source, TmdbCredentials, TmdbHttp, TmdbProvider, TmdbTimeouts,
    Transport, TransportError,
};
use plexify::data::{
    AliasCache, AliasLookup, ErrorKind, MetadataError, MetadataProvider, MetadataResult,
    NoAliasCache,
};
use plexify::domain::metadata_service::MetadataService;
use plexify::domain::model::{
    AlternativeTitles, CanonicalEpisode, CanonicalMedia, CanonicalMovie, CanonicalSeason,
    CanonicalShow, Database, EpisodeGroup, ExternalIds, MediaId, MediaSearchResult, SearchResult,
    SeasonTitles,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::logging::Log;
use serde_json::{Value, json};
use support::{assert_no_failures, bits, double, export, int, string};

/// Answers each request with the next exchange of the scenario, and notes a request that differs from the recorded one.
struct FakeTmdb {
    exchanges: RefCell<VecDeque<Value>>,
    answered: RefCell<usize>,
    differences: RefCell<Vec<String>>,
}

struct FakeTransport(Rc<FakeTmdb>);

impl Transport for FakeTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let fake = &self.0;
        let Some(exchange) = fake.exchanges.borrow_mut().pop_front() else {
            fake.differences
                .borrow_mut()
                .push(format!("an extra request: {}", request_json(request)));
            return Err(TransportError::Timeout);
        };
        *fake.answered.borrow_mut() += 1;
        let sent = request_json(request);
        if sent != exchange["request"] {
            fake.differences.borrow_mut().push(format!(
                "request\n  sent:     {sent}\n  recorded: {}",
                exchange["request"]
            ));
        }
        answer(&exchange["response"])
    }
}

/// The request as the export records it: the encoded path, the parameters sorted by name.
fn request_json(request: &HttpRequest) -> Value {
    let mut parameters = request.query.clone();
    parameters.sort_by(|a, b| a.0.cmp(&b.0));
    json!({
        "path": format!("/3/{}", request.encoded_path()),
        "parameters": parameters.iter().map(|(name, value)| json!([name, value])).collect::<Vec<_>>(),
        "authorization": request.bearer.as_ref().map(|token| format!("Bearer {token}")),
        "requestTimeoutMillis": request.request_timeout.as_millis() as u64,
    })
}

/// The answer the recording's fake TMDB gave: a response, or a failure (a timeout, or a connection error, whose message
/// names the request).
fn answer(response: &Value) -> Result<HttpResponse, TransportError> {
    match response["outcome"].as_str().expect("an outcome") {
        "timeout" => return Err(TransportError::Timeout),
        "connectionError" | "connectionErrorPlain" => {
            return Err(TransportError::Failed(
                string(&response["failure"]).expect("a message"),
            ));
        }
        _ => {}
    }
    Ok(HttpResponse {
        status: int(&response["status"]).expect("a status") as u16,
        headers: response["headers"]
            .as_array()
            .expect("headers")
            .iter()
            .map(|pair| {
                (
                    string(&pair[0]).expect("a name"),
                    string(&pair[1]).expect("a value"),
                )
            })
            .collect(),
        body: response["body"]
            .as_str()
            .unwrap_or_default()
            .as_bytes()
            .to_vec(),
    })
}

/// The provider, shared by the scenario's direct calls and its service.
struct Shared(Rc<TmdbProvider>);

impl MetadataProvider for Shared {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn supported_ids(&self) -> &[&str] {
        self.0.supported_ids()
    }
    fn search(&self, title: &str, year: Option<&str>) -> MetadataResult<Vec<MediaSearchResult>> {
        self.0.search(title, year)
    }
    fn search_movies(&self, title: &str, year: &str) -> MetadataResult<Vec<MediaSearchResult>> {
        self.0.search_movies(title, year)
    }
    fn with_alternative_titles(
        &self,
        results: Vec<MediaSearchResult>,
        title: &str,
        cache: &mut dyn AliasCache,
        with_external_ids: bool,
    ) -> MetadataResult<Vec<MediaSearchResult>> {
        self.0
            .with_alternative_titles(results, title, cache, with_external_ids)
    }
    fn movie(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        self.0.movie(id)
    }
    fn show(&self, id: &MediaId) -> MetadataResult<MediaSearchResult> {
        self.0.show(id)
    }
    fn season(&self, show: &CanonicalShow, season: i32) -> MetadataResult<CanonicalSeason> {
        self.0.season(show, season)
    }
    fn episode_groups(&self, show: &CanonicalShow) -> MetadataResult<Vec<EpisodeGroup>> {
        self.0.episode_groups(show)
    }
    fn external_ids(&self, media: &CanonicalMedia) -> MetadataResult<ExternalIds> {
        self.0.external_ids(media)
    }
}

/// Keeps each record's aliases for one call, as the export's cache does, and notes every fetch.
#[derive(Default)]
struct MemoryCache {
    kept: Vec<(String, AlternativeTitles)>,
    fetches: Vec<Value>,
}

impl AliasCache for MemoryCache {
    fn get_or_fetch(
        &mut self,
        result: &MediaSearchResult,
        fetch: &mut dyn FnMut() -> MetadataResult<AliasLookup>,
    ) -> MetadataResult<AlternativeTitles> {
        let class = if result.is_show() { "TvShow" } else { "Movie" };
        let key = format!(
            "{class}:{}",
            result.common().tmdb_id.as_deref().unwrap_or("null")
        );
        if let Some((_, aliases)) = self.kept.iter().find(|(kept, _)| *kept == key) {
            return Ok(aliases.clone());
        }
        let found = fetch()?;
        self.fetches.push(json!({
            "key": key,
            "aliases": aliases_json(&found.aliases),
            "externalIds": found.external_ids.as_ref().map_or(Value::Null, external_ids_json),
        }));
        self.kept.push((key, found.aliases.clone()));
        Ok(found.aliases)
    }
}

#[test]
fn the_tmdb_client_behaves_as_recorded() {
    let export = export("tmdb/expected.json");
    let scenarios = export["scenarios"].as_array().expect("scenarios");
    let mut failures = Vec::new();
    let mut calls = 0;
    for (index, scenario) in scenarios.iter().enumerate() {
        calls += scenario["calls"].as_array().expect("calls").len();
        if let Err(difference) = run_scenario(scenario) {
            failures.push(format!("scenario {index}: {difference}"));
        }
    }
    assert!(calls > 1000, "the export has {calls} calls");
    assert_no_failures("TMDB scenarios", scenarios.len(), &failures);
}

fn run_scenario(scenario: &Value) -> Result<(), String> {
    let credentials = TmdbCredentials {
        api_key: string(&scenario["credentials"]["apiKey"]),
        access_token: string(&scenario["credentials"]["accessToken"]),
        source: match scenario["credentials"]["source"].as_str() {
            Some("USER") => Source::User,
            _ => Source::BuiltIn,
        },
    };
    let strategy = match scenario["strategy"].as_str() {
        Some("Plex") => NamingStrategy::Plex,
        _ => NamingStrategy::Jellyfin,
    };
    let exchanges: VecDeque<Value> = scenario["calls"]
        .as_array()
        .expect("calls")
        .iter()
        .flat_map(|call| {
            call["exchanges"]
                .as_array()
                .expect("exchanges")
                .iter()
                .cloned()
        })
        .collect();
    let fake = Rc::new(FakeTmdb {
        exchanges: RefCell::new(exchanges),
        answered: RefCell::new(0),
        differences: RefCell::new(Vec::new()),
    });
    let waits = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&waits);
    let timeouts = TmdbTimeouts {
        unreachable_after: int(&scenario["unreachableAfter"]).expect("a limit") as u32,
        retry_delay: Box::new(move |millis| recorded.borrow_mut().push(millis)),
        ..TmdbTimeouts::default()
    };
    let http = TmdbHttp::new(
        credentials,
        timeouts,
        Box::new(FakeTransport(Rc::clone(&fake))),
    );
    let provider = Rc::new(TmdbProvider::new(http));
    let service = MetadataService::new(vec![Box::new(Shared(Rc::clone(&provider)))], strategy);

    for (index, call) in scenario["calls"]
        .as_array()
        .expect("calls")
        .iter()
        .enumerate()
    {
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&lines);
        let log = Log::new(call["verbose"] == true, move |line| {
            sink.borrow_mut().push(line.to_string())
        });
        let (first_wait, first_answer) = (waits.borrow().len(), *fake.answered.borrow());

        let result = run_call(&call["call"], &provider, &service, &log);

        let name = &call["call"]["name"];
        let differences = fake.differences.borrow();
        if !differences.is_empty() {
            return Err(format!("call {index} {name}: {}", differences.join("\n")));
        }
        let answered = *fake.answered.borrow() - first_answer;
        let expected_answers = call["exchanges"].as_array().expect("exchanges").len();
        if answered != expected_answers {
            return Err(format!(
                "call {index} {name}: {answered} requests, {expected_answers} recorded"
            ));
        }
        if without_json_wording(&result) != without_json_wording(&call["result"]) {
            return Err(format!(
                "call {index} {name}: result\n  actual:   {result}\n  recorded: {}",
                call["result"]
            ));
        }
        let lines = lines.borrow();
        let expected_lines: Vec<&str> = call["log"]
            .as_array()
            .expect("a log")
            .iter()
            .map(|line| line.as_str().expect("a line"))
            .collect();
        if lines.len() != expected_lines.len()
            || !lines
                .iter()
                .zip(&expected_lines)
                .all(|(actual, recorded)| same_line(actual, recorded))
        {
            return Err(format!(
                "call {index} {name}: log\n  actual:   {lines:?}\n  recorded: {expected_lines:?}"
            ));
        }
        let waited = json!(
            waits.borrow()[first_wait..]
                .iter()
                .map(|millis| millis / 1000 * 1000)
                .collect::<Vec<_>>()
        );
        if waited != call["waits"] {
            return Err(format!(
                "call {index} {name}: waits\n  actual:   {waited}\n  recorded: {}",
                call["waits"]
            ));
        }
    }
    Ok(())
}

fn run_call(call: &Value, provider: &TmdbProvider, service: &MetadataService, log: &Log) -> Value {
    let title = || call["title"].as_str().expect("a title");
    let year = || call["year"].as_str();
    match call["name"].as_str().expect("a name") {
        "verifyCredentials" => result(provider.verify_credentials(), |_| Value::Null),
        "search" => results(provider.search(title(), year())),
        "searchMovies" => results(provider.search_movies(title(), year().expect("a year"))),
        "withAlternativeTitles" => with_aliases(call, |results, cache| {
            provider.with_alternative_titles(
                results,
                title(),
                cache,
                call["withExternalIds"] == true,
            )
        }),
        "movie" => result(provider.movie(&media_id(&call["id"])), search_result_json),
        "show" => result(provider.show(&media_id(&call["id"])), search_result_json),
        "season" => result(
            provider.season(&show(&call["show"]), season(call)),
            season_json,
        ),
        "episodeGroups" => result(provider.episode_groups(&show(&call["show"])), |groups| {
            groups_json(groups)
        }),
        "externalIds" => result(
            provider.external_ids(&media(&call["media"])),
            external_ids_json,
        ),
        "service.search" => results(service.search(log, title(), year())),
        "service.searchMovies" => {
            results(service.search_movies(log, title(), year().expect("a year")))
        }
        "service.withAlternativeTitles" => with_aliases(call, |results, cache| {
            service.with_alternative_titles(results, title(), cache)
        }),
        "service.findMovie" => result(
            service.find_movie(log, &media_id(&call["id"])),
            optional_result_json,
        ),
        "service.findShow" => result(
            service.find_show(log, &media_id(&call["id"])),
            optional_result_json,
        ),
        "service.getSeason" => result(
            service.get_season(log, &show(&call["show"]), season(call)),
            season_json,
        ),
        "service.getEpisodeGroups" => result(
            service.get_episode_groups(log, &show(&call["show"])),
            |groups| groups_json(groups),
        ),
        "service.getExternalIds" => result(
            service.get_external_ids(log, &media(&call["media"])),
            |ids| ids.as_ref().map_or(Value::Null, external_ids_json),
        ),
        other => panic!("unknown call {other}"),
    }
}

fn with_aliases(
    call: &Value,
    lookup: impl FnOnce(
        Vec<MediaSearchResult>,
        &mut dyn AliasCache,
    ) -> MetadataResult<Vec<MediaSearchResult>>,
) -> Value {
    let found: Vec<MediaSearchResult> = call["results"]
        .as_array()
        .expect("results")
        .iter()
        .map(search_result)
        .collect();
    if call["cache"] == "none" {
        return results(lookup(found, &mut NoAliasCache));
    }
    let mut cache = MemoryCache::default();
    let outcome = results(lookup(found, &mut cache));
    json!({"outcome": outcome, "fetches": cache.fetches})
}

/// [result] with the message of a JSON error left out: 0.6.8 worded it another way. The kind of error must still match.
fn without_json_wording(result: &Value) -> Value {
    let Value::Object(fields) = result else {
        return result.clone();
    };
    let mut fields = fields.clone();
    if let Some(error) = fields.get_mut("error")
        && error["kind"] == "JsonConvertException"
    {
        *error = json!({"kind": "JsonConvertException"});
    }
    if let Some(outcome) = fields.get_mut("outcome") {
        *outcome = without_json_wording(outcome);
    }
    Value::Object(fields)
}

/// Whether [actual] says what [recorded] says: the same line, or a JSON error at the same place in its own words.
fn same_line(actual: &str, recorded: &str) -> bool {
    match recorded.split_once("Illegal input: ") {
        Some((start, _)) => actual
            .strip_prefix(start)
            .is_some_and(|rest| rest.starts_with("TMDB sent a response that could not be read ")),
        None => actual == recorded,
    }
}

// --- Inputs ---

fn season(call: &Value) -> i32 {
    int(&call["season"]).expect("a season")
}

fn media_id(value: &Value) -> MediaId {
    MediaId {
        database: if value["database"] == "IMDB" {
            Database::Imdb
        } else {
            Database::Tmdb
        },
        id: string(&value["id"]).expect("an id"),
        from_title: value["fromTitle"] == true,
    }
}

fn show(value: &Value) -> CanonicalShow {
    CanonicalShow {
        title: string(&value["title"]).expect("a title"),
        year: int(&value["year"]),
        imdb_id: string(&value["imdbId"]),
        tmdb_id: string(&value["tmdbId"]),
    }
}

fn media(value: &Value) -> CanonicalMedia {
    if value["kind"] == "tv" {
        CanonicalMedia::TvShow(show(value))
    } else {
        let show = show(value);
        CanonicalMedia::Movie(CanonicalMovie {
            title: show.title,
            year: show.year,
            imdb_id: show.imdb_id,
            tmdb_id: show.tmdb_id,
        })
    }
}

fn search_result(value: &Value) -> MediaSearchResult {
    let common = SearchResult {
        title: string(&value["title"]).expect("a title"),
        year: string(&value["year"]),
        imdb_id: string(&value["imdbId"]),
        tmdb_id: string(&value["tmdbId"]),
        provider: string(&value["provider"]).expect("a provider"),
        match_confidence: double(&value["matchConfidence"]),
        original_title: string(&value["originalTitle"]),
        alternative_titles: value["alternativeTitles"]
            .as_array()
            .expect("aliases")
            .iter()
            .filter_map(string)
            .collect(),
    };
    if value["kind"] == "tv" {
        let seasons = value["seasonTitles"]
            .as_array()
            .expect("season titles")
            .iter()
            .map(|pair| {
                (
                    string(&pair[0]).expect("a title"),
                    int(&pair[1]).expect("a season"),
                )
            });
        MediaSearchResult::TvShow(common, SeasonTitles::from_pairs(seasons))
    } else {
        MediaSearchResult::Movie(common)
    }
}

// --- Results, as the export writes them ---

fn result<T>(outcome: MetadataResult<T>, ok: impl FnOnce(&T) -> Value) -> Value {
    match outcome {
        Ok(value) => json!({"ok": ok(&value)}),
        Err(error) => error_json(&error),
    }
}

/// [kind] as the recording names it.
fn recorded_kind(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotFound => "MetadataNotFoundException",
        ErrorKind::Timeout => "MetadataTimeoutException",
        ErrorKind::Connection => "MetadataConnectionException",
        ErrorKind::Unreachable => "MetadataUnreachableException",
        ErrorKind::RateLimited => "TmdbRateLimitedException",
        ErrorKind::CredentialsRejected => "TmdbCredentialsRejectedException",
        ErrorKind::Unsupported => "UnsupportedOperationException",
        ErrorKind::Failed => "IllegalStateException",
        ErrorKind::MissingInput => "IllegalArgumentException",
        ErrorKind::UnexpectedBody => "JsonConvertException",
        ErrorKind::Redacted => "TmdbRedactedException",
    }
}

fn error_json(error: &MetadataError) -> Value {
    json!({"error": {"kind": recorded_kind(error.kind()), "message": error.message()}})
}

fn results(outcome: MetadataResult<Vec<MediaSearchResult>>) -> Value {
    result(outcome, |found| {
        Value::Array(found.iter().map(search_result_json).collect())
    })
}

fn optional_result_json(found: &Option<MediaSearchResult>) -> Value {
    found.as_ref().map_or(Value::Null, search_result_json)
}

fn season_titles_json(titles: &SeasonTitles) -> Value {
    Value::Array(
        titles
            .iter()
            .map(|(title, season)| json!([title, season]))
            .collect(),
    )
}

fn search_result_json(found: &MediaSearchResult) -> Value {
    let common = found.common();
    let mut value = json!({
        "kind": if found.is_show() { "tv" } else { "movie" },
        "title": common.title,
        "year": common.year,
        "imdbId": common.imdb_id,
        "tmdbId": common.tmdb_id,
        "provider": common.provider,
        "matchConfidence": bits(common.match_confidence),
        "originalTitle": common.original_title,
        "alternativeTitles": common.alternative_titles,
    });
    if let Some(titles) = found.season_titles() {
        value["seasonTitles"] = season_titles_json(titles);
    }
    value
}

fn show_json(show: &CanonicalShow) -> Value {
    json!({"kind": "tv", "title": show.title, "year": show.year, "imdbId": show.imdb_id, "tmdbId": show.tmdb_id})
}

fn episode_json(episode: &CanonicalEpisode) -> Value {
    json!([episode.season, episode.episode, episode.title])
}

fn season_json(season: &CanonicalSeason) -> Value {
    json!({
        "show": show_json(&season.show),
        "seasonNumber": season.season_number,
        "episodes": season.episodes.iter().map(episode_json).collect::<Vec<_>>(),
    })
}

fn groups_json(groups: &[EpisodeGroup]) -> Value {
    Value::Array(
        groups
            .iter()
            .map(|group| {
                json!({
                    "name": group.name,
                    "type": group.kind.name(),
                    "parts": group.parts.iter().map(|part| json!({
                        "name": part.name,
                        "order": part.order,
                        "episodes": part.episodes.iter().map(episode_json).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

fn external_ids_json(ids: &ExternalIds) -> Value {
    json!({"imdbId": ids.imdb_id})
}

fn aliases_json(aliases: &AlternativeTitles) -> Value {
    json!({"titles": aliases.titles, "seasonTitles": season_titles_json(&aliases.season_titles)})
}
