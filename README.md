# doomscrolling

## Tidemark (project folder: BrainPal-Alternative)

*See how far you scrolled. Then let it ebb.*

Tidemark is a free, offline Android app that counts the short videos you
watch in Instagram Reels, TikTok and YouTube Shorts. It has no account, no
server, no payments and no internet permission. It was rebuilt from public
information about a similar app (clean room), with its own name, icon, colours
and copy. The folder name is historical only; "BrainPal" appears nowhere in
the app.

**Status:** rewritten in Rust on the Transcendence framework
(https://github.com/hlwone999-cmd/nusa-framework-); the APK is built by GitHub
Actions. Detection has not been verified on any app.

| where | what |
| --- | --- |
| `android/` | the app: Rust on the Transcendence framework (`android/rust/`) plus a thin Kotlin shell. Build steps are in `android/README.md` |
| `.github/workflows/main.yml` | CI: Rust tests, release APK + AAB (artifact `tidemark-apk`), signing SHA in the job summary |
| `replica/recon.md` | what was studied, screens and flows |
| `replica/architecture.md` | how it works, offline by design |
| `replica/schema.sql` | the database |
| `replica/design/` | design tokens and component specs |
| `replica/brand.md`, `replica/brand/` | name checks, palette, icon, Inter font and licence, voice |
| `replica/features.csv`, `replica/audit.md` | every feature and its status |
| `replica/test-plan.md`, `replica/bugs.md` | what was tested, what is still open |
| `replica/build-log.md` | build history and deviations |
| `replica/final-report.md` | the final audit report |
| `replica/tests/` | checks that run without Android: `python replica/tests/<name>.py` |

The app uses the phone's system fonts (the Inter font of the Kotlin version is no longer bundled).
