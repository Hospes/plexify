//! The option names Clikt suggests for an unknown one (`core/JaroWinkerSimilarity.kt` and `Context.kt`'s
//! `DEFAULT_CORRECTION_SUGGESTOR`): every candidate more similar than 0.8, most similar first. Strings are compared in
//! UTF-16 units, as Kotlin's are.

/// The [candidates] that [entered] may be a typo of, best first; ties keep the candidates' order.
pub fn suggestions(entered: &str, candidates: &[&str]) -> Vec<String> {
    let mut scored: Vec<(&str, f64)> = candidates
        .iter()
        .map(|&candidate| (candidate, jaro_winkler_similarity(entered, candidate)))
        .filter(|&(_, score)| score > 0.8)
        .collect();
    // A stable sort, as Kotlin's `sortedByDescending`.
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored
        .into_iter()
        .map(|(name, _)| name.to_string())
        .collect()
}

fn jaro_similarity(s1: &[u16], s2: &[u16]) -> f64 {
    if s1.is_empty() && s2.is_empty() {
        return 1.0;
    } else if s1.is_empty() || s2.is_empty() {
        return 0.0;
    } else if s1.len() == 1 && s2.len() == 1 {
        return if s1[0] == s2[0] { 1.0 } else { 0.0 };
    }
    let search_range = (s1.len().max(s2.len()) / 2) as i64 - 1;
    let mut s2_consumed = vec![false; s2.len()];
    let mut matches = 0.0;
    let mut transpositions = 0;
    let mut s2_match_index = 0;
    for (i, &c1) in s1.iter().enumerate() {
        let start = (i as i64 - search_range).max(0);
        let end = (s2.len() as i64 - 1).min(i as i64 + search_range);
        for j in start..=end {
            let j = j as usize;
            if c1 != s2[j] || s2_consumed[j] {
                continue;
            }
            s2_consumed[j] = true;
            matches += 1.0;
            if j < s2_match_index {
                transpositions += 1;
            }
            s2_match_index = j;
            break;
        }
    }
    if matches == 0.0 {
        0.0
    } else {
        (matches / s1.len() as f64
            + matches / s2.len() as f64
            + (matches - f64::from(transpositions)) / matches)
            / 3.0
    }
}

/// Unlike the classic Jaro-Winkler, the common prefix has no length limit.
fn jaro_winkler_similarity(s1: &str, s2: &str) -> f64 {
    let s1: Vec<u16> = s1.encode_utf16().collect();
    let s2: Vec<u16> = s2.encode_utf16().collect();
    let prefix_length = common_prefix_length(&s1, &s2);
    let jaro = jaro_similarity(&s1, &s2);
    let winkler = jaro + (0.1 * prefix_length as f64 * (1.0 - jaro));
    winkler.min(1.0)
}

/// Kotlin's `commonPrefixWith`: the length of the common prefix, without half of a surrogate pair at its end.
fn common_prefix_length(s1: &[u16], s2: &[u16]) -> usize {
    let mut length = 0;
    while length < s1.len().min(s2.len()) && s1[length] == s2[length] {
        length += 1;
    }
    let pair_at = |s: &[u16], index: usize| {
        index + 1 < s.len()
            && (0xd800..=0xdbff).contains(&s[index])
            && (0xdc00..=0xdfff).contains(&s[index + 1])
    };
    if length > 0 && (pair_at(s1, length - 1) || pair_at(s2, length - 1)) {
        length -= 1;
    }
    length
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 23] = [
        "--tmdb-api-key",
        "--tmdb-access-token",
        "-m",
        "--mode",
        "-o",
        "--overwrite",
        "--test",
        "--verbose",
        "-t",
        "--title",
        "-s",
        "--season",
        "--episode-offset",
        "-y",
        "--year",
        "-tp",
        "--template-plex",
        "-tj",
        "--template-jellyfin",
        "-v",
        "--version",
        "-h",
        "--help",
    ];

    #[test]
    fn the_suggestions_match_what_the_kotlin_binary_printed() {
        assert_eq!(suggestions("--verbos", &NAMES), ["--verbose", "--version"]);
        assert_eq!(
            suggestions("--tmdb-key", &NAMES),
            ["--tmdb-api-key", "--tmdb-access-token", "--mode"]
        );
        assert_eq!(
            suggestions("--templte-plex", &NAMES),
            ["--template-plex", "--template-jellyfin", "--test"]
        );
        assert_eq!(
            suggestions("--vers", &NAMES),
            ["--version", "--verbose", "--test", "--year", "--overwrite"]
        );
        assert_eq!(suggestions("--nope", &NAMES), ["--mode"]);
        assert_eq!(
            suggestions("-", &NAMES),
            ["-m", "-o", "-t", "-s", "-y", "-v", "-h"]
        );
    }
}
