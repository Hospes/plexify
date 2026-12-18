//! A media server's template strings for movies and TV shows (Kotlin: `NamingStrategy`). The built-in strategies are
//! the only ones; there are no user-defined templates.

use std::sync::LazyLock;

use crate::kotlin::pattern::KotlinRegex;
use crate::kotlin::text;

const BASE_NAME: &str = "{CleanTitle} ({year})";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamingStrategy {
    /// Plex's recommended format. Tags movie and show folders with the IMDb ID in `{imdb-tt…}` form, the curly-brace
    /// form Plex documents for IDs. The tag is left out without an IMDb ID.
    Plex,
    /// Jellyfin's recommended format. Tags movies and shows with the TMDB ID only: TMDB is plexify's metadata
    /// provider and Jellyfin's default one.
    Jellyfin,
}

/// A placeholder like `{cleantitle}` or `{season:2}`, its name in group 1.
static TEMPLATE_PLACEHOLDER: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"\{(\w+)(?::\d+)?}", true));

impl NamingStrategy {
    /// A unique, user-friendly name for the strategy.
    pub fn name(self) -> &'static str {
        match self {
            NamingStrategy::Plex => "Plex",
            NamingStrategy::Jellyfin => "Jellyfin",
        }
    }

    /// The template for the movie's folder.
    pub fn movie_folder_template(self) -> String {
        match self {
            NamingStrategy::Plex => format!("{BASE_NAME} {{imdb-{{imdbid}}}}"),
            NamingStrategy::Jellyfin => format!("{BASE_NAME} [tmdbid-{{tmdbid}}]"),
        }
    }

    /// The template for the movie file. No space before `{version}`: the version includes its own " - " when it has
    /// tags, and is "" without them.
    pub fn movie_file_template(self) -> String {
        match self {
            NamingStrategy::Plex => format!("{BASE_NAME}{{version}}.{{ext}}"),
            NamingStrategy::Jellyfin => {
                format!("{BASE_NAME} [tmdbid-{{tmdbid}}]{{version}}.{{ext}}")
            }
        }
    }

    pub fn tv_show_folder_template(self) -> String {
        self.movie_folder_template()
    }

    pub fn season_folder_template(self) -> String {
        "Season {season:2}".to_string()
    }

    pub fn episode_file_template(self) -> String {
        format!(
            "{BASE_NAME} - S{{season:2}}E{{episode:2}}{{multiEpisode}} - {{episodeTitle}}{{version}}.{{ext}}"
        )
    }

    /// The placeholders the templates use, lowercased, in the order they first appear ("cleantitle", "imdbid", …).
    pub fn required_metadata_fields(self) -> Vec<String> {
        let templates = [
            self.movie_folder_template(),
            self.movie_file_template(),
            self.tv_show_folder_template(),
            self.season_folder_template(),
            self.episode_file_template(),
        ];
        let mut fields: Vec<String> = Vec::new();
        for template in &templates {
            for found in TEMPLATE_PLACEHOLDER.find_all(template) {
                let field = text::lowercase(found.group(1));
                if !fields.contains(&field) {
                    fields.push(field);
                }
            }
        }
        fields
    }

    /// True when a template names folders by the IMDb ID (Plex's do), so a matched movie or show needs that lookup.
    pub fn needs_imdb_id(self) -> bool {
        self.required_metadata_fields()
            .iter()
            .any(|field| field == "imdbid")
    }
}

impl std::fmt::Display for NamingStrategy {
    /// As Kotlin's `toString()` prints the strategy: its name and templates.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} [\n    movieFolderTemplate='{}',\n    movieFileTemplate='{}',\n    tvShowFolderTemplate='{}',\n    \
             seasonFolderTemplate='{}',\n    episodeFileTemplate='{}'\n]",
            self.name(),
            self.movie_folder_template(),
            self.movie_file_template(),
            self.tv_show_folder_template(),
            self.season_folder_template(),
            self.episode_file_template()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plex_needs_the_imdb_id_and_jellyfin_does_not() {
        assert!(NamingStrategy::Plex.needs_imdb_id());
        assert!(!NamingStrategy::Jellyfin.needs_imdb_id());
        assert_eq!(
            NamingStrategy::Plex.movie_folder_template(),
            "{CleanTitle} ({year}) {imdb-{imdbid}}"
        );
    }
}
