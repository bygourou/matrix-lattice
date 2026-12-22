# Emoji data sources

Data of the emoji picker (5.9) and the emoji autocomplete (5.8), embedded with `include_str!`.
English only for now; other languages come with 5.11a.

| File | Source | Licence |
|---|---|---|
| `data.json` | `emojibase-data@16.0.3`, `en/data.json` (Emoji 16.0, 1941 entries) | MIT, `LICENSE` |
| `shortcodes-github.json` | same package, `en/shortcodes/github.json` | MIT |

Provenance of the content, as packaged by emojibase:

- The English labels and tags of `data.json` come from CLDR (Unicode Common Locale Data
  Repository), under the Unicode License V3.
- The GitHub shortcodes (`shortcodes-github.json`, aliases included) come from gemoji
  (`github/gemoji`), MIT.

Downloaded unchanged from `https://cdn.jsdelivr.net/npm/emojibase-data@16.0.3/`. The group and
skin tone names are not from these files: they are the picker's own strings (`i18n/en/w5.ftl`).
To update, fetch the same two paths of a newer version and bump the version here, then check the
`MAX_EMOJI_VERSION` constant in `data.rs`.

The bundled colour emoji font (Twemoji Mozilla v0.7.0, `../fonts/SOURCES.md`) covers Emoji up to
version 14: the picker must not offer emoji with a newer `version`, or they draw as empty boxes.
