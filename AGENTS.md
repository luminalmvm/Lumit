# Rules that are easy to miss

The contributor guide is `docs/GUIDE.md`, the binding rules are in `docs/`, and the
interface rules are in `DESIGN.md`. This file holds what's most often missed in pull
requests.

## Before you start

- Read `docs/GUIDE.md`, then `docs/01-GLOSSARY.md`. Read `docs/14-ENGINEERING-RULES.md`
  before any Rust, and `docs/17-BRIDGE-CONTRACT.md` before touching `crates/lumit-bridge`
  or a `_frb` file. Read `DESIGN.md` before building anything on screen.
- Bug fixes go to `main`. New features go to `nightly`.

## Words

The glossary binds identifiers, strings, comments and commits. Layer not track, speed not
velocity, Retime not time remap, export not render when a file is written, clip only
inside Sequence layers.

## Rust

- No panics in engine crates, and no `unwrap`, `expect` or `panic!` in
  `lumit-bridge/src/api`. Failures return typed errors.
- Time is typed rational time, never a float.
- No lock held across an `.await`, a GPU submit or readback, or an FFI call.
- Long operations cancel and report progress. Channels are bounded, allocations use the pools.
- Evaluation is deterministic: no wall clock, `Instant` or `HashMap` order in it.
- No `println!` in engine crates.
- No first-party `.rs` file over 1000 lines, no `pub use`, no `#[path = "..."]`, no
  `include!`. `frb_generated.rs` is exempt. Some older files already break this, so never
  add to them, and split or tidy one when it's the file you're working on.
- After editing `crates/lumit-bridge/src/api/**`, run `.\scripts\codegen.ps1`. Never
  hand-edit generated files.
- A new dependency needs its reason, licence and upkeep in the pull request.

## Performance

The budgets are in `docs/13-PERFORMANCE-RULES.md`. Build around the code that keeps them:

| What must stay true | Where |
|---|---|
| A frame's GPU submits don't grow with its layers. A submit or readback mid-frame needs a reason, as motion blur samples, flow and OFX plugins have | `lumit-gpu`, `lumit-render/src/realise.rs` |
| The Viewer draws the newest request, never a backlog | `lumit-bridge/src/api/worker_thread.rs` |
| A cached frame is looked up, not drawn again. A change to what a frame looks like bumps `ALGO_VERSION` | `lumit-render/src/cache.rs`, `lumit-eval/src/algo.rs` |
| Open decoders stay capped, and a preview decodes footage no larger than it's shown where it can | `lumit-render/src/decode.rs`, `lumit-core/src/shown_size.rs` |
| The UI thread never waits. A `#[frb(sync)]` call does no file work, rendering or long lock. Some older ones touch the disk, so don't copy them | `lumit-bridge/src/api` |
| Bridge calls and rebuilds per gesture don't grow with the project, and panels build only what's on screen | `flutter_ui/lib/panels` |
| Frame-sized memory goes through the governor, and preview resolution follows measured cost | `lumit-budget`, `lumit-bridge/src/preview_size.rs` |

- If a feature can't be built without giving one of these up, say so before changing it:
  which code, and why. Put the same in the pull request, with figures from before and
  after.
- Never raise a budget, a cap, a test's count or a baseline to get a pass without saying
  why in the pull request.
- The timing bench doesn't run on pull requests into `nightly`, and compares only some
  budgets when it does run. For a change to rendering, run `cargo run --release -p lumit-bench`
  on the base with `BENCH_OUT` set to a file, then on your branch with `BENCH_BASELINE`
  set to that file.
- For a change to a panel, `cargo build -p lumit_bridge`, then from `flutter_ui/` run
  `test/frb/rebuild_budget_test.dart` and `test/frb/bridge_call_budget_test.dart`.
  Without the library they skip, so check they ran.

## Flutter

- Flutter is a view. Rust decides, Flutter shows the answer and forwards calls. No bridge
  calls in a build or rebuild path.
- Every colour comes from `LumitTheme`. A hex literal, `Colors.*` or `Color.fromARGB`
  outside `flutter_ui/lib/theme/` fails CI.
- Two styles, Studio and Lantern. Check both.
- Use the shared components listed in `DESIGN.md`, not Material ones. If one is close,
  extend it rather than making a new one.
- Every user-facing string goes in `flutter_ui/lib/l10n/app_en.arb` with an `@key`
  description. A string the engine sends also needs `engine_labels.dart`. Never edit the
  other `app_*.arb` files, and don't list new keys in the pull request.
- Say less on screen. No taglines, helper text or secondary labels.
- Run single Flutter test files, never the whole suite.

## Tests and comments

- Only add a test when it's essential: it guards lost work, a crash or hang, wrong pixels,
  or a file that won't open. When behaviour changes, update the test that covers it. No
  tests for labels, layout, getters or small fixes.
- Don't add comments. `python scripts/comments.py check` fails any file with more comment
  lines than its baseline.

## The manual

docs.lumitlab.com covers every feature. A change that adds or alters something a user can
do, see or set updates its page in `web-docs/src/content/docs/` in the same pull request.
A new `use/` page also goes in the sidebar in `web-docs/astro.config.mjs`, or the site
won't build.

## Privacy

- Nothing personal or machine-specific in a committed file. The repo is public.
- Usage stats never carry anything that names a project, file, path or person.
- The websites load no fonts or scripts from Google Fonts or any other CDN.

## Before a pull request

- `.\scripts\check.ps1` runs CI's Rust checks. For Flutter, `flutter analyze` and the test
  files you touched. A red CI blocks everything else.
- Keep the diff to what the change needs. One concern per commit, and never mix
  formatting or renames with logic.
- A change to how the app looks shows before and after pictures.
