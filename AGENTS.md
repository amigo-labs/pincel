# AGENTS.md — Pincel Implementation Guide

This file is the operational contract between Claude Code and the Pincel codebase. It exists to keep work efficient, predictable, and **scoped small enough that no single session runs into context limits or timeouts**.

Read this entire file before starting any task. Re-read Section 3 ("Session Management") at the start of every session.

---

## 1. Project Overview

Pincel is a pixel-art and image editor in one app: a pixel-art editor at the feature level of Aseprite, focused on game asset creation, and — since M16 — a paint.net-style image editor for photos, screenshots, mockups and artwork. It ships as a PWA and a native Tauri app sharing one Svelte UI and two Rust cores: `pincel-core` behind **Pixel mode** and `pincel-image-core` (the former sister project `amigo-fineliner`) behind **Image mode**. The mode follows the document (`.aseprite` → Pixel; PNG / JPEG / WebP / BMP / GIF / TIFF → Image). The two cores stay separate on purpose — see the spec's Decision Log, 2026-09-06 "Two cores, one shell". `crates/pincel-effects` serves both.

The full design specification lives in **`docs/specs/pincel.md`**. That document is the source of truth for *what* to build. This file is the source of truth for *how* to build it.

**Always read the relevant section of `docs/specs/pincel.md` before starting an implementation task.** The spec is sectioned and indexed; load only what's needed.

---

## 2. Workflow Philosophy

### 2.1 Spec-Driven

Every implementation task traces back to a specific section of `docs/specs/pincel.md`. If a task implies a design decision not in the spec, **stop and update the spec first** with a Decision Log entry. Do not improvise architecture.

New features and behavior changes additionally get a **feature spec** `docs/specs/<name>.md` with testable acceptance criteria, written with `/spec`, built with `/spec-build`, accepted with `/spec-check`. Triage, the two kinds of spec and where knowledge goes: "Spec-driven workflow" below; the project facts the skills use: "Spec workflow profile". Bug fixes, refactorings, tooling and docs need no feature spec.

### 2.2 Compiler-as-Gatekeeper

For Rust work, the compiler is the primary verification tool. The loop is:

1. State the change in plain English (one sentence)
2. Make the smallest code change that could possibly satisfy it
3. `cargo check -p <crate>` — must pass
4. `cargo test -p <crate>` — must pass for changed module
5. `cargo clippy -p <crate> -- -D warnings` — must pass
6. Commit

If step 3 fails, **fix it immediately** before moving on. Never accumulate compiler errors. Never proceed with a "I'll fix that later" attitude.

### 2.3 Test-First Where Sensible

Codecs (`aseprite-writer`, `aseprite-read` adapter), command/undo logic, and `compose()` are test-first: write the test fixture and assertion, run it red, implement, run it green.

Tools, UI components, and rendering adapters are test-after: ship the implementation, then add interaction tests. UI testing is expensive; don't over-invest before the design is stable.

### 2.4 Micro-commits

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

## 3. Session Management

**This is the most important section.** The codebase is large enough that a careless session can run out of context mid-task and leave the repo in a broken state. Follow these rules to avoid that.

### 3.1 Pre-Flight Checklist

Before writing any code in a new session, run through this checklist:

```
[ ] git status is clean (or I have a plan for the dirty state)
[ ] cargo check passes from a clean checkout
[ ] I have read the relevant docs/specs/pincel.md section
[ ] I can state the task in one sentence
[ ] I can estimate complexity: T-shirt size XS / S / M / L
[ ] If L: STOP. Split into smaller tasks. Do not start.
```

If any line is unchecked, address it before writing code.

### 3.2 Task Sizing

| Size | Definition | Action |
| ------ | ------------ | -------- |
| **XS** | 1 file changed, ≤30 lines | Do it inline, no ceremony |
| **S** | 1–3 files changed, ≤150 lines | Single session, single commit |
| **M** | 3–6 files, ≤400 lines, multiple commits | Single session, plan commits up front |
| **L** | 6+ files, or new module / new crate | **Split into M tasks** before starting |
| **XL** | New phase milestone | **Split into L tasks**, write a sub-spec |

A session should produce one M task or two-to-three S tasks. Never a single L task.

### 3.3 Stopping Points

Stop and yield to human review at any of these triggers:

- A new public API surface is added (functions/types in `lib.rs` or `mod.rs` exports)
- A new dependency is added to `Cargo.toml` or `package.json`
- The spec needs a Decision Log entry
- Three consecutive `cargo check` failures with the same root cause
- A test would have to be disabled or `#[ignore]`d
- Any `unsafe` block is added
- The session has produced ~400 lines of changes and a coherent stopping point exists

When stopping, the state lives in the repository, not in a status file:

- Feature work: the spec's `## Evidence` (what is built), `## Open questions` (what blocks) and `## Decisions`
- Anything else: the commit message says what was completed and what comes next

### 3.4 Resume Protocol

When starting a session that continues prior work:

1. `git log --oneline -10` to see recent commits
2. Read the open feature specs the SessionStart hook lists (order: `docs/specs/README.md`)
3. Read the last commit message and diff
4. Run `cargo check && cargo test` — must be green before proceeding
5. State the next task explicitly
6. Run the Pre-Flight Checklist (§3.1)

If `cargo check` is red on a fresh checkout, **fix the build first**. Do not work on top of a broken state.

### 3.5 Context Discipline

When working in this repo:

- **Read minimally.** Don't load entire files when one function will do. Use `grep` / `rg` for navigation.
- **Don't re-read what you've just written.** Trust your own output for the duration of one session.
- **Drop irrelevant files from context.** If you opened `pincel-core/src/document.rs` to check a type and you're now in `aseprite-writer`, you don't need that file anymore.
- **Don't echo specs back.** When implementing a section, don't paraphrase the spec into the code as comments. Reference it: `// See docs/specs/pincel.md §3.2`.

---

## 4. Implementation Order

Milestones M1–M16 are done; their history is in git and in the Decision Log (`docs/specs/pincel.md` §15).

New work comes as feature specs (`docs/specs/<name>.md`, "Spec-driven workflow" below). Their order, dependencies and the backlog of gaps not yet written as specs live in `docs/specs/README.md`. Open items that are not code — release secrets, checks on real hardware — are listed there too.

A spec is at most size L (§3.2); an XL feature is split into several specs before work starts.

---

## 5. Crate Conventions

### 5.1 `pincel-core`

- **No platform dependencies.** No `tokio`, no `wasm-bindgen`, no `web-sys`, no `tauri`. Pure logic.
- **No file I/O.** Codec functions take `Read` / `Write` trait objects.
- **`std`-only is acceptable.** Don't waste time on `no_std` unless explicitly requested.
- **Errors:** `thiserror` for crate-level error types. One enum per submodule (`DocumentError`, `CodecError`, `CommandError`, `RenderError`, …).
- **Public API:** re-exported from `lib.rs`; import from the crate root, not from a submodule path.
- **Modules per concept:**

  ```
  src/
    lib.rs              re-exports
    document/           Sprite, Layer, Frame, Cel, Palette, Tileset, …
    command/            Command trait, command bus, undo stack (100 steps)
    codec/              .aseprite read / write, PNG, palettes, sprite sheets, animations
    render/             compose(), blend modes, onion skin, indexed→rgba
    selection.rs        selection masks
    clipboard.rs        copy / cut / paste
    generate.rs         generated images into cels
    geometry.rs         Rect, Point, basic geometry helpers
  ```

- **No tool layer in the core.** A tool is pointer handling in `ui/src/modes/pixel/` (`tools.ts`, `pointer.ts`) that ends in a core command.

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
- **Two modes, one shell:** `src/App.svelte` owns the start screen, the New dialog, file → mode routing (`src/lib/fs` `sniffFormat`) and loads the editors — `src/modes/pixel/PixelEditor.svelte`, `src/modes/image/ImageEditor.svelte` — via dynamic `import()`. Each open document is a tab; with tabs of both modes open both editors are mounted and only one is `active` (Gotchas). Editors talk to the shell only through `EditorProps` (`src/lib/shell/types.ts`). Shared layers (`src/lib/fs`, `src/lib/idb`, `src/lib/menu`, `src/lib/platform`) stay mode-agnostic.

### 5.5 `src-tauri/`

- **Tauri 2.** Don't introduce v1 patterns.
- **`pincel-core` is a direct cargo dependency.** No WASM round-trip for native FS.
- **Commands** are thin wrappers: deserialize args, call into core or the feature's module, serialize result. No business logic in command handlers.
- **Feature modules:** `mcp/` (live MCP endpoint on 127.0.0.1), `assistant/` (the AI chat's CLI processes), `comfyui/` (managed server, downloads, generation), `updater.rs`, `native_menu.rs` (macOS).

---

## 6. Code Style

### 6.1 Rust

- Edition: latest stable in workspace `Cargo.toml`
- Formatter: `cargo fmt` with default config
- Linter: `cargo clippy -- -D warnings` — must be clean
- No `unwrap()` outside tests. Use `?` or `.expect("documented invariant")`.
- No `unsafe` without a `// SAFETY:` comment justifying it. PR must call out new `unsafe` in description.
- Prefer `&[u8]` over `Vec<u8>` for function args when ownership isn't needed.
- Doc comments on every public item. `///` not `//`.

### 6.2 TypeScript

- Strict mode, all flags on
- ESLint config matches the amigo-labs convention (see existing repos)
- No `any`. Use `unknown` and narrow.
- Imports: `import type { … }` for type-only imports
- File naming: `kebab-case.ts` for utilities, `PascalCase.svelte` for components

### 6.3 Markdown / Specs

- Headings sentence case
- Code blocks always have a language tag
- Tables for any structured comparison
- One blank line above and below code blocks and tables

### 6.4 Line endings

`.gitattributes` at repo root owns line endings. `* text=auto eol=lf` means:

- **LF in the index and LF in the working tree, on every platform.** Not "LF in
  the repo, CRLF on Windows" — both sides match byte-for-byte, so a checkout can
  never produce a whitespace-only diff.
- **`core.autocrlf` and `core.eol` are irrelevant here.** Don't set them, don't
  ask contributors to set them, and never resolve line-ending noise by changing a
  git config: attributes override both, and a config change only fixes the one
  machine it ran on. (The Windows Git installer writes `core.autocrlf=true` into
  the *system* config, which is exactly the kind of invisible per-machine state
  this file removes.)
- **Binary types are listed explicitly** in `.gitattributes` (`binary` =
  `-text -diff`). Add a new binary extension to that list in the same commit
  that first adds such a file — `.aseprite` fixtures above all: content
  detection is a heuristic, and a line-ending-mangled fixture is a silently
  failing test, not a compile error.

If `git status` ever reports a batch of files as modified with equal insertion
and deletion counts and no visible content change, the working tree has drifted
from the attributes. Re-apply them:

```bash
git rm --cached -r . && git reset --hard
```

That empties the index so every entry counts as new, then rewrites the working
tree through the attribute filters. It discards uncommitted work — commit or
stash first. `git checkout-index -a -f` does *not* do the job: it skips entries
whose cached stat still matches, which is every entry in exactly this situation.

---

## 7. Testing Requirements

### 7.1 Unit Tests

Inline `#[cfg(test)] mod tests { ... }` in the same file as the code under test. Name tests `<function>_<scenario>_<expected>`:

```rust
#[test]
fn add_layer_at_top_increases_layer_count() { … }

#[test]
fn add_layer_with_existing_name_returns_err() { … }
```

### 7.2 Integration Tests

`tests/` directory at crate root. Use these for cross-module flows: load → modify → save round-trips, command/undo sequences across modules.

### 7.3 Property-Based Tests

`proptest` for codecs and pixel-level operations; so far only `pincel-image-core` uses it. When extending it to the Pixel side:

- For `aseprite-writer`: generate a random valid `AseFile`, write, read back via `aseprite-loader`, assert structural equality
- For `compose()`: assert idempotency of identity operations, associativity of layer ordering, etc.

### 7.4 UI Tests

Playwright (`@playwright/test`, set up 2026-10-11) under `ui/e2e/`, run against the built bundle via `vite preview` at the root (`ui/playwright.config.ts`). Shared helpers (start screen, New dialog, canvas drags) live in `ui/e2e/helpers.ts`. Each tool has a happy-path interaction test minimum; every UI block adds at least one spec. Tests may inspect the DOM and screenshots; app code still never reads canvas pixels (§9).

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

## 9. Forbidden Patterns

These produce immediate revert. No exceptions.

- **`unwrap()` in non-test code.** Always `?` or documented `expect`.
- **Reading pixel data from a `<canvas>` element.** Document state lives in Rust; canvas is render-only. See spec §17.1.
- **`localStorage` / `sessionStorage` in the UI.** Use IndexedDB for persistence.
- **New runtime dependencies without explicit approval.** A new entry in `Cargo.toml` `[dependencies]` or `package.json` requires either a Decision Log entry or stop-and-ask.
- **`// @ts-ignore` / `#[allow(clippy::…)]` blanket suppressions.** Fix the underlying issue or document why the suppression is correct in a comment.
- **Disabling a test instead of fixing it.** If a test must be disabled, file an issue and link it from the `#[ignore]` attribute.
- **Touching `aseprite-writer` and the Pincel app in the same commit.** Separate concerns, separate commits.

---

## 10. Common Commands

Quick reference. All commands run from repo root unless noted.

### Rust workspace

```bash
cargo check                                  # all crates (pincel-tauri needs GTK/WebKit libs)
cargo check -p pincel-core                   # one crate
cargo test -p pincel-core
cargo clippy -p pincel-core -p pincel-effects -p pincel-trace -p pincel-ocr -p pincel-palette -p aseprite-writer -p pincel-wasm -p pincel-image-core -p pincel-image-wasm -p pincel-agent -p pincel-mcp --all-targets -- -D warnings
cargo fmt
cargo doc --workspace --no-deps --open

# `--workspace` clippy/test include pincel-tauri, which needs the GTK /
# WebKit system libraries — absent from most dev containers. CI checks
# pincel-tauri in a dedicated job; scope local clippy/test to the
# eleven library crates as above.

# Image mode: the TypeScript mirror of pincel-image-wasm's CommandSpec /
# EffectSpec is generated by a test and committed; CI fails on drift.
cargo test -p pincel-image-wasm export_command_spec   # writes ui/src/modes/image/core/generated/
```

### WASM

```bash
cd crates/pincel-wasm
wasm-pack build --target web --release       # produces pkg/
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
cd ui
pnpm tauri:dev                               # native dev
pnpm tauri:build                             # release binary
```

### Full pre-commit gate

```bash
cargo fmt && cargo clippy -p pincel-core -p pincel-effects -p pincel-trace -p pincel-ocr -p pincel-palette -p aseprite-writer -p pincel-wasm -p pincel-image-core -p pincel-image-wasm -p pincel-agent -p pincel-mcp --all-targets -- -D warnings && cargo test -p pincel-core -p pincel-effects -p pincel-trace -p pincel-ocr -p pincel-palette -p aseprite-writer -p pincel-wasm -p pincel-image-core -p pincel-image-wasm -p pincel-agent -p pincel-mcp && cd ui && pnpm lint && pnpm check && pnpm build && pnpm test:e2e
```

If any step fails, do not commit.

---

## 11. Definition of Done

A task is done when **all** of the following hold:

- [ ] Code change is minimal and matches the spec
- [ ] `cargo check` and `cargo test` pass for the affected crate(s)
- [ ] `cargo clippy -- -D warnings` is clean
- [ ] New public API has doc comments
- [ ] New behavior has at least one test
- [ ] Spec references are updated if the design shifted
- [ ] Commit message follows the convention
- [ ] No forbidden patterns introduced (§9)

For UI tasks add:

- [ ] `pnpm lint` clean
- [ ] `pnpm build` succeeds
- [ ] Visually verified in dev server
- [ ] Demo recorded or screenshotted in PR description

For feature-spec work add:

- [ ] `/spec-check` verdict is `READY` and the spec is `status: implemented`
- [ ] `docs/specs/README.md` lists the spec under "Done"

---

## 12. When to Stop and Ask

Some situations warrant stopping the session and asking for human input. **It is always better to stop than to guess.**

Stop and ask when:

- The spec is silent or ambiguous on a question that affects the public API
- Two reasonable implementations exist and the choice is not local
- A new dependency is needed
- The task as written would take more than one session
- A test is failing for a reason that suggests the spec is wrong
- An external API behavior contradicts the spec assumption
- Performance work requires architectural changes (cross-crate boundaries)

Do not stop for:

- Style choices that don't affect API
- Local refactors that improve clarity
- Adding tests beyond the requirement
- Documentation improvements
- Renames within a single module

---

## 13. Skills Directory

Skills live in `.agents/skills/` — read by Codex, Gemini CLI, Copilot, Cursor and other agents — and are mirrored to `.claude/skills/` for Claude Code. The spec workflow, `qa`, `ui-polish` and `improve` are vendored from [amigo-labs/skills](https://github.com/amigo-labs/skills) (`.agents/skills.json`, `node .agents/sync.mjs`); the workflow rules are the managed block "Spec-driven workflow" below, the project facts they rely on the "Spec workflow profile". When a skill exists for a task type, follow it.

| Skill | Purpose |
| ------- | --------- |
| `/ui-polish` | Screenshot-scored UI improvement loop (Playwright) |
| `/improve <target> [idea]` | Measure → change once → compare once: scripted defect list, one builder, a blind old/new comparison in both orders |

Gate commands: `.agents/gates.json`. Hooks (`.claude/settings.json`, Claude Code only): SessionStart lists open feature specs, a guard refuses new suppressions (§9), the Stop hook runs the quick `stop` gates (rustfmt, clippy on the changed crates) after a turn that changed code, and the commit gate runs the `fast` gates before `git commit`.

---

## Spec workflow profile

The project facts the shared spec skills (`spec`, `spec-build`, `spec-check`, `spec-extract`, `spec-fix`, `qa`) look up by these keys.

- **Design spec** — `docs/specs/pincel.md` (architecture, data model, Decision Log §15, competitive landscape §18); also `canvas.md`, `cli.md`, `lessons.md`, `mcp.md`. Index: `docs/specs/README.md`.
- **Decisions** — a Decision Log entry in `docs/specs/pincel.md` §15 (§2.1).
- **Code map** — Pixel mode: `pincel-core` (document model, commands and their undo, codecs under `codec/`), `aseprite-writer`, `pincel-wasm` and the adapter `ui/src/lib/core/`; Image mode: `pincel-image-core`, `pincel-image-wasm` and `ui/src/modes/image/core/`; shared: `pincel-effects`, `pincel-trace`, `pincel-ocr`, `pincel-palette` (palette file codecs); agents: `pincel-agent`, `pincel-mcp`; UI: `ui/src/modes/<mode>/` (components, stores, menus), shared `ui/src/lib/` (shell, shortcuts, i18n keys); native shell `src-tauri/` (live MCP endpoint, assistant, ComfyUI, updater). Layout in §14.
- **Spec questions** — Mode: Pixel, Image, both or shell? Does the document model or a file format change (`.aseprite`, `.ora`, …)? UI: which menu, tool, panel or dialog, which keyboard shortcut (`ui/src/lib/shell/shortcuts.ts`), what undo behavior? Front matter: `mode: {Pixel | Image | both | shell}`.
- **AC subject** — "The editor …".
- **Performance AC example** — "Image compose of a 1024×1024 document with 4 layers takes under 16 ms in the benchmark".
- **Tests** — §7: inline `#[cfg(test)]` unit tests named `<function>_<scenario>_<expected>`, `tests/` integration tests for cross-module flows, round-trip and `proptest` tests for codecs, Playwright specs under `ui/e2e/` (helpers in `ui/e2e/helpers.ts`) for UI behavior. Red run: `cargo test -p <crate> <test_name>`; e2e: `pnpm build`, then `pnpm exec playwright test <file>` in `ui/` (after `pnpm wasm:build` if Rust changed). UI ACs never require reading canvas pixels from app code (§9); e2e tests may compare element screenshots (§7.4). Manual only for what cannot be automated, e.g. purely visual design or the feel of a pen on a tablet.
- **CI-only checks** — the `pincel-tauri` CI job (needs the GTK / WebKit libraries, §10); everything else runs in the full gates.
- **Build check** — `cargo check -p <crate>` for the crates the spec touches (§3.4).
- **Conventions** — §5 (no platform dependencies in the cores, UI reaches the cores only through the wasm adapters, every user-visible string through `t()` in all six languages, §5.4), §6 (doc comments on every public item), §9 forbidden patterns, §11 definition of done.
- **Stopping points** — §3.3 and §12: a new dependency in `Cargo.toml` / `package.json`, a new `unsafe` block, a test that would have to be disabled, an architectural decision missing from the Decision Log, an AC that turns out wrong. New public API the ACs require is fine: list it for review.
- **Sizing** — §3.2: one session builds about one M task (~400 changed lines); an XL feature is split into several specs.
- **Commits** — §2.4: one concept per commit, scopes `pincel-core`, `aseprite-writer`, `pincel-wasm`, `pincel-image-core`, `ui`, `tauri`, `spec`, …; a block touching `pincel-core`, `pincel-wasm` and `ui` is a series of commits, one per scope; `aseprite-writer` never shares a commit with app changes (§9). Example: `feat(pincel-core): add grid to Sprite (AC-02, AC-03)`.
- **Improve** — for `/improve`. Serve the UI: `cd ui && pnpm build && pnpm preview --port <p>` (a free port, see Gotchas), URL `http://localhost:<p>/`; the Playwright package is `ui/` (`sweep.mjs --pkg ui`). Project check: `node scripts/ui-lint.mjs <base>` (raw colours in `.svelte`, en/de key parity). Covering e2e specs: `grep -l` the target's accessible names in `ui/e2e/`; stress setups for `sweep.mjs` live in the run's scratch folder and seed state the way `ui/e2e/helpers.ts` does (IndexedDB recents, German locale, open cards). Builder constraints: only `pc-*` tokens and `app.css` classes, the `Icon` component; keep every prop, binding, id, `data-tour` anchor and accessible name e2e uses; no localStorage (§9); every string through `t()` in all six languages (§5.4). Worktrees need their own `CARGO_TARGET_DIR` and `PINCEL_E2E_PORT` (Gotchas).
- **Branches** — `main` is protected (§8); feature branch `feat/<spec-name>`.

<!-- amigo-skills:begin spec-workflow -->
<!-- Managed by .agents/sync.mjs from amigo-labs/skills (agents-md/). Edit it there, not here. -->

## Spec-driven workflow

Features are built spec-driven: first a feature spec `docs/specs/<name>.md` with testable acceptance criteria, then the implementation with tests, then an independent acceptance check. The project specifics (design spec, where decisions go, code map, tests, commits) are in the **spec workflow profile** of this file; the skills read it.

The skills live in `.agents/skills/` (read by Codex, Gemini CLI, Copilot, Cursor, OpenCode and others) and are mirrored to `.claude/skills/` for Claude Code. They are vendored from [amigo-labs/skills](https://github.com/amigo-labs/skills): change them there and run `node .agents/sync.mjs`, never edit the copies here. Skills only this repository has live in `.agents/skills/` too and are mirrored the same way.

| Skill | Purpose |
| ----- | ------- |
| `spec <name>` | Write or revise a feature spec with acceptance criteria and a clarification pass |
| `spec-build <name>` | Implement a feature spec test-first, one commit series per AC block, independent verifier loop |
| `spec-check <name>` | Independent acceptance against a full gate run; only it sets `status: implemented` |
| `spec-extract` | Spec from existing code, or current-state analysis of an open spec |
| `spec-fix <bug>` | Bug fix: root cause, regression test that is red first, minimal fix |
| `qa` | Full gate run (`.agents/gates.json`, mirrors CI) |

An agent that cannot invoke skills by name reads `.agents/skills/<name>/SKILL.md` and follows it. At the start of a task, an agent without a session-start hook runs `node .agents/skills/qa/scripts/open-specs.mjs` to see the open feature specs.

Two kinds of spec live in `docs/specs/`:

| Kind | Status | Owns |
| ---- | ------ | ---- |
| Design spec (named in the profile) | `status: draft`, no acceptance criteria | Architecture, data model, the decisions |
| Feature spec `docs/specs/<name>.md` | `status: todo` / `implemented`, `## Acceptance criteria` | One feature: what it does, how we prove it |

A feature spec references the design-spec sections it builds on and never contradicts them. A feature that needs an architectural decision (cross-crate or cross-package boundary, file format, new dependency, public API shape) gets a decision where the profile says, in the same commit as the spec. The spec index (profile **Spec index**, default `docs/specs/README.md`) lists the feature specs: order, dependencies, done, and the backlog of gaps not yet written as specs.

### Triage

Classify every new input before touching code:

| Input | Approach |
| ----- | -------- |
| New feature or changed behavior ("I want …", "it should …") | Start `spec`, no code before the spec. If the user says "just do it", implement directly. |
| Request touches an existing feature spec | Revise that spec in `spec`'s revision mode, never create a second one |
| Unclear whether small change or feature | Exactly one question: "Capture as spec" / "Implement directly" |
| Bug fix | `spec-fix`: directly, always with a regression test that is red before the fix. If the fix changes specified behavior, revise the spec too. |
| Refactoring, tooling, docs, questions | Directly, no spec |
| "Carry on", "build X", "implement the spec" | `spec-build <name>` |
| "Is X done?", acceptance after manual implementation | `spec-check <name>` |
| Document existing behavior | `spec-extract <area>` |

Only `spec-check` sets a spec to `status: implemented` — never by hand.

### Keeping knowledge

Project knowledge belongs in the repository, not on one machine:

- **Pitfalls and non-obvious knowledge** → `## Gotchas` in this file. Only what cannot be read from code or git history; no noise.
- **Architecture decisions** → where the profile's **Decisions** entry says.
- **Feature-local decisions** → `## Decisions` of the feature spec, with the reason.
- **Progress of a feature** → `## Evidence` of the feature spec (there is no separate status file).
- **Never** into an agent's private memory (e.g. Claude Code auto memory): it stays on one machine.

### Quality gates

- **Run the `qa` skill before finishing any coding task** and report the result. The gate commands are in `.agents/gates.json`: `stop` (seconds: formatting, clippy on the changed crates — the Claude Code Stop hook runs it after every turn that changed code), `fast` (before every commit — the Claude Code commit gate refuses a commit while one is red; other agents run `node .agents/skills/qa/scripts/gates.mjs fast` before committing) and `full` (mirrors CI, `node .agents/skills/qa/scripts/gates.mjs full`).
- **Fix the cause, never lower the gates.** No suppressions (the list is `suppressions` in `.agents/gates.json`), no weakened, skipped or ignored tests. The Claude Code guard hook refuses new suppressions; a justified one is added by the user.
- **Don't loosen the gate configuration**: `.agents/gates.json`, `.agents/skills/qa/scripts/`, `.claude/settings.json` and `.claude/hooks/` change only on the user's explicit request.
- Where a gate names a `fix` command (formatting, lint autofix), that fix is allowed; everything else is fixed in the code. Where a gate has a `note`, follow it.
- `STOP_GATE=off` / `COMMIT_GATE=off` in the environment switch the Claude Code Stop hook / commit gate off, e.g. for a bulk migration — only on the user's request.

<!-- amigo-skills:end spec-workflow -->

---

## 14. Quick Reference: Where Things Live

```
docs/specs/pincel.md          The design spec — architecture, data model, Decision Log (§15)
docs/specs/<name>.md          Feature specs with acceptance criteria (/spec), next to the design specs
docs/specs/README.md          Index: spec order, dependencies, backlog, open non-code items
AGENTS.md                     This file — how to build it (CLAUDE.md only imports it)
.gitattributes                Line endings (§6.4) — LF in index and working tree
.agents/skills/               Skills for every agent (shared ones vendored from amigo-labs/skills)
.agents/skills.json           Which shared skills; `node .agents/sync.mjs` updates, `--check` finds drift
.agents/gates.json            Gate commands: stop (Stop hook), fast (before a commit), full (/qa, mirrors CI)
.claude/skills/               Mirror of .agents/skills for Claude Code — never edit it
.claude/hooks/                Claude Code hooks: SessionStart / guard / Stop / commit gate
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
ui/src/lib/components/icons/  Inline-SVG icon set (no icon dependency)
ui/src/lib/components/layers/ The layers panel both modes render (rows mapped by each mode)
ui/src/lib/i18n/              UI strings: en.ts (keys), five languages typed against it, t(), locale switch
ui/src/lib/shell/shortcuts.ts The one keyboard map both modes use (spec §9.4)
ui/src/modes/pixel/components/ Pixel-only panels, menus, dialogs (timeline, palette, layers, …)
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
ui/src/lib/menu/              Native menu bridge (Tauri)
ui/src/lib/platform/          Host detection (isTauri)
ui/src/lib/view/              Viewport helpers (fit/zoom)

src-tauri/                    Native shell: main.rs (commands, menus), mcp/, assistant/, comfyui/, updater.rs, native_menu.rs, open_files.rs, fonts.rs
```

---

## Gotchas

Pitfalls and non-obvious knowledge that code and git history don't show. Short entries, no noise; `/spec-build` adds to this list when a loop surprised it.

- **Stale wasm package breaks `pnpm check`.** `ui/` links `crates/*/pkg` (gitignored build output). After Rust changes to a wasm crate — or pulling someone else's — svelte-check reports missing exports (e.g. "has no exported member 'paste_layer'") although the Rust source has them. Fix: `pnpm wasm:build` in `ui/`, not a code change.
- **Parallel worktrees share the e2e port.** Locally Playwright reuses any server already on port 4173 (`reuseExistingServer`), so a second checkout silently tests the other checkout's build. Give each worktree its own port: `PINCEL_E2E_PORT=4291 pnpm test:e2e`. Before trusting a run, check that nothing foreign serves the port — a `vite preview` left behind by another checkout counts. On a German Windows `netstat` prints `ABHÖREN`, not `LISTENING`, so `netstat -ano | grep LISTENING` silently finds nothing; use PowerShell `Get-NetTCPConnection -State Listen -LocalPort 4291` instead.
- **`aseprite-loader` accepts any chunk order; Aseprite does not.** The loader collects every chunk of a frame before resolving it. Aseprite's decoder resolves while it reads: a tilemap layer needs its Tileset chunk earlier, and a User Data chunk attaches to the chunk read just before it. A write → `aseprite-loader` round trip therefore does not prove Aseprite can open the file. Pin the chunk order with tests (`crates/aseprite-writer/tests/roundtrip.rs`). After a writer change, repeat the manual check in `crates/pincel-core/tests/fixtures/aseprite-compat-check.md`.
- **E2e input waits for `data-ready`, not for a visible canvas.** Both editors mount their canvas, menus, panels and key handlers before the core hands back a document; under CPU load a spec that clicks, types or takes `boundingBox()` then hits a 64×64 placeholder canvas or a document-less editor (passes idle, fails with many workers). The canvas carries `data-ready="true"` once the document is loaded, fitted and drawn — `createDocument` / `waitForEditor` in `ui/e2e/helpers.ts` wait for it. Any other way into an editor (Open… from the start screen, a startup document after reload) calls `waitForEditor` before the first input or status-bar check. It also keeps editor start-up (fetching and compiling the dev wasm takes 10–15 s with 16 workers) off the 30 s test timeout — don't wait for an editor with a bare `expect` instead.
- **Canvas screenshots include overlays.** An element screenshot of the canvas also captures what floats over it: the first pen or touch pointerdown reveals the on-screen Shift / Alt toggles over the canvas corner, and a focused zoom-control button draws its focus ring over it. A spec that compares canvas screenshots before and after a pen stroke reveals the toggles first (one stroke + undo) and keeps focus off the zoom control (`ui/e2e/pixel-pressure.spec.ts`). An active selection's marching ants move between two shots, so compare canvas shots only without a selection (`ui/e2e/rotsprite.spec.ts`).
- **No service worker in the desktop app.** WebView2 cannot fetch a worker script from Tauri's `http://tauri.localhost` (`registration.update()` fails with "unknown error when fetching the script"), so a registered worker never updates and serves its first cached bundle forever — an updated app silently shows an old UI. `ui/vite.config.ts` disables `vite-plugin-pwa` when `TAURI_ENV_PLATFORM` is set, and `src-tauri/src/webview_data.rs` deletes a worker an older build left behind. To inspect the installed app's webview, start it with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333` and connect Playwright over CDP.
- **A drag on a selectable stage cancels the next one.** Pointer handlers on a container (not on the canvas) let a mouse drag start a text selection over the container; the next press inside that selection starts a native drag (`dragstart`) and the browser ends the pointer with `pointercancel`, so the gesture silently does nothing. Both editors' stages carry `select-none`; keep it on any element that takes tool input.
- **Preinstalled Chromium older than the pinned Playwright.** `@playwright/test` looks for its own browser revision (e.g. `chromium_headless_shell-1248`) under `PLAYWRIGHT_BROWSERS_PATH`; a container that ships an older one (`-1243`) fails every e2e spec with "Executable doesn't exist" — not a code failure. Without network installs, point `PLAYWRIGHT_BROWSERS_PATH` at a scratch directory that symlinks the expected revision names to the installed ones, then run `pnpm test:e2e` or the full gates.
- **CI's clippy can be newer than the container's.** CI installs the current stable toolchain; a container on an older one passes `-D warnings` and then CI fails on a lint the local clippy doesn't know (Rust 1.99's `chunks_exact_to_as_chunks` on `chunks_exact(4)`). Check with CI's version before pushing Rust: `rustup toolchain install <version> --profile minimal -c clippy`, then `cargo +<version> clippy …`.
- **Headless Chromium crashes on a stored file handle.** Reading a real `FileSystemFileHandle` back from IndexedDB kills the e2e browser (SIGTRAP), so Open Recent cannot be tested with real handles. Specs fake the open picker and store a fake handle as a marker (`fakeFileHandles` in `ui/e2e/shell-open.spec.ts`).
- **E2e Chromium has no WebGPU adapter.** The Playwright browser exposes `navigator.gpu`, but `requestAdapter()` resolves `null` even with `--enable-unsafe-webgpu` / SwiftShader flags, so every e2e run renders through Canvas2D. A spec about the WebGPU path installs a stand-in device with `addInitScript` (see `ui/e2e/renderer.spec.ts`); it cannot check GPU output.
- **Node-side Playwright specs can import plain TS, not runes.** A spec without a `page` (e.g. `ui/e2e/effect-catalog.spec.ts`) can import `src/` modules that are plain TypeScript (`lib/effects/catalog.ts`, `lib/i18n/en.ts`), but anything that pulls in a `.svelte.ts` module (`lib/i18n/index.svelte`, `lib/effects/menu.ts`) dies at load: `$state` is a compile-time rune and undefined in Node. Keep pure data and helpers in rune-free modules when they need a unit-style test; there is no Vitest yet.
- **Deselect is an undo step in Image mode.** Ctrl+D (⌘D) pushes its own entry onto Image mode's undo stack, so an e2e helper that deselects before copying or before an assertion shifts every later undo count by one; count undo steps after the deselect, or deselect through the selection tool instead.
- **An effect teardown can read `$state` from before the change.** When a state change unmounts a component in the same flush, its `onMount` cleanup may still see the reactive list as it was before that change: the Pixel editor released with its last tab freed the closed tab's wasm `Document` a second time ("null pointer passed to rust"), and the throw aborted the update that shows the other editor. Anything a teardown must free comes from a plain (non-reactive) collection — the editors' `allocated` lists in `modes/*/tabs.svelte.ts`.
- **Both editors' window listeners see every key.** With a Pixel and an Image tab open both editors are mounted, and `$derived` props are read synchronously: a key that makes one editor switch tabs (Alt+Page Down, Alt+W) makes the other editor `active` before the same event reaches its listener. Window key and paste handlers return on `e.defaultPrevented` as well as on `!active`.
- **Desktop paths can run in e2e against a mocked Tauri bridge.** An `addInitScript` that defines `__TAURI_INTERNALS__` (`invoke`, `transformCallback`, `metadata.currentWindow`) makes `isTauri()` true, so close requests, native-menu events, `open-file` and path-based recents can be driven from Playwright (`installTauriMock` in `ui/e2e/tauri-mock.ts`; set the platform with `test.use({ userAgent })`). Side effects of the switch: the first-launch file-association note shows on every page load (dismiss "Got it" first), recents are on, and a reload with unsaved work raises the leave-page dialog the test must accept.
- **The macOS Dock menu's Quit bypasses the close guard.** It calls `NSApplication terminate:`; tao implements no `applicationShouldTerminate:` and Tauri emits neither a close nor an exit request for it, so the UI cannot ask about unsaved changes (File ▸ Quit / Cmd+Q are a custom `menu:quit` item for that reason).
- **`svelte-check` passes `$state(...)` where the build rejects it.** `$state` is only valid as a variable initializer or class field; passed as an argument (`tabStore($state({...}), …)`) it type-checks and lints clean, then `pnpm build` fails with "`$state(...)` can only be used as a variable declaration initializer". Declare the state in a `const` first.
- **Two Playwright runs in one checkout share `ui/test-results/`.** A second `playwright test` started while another runs empties the folder at its start, and the first run's traces vanish under it: its tests fail with `ENOENT … .playwright-artifacts-N` on `browserContext.close`, not on an assertion. Run one Playwright process per checkout at a time (a Node-only spec too).
- **`createDocument` loads the page.** The e2e helper starts with `page.goto`, so a second `createDocument` in a spec is a reload, not New: the Recovery probe runs again, and an IndexedDB write or delete the app fires in the background (a snapshot dropped by Don't Save, a pref) is aborted if it has not landed yet. For New in the same page load use `newDocument` from the start screen; before a reload or navigation, poll IndexedDB for the write (`metaRows`, `storedPref`).
- **A screenshot that hides a focused element takes its focus.** Playwright's `screenshot({ style })` applies the CSS for the capture; an element it makes `visibility: hidden` loses keyboard focus and keeps it lost, so the next key goes to the window. The live text's hidden input field sits inside the text overlay: hide the box, caret and handle by their own selectors, never the overlay around the field (`canvasShot` in `ui/e2e/text-helpers.ts`).
- **Only the tab names the document.** Since `frame-layout` the app bar shows no document name, unsaved marker or mode badge; the tab does, with the tooltip "<name>" or "<name> — unsaved changes" and the mode in its accessible name ("a.png Image"). `page.getByTitle(name, { exact: true })` finds the tab, and two tabs of the same name are two matches (strict-mode violation): address the active one with `activeTab(page)` from `ui/e2e/tab-helpers.ts`, any other with `getByRole('tab', …)`. The zoom value is a menu button, not Fit: use `zoomReadout`, `zoomFit` and `zoomActual` from `ui/e2e/helpers.ts`.
- **Element boxes saturate at 2²⁰ px.** Chromium clamps `getBoundingClientRect()` (and so Playwright's `boundingBox()`) at 1 048 576 CSS px: a 20000 px wide image at 6400 % reads 1048576 px wide, and a zoom read from that width stops changing. Read the zoom from the short side of the image, or from the zoom readout (`ui/e2e/image-view-aids.spec.ts`).
- **An Image-mode effect is an undo step even when it changes nothing.** A blur over a flat or linearly graded area leaves the pixels as they were, yet Apply still pushes its `SetPixels` step, and e2e specs count on that (`effect-panel` AC-04, `adjustments-paintnet` AC-10); only Rotate / Zoom skips an unchanged layer (`commit_region` in `pincel-image-wasm`). A test that expects a change from an effect needs content the effect really changes.
- **Touch input: a pinch starts as a press, a tap ends with a mousedown.** The first finger of a pinch reaches the tools as an ordinary primary press; the second finger only arrives later, so whatever that press did and an undo cannot take back (committing a live object, opening a text box, moving the caret) has happened by then. While a live object is open, Image mode holds a touch press until its finger lifts or moves past the slop (`touchHold` in `ui/src/modes/image/tools/pointer-input.ts`). And after a one-finger tap's `pointerup` Chrome fires compatibility `mousedown` / `mouseup` / `click`; the `mousedown` moves the focus to the nearest focusable ancestor (the stage), undoing a focus taken on the lift — `TextBox.svelte` cancels it. Mouse-driven e2e specs see neither; drive touch with CDP `Input.dispatchTouchEvent` (`ui/e2e/image-live-pinch.spec.ts`).
- **An Image-mode Save ignores the next one until its tail is done.** `saveTab` (`ui/src/modes/image/core/tab-session.ts`) drops a Save / Save As while the previous one still runs, and that run outlives the download or the cancelled picker: it still writes the autosave snapshot and the recents. An e2e spec that opens Save As right after a save can hit that tail under load and wait forever for a dialog that never comes. Open it through a retrying helper (`openSaveAs` in `ui/e2e/save-original.spec.ts`).

- **Harness specs can race Vite's dependency optimizer on Windows.** `ui/e2e/tool-flyout-harness.spec.ts` starts a Vite dev server; in a full parallel run on Windows the optimizer's rename `node_modules/.vite/deps_temp_* → deps` can fail with `EPERM` (a file still held open), and the spec fails before any assertion. It is not a code failure: rerun that spec alone before chasing it.
- **`pnpm build` can fail after rewriting `dist/`.** The PWA plugin builds the service worker last and fails when a precached file passes `maximumFileSizeToCacheInBytes` (`ui/vite.config.ts`; the dev-profile wasm modules carry the agent tools and are ~20 MB each). By then the client bundle in `dist/` is already new, so an e2e run after a red build tests fresh code that would not ship. Read the build's exit code, not the e2e result.
- **`JsError` panics in native tests.** Building a `wasm_bindgen::JsError` outside wasm32 panics ("cannot call wasm-bindgen imported functions on non-wasm targets"), so a `cargo test` of a wasm crate cannot assert the `Err` of an exported function that returns `Result<_, JsError>` (an unknown handle, say). Test the Rust helper behind it instead.
- **Faked Local Font Access sessions stack.** `addInitScript` scripts accumulate and run in order on every load, so an e2e spec simulates a later session (font uninstalled, permission revoked) by calling `installLocalFonts` again before the next `createDocument`: the newer fake replaces `queryLocalFonts` and the permission query (`ui/e2e/font-helpers.ts`). Image mode's status notice is reset by the next action (Copy, a commit), so assert a font notice right after the press that raises it.
- **wasm and native disagree in the last bit of float math.** `f32::exp`, `sin`, `cos`, `tan`, `powf`, `ln`, `hypot`, `atan2` run Rust's own `libm` port on wasm32 but the OS math library natively (Windows UCRT, glibc, Apple libm); on Windows up to a quarter of the results differ by one ulp, and compose's sRGB tables differ in 74 of 512 entries. Code that must give the same bytes in the browser and in a native build (`pincel-mcp`) cannot rely on std's float functions: `pincel-effects` and `pincel-image-core` call `libm`, and their `clippy.toml` disallows std's (Decision Log 2026-11-11).
- **Tauri IPC is slow for bulk bytes on WebView2.** A raw-body `invoke` moves about 18 MB/s and blocks the page's main thread for the whole transfer (8 MB: ~470 ms frame). Fine for commands and small files, not for document-sized data on every job or frame (measured for the removed native job backend, docs/specs/performance-desktop-jobs.md).
- **The zip crate stamps the host OS into each entry.** Without `.system(zip::System::Unix)` an archive written on Windows differs from the same archive written in wasm or on Linux (`codec/ora.rs` `stored()`).
- **A shared cargo target dir runs the wrong crate.** Worktrees (or copies) of this repo built with one `CARGO_TARGET_DIR` share the artifact names of `pincel-core` & co., and cargo does not rebuild a same-named crate from another path: `cargo test` in checkout B silently runs checkout A's test binary. Give every checkout its own target dir, and check the test names in the log.
- **Windows reads clipboard text back with CRLF.** Text an e2e spec copies with LF line breaks (`navigator.clipboard.writeText`) comes back from `readText()` with CRLF on a Windows host and with LF on Linux CI; normalize CRLF to LF before comparing (`ui/e2e/ocr-dialog-result.spec.ts`).
- **The pincel IndexedDB schema version moves.** `ui/src/lib/idb/db.ts` raises `DB_VERSION` when a store is added (3 for `system-fonts`, 4 for `ocr-dialog`); two branches that each add a store must not claim the same number — a profile already at that version never runs the other branch's upgrade (`ui/e2e/idb-upgrade.spec.ts`); an e2e helper that waits for the app's database checks for a minimum version, never an exact one (`seedSnapshots` in `ui/e2e/recovery.spec.ts`).
- **`reqwest` in `pincel-tauri` panics without a rustls crypto provider.** The updater plugin compiles it with `rustls-no-provider`; `Client::new()` / `ClientBuilder::build()` panic ("No provider set") until a process-wide provider is installed. Call `comfyui::http::install_crypto_provider()` (rustls ring, Decision Log 2026-11-11) before building any client — the app does at setup, the ComfyUI client does before its first build.
- **Send reqwest requests inside the runtime's future.** In `pincel-tauri` a blocking caller runs requests through `tauri::async_runtime::block_on`; a client with `connect_timeout` / `read_timeout` creates its timers when `.send()` is called, so `block_on(request.send())` panics ("there is no reactor running") — write `block_on(async move { request.send().await })`, and the same for `response.chunk()` (`src-tauri/src/comfyui/download.rs`).
- **Plain `Map`s in `.svelte.ts` files fail the lint.** `svelte/prefer-svelte-reactivity` flags every `new Map()` / `new Set()` in a rune module, also a deliberately non-reactive one (job routing, handles looked up by events). Keep such collections in a plain `.ts` module beside it (`ui/src/modes/image/generate/job-routing.ts`) instead of switching to `SvelteMap`.
- **A venv's `python.exe` on Windows is a launcher.** It runs the real interpreter as a child process, so `Child::kill()` on it leaves the server running. End a started Python process tree with `taskkill /PID <pid> /T /F` (`src-tauri/src/comfyui/process.rs`).
- **A killed Windows build leaves link artifacts the linker rejects.** When a `cargo build` / `cargo test` is stopped mid-link (a restarted agent, a closed terminal), the next run can fail with `LNK1207` (incompatible PDB) or `LNK1328` (string table missing) for that test binary — not a code failure. `cargo clean -p <crate>` and rerun.
- **Two full e2e runs on one machine starve each other.** With another worktree's Playwright suite running at the same time, `pnpm test:e2e` in a second checkout fails a dozen or more unrelated specs on wait timeouts (`data-ready`, 5 s `toBeVisible`), and the full gates' e2e stage hits its 30-minute cap; the same commit runs green in ~15 min alone. Before trusting a red full run, check that no other checkout's Playwright is active (PowerShell `Get-CimInstance Win32_Process | ? { $_.CommandLine -match 'playwright' }`), and rerun the failures alone first.
- **Worktrees share one stash list.** `git stash` in a worktree writes to the repository's single stash stack, so `stash@{0}` may be another worktree's work. Pop or drop only an entry whose message names your branch.
- **Run the Tauri CLI from the repo root.** `tauri build` looks for `tauri.conf.json` below the current folder, so started from `ui/` (`pnpm tauri build`) it panics with "Couldn't recognize the current folder as a Tauri project"; run `ui/node_modules/.bin/tauri build` from the root. Its `beforeBuildCommand` bundles whatever wasm package is built, so run `pnpm wasm:build:release` first for a release measurement.
- **The OCR wasm32 test builds its own target.** `read_page_8192_square_page_reads_in_wasm32` (`crates/pincel-ocr/tests/page.rs`) builds an example for `wasm32-unknown-unknown` under `target/tmp/` and runs it in Node: it needs that target and Node, and its first build adds about a minute to `cargo test -p pincel-ocr`.
- **Not every UI file is Prettier-clean.** Formatting is no gate, and about 80 files under `ui/src` differ from what `prettier --write` would produce. Format only the files you wrote yourself; `prettier --write "src/**"` buries a change under hundreds of reformatted lines.
- **The production build shortens colours.** A custom property written `#ffffff` in the source reads `#fff` from `getComputedStyle(...).getPropertyValue(...)` in an e2e run against the built bundle; a spec that compares a theme token expands the short form first (`token` in `ui/e2e/amigo-theme.spec.ts`).
- **A row on a half pixel makes an element screenshot one pixel taller.** The UI font decides text rows' heights; when a row lands on a fractional position, Playwright's element screenshot rounds outwards (a 32 px thumbnail comes back 32 × 33), and whatever a spec assumed about the border's place shifts by one pixel (`thumbnailInkRight` in `ui/e2e/image-live-text.spec.ts`).
- **Script focus is keyboard focus only after a key.** `locator.focus()` right after a mouse click does not match `:focus-visible`, so no focus ring shows and a spec that reads the ring fails on a correct app. Press a key first (`Shift` alone is enough), or reach the element with Tab or the arrow keys (`keyFocus` in `ui/e2e/amigo-theme.spec.ts`). In Pixel mode Enter is Play / Pause and does not press a focused button; a spec opens it with a click or Space.
- **Opening an animated GIF / PNG / WebP loads the Pixel core first.** The shell probes a file whose headers announce several frames through the Pixel wasm (`ui/src/lib/shell/animation-open.ts`) before the "Animated image" dialog shows or the open goes on, so even an Image-mode open of such a file waits for the Pixel module to compile. An e2e spec waits for that dialog (or for the open's notice) with the editor start-up budget, not a bare `expect` (`waitForDialog` in `ui/e2e/animated-image-import.spec.ts`); a spec fixture that is animated by accident (a two-frame GIF) asks first.
- **Test binaries moved in Rust 1.100.** Cargo's build-dir layout puts a test binary under `target/<profile>/build/<package>/<hash>/out/` (before: `target/<profile>/deps/`), while examples stay in `target/<profile>/examples/`. A test that finds a helper example by a fixed number of `parent()` steps from `current_exe()` breaks in CI first (CI installs the newest stable); search `current_exe().ancestors()` for `examples/<name>` instead (`fake_cli` in `src-tauri/src/assistant/tests.rs`).
- **A shared button fades its fill, and Reduce motion makes every change a transition.** `am-btn` has `transition: background 150ms`, and with Reduce motion on (`data-reduce-motion`) every property changes over 0.01 ms, which still counts as a transition: a computed style read right after an enable, a hover or a check can be the old value. An e2e spec that reads a control's colours polls (`expect.poll`), it does not read once (`ui/e2e/amigo-theme-controls.spec.ts`).
- **A dialog's Escape needs the focus inside it.** The dialogs listen for Escape on their own element; after a spec blurs a field (`el.blur()` moves the focus to `body`) Escape closes nothing, and the next click behind the dialog runs into the test timeout without naming a locator. Close through the dialog's button and wait for it to hide.
- **The macOS desktop app has no in-window menu bar.** With `installTauriMock` and a Mac user agent, `getByRole('menubar')` finds nothing and `menu()` from `ui/e2e/helpers.ts` times out: the editor menus go to the native bar as data. Read them from the last `set_editor_menu` call and pick an entry by emitting its `ed:` id (`pick` / `lastMenus` in `ui/e2e/macos-native-menu.spec.ts`); the shell's own entries keep their fixed ids (`menu:new`, `menu:open`, `menu:settings`). Don't add fields to the mock's `calls` entries — specs compare them with `toEqual`; times sit in `callTimes`.
- **The shared classes sit in the `components` layer.** `ui/src/theme/components.css` is imported into that layer, so a utility on the same element wins (a leftover `bg-*` or `border-*` class restyles a shared control without anyone noticing), and a shorthand in a shared rule resets what a `base` rule set: `.am-input { background }` drops the select's chevron image, which is why that rule is unlayered in `app.css`.

---

*Last updated: 2026-12-25. Amend in place via PR. Significant changes get a Decision Log entry in `docs/specs/pincel.md` §15.*
