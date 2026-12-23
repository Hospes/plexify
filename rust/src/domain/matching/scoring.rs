//! The weights and thresholds that decide which provider record a file matches (Kotlin: `MatchScoring`, whose KDoc
//! gives the formula). Changing a value changes which files match.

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
/// [`MINIMUM_CONFIDENCE_SCORE`] as Kotlin prints a `Double` in a message.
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
    fn the_minimum_prints_as_kotlin_prints_it() {
        assert_eq!(
            format!("{MINIMUM_CONFIDENCE_SCORE:?}"),
            MINIMUM_CONFIDENCE_SCORE_TEXT
        );
    }
}
