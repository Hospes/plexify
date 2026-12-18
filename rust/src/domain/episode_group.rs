//! Maps a release's season and episode numbering onto the provider's own numbering through an alternative ordering
//! (episode group) (Kotlin: `EpisodeGroupMapper`). Anime is the usual case: TMDB keeps "Gate" as one 24-episode season,
//! while releases ship it as two 12-episode seasons, so S2E01 of the release is S1E13 on TMDB.

use crate::domain::model::{CanonicalEpisode, EpisodeGroup, EpisodeGroupPart, EpisodeGroupType};

/// Group types whose parts can stand in for seasons, most trusted first.
pub const SEASON_LIKE_TYPES: [EpisodeGroupType; 5] = [
    EpisodeGroupType::Tv,
    EpisodeGroupType::Production,
    EpisodeGroupType::OriginalAirDate,
    EpisodeGroupType::Digital,
    EpisodeGroupType::Dvd,
];

/// Where the release's episode is in the provider's numbering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution<'g> {
    Found {
        episode: &'g CanonicalEpisode,
        group: &'g EpisodeGroup,
        part: &'g EpisodeGroupPart,
    },
    /// Equally trusted groups place the episode differently; guessing could mislabel it.
    Ambiguous(Vec<&'g EpisodeGroup>),
    NotFound,
}

/// The provider's episode for the release's [season] and [episode]. [provider_has_season] says whether the provider
/// has that season at all: when it doesn't, the matching part is a cour split out of a longer provider season, and the
/// specials before or between its episodes don't count.
pub fn resolve(
    groups: &[EpisodeGroup],
    season: i32,
    episode: i32,
    provider_has_season: bool,
) -> Resolution<'_> {
    if season < 1 || episode < 1 {
        return Resolution::NotFound;
    }
    let mut candidates = Vec::new();
    for group in groups
        .iter()
        .filter(|group| SEASON_LIKE_TYPES.contains(&group.kind))
    {
        let parts = season_parts(group);
        let Some(&part) = parts.get((season - 1) as usize) else {
            continue;
        };
        let episodes = if provider_has_season {
            part.episodes.iter().collect()
        } else {
            cour_episodes(part)
        };
        let Some(&target) = episodes.get((episode - 1) as usize) else {
            continue;
        };
        candidates.push((target, group, part));
    }
    if candidates.is_empty() {
        return if season == 1 {
            resolve_absolute(groups, episode)
        } else {
            Resolution::NotFound
        };
    }
    // Trust the most reliable group type that can place the episode at all; within that type, groups must agree.
    let best_type = SEASON_LIKE_TYPES
        .into_iter()
        .find(|kind| candidates.iter().any(|(_, group, _)| group.kind == *kind))
        .expect("a candidate has a season-like type");
    let tier: Vec<_> = candidates
        .into_iter()
        .filter(|(_, group, _)| group.kind == best_type)
        .collect();
    agreeing(tier)
}

/// Season 1 running past every season-like part is how absolute numbering reads: "One Piece - 1071" arrives as
/// S1E1071. Its position in an absolute ordering, specials left out, is the episode.
fn resolve_absolute(groups: &[EpisodeGroup], episode: i32) -> Resolution<'_> {
    let mut candidates = Vec::new();
    for group in groups
        .iter()
        .filter(|group| group.kind == EpisodeGroupType::Absolute)
    {
        let found = season_parts(group)
            .into_iter()
            .flat_map(|part| part.episodes.iter().map(move |target| (part, target)))
            .filter(|(_, target)| target.season != 0)
            .nth((episode - 1) as usize);
        if let Some((part, target)) = found {
            candidates.push((target, group, part));
        }
    }
    if candidates.is_empty() {
        Resolution::NotFound
    } else {
        agreeing(candidates)
    }
}

fn agreeing<'g>(
    candidates: Vec<(&'g CanonicalEpisode, &'g EpisodeGroup, &'g EpisodeGroupPart)>,
) -> Resolution<'g> {
    let mut targets: Vec<(i32, i32)> = Vec::new();
    for (target, _, _) in &candidates {
        if !targets.contains(&(target.season, target.episode)) {
            targets.push((target.season, target.episode));
        }
    }
    if targets.len() == 1 {
        let (episode, group, part) = candidates[0];
        Resolution::Found {
            episode,
            group,
            part,
        }
    } else {
        Resolution::Ambiguous(candidates.into_iter().map(|(_, group, _)| group).collect())
    }
}

/// The group's parts in season order, without a specials part: groups often lead with TMDB's season 0, which would
/// otherwise shift every season by one. The sort is stable, as Kotlin's `sortedBy`.
fn season_parts(group: &EpisodeGroup) -> Vec<&EpisodeGroupPart> {
    let mut parts: Vec<&EpisodeGroupPart> = group
        .parts
        .iter()
        .filter(|part| {
            !(!part.episodes.is_empty() && part.episodes.iter().all(|episode| episode.season == 0))
        })
        .collect();
    parts.sort_by_key(|part| part.order);
    parts
}

/// A cour's episodes as releases number them, without the specials before or between its episodes. Specials after
/// the last regular episode stay, as releases count those on.
fn cour_episodes(part: &EpisodeGroupPart) -> Vec<&CanonicalEpisode> {
    let last_regular = part
        .episodes
        .iter()
        .rposition(|episode| episode.season != 0);
    part.episodes
        .iter()
        .enumerate()
        .filter(|&(index, episode)| {
            episode.season != 0 || last_regular.is_none_or(|last| index > last)
        })
        .map(|(_, episode)| episode)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(season: i32, number: i32) -> CanonicalEpisode {
        CanonicalEpisode {
            season,
            episode: number,
            title: format!("Episode {number}"),
            ..CanonicalEpisode::default()
        }
    }

    #[test]
    fn a_cour_maps_onto_the_providers_season() {
        let group = EpisodeGroup {
            name: "TV Cours".to_string(),
            kind: EpisodeGroupType::Tv,
            parts: vec![
                EpisodeGroupPart {
                    name: "Cour 2".to_string(),
                    order: 2,
                    episodes: (13..=24).map(|n| episode(1, n)).collect(),
                },
                EpisodeGroupPart {
                    name: "Cour 1".to_string(),
                    order: 1,
                    episodes: (1..=12).map(|n| episode(1, n)).collect(),
                },
            ],
        };
        let groups = [group];
        let Resolution::Found { episode, .. } = resolve(&groups, 2, 1, false) else {
            panic!("found")
        };
        assert_eq!((episode.season, episode.episode), (1, 13));
        assert_eq!(resolve(&groups, 3, 1, false), Resolution::NotFound);
        assert_eq!(resolve(&groups, 0, 1, false), Resolution::NotFound);
    }

    #[test]
    fn parts_of_the_same_order_keep_their_place() {
        // Kotlin's sortedBy is stable; enough parts that an unstable sort would reorder them.
        let parts: Vec<EpisodeGroupPart> = (0..64)
            .map(|n| EpisodeGroupPart {
                name: format!("Part {n}"),
                order: n % 3,
                episodes: Vec::new(),
            })
            .collect();
        let group = EpisodeGroup {
            name: "Group".to_string(),
            kind: EpisodeGroupType::Tv,
            parts,
        };
        let names: Vec<&str> = season_parts(&group)
            .iter()
            .map(|part| part.name.as_str())
            .collect();
        let mut expected: Vec<String> = Vec::new();
        for order in 0..3 {
            expected.extend(
                (0..64)
                    .filter(|n| n % 3 == order)
                    .map(|n| format!("Part {n}")),
            );
        }
        assert_eq!(names, expected);
    }

    #[test]
    fn specials_inside_a_cour_are_skipped_only_when_the_provider_lacks_the_season() {
        let part = EpisodeGroupPart {
            name: "Cour".to_string(),
            order: 1,
            episodes: vec![
                episode(0, 1),
                episode(1, 1),
                episode(0, 2),
                episode(1, 2),
                episode(0, 3),
            ],
        };
        let numbers: Vec<(i32, i32)> = cour_episodes(&part)
            .iter()
            .map(|e| (e.season, e.episode))
            .collect();
        assert_eq!(numbers, [(1, 1), (1, 2), (0, 3)]);
    }
}
