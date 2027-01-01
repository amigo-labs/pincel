# AGENTS.md — Pincel implementation guide

How to build Pincel. *What* to build is in `docs/specs/`. Specs and code comments refer to the section numbers here: keep them stable.

---

## 1. Project overview

Pincel is a pixel-art and image editor in one app: a pixel-art editor at the feature level of Aseprite, focused on game assets, and a paint.net-style image editor for photos, screenshots, mockups and artwork. It ships as a PWA and a native Tauri app sharing one Svelte UI and two Rust cores: `pincel-core` behind **Pixel mode** and `pincel-image-core` behind **Image mode**. The mode follows the document (`.aseprite` → Pixel; PNG / JPEG / WebP / BMP / GIF / TIFF → Image). The two cores stay separate on purpose (Decision Log 2026-09-06, "Two cores, one shell"); `pincel-effects` and a few smaller crates serve both.

The design specification is **`docs/specs/pincel.md`**, with the Decision Log in §15. The feature specs next to it say what each feature does and prove it with tests. Read the section and the feature spec a task touches before changing behavior.

---

## 2. Workflow

### 2.1 Spec-driven

A design decision that `docs/specs/pincel.md` does not cover goes there first, as a Decision Log entry. New features and behavior changes get a feature spec; triage and where knowledge goes: "Spec-driven workflow" below.

### 2.2 Before each commit

`cargo test -p <crate>` for the crates you changed, the e2e specs that cover the UI you changed, then the `fast` gates (§10). Every commit builds.

### 2.3 Test first where sensible

Codecs (`aseprite-writer`, the `aseprite_read` adapter), command / undo logic and `compose()` are test-first: write the fixture and the assertion, run it red, implement, run it green.

Tools, UI components and rendering adapters are test-after: ship the implementation, then add interaction tests.

### 2.4 Commits

One concept per commit. Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): description`, the scope being the crate or area (`pincel-core`, `aseprite-writer`, `pincel-wasm`, `ui`, `tauri`, `spec`, …):

```
feat(pincel-core): add Sprite struct with Layers and Frames
feat(aseprite-writer): implement Layer Chunk (0x2004) write
fix(ui): keep the Pencil stroke when the pointer leaves the canvas
docs(spec): Decision Log entry for the updater
```

The type drives releases (release-please, `docs/RELEASING.md`): `feat` and `fix` (and `perf`, `revert`) go into `CHANGELOG.md` and start a release; `docs`, `refactor`, `test`, `build`, `ci` and `chore` don't. A breaking change (`feat!:` or a `BREAKING CHANGE:` footer) bumps the major version — only on purpose.

If a commit message needs an "and" between two unrelated changes, split it.

---

## 3. Commits and pull requests

### 3.1 State lives in the repository

When you stop with work open: a feature spec's `## Evidence` (what is built), `## Open questions` (what blocks) and `## Decisions`, otherwise the commit message.

### 3.2 Size

A pull request is one reviewable change, about 400 changed lines not counting generated files and fixtures. Specs name sizes: **S** is up to 3 files and 150 lines, **M** up to 6 files and 400 lines, **L** is more than that or a new module or crate, **XL** a whole phase. An L spec is delivered in several pull requests; an XL feature is split into several specs.

### 3.3 Stopping points

Stop and ask before:

- a new dependency in `Cargo.toml` or `package.json`
- a new `unsafe` block
- disabling a test or marking it `#[ignore]`
- a design decision that is missing from the spec's Decision Log, or an architectural change across crate boundaries, performance work included
- new public API that the spec does not name (API its acceptance criteria need is fine; list it for review)
- a choice the spec leaves open that affects public API or what the user sees

Also stop when a failing test, or an external API that behaves differently from what the spec assumes, suggests that the spec is wrong.

---

## 4. Implementation order

New work comes as feature specs. Their order, dependencies, the backlog of gaps not yet written as specs and the open items that are not code (release secrets, checks on real hardware) are in `docs/specs/README.md`.

---

## 5. Crate conventions

### 5.1 `pincel-core`

- **No platform dependencies** (`tokio`, `wasm-bindgen`, `web-sys`, `tauri`) and **no file I/O**: codec functions take `Read` / `Write` trait objects. `std` is fine.
- **Errors:** `thiserror`, one enum per submodule (`DocumentError`, `CodecError`, `CommandError`, `RenderError`, …).
- **Public API:** re-exported from `lib.rs`; import from the crate root, not from a submodule path.
- **No tool layer in the core.** A tool is pointer handling in `ui/src/modes/pixel/` (`tools.ts`, `pointer.ts`) that ends in a core command (`src/command/`, one undo step each, 100 steps).

### 5.2 `aseprite-writer`

- **Independent.** No `pincel-core` dependency. Mirrors `aseprite-loader`'s data model so a user could go loader → writer without touching Pincel types.
- **License:** `MIT OR Apache-2.0` — match `aseprite-loader`. README must include the disclaimer about Aseprite trademark.
- **Format reference:** `https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md` — link in module docs.
- **Round-trip tests:** `tests/roundtrip.rs` builds an `AseFile` per feature variant in code, writes it, reads it back with `aseprite-loader` and asserts equality; add a case there for every new chunk or field. The `.aseprite` fixture files live in `crates/pincel-core/tests/fixtures/`.

### 5.3 `pincel-wasm` and `pincel-image-wasm`

- **Crate type:** `cdylib`. Built via `wasm-pack build --target web --release` (`pnpm wasm:build` in `ui/` builds both).
- **Public API:** `pincel-wasm` matches the npm-package surface in spec §17.5. Keep it small and stable. It is published to npm as `@amigo-labs/pincel-wasm` (`wasm-pack --scope amigo-labs`), which is the name `ui/` links and imports; the crate and its directory keep the bare name. `pincel-image-wasm` is handle-based with a JSON `CommandSpec` / `EffectSpec`; its TypeScript mirror under `ui/src/modes/image/core/generated/` is generated by `cargo test -p pincel-image-wasm export_command_spec` and committed (CI fails on drift).
- **Memory:** state owned in Rust. JS receives `Uint8ClampedArray` views, never owned copies, when possible.
- **Build output:** `pkg/` — gitignored, generated.
- **Image-mode core conventions** (`pincel-image-core`): same rules as §5.1 — no platform deps, no system-level file I/O, `thiserror` errors, `std`-only. Codec dependencies: `image`, plus `jxl-oxide` / `zune-jpegxl` (JPEG XL) and `zip` (OpenRaster).

### 5.4 `ui/`

- **Framework:** Svelte 5 with runes (`$state`, `$derived`, `$effect`).
- **Styling:** Tailwind 4 utility classes plus the shared amigo theme: controls use its `am-*` classes (`am-btn`, `am-input`, `am-menu`, `am-dialog`, …). `src/theme/` is generated by amigo-labs/website — never edit it; `app.css` maps the `pc-*` names onto it. No component library.
- **TypeScript strict mode.** No implicit `any`. No `// @ts-ignore` without an issue link.
- **State stores:** Svelte 5 runes in `.svelte.ts` files. Editor state lives with its mode — `src/modes/<mode>/stores/editor.svelte.ts`, one `$state` object per concern (document, view, tools, colors, dialogs, …); logic that mutates it sits in plain modules beside the editor component (`modes/pixel/{render,pointer,doc-ops,file-ops,…}.ts`, `modes/image/core/controller.ts`). State both editors share is a helper under `src/lib/` (e.g. `lib/idb/autosave-session.svelte.ts`, `lib/i18n`). Components keep markup, keyboard wiring and mount / unmount only.
- **WASM bridge:** all Pixel-mode calls go through the `src/lib/core/` adapter and all Image-mode calls through `src/modes/image/core/wasm.ts`; UI never imports `pincel-wasm` / `pincel-image-wasm` directly.
- **Strings:** every user-visible string goes through `t()` from `src/lib/i18n/` (spec §9.5); add the key to all six languages together (`en`, `de`, `es`, `fr`, `ja`, `pt-br`; history step names in `history-<lang>.ts`) — each is typed against `en.ts`, so a missing one fails `pnpm check`. Native menu and updater labels are in `src-tauri/src/menu_labels.rs`. Document content (layer / tag / slice names) is never translated.
- **One editor frame:** both editors render through `src/lib/components/layout/EditorFrame.svelte` (menus as data, tool groups, `Panel`-wrapped panels) and style with the `pc-*` theme tokens from `app.css` — no raw `neutral-*` colors, no emoji icons. Keys come from `src/lib/shell/shortcuts.ts`.
- **Two modes, one shell:** `src/App.svelte` owns the start screen, the New dialog, file → mode routing (`src/lib/fs` `sniffFormat`) and loads the editors — `src/modes/pixel/PixelEditor.svelte`, `src/modes/image/ImageEditor.svelte` — via dynamic `import()`. Each open document is a tab; with tabs of both modes open both editors are mounted and only one is `active` (`ui/AGENTS.md`). Editors talk to the shell only through `EditorProps` (`src/lib/shell/types.ts`). Shared layers (`src/lib/fs`, `src/lib/idb`, `src/lib/menu`, `src/lib/platform`) stay mode-agnostic.

### 5.5 `src-tauri/`

- **Tauri 2.** Don't introduce v1 patterns.
- **`pincel-core` is a direct cargo dependency.** No WASM round-trip for native FS.
- **Commands** are thin wrappers: deserialize args, call into core or the feature's module, serialize result. No business logic in command handlers.
- **Feature modules:** `mcp/` (live MCP endpoint on 127.0.0.1), `assistant/` (the AI chat's CLI processes), `comfyui/` (managed server, downloads, generation), `updater.rs`, `native_menu.rs` (macOS).

---

## 6. Code style

### 6.1 Rust

- `cargo fmt` with the default config; clippy clean with `-D warnings`. The edition is set in the workspace `Cargo.toml`.
- `unsafe` gets a `// SAFETY:` comment and is called out in the PR description.
- Doc comments (`///`) on every public item.
- Prefer `&[u8]` over `Vec<u8>` for arguments when ownership isn't needed.

### 6.2 TypeScript

- Strict mode, all flags on. No `any`: use `unknown` and narrow.
- `import type { … }` for type-only imports.
- `kebab-case.ts` for utilities, `PascalCase.svelte` for components.

### 6.3 Markdown / specs

- Headings in sentence case, code blocks with a language tag, tables for structured comparisons, a blank line around code blocks and tables.
- Code refers to a spec instead of repeating it: `// See docs/specs/pincel.md §3.2`.

### 6.4 Line endings

`.gitattributes` owns them: `* text=auto eol=lf`, LF in the index and in the working tree on every platform. It overrides `core.autocrlf` and `core.eol`, so never answer line-ending noise with a git config.

- Binary types are listed there explicitly. Add a new binary extension in the commit that first adds such a file: a mangled `.aseprite` fixture is a silently failing test, not a compile error.
- If `git status` reports many files as modified with equal insertions and deletions, the working tree has drifted. `git rm --cached -r . && git reset --hard` re-applies the attributes. It discards uncommitted work, so commit or stash first. `git checkout-index -a -f` does not help: it skips entries whose cached stat still matches.

---

## 7. Testing Requirements

### 7.1 Unit Tests

Inline `#[cfg(test)] mod tests { ... }` in the same file as the code under test. Name tests `<function>_<scenario>_<expected>`, e.g. `add_layer_with_existing_name_returns_err`.

### 7.2 Integration Tests

`tests/` directory at crate root. Use these for cross-module flows: load → modify → save round-trips, command/undo sequences across modules.

### 7.3 Property-Based Tests

`proptest` for codecs and pixel-level operations; so far only `pincel-image-core` uses it. When extending it to the Pixel side:

- For `aseprite-writer`: generate a random valid `AseFile`, write, read back via `aseprite-loader`, assert structural equality
- For `compose()`: assert idempotency of identity operations, associativity of layer ordering, etc.

### 7.4 UI Tests

Playwright (`@playwright/test`) under `ui/e2e/`, run against the built bundle via `vite preview` at the root (`ui/playwright.config.ts`). Shared helpers (start screen, New dialog, canvas drags) live in `ui/e2e/helpers.ts`. Each tool has a happy-path interaction test minimum; every UI block adds at least one spec. Tests may inspect the DOM and screenshots; app code still never reads canvas pixels (§9). Pitfalls: `ui/e2e/AGENTS.md`.

### 7.5 Test Performance

Tests run in CI on every push. Keep the Rust suite under 60 seconds. If a test is slow, make it faster instead of ignoring it: smaller input, or an `opt-level = 3` dev override for a number-crunching crate (root `Cargo.toml`, as for `pincel-trace` and `pincel-ocr`). Speed itself is measured by `cargo bench` and `pnpm perf` (`perf.yml`, nightly).

---

## 8. Branch & PR Conventions

- `main` is protected; all changes via PR
- Branch names: `feat/<short-desc>`, `fix/<short-desc>`, `chore/<short-desc>`, `spec/<short-desc>`
- PR title matches commit message convention: `type(scope): description`
- PR description includes:
  - Spec section reference (e.g., "Implements §5.2 Pencil Tool")
  - Test evidence (test names that cover the change)
  - Any open questions for review
- Before requesting review, the PR must be green in CI

---

## 9. Forbidden patterns

- **`unwrap()` in non-test code.** Use `?` or `.expect("documented invariant")`.
- **Reading pixel data from a `<canvas>` element.** Document state lives in Rust; the canvas is render-only (spec §17.1).
- **`localStorage` / `sessionStorage` in the UI.** Use IndexedDB for persistence.
- **New runtime dependencies without approval.** An entry in `Cargo.toml` `[dependencies]` or `package.json` needs a Decision Log entry or the user's yes.
- **`// @ts-ignore` / `#[allow(clippy::…)]` instead of a fix.** Where a suppression is correct, a comment says why, and the user adds it.
- **Disabling a test instead of fixing it.** If one must be disabled, the user decides, and the `#[ignore]` links an issue.
- **`aseprite-writer` and the Pincel app in the same commit.** The crate is published on its own.

---

## 10. Common Commands

Quick reference. All commands run from repo root unless noted.

### Rust workspace

```bash
cargo check                                  # all crates (pincel-tauri needs GTK/WebKit libs)
cargo check -p pincel-core                   # one crate
cargo test -p pincel-core
cargo fmt
cargo doc --workspace --no-deps --open

# `--workspace` clippy / test include pincel-tauri and its system libraries,
# absent from most dev containers. The gates below name the library crates.

# Image mode: the TypeScript mirror of pincel-image-wasm's CommandSpec /
# EffectSpec is generated by a test and committed; CI fails on drift.
cargo test -p pincel-image-wasm export_command_spec   # writes ui/src/modes/image/core/generated/
```

### UI

```bash
cd ui
pnpm wasm:build                              # build both wasm pkgs (pincel-wasm, pincel-image-wasm) — required before install
pnpm install
pnpm dev                                     # Vite dev server
pnpm build                                   # production bundle
pnpm check                                   # svelte-check (type-check)
pnpm lint
pnpm test:e2e                                # Playwright, needs `pnpm build` first (§7.4)
pnpm wasm:build:release                      # release wasm, for measurements and releases
pnpm perf && pnpm perf:check                 # performance scenarios against ui/e2e-perf/budgets.json
pnpm simd:check                              # SIMD wasm = scalar wasm (needs `pnpm wasm:build:scalar`)
```

UI unit tests (Vitest) are not set up yet. Locally Playwright uses the
preinstalled Chromium (`PLAYWRIGHT_BROWSERS_PATH`); CI runs
`pnpm exec playwright install --with-deps chromium`.

### Tauri

```bash
# From the repo root: the CLI does not find src-tauri/ from ui/, where the
# `pnpm tauri:*` scripts run (they need TAURI_APP_PATH=../src-tauri).
ui/node_modules/.bin/tauri dev               # native dev
ui/node_modules/.bin/tauri build             # release binary
```

### Gates

```bash
node .agents/skills/qa/scripts/gates.mjs fast   # before every commit: rustfmt, clippy on the library crates, pnpm lint and check
node .agents/skills/qa/scripts/gates.mjs full   # what CI runs, without the pincel-tauri job
cargo test -p pincel-tauri                      # that job; needs the GTK / WebKit libraries
```

---

## 11. Definition of done

- [ ] The change is minimal and matches the spec; the spec is updated where the design shifted
- [ ] New behavior has at least one test, new public API has doc comments
- [ ] The gates are green (§10) and no forbidden pattern was introduced (§9)
- [ ] UI changes were looked at in the running app; the PR description has a screenshot or recording
- [ ] Feature specs: the `/spec-check` verdict is `READY`, the spec is `status: implemented` and `docs/specs/README.md` lists it under "Done"

---

## 12. When to stop and ask

See §3.3. Style, local refactors, extra tests, documentation and renames within one module need no question.

---

## 13. Skills

Skills live in `.agents/skills/` and are mirrored to `.claude/skills/`. All of them are vendored from [amigo-labs/skills](https://github.com/amigo-labs/skills) (`.agents/skills.json`): besides the spec workflow and `qa` these are `ui-polish` (screenshot-scored UI improvement loop) and `improve <target> [idea]` (measure, change once, blind old / new comparison). Claude Code hooks (`.claude/settings.json`) list the open specs at the start, refuse new suppressions and run the `stop` and `fast` gates.

---

## Spec workflow profile

The project facts the shared spec skills (`spec`, `spec-build`, `spec-check`, `spec-extract`, `spec-fix`, `qa`) look up by these keys.

- **Design spec** — `docs/specs/pincel.md` (architecture, data model, Decision Log §15, competitive landscape §18); also `canvas.md`, `cli.md`, `lessons.md`, `mcp.md`. Index: `docs/specs/README.md`.
- **Decisions** — a Decision Log entry in `docs/specs/pincel.md` §15 (§2.1).
- **Code map** — §14 lists the crates, `ui/` and `src-tauri/`; their rules are §5. Pixel mode is `pincel-core` → `pincel-wasm` → `ui/src/lib/core/` → `ui/src/modes/pixel/`, Image mode `pincel-image-core` → `pincel-image-wasm` → `ui/src/modes/image/core/` → `ui/src/modes/image/`. Undo of each mode is part of its core; shortcuts are in `ui/src/lib/shell/shortcuts.ts`, strings in `ui/src/lib/i18n/`.
- **Spec questions** — Mode: Pixel, Image, both or shell? Does the document model or a file format change (`.aseprite`, `.ora`, …)? UI: which menu, tool, panel or dialog, which keyboard shortcut (`ui/src/lib/shell/shortcuts.ts`), what undo behavior? Front matter: `mode: {Pixel | Image | both | shell}`.
- **AC subject** — "The editor …".
- **Performance AC example** — "Image compose of a 1024×1024 document with 4 layers takes under 16 ms in the benchmark".
- **Tests** — §7: inline `#[cfg(test)]` unit tests named `<function>_<scenario>_<expected>`, `tests/` integration tests for cross-module flows, round-trip and `proptest` tests for codecs, Playwright specs under `ui/e2e/` (helpers in `ui/e2e/helpers.ts`) for UI behavior. Red run: `cargo test -p <crate> <test_name>`; e2e: `pnpm build`, then `pnpm exec playwright test <file>` in `ui/` (after `pnpm wasm:build` if Rust changed). UI ACs never require reading canvas pixels from app code (§9); e2e tests may compare element screenshots (§7.4). Manual only for what cannot be automated, e.g. purely visual design or the feel of a pen on a tablet.
- **CI-only checks** — the `pincel-tauri` CI job (needs the GTK / WebKit libraries, §10); everything else runs in the full gates.
- **Build check** — `cargo check -p <crate>` for the crates the spec touches; `pnpm check` for the UI.
- **Conventions** — §5 (no platform dependencies in the cores, UI reaches the cores only through the wasm adapters, every user-visible string through `t()` in all six languages, §5.4), §6 (doc comments on every public item), §9 forbidden patterns, §11 definition of done.
- **Stopping points** — §3.3: a new dependency in `Cargo.toml` / `package.json`, a new `unsafe` block, a test that would have to be disabled, an architectural decision missing from the Decision Log, an AC that turns out wrong. New public API the ACs require is fine: list it for review.
- **Sizing** — §3.2: a spec is one or a few reviewable pull requests of about 400 changed lines each; anything larger is split into several specs.
- **Commits** — §2.4: one concept per commit, scopes `pincel-core`, `aseprite-writer`, `pincel-wasm`, `pincel-image-core`, `ui`, `tauri`, `spec`, …; a block touching `pincel-core`, `pincel-wasm` and `ui` is a series of commits, one per scope; `aseprite-writer` never shares a commit with app changes (§9). Example: `feat(pincel-core): add grid to Sprite (AC-02, AC-03)`.
- **Improve** — for `/improve`. Serve the UI: `cd ui && pnpm build && pnpm preview --port <p>` (a free port, see `ui/e2e/AGENTS.md`), URL `http://localhost:<p>/`; the Playwright package is `ui/` (`sweep.mjs --pkg ui`). Project check: `node scripts/ui-lint.mjs <base>` (raw colours in `.svelte`, en/de key parity). Covering e2e specs: `grep -l` the target's accessible names in `ui/e2e/`; stress setups for `sweep.mjs` live in the run's scratch folder and seed state the way `ui/e2e/helpers.ts` does (IndexedDB recents, German locale, open cards). Builder constraints: only `pc-*` tokens and `app.css` classes, the `Icon` component; keep every prop, binding, id, `data-tour` anchor and accessible name e2e uses; no localStorage (§9); every string through `t()` in all six languages (§5.4). Worktrees need their own `CARGO_TARGET_DIR` and `PINCEL_E2E_PORT` (Gotchas, `ui/e2e/AGENTS.md`).
- **Branches** — `main` is protected (§8); feature branch `feat/<spec-name>`.

<!-- amigo-skills:begin spec-workflow -->
<!-- Managed by .agents/sync.mjs from amigo-labs/skills (agents-md/). Edit it there, not here. -->

## Spec-driven workflow

A feature starts as a feature spec `docs/specs/<name>.md` with testable acceptance criteria, is implemented with tests, and is then accepted independently. The skills for this read the **spec workflow profile** of this file for everything specific to this repository.

The skills are in `.agents/skills/`, mirrored to `.claude/skills/` for Claude Code. The shared ones and this section are vendored from [amigo-labs/skills](https://github.com/amigo-labs/skills): change them there and run `node .agents/sync.mjs`, not here. An agent that cannot invoke skills by name reads `.agents/skills/<name>/SKILL.md`; one without a session-start hook lists the open specs with `node .agents/skills/qa/scripts/open-specs.mjs`.

| Kind of spec | Status | Owns |
| ---- | ------ | ---- |
| Design spec (named in the profile) | `status: draft`, no acceptance criteria | Architecture, data model, the decisions |
| Feature spec `docs/specs/<name>.md` | `status: todo` / `implemented`, `## Acceptance criteria` | One feature: what it does, how we prove it |

A feature spec builds on the design spec and never contradicts it. An architectural decision it needs (crate or package boundary, file format, new dependency, public API shape) is recorded where the profile's **Decisions** says, in the same commit as the spec. The spec index (**Spec index**, default `docs/specs/README.md`) holds order, dependencies, done and the backlog.

### Triage

| Input | Approach |
| ----- | -------- |
| New feature or changed behavior | `spec` before any code. If the user says "just do it", implement directly. |
| Request touches an existing feature spec | `spec` in revision mode, never a second spec |
| Unclear whether small change or feature | One question: "Capture as spec" / "Implement directly" |
| Bug fix | `spec-fix`: regression test that is red before the fix; revise the spec if specified behavior changes |
| Refactoring, tooling, docs, questions | Directly, no spec |
| "Carry on", "build X", "implement the spec" | `spec-build <name>` |
| "Is X done?", acceptance after manual implementation | `spec-check <name>`; only it sets `status: implemented` |
| Document existing behavior | `spec-extract <area>` |

### Keeping knowledge

Project knowledge goes into the repository, not into an agent's private memory, which stays on one machine:

- **Pitfalls** that neither code nor git history shows → `## Gotchas` in this file, or in an `AGENTS.md` in the folder they are about (with a `CLAUDE.md` containing `@AGENTS.md` next to it), which agents load only when they work there.
- **Architecture decisions** → where the profile's **Decisions** says; feature-local ones with their reason → `## Decisions` of the feature spec.
- **Progress of a feature** → `## Evidence` of the feature spec; there is no separate status file.

### Quality gates

`.agents/gates.json` lists the commands: `stop` (seconds, after a turn that changed code), `fast` (before every commit) and `full` (mirrors CI). Claude Code hooks run the first two; other agents run `node .agents/skills/qa/scripts/gates.mjs fast` before committing.

- Finish a coding task with the `qa` skill (`full`) and report its result.
- Fix the cause of a red gate. No new suppressions (`suppressions` in `.agents/gates.json`) and no weakened, skipped or ignored tests, because either hides the defect from every later run; a justified suppression is added by the user.
- `.agents/gates.json`, `.agents/skills/qa/scripts/`, `.claude/settings.json` and `.claude/hooks/` change only on the user's explicit request; so do `STOP_GATE=off` and `COMMIT_GATE=off`, which switch the hooks off.

<!-- amigo-skills:end spec-workflow -->

---

## 14. Where things live

```
docs/specs/pincel.md          The design spec — architecture, data model, Decision Log (§15)
docs/specs/<name>.md          Feature specs with acceptance criteria (/spec), next to the design specs
.agents/gates.json            Gate commands: stop (Stop hook), fast (before a commit), full (/qa, mirrors CI)
docs/RELEASING.md             Releases: release-please, signing, web deploy, npm

crates/pincel-core/           Pixel-mode core: pure logic, no I/O, no platform
crates/pincel-image-core/     Image-mode core (from amigo-fineliner): layers, brushes, codecs
crates/pincel-effects/        Stateless effects + adjustments, shared by both cores
crates/pincel-trace/          Raster → SVG tracing (Potrace port of Vectorizer, pixel-exact mode), shared by both modes
crates/pincel-ocr/            Text recognition: Rust port of Tesseract's LSTM line recognizer + tessdata_fast models (Apache-2.0)
crates/pincel-palette/        Palette file codecs (.gpl, .hex, .pal, PNG strip), shared by both modes
crates/aseprite-writer/       Standalone, publishable, MIT/Apache
crates/pincel-wasm/           wasm-bindgen layer for pincel-core, cdylib
crates/pincel-image-wasm/     wasm-bindgen layer for pincel-image-core, cdylib
crates/pincel-agent/          Agent (MCP) tools over pincel-core, platform-free, no I/O
crates/pincel-mcp/            `pincel-mcp` binary: MCP over stdio + workspace sandbox

ui/                           Svelte 5 + Vite frontend (PWA + Tauri)
ui/src/App.svelte             Two-mode shell: start screen, New dialog, mode routing
ui/src/lib/shell/             Shell contract (EditorProps), session store, start screen, New dialog
ui/src/modes/pixel/           PixelEditor.svelte (markup, keys, menus) + its modules (render, view-ops, pointer, doc-ops, image-ops, text-tool, file-ops)
ui/src/modes/pixel/stores/    Pixel-mode editor state (one $state object per concern)
ui/src/modes/image/           ImageEditor.svelte + its stores / controller / components
ui/src/lib/core/              WASM adapter (Pixel mode)
ui/src/modes/image/core/      WASM adapter (Image mode) + generated ts-rs types
ui/src/lib/render/            WebGPU + Canvas2D adapters
ui/src/lib/components/        Components both editors / the shell share (effect + recovery dialogs, ColorPair)
ui/src/lib/components/layout/ Shared responsive editor frame: EditorFrame, MenuBar, ToolRail, Panel, ZoomControl
ui/src/lib/components/layers/ The layers panel both modes render (rows mapped by each mode)
ui/src/lib/i18n/              UI strings: en.ts (keys), five languages typed against it, t(), locale switch
ui/src/lib/shell/shortcuts.ts The one keyboard map both modes use (spec §9.4)
ui/src/theme/                 Shared amigo theme, generated by amigo-labs/website — never edit it
ui/e2e/                       Playwright specs (§7.4)
ui/e2e-perf/, ui/e2e-simd/    Performance scenarios with budgets; SIMD vs. scalar wasm check
ui/src/lib/fs/                File open/save (FSA / download / Tauri)
ui/src/lib/idb/               IndexedDB: prefs, recents, autosave
ui/src/lib/agent/             Live MCP tool calls: routing to tabs, dialogs, fonts
ui/src/lib/assistant/         The AI chat panel
ui/src/lib/comfyui/           Image generation: setup, models, jobs
ui/src/lib/effects/           Effect catalog and menus both modes share
ui/src/lib/jobs/              Background jobs in the wasm worker
ui/src/lib/platform/          Host detection (isTauri)

src-tauri/                    Native shell: main.rs (commands, menus), mcp/, assistant/, comfyui/, updater.rs, native_menu.rs, open_files.rs, fonts.rs
```

---

## Gotchas

Pitfalls that code and git history don't show; `/spec-build` adds to them. Those about one area are next to it: [`ui/e2e/AGENTS.md`](ui/e2e/AGENTS.md) (Playwright specs), [`ui/AGENTS.md`](ui/AGENTS.md), [`src-tauri/AGENTS.md`](src-tauri/AGENTS.md), [`crates/AGENTS.md`](crates/AGENTS.md). Read the one for the area you change, and add new entries there; only what concerns several areas belongs here.

- **Stale wasm package breaks `pnpm check`.** `ui/` links `crates/*/pkg` (gitignored build output). After Rust changes to a wasm crate — or pulling someone else's — svelte-check reports missing exports (e.g. "has no exported member 'paste_layer'") although the Rust source has them. Fix: `pnpm wasm:build` in `ui/`, not a code change.
- **CI's clippy can be newer than the container's.** CI installs the current stable toolchain; a container on an older one passes `-D warnings` and then CI fails on a lint the local clippy doesn't know (Rust 1.99's `chunks_exact_to_as_chunks` on `chunks_exact(4)`). Check with CI's version before pushing Rust: `rustup toolchain install <version> --profile minimal -c clippy`, then `cargo +<version> clippy …`.
- **wasm and native disagree in the last bit of float math.** `f32::exp`, `sin`, `cos`, `tan`, `powf`, `ln`, `hypot`, `atan2` run Rust's own `libm` port on wasm32 but the OS math library natively (Windows UCRT, glibc, Apple libm); on Windows up to a quarter of the results differ by one ulp, and compose's sRGB tables differ in 74 of 512 entries. Code that must give the same bytes in the browser and in a native build (`pincel-mcp`) cannot rely on std's float functions: `pincel-effects` and `pincel-image-core` call `libm`, and their `clippy.toml` disallows std's (Decision Log 2026-11-11).
- **A shared cargo target dir runs the wrong crate.** Worktrees (or copies) of this repo built with one `CARGO_TARGET_DIR` share the artifact names of `pincel-core` & co., and cargo does not rebuild a same-named crate from another path: `cargo test` in checkout B silently runs checkout A's test binary. Give every checkout its own target dir, and check the test names in the log.
- **Worktrees share one stash list.** `git stash` in a worktree writes to the repository's single stash stack, so `stash@{0}` may be another worktree's work. Pop or drop only an entry whose message names your branch.
