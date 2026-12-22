//! The release group a media file name names (Kotlin: `ReleaseGroupReader`): a tag leading it ("[SubsPlease] Show -
//! 01"), a scene group closing it ("x264-YTS"), the last tag of plexify's own {version} suffix, or a known group
//! signing anywhere in it or its folder. Which one wins is the name parsers' choice.

use std::sync::LazyLock;

use regex::Regex;

use super::release_tags;

/// Release group tags leading the name, as fansubs write them: "[SubsPlease] Show - 01".
pub static LEADING_GROUPS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[[:space:]]*\[[^\[\]]*])+").unwrap());
static LEADING_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[[:space:]]*\[([^\[\]]+)]").unwrap());
static BRACKET_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\[\]]+)]").unwrap());
/// A site advertising itself in the leading tag ("[ www.Torrenting.com ] - Show"), not a group.
static WEBSITE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^www\.|\.(?:com|net|org|info|io|to|cc|cd|me|ws)$").unwrap());

/// Groups that sign anywhere in the name ("The.Boys.S03E01.LostFilm.TV"), read in this spelling, so a library gets
/// one tag per group.
const RELEASE_GROUP_TAGS: [&str; 3] = ["LostFilm", "AniLibria", "AniLiberty"];
static RELEASE_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)\b({})\b", RELEASE_GROUP_TAGS.join("|"))).unwrap());

/// A known group signing [text], in its own spelling.
pub fn known_group(text: &str) -> Option<String> {
    let found = RELEASE_GROUP.find(text)?;
    let group = RELEASE_GROUP_TAGS
        .iter()
        .find(|tag| tag.eq_ignore_ascii_case(found.as_str()))?;
    Some(group.to_string())
}

/// A scene release group closing the name: "x264-YTS", "x264-YTS.MX", "x264-[YTS.MX]", "x265-GalaxyRG[TGx]", and
/// Radarr's "[x264]-GROUP". The hyphen must follow a letter, digit or ']', which rules out " - " in titles and
/// plexify's own " - [1080p]" suffix.
static SCENE_GROUP: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(
        r"(?<=[A-Za-z0-9\]])-(?:\[([A-Za-z0-9][A-Za-z0-9.]*)]|([A-Za-z0-9]+(?:\.[A-Z]{2})?)(?:\[[A-Za-z0-9]+])?)$",
    )
    .unwrap()
});
/// Words that end a hyphenated tag, close a name as a tag, or are no group at all. Not stop words: those would
/// change titles.
const NOT_SCENE_GROUPS: &[&str] = &[
    "dl", "rip", "dlrip", "ray", "hd", "ma", "hdma", "es", "ex", "x", "avc", "h265", "av1", "8bit",
    "10bit", "sample", "trailer", "multi", "dual", "sub", "subs", "dub", "eng", "rus", "ukr",
    "ita", "fre", "french", "ger", "german", "spa", "pol", "jpn", "kor",
];
/// Usenet reposts append their own word after the group: "x264-SPARKS-Obfuscated", "h264-NTb-postbot".
static REPOST_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)-(?:Obfuscated|Scrambled|postbot|xpost|Rakuv[[:word:]]*|AsRequested|AlternativeToRequested|WhiteRev|BUYMORE|RePACKPOST|sample)$",
    )
    .unwrap()
});

/// The group in the tag leading [name] (no extension, delimiters still in place). A bracketed number leading the
/// name ("[01].mkv") is an episode, not a group.
pub fn leading_group(name: &str) -> Option<String> {
    let tag = LEADING_GROUP.captures(name)?.get(1)?.as_str().trim();
    let is_group =
        tag.chars().any(char::is_alphabetic) && !WEBSITE.is_match(tag) && !looks_like_tag(tag);
    is_group.then(|| tag.to_string())
}

/// A known group signing the release folder. Normalized like a file name, as `\b` never matches between "_" and a
/// word ("Show_[AniLibria_TV]_[WEBRip]").
pub fn folder_group(folder_name: &str) -> Option<String> {
    known_group(&release_tags::with_spaces(folder_name))
}

/// The scene group closing [full_name] (no extension, delimiters still in place); `None` unless it is plainly one.
/// Groups sign after the release tags, so a hyphen with no tag before it is a title's ("Spider-Man"), and one inside
/// the first tag is the tag's own ("Movie.2019.WEB-DL").
pub fn scene_group_of(full_name: &str, after_bracket_only: bool) -> Option<String> {
    let name = REPOST_SUFFIX.replace(full_name, "");
    let found = SCENE_GROUP.captures(name.as_ref()).ok()??;
    let hyphen = found.get(0)?.start();
    let group = found.get(1).or(found.get(2))?.as_str();
    if after_bracket_only && !name[..hyphen].ends_with(']') {
        return None;
    }
    let words = release_tags::with_spaces(&name);
    let first_tag = release_tags::STOP_WORD.find(&words)?;
    if hyphen < first_tag.end() {
        return None;
    }
    // A second hyphen in the segment before it: a hyphenated group ("x264-D-Z0N3") we would cut in half, unless the
    // segment is a tag itself ("WEB-DL-GROUP").
    let before = &name[..hyphen];
    let segment_start = before
        .char_indices()
        .rev()
        .find(|&(_, c)| "._ []".contains(c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let segment = &before[segment_start..];
    if segment.contains('-') && !release_tags::is_whole_tag(segment) {
        return None;
    }
    // "x264-2020" ends in a year, not a group
    if !group.chars().any(char::is_alphabetic) {
        return None;
    }
    let word = group.split('.').next()?.to_lowercase();
    if NOT_SCENE_GROUPS.contains(&word.as_str()) {
        return None;
    }
    (!looks_like_tag(group)).then(|| group.to_string())
}

/// A would-be group holding release metadata rather than a name: "-x264", "-2020", "[1080p HEVC]", "[Extended]".
fn looks_like_tag(text: &str) -> bool {
    let words = release_tags::with_spaces(text);
    release_tags::STOP_WORD.is_match(&words)
        || release_tags::YEAR.is_match(&words)
        || release_tags::HDR.is_match(&words).unwrap_or(false)
        || release_tags::EDITION.is_match(&words)
}

/// The release group closing plexify's own {version} suffix (" - [1080p] [BluRay] [YTS]"): its last tag, unless that
/// is one of the tags written before the group, as in names without one (" - [1080p] [Directors Cut]").
pub fn version_suffix_group(version_suffix: &str) -> Option<String> {
    let last = BRACKET_TAG.captures_iter(version_suffix).last()?;
    let last = last.get(1)?.as_str().trim();
    let is_whole = |found: Option<regex::Match>| found.is_some_and(|tag| tag.as_str() == last);
    let is_tag = is_whole(release_tags::RESOLUTION.find(last))
        || is_whole(release_tags::QUALITY.find(last))
        || is_whole(release_tags::EDITION.find(last))
        || matches!(release_tags::HDR.find(last), Ok(Some(tag)) if tag.as_str() == last);
    (!is_tag && last.chars().any(char::is_alphanumeric)).then(|| last.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_groups() {
        assert_eq!(
            scene_group_of("The.Matrix.1999.1080p.BluRay.x264-YTS", false).as_deref(),
            Some("YTS")
        );
        assert_eq!(
            scene_group_of("Movie.1999.1080p.x264-SPARKS-Obfuscated", false).as_deref(),
            Some("SPARKS")
        );
        assert_eq!(
            scene_group_of("Spider-Man.2002.mkv", false),
            None,
            "a hyphen before any tag is the title's"
        );
        assert_eq!(
            scene_group_of("Movie.2019.1080p.WEB-DL", false),
            None,
            "DL ends a hyphenated tag"
        );
        assert_eq!(
            scene_group_of("Movie.2019.1080p.x264-2020", false),
            None,
            "a year is no group"
        );
    }

    #[test]
    fn leading_and_known_groups() {
        assert_eq!(
            leading_group("[SubsPlease] Show - 01").as_deref(),
            Some("SubsPlease")
        );
        assert_eq!(leading_group("[01] Show"), None);
        assert_eq!(leading_group("[ www.Torrenting.com ] - Show"), None);
        assert_eq!(
            known_group("show anilibria tv").as_deref(),
            Some("AniLibria")
        );
        assert_eq!(
            folder_group("Show_[AniLibria_TV]_[WEBRip]").as_deref(),
            Some("AniLibria")
        );
    }

    #[test]
    fn version_suffix_groups() {
        assert_eq!(
            version_suffix_group(" - [1080p] [BluRay] [YTS]").as_deref(),
            Some("YTS")
        );
        assert_eq!(version_suffix_group(" - [1080p] [Directors Cut]"), None);
    }
}
