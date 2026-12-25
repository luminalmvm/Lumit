# Lumit

Read `docs/GUIDE.md` then `docs/01-GLOSSARY.md`, and `DESIGN.md` before building anything on
screen. Fixes target `main`, features `nightly`. The glossary applies to identifiers, UI, comments and commits, including
the exceptions for Cut and Audio timelines. Use Layer, Speed, Retime and Export.

## Verification

- Start with the affected package and test target. Use `cargo check -p <package>`
  for type errors, `cargo test -p <package> --lib <filter>` for a library test or
  `--test <target>` for an integration test. Check how many ran and what skipped.
- For a cold, disposable Windows test use `.\scripts\quick-test.ps1 -Crate lumit-keymap`.
  See the guide for reuse and cleanup. Keep Cargo outputs separate per checkout.
  Remove temporary builds after use, including on failure. Preserve active caches,
  user data and requested artefacts. Never clean another checkout.
- Before a PR run `.\scripts\check.ps1` for Rust. For Flutter run `flutter analyze`
  and affected test files individually, never the whole suite locally. Red CI blocks merge.
- Update existing tests when behaviour changes. Follow the engineering rules for new
  coverage. Reserve regressions for lost work, crashes, hangs, wrong pixels or unreadable
  files. No label, layout or getter tests. Don't add comments or raise comment baselines.
- Keep each commit to one concern. Separate formatting and renames from logic.

## Engine

Read `docs/14-ENGINEERING-RULES.md` before Rust and `docs/17-BRIDGE-CONTRACT.md`
before bridge or `_frb` changes. Use typed errors and rational time. Keep evaluation
deterministic. No engine panics or `println!`, no `unwrap` or `expect` in bridge APIs.
Release locks before await, GPU submit, readback and FFI. Bound channels, pool allocations
and support cancellation and progress for long operations.

Keep first-party Rust files within 1000 lines. No `pub use`, `#[path]` or `include!`.
Tidy existing violations in files you change. Generated `frb_generated.rs` is exempt.
Run `.\scripts\codegen.ps1` after editing `crates/lumit-bridge/src/api/**`. Never edit
generated files. Explain new dependencies, licences and maintenance in the PR.

## Performance

Follow `docs/13-PERFORMANCE-RULES.md`. GPU submits stay independent of layer count.
Justify mid-frame submits and readbacks. The Viewer serves the newest request, reuses
cached frames and sizes previews by measured cost. Bump `ALGO_VERSION` for pixel changes.
Cap decoders and decode at shown size where possible. Frame memory goes through the
governor. Sync bridge calls must avoid I/O, rendering and long locks. Keep calls and
rebuilds per gesture independent of project size. Build only visible panel content.

Discuss budget exceptions before implementation. Include before and after measurements
in the PR. Explain any increases to budgets, caps, test counts or baselines.

- The timing bench doesn't run on pull requests into `nightly`, and compares only some
  budgets when it does run. For a change to rendering, run `cargo run --release -p lumit-bench`
  on the base with `BENCH_OUT` set to a file, then on your branch with `BENCH_BASELINE`
  set to that file.
- For a change to a panel, `cargo build -p lumit_bridge`, then from `flutter_ui/` run
  `test/frb/rebuild_budget_test.dart` and `test/frb/bridge_call_budget_test.dart`.
  Without the library they skip, so check they ran.

## Flutter

Follow the interface rules in `docs/GUIDE.md`. Show before and after images for visual changes.

- Flutter is a view. Rust decides, Flutter shows the answer and forwards calls. No bridge
  calls in a build or rebuild path.
- Every colour comes from `LumitTheme`. A hex literal, `Colors.*` or `Color.fromARGB`
  outside `flutter_ui/lib/theme/` fails CI.
- Two styles, Studio and Lantern. Check both.
- Use the shared components listed in `DESIGN.md`, not Material ones. If one is close,
  extend it rather than making a new one.
- Use British English and sentence case. No exclamation marks or emoji.
- Every user-facing string goes in `flutter_ui/lib/l10n/app_en.arb` with an `@key`
  description. A string the engine sends also needs `engine_labels.dart`. Never edit the
  other `app_*.arb` files, and don't list new keys in the pull request.
- Say less on screen. No taglines, helper text or secondary labels.

## The manual

docs.lumitlab.com covers every feature. A change that adds or alters something a user can
do, see or set updates its page in `web-docs/src/content/docs/` in the same pull request.
A new `use/` page also goes in the sidebar in `web-docs/astro.config.mjs`, or the site
won't build.

## Privacy

- Nothing personal or machine-specific in a committed file. The repo is public.
- Usage stats never carry anything that names a project, file, path or person.
- The websites load no fonts or scripts from Google Fonts or any other CDN.
