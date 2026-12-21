# HeadMorph project rules

## Interface languages

The user interface must remain available in all of these languages:

- English (`en`)
- Russian (`ru`)
- German (`de`)
- French (`fr`)
- Spanish (`es`)
- Serbian, Latin script (`sr_latn`)
- Italian (`it`)

Every user-facing string (tray, tooltips, settings window, pickers, hints and
notifications) must exist in every language in `crates/headmorph/src/i18n.rs`.
When adding or changing an interface string, update all seven locales and keep
the placeholder tests in `crates/headmorph/src/i18n.rs` passing. The default
language is Russian for backward compatibility.

## Commits

All commit messages (subject and body) must be written in English.

## Releases

All releases must be written in English: GitHub release titles, descriptions
and release notes. The release notes under `docs/release-notes/<version>.md`
are the source used by `.github/workflows/release.yml` and must be in English.
