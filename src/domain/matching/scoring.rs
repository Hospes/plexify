//! The weights and thresholds that decide which provider record a file matches, in one place. Changing a value changes
//! which files match: measure it against the corpus (`tests/corpus_parity.rs`, which pins every target path).
//!
//! The [ranker](super::ranker) groups the search results by candidate (TMDB ID, else IMDb ID) and scores each group:
//!
//! ```text
//! score = TITLE_WEIGHT · similarity                        similarity < MIN_TITLE_SIMILARITY → discarded
//!       + year score                                       no year on either side → 0; negative → discarded
//!       + PROVIDER_AGREEMENT_BONUS · (providers − 1)       distinct providers in the group
//!       + mean(provider confidence) / PROVIDER_CONFIDENCE_DIVISOR
//! ```
//!
//! The groups scoring at least [`MINIMUM_CONFIDENCE_SCORE`] are the matches, best first.
//!
//! - **similarity**: `title_similarity` (normalized Levenshtein, 0..1) between the parsed title and the closest title
//!   of the group (title, original title, aliases), both reduced to lowercase letters and digits.
//! - **year score** (`year_score`): [`EXACT_YEAR_SCORE`] for the same year, [`ADJACENT_YEAR_SCORE`] one year off either
//!   way. A show that premiered two or more years before the filename year (an episode's year is its season's) gets
//!   [`ADJACENT_YEAR_SCORE`] less [`SHOW_YEAR_DECAY`] per year beyond the first, but at least [`SHOW_YEAR_FLOOR`].
//!   Anything else is [`YEAR_MISMATCH_SCORE`] and the candidate is discarded, so only the sign of that value matters.
//! - **providers**: always 1 today, since TMDB is the only provider, so the agreement term is 0.
//! - **provider confidence**: a result's `match_confidence` (0..100), the best `calculate_title_confidence` between the
//!   query and the result's title or original title, and its aliases once they are looked up (see
//!   [`ALT_TITLES_CONFIDENCE_THRESHOLD`]). It adds 0..5.
//!
//! Two consequences of this arithmetic, deliberately left as they are:
//!
//! - **The title is counted twice, with two normalizations.** The similarity compares letters and digits only, while the
//!   confidence only lowercases. "Spider-Man" against "Spiderman" has similarity 1.0 (10 points) but confidence 90 (4.5
//!   points instead of 5), so punctuation can break a tie between candidates.
//! - **[`MINIMUM_CONFIDENCE_SCORE`] rarely decides.** A candidate past the similarity cut already has 4.0 from its title,
//!   and when the filename and the candidate both have a year, at least [`SHOW_YEAR_FLOOR`] more. It can fall below the
//!   minimum only when a year is missing, its similarity is under 0.5, and its confidence is under `100 − 200 ·
//!   similarity`. So in practice [`MIN_TITLE_SIMILARITY`] is the gate.

/// Below this title similarity a candidate is discarded, whatever else it has.
pub const MIN_TITLE_SIMILARITY: f64 = 0.4;
/// Points per unit of title similarity (0..1).
pub const TITLE_WEIGHT: f64 = 10.0;
/// The filename year is the candidate's.
pub const EXACT_YEAR_SCORE: f64 = 10.0;
/// The years differ by one (release dates often disagree by a year).
pub const ADJACENT_YEAR_SCORE: f64 = 5.0;
/// Per year a show premiered before the filename year, beyond the first, off [`ADJACENT_YEAR_SCORE`].
pub const SHOW_YEAR_DECAY: f64 = 0.1;
/// The least a show that premiered before the filename year gets, however long before.
pub const SHOW_YEAR_FLOOR: f64 = 1.0;
/// The years contradict each other: a remake or a namesake. Negative, so the candidate is discarded.
pub const YEAR_MISMATCH_SCORE: f64 = -10.0;
/// Per provider beyond the first that returned the candidate.
pub const PROVIDER_AGREEMENT_BONUS: f64 = 2.0;
/// Divides the mean provider confidence (0..100), so it is a bonus, not the main driver of the score.
pub const PROVIDER_CONFIDENCE_DIVISOR: f64 = 20.0;
/// A candidate scoring below this is a poor match.
pub const MINIMUM_CONFIDENCE_SCORE: f64 = 5.0;
/// [`MINIMUM_CONFIDENCE_SCORE`] as a message prints it.
pub const MINIMUM_CONFIDENCE_SCORE_TEXT: &str = "5.0";
/// Runner-up shows tried when the best match lacks the file's season.
pub const MAX_FALLBACK_SHOWS: usize = 3;
/// The least title similarity of the movie a name with a leading number matches ("[02] The Bourne Supremacy (2004)"):
/// the number may be an episode's, and its show's title is often part of some movie's ("Overlord", "Robot Overlords").
pub const MIN_NUMBERED_MOVIE_SIMILARITY: f64 = 0.7;
/// A search result whose title or original title already has this provider confidence doesn't get its alternative
/// titles looked up.
pub const ALT_TITLES_CONFIDENCE_THRESHOLD: f64 = 60.0;
/// Alternative-titles lookups per search, at most.
pub const MAX_ALT_TITLES_LOOKUPS: usize = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_minimum_and_its_text_agree() {
        assert_eq!(
            format!("{MINIMUM_CONFIDENCE_SCORE:?}"),
            MINIMUM_CONFIDENCE_SCORE_TEXT
        );
    }
}
