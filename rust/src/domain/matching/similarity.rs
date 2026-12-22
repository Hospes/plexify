//! Title similarity (Kotlin: `TitleSimilarity.kt`), counted in characters.

use std::sync::LazyLock;

use regex::Regex;

/// What a title is compared without: everything but letters and decimal digits. `char::is_alphanumeric` would also keep
/// "½", "²" and the vowel signs of Indic scripts, and so change which record a title matches.
static NOT_LETTERS_OR_DIGITS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{Nd}]+").unwrap());

/// The title with only its letters and digits, lowercased, so "Spider-Man" matches "Spiderman".
pub fn normalized_title(title: &str) -> String {
    NOT_LETTERS_OR_DIGITS.replace_all(title, "").to_lowercase()
}

/// Normalized Levenshtein similarity in [0.0, 1.0]; 1.0 means identical strings.
pub fn title_similarity(lhs: &str, rhs: &str) -> f64 {
    let distance = levenshtein(lhs, rhs);
    let length = lhs.chars().count().max(rhs.chars().count());
    if length > 0 {
        1.0 - (distance as f64 / length as f64)
    } else {
        0.0
    }
}

/// How closely a result's title matches the query, 0..100, after lowercasing both. The length is the longer of the
/// two titles as given, before lowercasing.
pub fn calculate_title_confidence(query: &str, result_title: &str) -> f64 {
    let distance = levenshtein(&query.to_lowercase(), &result_title.to_lowercase());
    let title_length = query.chars().count().max(result_title.chars().count());
    if title_length > 0 {
        (1.0 - (distance as f64 / title_length as f64)) * 100.0
    } else {
        0.0
    }
}

/// The Levenshtein distance between two strings: the single-character edits (insertions, deletions, substitutions)
/// that turn one into the other.
pub fn levenshtein(lhs: &str, rhs: &str) -> usize {
    let lhs: Vec<char> = lhs.chars().collect();
    let rhs: Vec<char> = rhs.chars().collect();
    let mut cost: Vec<usize> = (0..=lhs.len()).collect();
    let mut new_cost = vec![0; lhs.len() + 1];
    for i in 1..=rhs.len() {
        new_cost[0] = i;
        for j in 1..=lhs.len() {
            let replace = cost[j - 1] + usize::from(lhs[j - 1] != rhs[i - 1]);
            let insert = cost[j] + 1;
            let delete = new_cost[j - 1] + 1;
            new_cost[j] = insert.min(delete).min(replace);
        }
        std::mem::swap(&mut cost, &mut new_cost);
    }
    cost[lhs.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similarity_of_known_pairs() {
        assert_eq!(normalized_title("Spider-Man"), "spiderman");
        assert_eq!(title_similarity("spiderman", "spiderman"), 1.0);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert!((calculate_title_confidence("Spider-Man", "Spiderman") - 90.0).abs() < 1e-9);
        assert_eq!(title_similarity("", ""), 0.0);
        assert_eq!(levenshtein("\u{1D538}", "a"), 1);
    }
}
