//! The shows an episode file may be in, best first: the show the ID in its path names, else the shows its title
//! matches, once the number closing the title is read as its season or as part of it (Kotlin: `ShowMatcher.kt`). What
//! the run decides about each show goes into the [`ShowStates`], for the episode resolver.

use super::episode_resolver::can_stand_in_for;
use super::match_search::{Found, Kind, MatchSearch};
use super::repository::MetadataRepository;
use super::state::{ShowKey, ShowStates, identity};
use super::{describe, describe_show};
use crate::data::MetadataResult;
use crate::domain::model::{CanonicalMedia, CanonicalShow, Episode, NumberedSeason};
use crate::logging::Log;

/// The file read with the season the number closing its title names, if it does; the shows it may be in, best first
/// (empty when none matches confidently), and the key what the run decides about them is kept under.
#[derive(Debug, Clone)]
pub struct ShowMatch {
    pub parsed: Episode,
    pub shows: Vec<CanonicalShow>,
    pub key: ShowKey,
}

pub struct ShowMatcher<'a> {
    pub metadata: &'a MetadataRepository,
    pub search: &'a MatchSearch,
    pub show_states: &'a mut ShowStates,
    pub title_override: Option<&'a str>,
    pub year_override: Option<&'a str>,
}

fn as_show(media: CanonicalMedia) -> Option<CanonicalShow> {
    match media {
        CanonicalMedia::TvShow(show) => Some(show),
        CanonicalMedia::Movie(_) => None,
    }
}

impl ShowMatcher<'_> {
    /// The [`ShowMatch`] for [parsed]. Fails when a lookup failed: that says nothing about the show, so the file is a
    /// failure.
    pub fn find(&mut self, log: &Log, parsed: Episode) -> MetadataResult<ShowMatch> {
        let parsed = self.with_season_from_title(log, parsed)?;

        // The show the path's ID names is the only one: it has no runner-ups to take a season it lacks. It is kept
        // under its ID too, as two shows may share their cleaned titles.
        if let Some((key, show)) = self.find_show_by_id(&log.indent(), &parsed)? {
            return Ok(ShowMatch {
                parsed,
                shows: vec![show],
                key,
            });
        }
        let key = ShowKey::searched(&parsed.show_title, parsed.year.as_deref());
        let shows = self.find_or_fetch_shows(&log.indent(), &key, parsed.bare_show_year)?;
        Ok(ShowMatch { parsed, shows, key })
    }

    /// The release read with the number closing its show title as the season ("Devil_May_Cry_2_[01]" is Devil May Cry
    /// season 2), when the title without it matches a show that has that season and the whole title matches no other
    /// show; else as parsed. Decided once per show title; a failed lookup is not decided and fails the file.
    fn with_season_from_title(&mut self, log: &Log, parsed: Episode) -> MetadataResult<Episode> {
        let Some(numbered) = parsed.numbered_season.clone() else {
            return Ok(parsed);
        };
        // A season from the parent directory or the command line that differs makes the number the title's.
        if self.title_override.is_some()
            || parsed
                .season
                .is_some_and(|season| season != numbered.season)
        {
            return Ok(parsed);
        }

        let key = ShowKey::searched(&parsed.show_title, parsed.year.as_deref());
        let is_season = match self.show_states.get(&key).number_is_season {
            Some(is_season) => is_season,
            None => {
                let show = self.show_with_title_season(&log.indent(), &parsed, &numbered)?;
                if let Some(show) = &show {
                    log.status(&format!(
                        "No season number in filenames; '{}' is Season {} of {}",
                        parsed.show_title,
                        numbered.season,
                        describe_show(show)
                    ));
                }
                self.show_states.get(&key).number_is_season = Some(show.is_some());
                show.is_some()
            }
        };
        Ok(if is_season {
            Episode {
                show_title: numbered.show_title,
                season: Some(numbered.season),
                numbered_season: None,
                ..parsed
            }
        } else {
            parsed
        })
    }

    /// The show [numbered] names, when it has that season and the whole title names no other show.
    fn show_with_title_season(
        &self,
        log: &Log,
        parsed: &Episode,
        numbered: &NumberedSeason,
    ) -> MetadataResult<Option<CanonicalShow>> {
        log.debug(&format!(
            "Trying '{}' Season {} for '{}'",
            numbered.show_title, numbered.season, parsed.show_title
        ));
        // With its external IDs now, so the season cached below carries them, as the episode resolver expects.
        let Some(show) = self.best_show(log, &numbered.show_title, parsed.year.as_deref())? else {
            return Ok(None);
        };
        let show = self.metadata.show_with_imdb_id(log, show)?;
        let season = self.metadata.season(log, &show, numbered.season)?;
        if season.episodes.is_empty() {
            log.debug(&format!(
                "{} has no Season {}; the number is part of the title",
                describe_show(&show),
                numbered.season
            ));
            return Ok(None);
        }
        let whole = self.best_show(log, &parsed.show_title, parsed.year.as_deref())?;
        if let Some(whole) = whole
            && identity(&whole) != identity(&show)
        {
            log.debug(&format!(
                "'{}' is {}, not {}",
                parsed.show_title,
                describe_show(&whole),
                describe_show(&show)
            ));
            return Ok(None);
        }
        Ok(Some(show))
    }

    /// The best show match for [title]; a reading being tried reports no miss of its own.
    fn best_show(
        &self,
        log: &Log,
        title: &str,
        year: Option<&str>,
    ) -> MetadataResult<Option<CanonicalShow>> {
        let results = self.search.search_for(
            log,
            self.metadata,
            Kind::Show,
            title,
            year,
            &|_| true,
            || self.metadata.search(log, title, year),
        )?;
        Ok(self
            .search
            .rank(log, &results, title, year, false)
            .matches
            .into_iter()
            .next()
            .and_then(|best| as_show(best.media)))
    }

    /// The shows matching a title, best first (empty when none is confident), from the cache when it was looked up
    /// before. Only the best is reported; the rest, same-titled shows only, back up the episode lookup. A failed search
    /// is not cached, so the next file of the show searches again.
    fn find_or_fetch_shows(
        &mut self,
        log: &Log,
        key: &ShowKey,
        bare_year: bool,
    ) -> MetadataResult<Vec<CanonicalShow>> {
        let ShowKey::Searched { title, year } = key else {
            unreachable!("a searched show's key")
        };
        if let Some(cached) = self.metadata.cached_shows(key) {
            log.debug(&if cached.is_empty() {
                format!("Cache HIT (negative) for show: '{title}'")
            } else {
                format!("Cache HIT for show: '{title}'")
            });
            return Ok(cached);
        }
        log.debug(&format!(
            "Cache MISS for show: '{title}'. Searching providers..."
        ));

        let (results, ranked) = self.look_up_shows(log, title, year.as_deref(), bare_year)?;

        let shows = if results.is_empty() {
            log.status(&format!(
                "No match for '{title}': providers returned no results."
            ));
            Vec::new()
        } else {
            let best = ranked.first();
            // Only the best match gets its external IDs now; a runner-up gets them if the episode fallback picks it.
            // A failed lookup fails before anything is kept.
            let best_show = match best.and_then(|best| as_show(best.media.clone())) {
                Some(show) => Some(self.metadata.show_with_imdb_id(log, show)?),
                None => None,
            };
            let state = self.show_states.get(key);
            state.title_season = best.and_then(|best| best.title_season.clone());
            if best.is_some_and(|best| best.names_unplaced_arc) {
                state.names_unplaced_arc = true;
            }
            let mut shows: Vec<CanonicalShow> = best_show.into_iter().collect();
            for candidate in ranked.iter().skip(1) {
                let same_show = best.is_some_and(|best| can_stand_in_for(candidate, best));
                if same_show {
                    shows.extend(as_show(candidate.media.clone()));
                } else {
                    log.debug(&format!(
                        "Not a fallback for '{title}': {} (title or year differs)",
                        describe(&candidate.media)
                    ));
                }
            }
            shows
        };

        if let Some(best) = shows.first() {
            self.metadata.put_shows(key, shows.clone());
            log.status(&format!("Matched show: {}", describe_show(best)));
        } else {
            // Negative cache: don't repeat the search (and its log output) for every episode file.
            self.metadata.mark_show_unmatched(key);
        }
        Ok(shows)
    }

    /// The show the ID in the path names, with its external IDs and the key it is kept under, looked up once per ID,
    /// title and year; `None` when the path names none or it isn't this file's show, so the title is searched. A
    /// failed lookup is not cached, so the next file of the show tries again.
    fn find_show_by_id(
        &mut self,
        log: &Log,
        parsed: &Episode,
    ) -> MetadataResult<Option<(ShowKey, CanonicalShow)>> {
        let Some(id) = &parsed.media_id else {
            return Ok(None);
        };
        let key = ShowKey::by_id(id, &parsed.show_title, parsed.year.as_deref());
        if let Some(cached) = self.metadata.cached_shows(&key) {
            return Ok(cached.into_iter().next().map(|show| (key, show)));
        }

        log.debug(&format!("Looking up the show {id} in the path"));
        let record = self.metadata.find_show(log, id)?;
        let ranked = self.search.rank_by_id(
            log,
            id,
            record.as_ref(),
            "show",
            &parsed.show_title,
            parsed.year.as_deref(),
        );
        let show = match ranked
            .as_ref()
            .and_then(|ranked| as_show(ranked.media.clone()))
        {
            Some(show) => Some(self.metadata.show_with_imdb_id(log, show)?),
            None => None,
        };
        match (&ranked, &show) {
            (Some(ranked), Some(show)) => {
                let state = self.show_states.get(&key);
                state.title_season = ranked.title_season.clone();
                if ranked.names_unplaced_arc {
                    state.names_unplaced_arc = true;
                }
                self.metadata.put_shows(&key, vec![show.clone()]);
                log.status(&format!(
                    "Matched show by the ID in its path: {}",
                    describe_show(show)
                ));
            }
            _ => self.metadata.mark_show_unmatched(&key),
        }
        Ok(show.map(|show| (key, show)))
    }

    /// Every show result found for [title] and [year], with the ranked candidates. A [bare_year] closed the show name
    /// without brackets, so unless the user set the title or the year, it may belong to the title: when no show from
    /// that year matches, the name is also searched with the year as part of the title ("Space.1999.S01E01").
    fn look_up_shows(
        &self,
        log: &Log,
        title: &str,
        year: Option<&str>,
        bare_year: bool,
    ) -> MetadataResult<Found> {
        let found = self.search.search_for(
            log,
            self.metadata,
            Kind::Show,
            title,
            year,
            &|_| true,
            || self.metadata.search(log, title, year),
        )?;
        let title_year = year
            .filter(|_| bare_year && self.title_override.is_none() && self.year_override.is_none());
        let ranking = self
            .search
            .rank(log, &found, title, year, title_year.is_none());
        let Some(title_year) = title_year else {
            return Ok((found, ranking.matches));
        };
        let best_year = match ranking.matches.first().map(|best| &best.media) {
            Some(CanonicalMedia::TvShow(show)) => show.year.map(|year| year.to_string()),
            _ => None,
        };
        if best_year.as_deref() == Some(title_year) {
            return Ok((found, ranking.matches));
        }
        self.search.with_year_in_title(
            log,
            self.metadata,
            Kind::Show,
            title,
            title_year,
            found,
            ranking,
            &format!("No show from {title_year} matched"),
        )
    }
}
