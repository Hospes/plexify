//! The provider episode an episode file is, once its show is matched (Kotlin: `EpisodeResolver.kt`): the season (as
//! the file numbers it, as the show's title names it, or season 1), the episode in the best-matching show or, when
//! that show lacks the season, in a same-titled runner-up, else through the show's episode groups, and the whole range
//! of a multi-episode file.
//!
//! It prints what it decides as it goes, as the rest of the pipeline does: the repository's calls print their cache
//! lines in between. What skips the file, it returns ([`Resolution::Skipped`]) for the caller to report and count.

use std::collections::HashSet;
use std::path::Path;

use super::repository::MetadataRepository;
use super::state::{SeasonKey, ShowIdentity, ShowKey, ShowStates, identity};
use super::{describe_show, pad2};
use crate::data::MetadataResult;
use crate::domain::episode_group::{self, Resolution as GroupResolution};
use crate::domain::matching::ranker::RankedMatch;
use crate::domain::matching::scoring::MAX_FALLBACK_SHOWS;
use crate::domain::model::{CanonicalEpisode, CanonicalShow, Episode};
use crate::files::path::{name, parent};
use crate::logging::Log;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Found(CanonicalEpisode),
    /// The file has no episode; the reason says why.
    Skipped(String),
}

#[derive(Debug, Default)]
pub struct EpisodeResolver {
    // Directories already warned about missing season numbers, to avoid repeating the warning for every episode file
    // of the same release.
    season_warned_dirs: HashSet<String>,
    // Provider shows (by identity) and seasons already reported as mapped (or unmappable) through episode groups.
    episode_group_notices: HashSet<(ShowIdentity, i32)>,
}

impl EpisodeResolver {
    /// The episode [source], read as [parsed], is in [candidates] (the matched shows, best first), whose decisions are
    /// kept under [show_key]. Fails when a season or a lookup it needs could not be loaded: that says nothing about the
    /// episode, so the file is a failure, not a miss.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &mut self,
        log: &Log,
        metadata: &MetadataRepository,
        show_states: &mut ShowStates,
        source: &Path,
        parsed: &Episode,
        candidates: &[CanonicalShow],
        show_key: &ShowKey,
    ) -> MetadataResult<Resolution> {
        // A release named after one season's own title (an anime arc, numbered from 1 with no season in the
        // filenames) is that season, not season 1.
        let state = show_states.get(show_key);
        let season = if let Some(season) = parsed.season {
            season
        } else if let Some(named) = state.title_season.clone() {
            if !state.title_season_reported {
                state.title_season_reported = true;
                log.status(&format!(
                    "No season number in filenames; '{}' is Season {} of {}",
                    named.title,
                    named.season,
                    describe_show(&candidates[0])
                ));
            }
            named.season
        } else {
            if state.names_unplaced_arc {
                return Ok(Resolution::Skipped(format!(
                    "'{}' names an arc that matches no season title of {}; set the season with -s/--season",
                    parsed.show_title,
                    describe_show(&candidates[0])
                )));
            }
            let folder = parent(source).map_or_else(
                || name(source),
                |parent| parent.to_string_lossy().into_owned(),
            );
            if self.season_warned_dirs.insert(folder) {
                log.status(
                    "Warning: No season number found in filenames, defaulting to Season 1 (use -s/--season to set it \
                     explicitly).",
                );
            }
            1
        };

        // The episode, via a season-level fetch (fills the whole season's cache in one call).
        let season_key = SeasonKey {
            show: show_key.clone(),
            season,
        };
        let mut lookup = Lookup {
            metadata,
            show_states,
            notices: &mut self.episode_group_notices,
        };
        let Some(first) = lookup.find_episode(log, candidates, &season_key, parsed.episode)? else {
            return Ok(Resolution::Skipped(format!(
                "episode S{season}E{} not found",
                parsed.episode
            )));
        };
        let episode = match parsed.last_episode {
            Some(last) => lookup.extend_to_range(
                log,
                first,
                candidates,
                &season_key,
                parsed.episode,
                last,
                &name(source),
            )?,
            None => first,
        };
        Ok(Resolution::Found(episode))
    }
}

/// The lookups of one file's episode.
struct Lookup<'a> {
    metadata: &'a MetadataRepository,
    show_states: &'a mut ShowStates,
    notices: &'a mut HashSet<(ShowIdentity, i32)>,
}

impl Lookup<'_> {
    /// Extends the first episode of a multi-episode file ("S01E01-E03") to its whole range. Every other episode is
    /// looked up like the first; the range is kept only when they land on consecutive episodes of one provider season,
    /// else the file is filed as its first episode. Fails as [find_episode](Lookup::find_episode) does.
    #[allow(clippy::too_many_arguments)]
    fn extend_to_range(
        &mut self,
        log: &Log,
        first: CanonicalEpisode,
        candidates: &[CanonicalShow],
        season_key: &SeasonKey,
        first_episode: i32,
        last_episode: i32,
        file_name: &str,
    ) -> MetadataResult<CanonicalEpisode> {
        let season = season_key.season;
        let mut episodes = vec![first.clone()];
        let mut episode = first_episode.wrapping_add(1);
        // Kotlin's `(first + 1)..last`. `first + 1` wraps as Kotlin's `Int` does, so for `first` = `Int.MAX_VALUE` the
        // range starts at `Int.MIN_VALUE` and isn't empty: its first episode isn't the one after `first`, so the file is
        // filed as `first` alone. The loop stops at `Int.MAX_VALUE`, where Kotlin's range ends.
        while episode <= last_episode {
            let found = self.find_episode(log, candidates, season_key, episode)?;
            let previous = episodes.last().expect("the first episode");
            match found {
                Some(found)
                    if found.season == previous.season
                        && found.episode == previous.episode.wrapping_add(1) =>
                {
                    episodes.push(found)
                }
                _ => {
                    log.status(&format!(
                        "Warning: {file_name} — S{}E{} is not the episode after S{}E{} in '{}'; filing it as S{}E{} only.",
                        pad2(season),
                        pad2(episode),
                        pad2(previous.season),
                        pad2(previous.episode),
                        first.show.title,
                        pad2(first.season),
                        pad2(first.episode)
                    ));
                    return Ok(first);
                }
            }
            if episode == i32::MAX {
                break;
            }
            episode += 1;
        }
        let mut titles: Vec<&str> = Vec::new();
        for found in &episodes {
            if !titles.contains(&found.title.as_str()) {
                titles.push(&found.title);
            }
        }
        Ok(CanonicalEpisode {
            last_episode: Some(episodes.last().expect("the first episode").episode),
            title: titles.join(" & "),
            ..first.clone()
        })
    }

    /// Finds the episode in the best-matching show. When that show has no such season at all, it is not the release's
    /// show, so the same-titled runner-up shows are tried and the first that has the exact episode is used. The show
    /// that places a season is kept for the rest of that season's files, so one season never splits across shows.
    /// Fails when a season could not be loaded.
    fn find_episode(
        &mut self,
        log: &Log,
        candidates: &[CanonicalShow],
        season_key: &SeasonKey,
        episode: i32,
    ) -> MetadataResult<Option<CanonicalEpisode>> {
        let season = season_key.season;
        // A runner-up's season was fetched before its external IDs were, so its cached episodes carry the show
        // without them: hand out the season's show as decided.
        if let Some(show) = self.show_states.season_show(season_key) {
            let found = self.find_or_fetch_episode(&log.indent(), &show, season, episode)?;
            return Ok(found.map(|found| CanonicalEpisode { show, ..found }));
        }

        let primary = &candidates[0];
        if let Some(found) = self.find_or_fetch_episode(&log.indent(), primary, season, episode)? {
            self.show_states.place_season(season_key, primary.clone());
            return Ok(Some(found));
        }

        // The show has the season, just not this episode: a numbering quirk, not evidence of a wrong show.
        if !self.metadata.is_season_missing(primary, season) {
            return Ok(None);
        }

        for candidate in candidates.iter().skip(1).take(MAX_FALLBACK_SHOWS) {
            // A runner-up whose season fails to load fails the file: whether it has the season is unknown, and taking
            // the next one could file the season under the wrong show.
            let candidate_season = self.metadata.season(&log.indent(), candidate, season)?;
            let Some(found) = candidate_season
                .episodes
                .iter()
                .find(|found| found.episode == episode)
            else {
                continue;
            };
            let alternative = self.metadata.show_with_imdb_id(log, candidate.clone())?;
            self.show_states
                .place_season(season_key, alternative.clone());
            log.status(&format!(
                "Season {season} is not in {}; matched show: {}",
                describe_show(primary),
                describe_show(&alternative)
            ));
            return Ok(Some(CanonicalEpisode {
                show: alternative,
                ..found.clone()
            }));
        }
        Ok(None)
    }

    /// Fetches the whole season (one API call) and returns the requested episode. Later episodes of the season come
    /// from the cache.
    fn find_or_fetch_episode(
        &mut self,
        log: &Log,
        show: &CanonicalShow,
        season: i32,
        episode: i32,
    ) -> MetadataResult<Option<CanonicalEpisode>> {
        let cached = self.metadata.season(log, show, season)?;
        if let Some(found) = cached
            .episodes
            .iter()
            .find(|found| found.episode == episode)
        {
            return Ok(Some(found.clone()));
        }
        log.debug(&format!(
            "Episode E{episode} not found in S{season} data. Trying episode groups..."
        ));
        self.find_via_episode_groups(
            &log.indent(),
            show,
            season,
            episode,
            !cached.episodes.is_empty(),
        )
    }

    /// Fallback for releases numbered differently from the provider, typically anime split into cours: the release's
    /// S2E01 is TMDB's S1E13. Episode groups (fetched once per show) record that split; the episode found is the
    /// provider's own, so the file gets TMDB's numbering. Fails when the groups could not be loaded.
    fn find_via_episode_groups(
        &mut self,
        log: &Log,
        show: &CanonicalShow,
        season: i32,
        episode: i32,
        provider_has_season: bool,
    ) -> MetadataResult<Option<CanonicalEpisode>> {
        let groups = self.metadata.episode_groups(log, show)?;
        let found = match episode_group::resolve(&groups, season, episode, provider_has_season) {
            GroupResolution::Found {
                episode: mapped,
                group,
                part,
            } => {
                if self.notices.insert((identity(show), season)) {
                    log.status(&format!(
                        "Season {season} of '{}' mapped through episode group '{}' (S{}E{} → S{}E{})",
                        show.title,
                        group.name,
                        pad2(season),
                        pad2(episode),
                        pad2(mapped.season),
                        pad2(mapped.episode)
                    ));
                }
                log.debug(&format!(
                    "Mapped S{season}E{episode} → S{}E{} via '{}' part '{}'",
                    mapped.season, mapped.episode, group.name, part.name
                ));
                Some(mapped.clone())
            }
            GroupResolution::Ambiguous(ambiguous) => {
                if self.notices.insert((identity(show), season)) {
                    let names: Vec<String> = ambiguous
                        .iter()
                        .map(|group| format!("'{}'", group.name))
                        .collect();
                    log.status(&format!(
                        "Season {season} of '{}' is numbered differently by episode groups {}; use -s/--season and \
                         --episode-offset to place it.",
                        show.title,
                        names.join(", ")
                    ));
                }
                None
            }
            GroupResolution::NotFound => {
                log.debug(&format!(
                    "No episode group places S{season}E{episode} ({} group(s) checked).",
                    groups.len()
                ));
                None
            }
        };
        Ok(found)
    }
}

/// Whether this runner-up may take a season the best match lacks: only a show named as the release is, as closely as
/// the best match (a same-titled show, like Being Human UK and US), and not contradicted by the file name's year.
pub fn can_stand_in_for(candidate: &RankedMatch, best: &RankedMatch) -> bool {
    candidate.title_similarity >= best.title_similarity
        && candidate.year_score.is_none_or(|score| score > 0.0)
}
