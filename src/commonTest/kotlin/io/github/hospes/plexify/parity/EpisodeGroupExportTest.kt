package io.github.hospes.plexify.parity

import io.github.hospes.plexify.domain.model.CanonicalMedia
import io.github.hospes.plexify.domain.model.CanonicalMedia.EpisodeGroup
import io.github.hospes.plexify.domain.service.EpisodeGroupMapper
import kotlinx.io.files.Path
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.random.Random
import kotlin.test.Test

/**
 * Exports what Kotlin's [EpisodeGroupMapper] gives for generated episode groups and lookups to
 * `testdata/episode-groups/expected.json`, the reference of the Rust port (rust/MIGRATION.md, Phase 2). Test code
 * only. Fails and rewrites the file when it is out of date.
 */
class EpisodeGroupExportTest {

    private val random = Random(20261220)
    private val show = CanonicalMedia.TvShow("Show", 2010, tmdbId = "1")

    @Test
    fun `the exported episode group results match Kotlin`() {
        val export = buildJsonObject {
            put("seasonLikeTypes", buildJsonArray { EpisodeGroupMapper.SEASON_LIKE_TYPES.forEach { add(JsonPrimitive(it.name)) } })
            put("cases", buildJsonArray { repeat(250) { add(case()) } })
        }
        checkExport(Path("testdata/episode-groups/expected.json"), ExportInputs.json.encodeToString(JsonObject.serializer(), export) + "\n", "episode groups")
    }

    private fun case(): JsonObject {
        val groups = List(random.nextInt(0, 5)) { index -> group(index) }
        val queries = List(8) {
            Triple(random.nextInt(-1, 5), listOf(-1, 0, 1, 2, 3, 5, 12, 13, 24, 25, random.nextInt(1, 60)).random(random), random.nextBoolean())
        }
        return buildJsonObject {
            put("groups", buildJsonArray {
                groups.forEach { group ->
                    add(buildJsonObject {
                        put("name", group.name)
                        put("type", group.type.name)
                        put("parts", buildJsonArray {
                            group.parts.forEach { part ->
                                add(buildJsonObject {
                                    put("name", part.name)
                                    put("order", part.order)
                                    put("episodes", buildJsonArray {
                                        part.episodes.forEach { episode ->
                                            add(buildJsonArray { add(JsonPrimitive(episode.season)); add(JsonPrimitive(episode.episode)); add(JsonPrimitive(episode.title)) })
                                        }
                                    })
                                })
                            }
                        })
                    })
                }
            })
            put("queries", buildJsonArray {
                queries.forEach { (season, episode, providerHasSeason) ->
                    val resolution = EpisodeGroupMapper.resolve(groups, season, episode, providerHasSeason)
                    add(buildJsonObject {
                        put("season", season)
                        put("episode", episode)
                        put("providerHasSeason", providerHasSeason)
                        put("resolution", when (resolution) {
                            is EpisodeGroupMapper.Resolution.Found -> buildJsonObject {
                                put("kind", "found")
                                put("season", resolution.episode.season)
                                put("episode", resolution.episode.episode)
                                put("title", resolution.episode.title)
                                put("group", groups.indexOf(resolution.group))
                                put("part", resolution.group.parts.indexOf(resolution.part))
                            }
                            is EpisodeGroupMapper.Resolution.Ambiguous -> buildJsonObject {
                                put("kind", "ambiguous")
                                put("groups", buildJsonArray { resolution.groups.forEach { add(JsonPrimitive(groups.indexOf(it))) } })
                            }
                            EpisodeGroupMapper.Resolution.NotFound -> buildJsonObject { put("kind", "notFound") }
                        })
                    })
                }
            })
        }
    }

    private fun group(index: Int): EpisodeGroup {
        val type = EpisodeGroup.Type.entries.random(random)
        var providerEpisode = 0
        val parts = List(random.nextInt(0, 5)) { partIndex ->
            val specialsPart = random.nextInt(5) == 0
            val episodes = List(random.nextInt(0, 16)) {
                providerEpisode++
                val season = when {
                    specialsPart -> 0
                    random.nextInt(8) == 0 -> 0
                    else -> random.nextInt(1, 3)
                }
                CanonicalMedia.Episode(show, season, if (random.nextInt(6) == 0) random.nextInt(1, 30) else providerEpisode, "Episode $providerEpisode")
            }
            EpisodeGroup.Part("Part $partIndex", order = random.nextInt(0, 5), episodes = episodes)
        }
        return EpisodeGroup("Group $index", type, parts)
    }
}
