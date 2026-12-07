# Releasing Pincel

Releases work as in amigo-blinzel: **release-please** keeps a release PR
open on `main`; merging it tags the version, and `release.yml` builds the
web bundle and the desktop installers, attaches them to the draft release
and publishes it. Installed desktop apps update themselves from there.
Decision Log: spec §15, 2026-10-26.

## TL;DR

- **Write Conventional Commits** (`feat(ui): …`, `fix(pincel-core): …`,
  CLAUDE.md §2.4). `feat` / `fix` / `perf` / `revert` end up in the
  changelog and make a release; `docs`, `ci`, `chore`, `refactor`,
  `test`, `build` don't.
- **Every push to `main` opens or refreshes the release PR**
  ("chore: release Pincel X.Y.Z"): the version in `Cargo.toml`,
  `ui/package.json`, `src-tauri/tauri.conf.json` and `Cargo.lock`, plus
  the new `CHANGELOG.md` entry.
- **Merge the release PR to release.** release-please tags `vX.Y.Z` and
  creates the release as a draft with the changelog; `release.yml` builds
  everything, attaches it and publishes the release.
- **Web deploy is Cloudflare's Git integration**, not this flow: site and
  editor go live from every push to `main` (see "Web deploy" below).

## Versioning

SemVer, one version for the whole workspace (`[workspace.package]` in
`Cargo.toml`; every crate inherits it). release-please derives the next
version from the commits since the last release:

| Commits since the last release | Next version |
|--------------------------------|--------------|
| a breaking change (`feat!:`, `BREAKING CHANGE:` footer) | major |
| at least one `feat` | minor |
| only `fix` / `perf` / `revert` | patch |
| only hidden types (`docs`, `ci`, `chore`, …) | no release PR |

A footer `Release-As: X.Y.Z` in a commit on `main` forces a version
(that is how 1.0.0 was set). The released version reaches the web build as
`VITE_APP_VERSION` (editor footer) and the npm package through the crate
version.

Configuration: `release-please-config.json` and
`.release-please-manifest.json` (the last released version). The manifest
started at 0.1.9, the last tag of the old push-to-release flow;
`bootstrap-sha` is the merge of PR #59.

## What runs

| Workflow / job | Runs when | Result |
|----------------|-----------|--------|
| `release-please.yml` → `release-please` | every push to `main` | Opens / updates the release PR; commits `Cargo.lock` to it; on the merge of a release PR creates the tag and the draft release |
| `release.yml` → `web` | after a release PR is merged, or by hand | Checks tag = crate version and the updater public key, runs the Rust test gate, builds the optimized wasm and the web bundle → `pincel-web.zip` |
| `release.yml` → `desktop` (3 runners) | same | `pnpm tauri build` on Windows (x64), macOS (universal) and Ubuntu 22.04 (x64); installers plus signed updater artifacts |
| `release.yml` → `publish` | all builds green | `SHA256SUMS`, the updater manifest `latest.json`, uploads everything to the draft, then publishes it as latest |
| `release.yml` → `publish-npm` | repository variable `PUBLISH_NPM` is `true`, and the run came from a release PR (not a manual one) | Publishes `@amigo-labs/pincel-wasm` to npm at the release version, through OIDC trusted publishing (no token) |

The files go up before the release is published, so neither the download
links nor the updaters ever see a release without its files. If a build
fails, the release stays a draft: fix the cause and run **Actions →
Release → Run workflow** with the existing tag (e.g. `v1.0.0`). A fix that
needs a code change becomes a new release instead.

### Release files

Stable names, so `releases/latest/download/<name>` always works — Pincel's
page on amigo-labs.dev (built from `docs/site/` and the GitHub releases)
links them that way, so renaming a file means changing it there too:

| File | What |
|------|------|
| `pincel-web.zip` | The web site the `amigo-pincel` Worker serves: the editor at the root, `ocr/`, the files of `cloudflare/`; `deploy-web` deploys exactly this zip |
| `pincel-windows-x64-setup.exe`, `pincel-windows-x64.msi` | Windows installers (NSIS, MSI) |
| `pincel-macos-universal.dmg` | macOS disk image (Apple silicon + Intel) |
| `pincel-linux-x64.AppImage`, `.deb`, `.rpm` | Linux (glibc 2.35+, Ubuntu 22.04 and newer) |
| `*.sig`, `pincel-macos-universal.app.tar.gz` | Updater artifacts and their signatures |
| `latest.json` | Updater manifest |
| `SHA256SUMS` | Checksums of every file except the signatures |

Nothing carries a code signing certificate from a CA (no Authenticode,
no Apple notarization), as in amigo-blinzel: Windows SmartScreen and
macOS Gatekeeper warn on first launch (macOS: right-click → Open). The
Mac app and disk image are signed with amigo-labs' self-signed
certificate (see "macOS signing certificate" below), ad hoc without it.

## Self-updater (desktop)

`src-tauri/src/updater.rs`, built on `tauri-plugin-updater`, behaves like
amigo-blinzel's updater:

- **Update choice:** the first start asks "Install automatically
  (recommended)", "Notify me when an update is available" or "Never check
  for updates"; the About dialog changes it later. Stored as `mode` in
  `updater.json` in the app config directory (a file from before the
  choice keeps its meaning: `auto_update` on = automatic, off = never). A
  silent Windows install (`/S`, winget) stores "automatic" and asks nothing.
- **Check:** at most once a day, 10 s after start (after the first-start
  question is closed), on a background thread; "notify" only looks and
  shows a notice with Install / Later. Opening About checks too, unless
  the choice is "never check". Source:
  `https://github.com/amigo-labs/pincel/releases/latest/download/latest.json`
  (only published releases are "latest").
- **Verify:** the download's minisign signature is checked against the
  public key in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).
  Nothing unsigned is installed.
- **Swap:** macOS and the Linux AppImage replace the installed app right
  away, and the next start runs the new version. Windows keeps the
  verified installer and runs it (passive) when Pincel exits.
- **Restart Now:** the About dialog offers it once a version is
  downloaded; after the unsaved-changes prompt Pincel closes and starts
  again — on Windows the passive installer runs with `/R` and starts the
  new version, elsewhere the replaced app is started.
- **Menu:** Help → "Check for Updates…" checks whatever the choice and
  reports in the About dialog; on macOS the native menu's entries open the
  same dialog.
- **Never:** debug builds, Linux `.deb` / `.rpm` installs (they belong
  to the package manager) and an AppImage that wasn't installed with
  `--install` (a portable download stays as it is).

Rollback after failed starts (amigo-blinzel has it) is not ported: Tauri
has no mechanism for it.

## Setup and start-up (desktop)

Also modelled on amigo-blinzel (spec §15, 2026-10-26). There is no
resident mode and no tray: closing the window ends Pincel.

- **Windows:** `pincel-windows-x64-setup.exe` (Tauri's NSIS setup,
  `bundle.windows.nsis` in `src-tauri/tauri.conf.json`):
  - installs per user, without admin rights, to
    `%LOCALAPPDATA%\Pincel`, with a Start menu shortcut and an "Installed
    apps" entry (publisher amigo-labs);
  - speaks English or German, following the system language;
  - `src-tauri/windows/hooks.nsh` registers Pincel for its file types
    (Capabilities, RegisteredApplications, Open with). Windows lets only
    the user choose defaults, so a first interactive install opens
    Settings → Default apps on Pincel's page;
  - silent with `/S`, with a progress bar but no questions with `/P`
    (winget, the updater); uninstall through Settings → Apps.
  - `packaging/winget/` holds the winget manifest templates.
- **Linux:** the AppImage is portable as downloaded.
  `./pincel-linux-x64.AppImage --install` copies it to
  `~/.local/share/pincel/pincel.AppImage`, links `~/.local/bin/pincel`
  and adds the desktop entry (with the MIME types it opens, plus an
  Aseprite MIME type) and icons; this copy updates itself.
  `pincel --uninstall` removes all of it. `.deb` / `.rpm` stay with the
  package manager.
- **macOS:** the universal `.dmg`; drag Pincel to Applications.
- **Start:** the window starts hidden on the editor's background colour
  and shows once the page has loaded (after 400 ms at the latest), so it
  never flashes white or empty. A second start hands its file to the
  running window and brings it to the front (also out of the minimized
  state).

## One-time setup

### Release PR token

release-please opens the release PR and pushes `Cargo.lock` to it with
the organization secret `RELEASE_PLEASE_TOKEN`: a fine-grained personal
access token, resource owner amigo-labs, for amigo-pincel and
amigo-blinzel, with **Contents** and **Pull requests** read and write.
GitHub then runs CI on the release PR too, and Settings → Actions →
General → "Allow GitHub Actions to create and approve pull requests"
stays **off**.

- Keep the token in the password manager; GitHub shows it only once.
- When it expires, release-please fails with "not permitted to create
  pull requests": regenerate the token and update the organization
  secret. Don't turn the setting back on.
- A repository secret of the same name would shadow the organization's;
  there is none.
- Without any token the workflow falls back to its own `GITHUB_TOKEN`,
  which needs the setting above on and starts no CI on the PR.

### Updater signing key (required)

The desktop apps of amigo-labs (Pincel, amigo-downloader) share one
updater key, minisign key ID `3098504C1538B8F6`, protected by a
password. Its public half is `plugins.updater.pubkey` in
`src-tauri/tauri.conf.json`; the private half and its password are the
**organization secrets** `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (and live in the maintainer's
password manager). Pincel used a key of its own (`313783124C4CF977`)
up to 1.1.0, before any copy was downloaded. 1.1.1 was to switch to the
organization key `5C882412026EA1D4`, but its password was not on record,
so that release was never published; the key was replaced by
`3098504C1538B8F6` (2026-10-27), and 1.1.2 is the first release signed
with the organization's.

- A repository secret of the same name shadows the organization secret.
  amigo-pincel has none, and must not get one.
- The release job refuses to run without the key. Before it publishes,
  it checks that every `.sig` carries the key ID of
  `plugins.updater.pubkey`, so a wrong key stops the release instead of
  shipping updates no installed copy accepts. A wrong password already
  fails `tauri build`.

Keep the private key safe outside GitHub. If it is lost, installed
copies of every app that trusts it accept no further updates. To
replace it (for all apps at once):

1. `pnpm --dir ui tauri signer generate -w ~/.tauri/amigo-labs.key`
   (asks for the new password).
2. In every app, put `~/.tauri/amigo-labs.key.pub` into
   `plugins.updater.pubkey` and ship one release **still signed with the
   old key**: a new key reaches installed copies only through it. For
   that release, set the repository variable `UPDATER_SIGNING_KEY_ID`
   (Settings → Secrets and variables → Actions → Variables) to the old
   key's ID, or the signature check stops it.
3. Then store the new key and password in the two organization secrets
   and delete `UPDATER_SIGNING_KEY_ID`; later releases are signed with
   the new key and checked against the app's public key again.

### macOS signing certificate (optional)

The Mac app is signed with amigo-labs' self-signed code signing
certificate (CN `amigo-labs`), the one amigo-blinzel uses. Gatekeeper
does not trust it, so the first-launch warning stays; it gives the app a
stable identity instead: macOS keeps what the user allowed (access to
Documents, Desktop, Downloads, …) across updates, while an ad hoc
signature changes with every build and asks again.

- The certificate is the **organization secrets** `MACOS_SIGNING_CERT`
  (the .p12, base64) and `MACOS_SIGNING_CERT_PASSWORD`, shared with the
  selected repositories. amigo-blinzel's
  `packaging/macos/create-signing-cert.sh` creates it and sets the
  secrets; to give Pincel access, run it with the full repository list:
  `create-signing-cert.sh --repos amigo-blinzel,amigo-pincel` (asks for
  the .p12's password, needs organization admin rights).
- `release.yml` imports it into a temporary keychain on the macOS
  runner, trusts it there for code signing, and hands its SHA-1 hash to
  `tauri build` as `APPLE_SIGNING_IDENTITY`; Tauri signs the app (with
  the hardened runtime) and the disk image, and the updater archive
  holds the signed app. A step then checks the signature with
  `codesign --verify`.
- Without the secrets the release still runs and the app is ad hoc
  signed, as before.
- Never replace the certificate: a new one makes every Mac ask for its
  permissions again, for every amigo-labs app.

### npm publish (`@amigo-labs/pincel-wasm`)

No secret. The job authenticates through npm's **OIDC trusted
publishing**: npm revoked every classic token in December 2025, and a
granular token of the "Read and write (stage only)" kind — the one npm
steers automation to — may not publish a version at all, which npm
answers with a bare `404 Not Found - PUT`. Direct publishing through
bypass-2FA tokens goes away in January 2027.

One-time setup, in this order:

1. **Publish 1.x.y by hand once.** A trusted publisher is configured in
   the package's settings, so the package has to exist first. With the
   wasm toolchain in place (`wasm-pack`, target `wasm32-unknown-unknown`):

   ```bash
   pnpm --dir ui wasm:build:release
   # the crate disables wasm-pack's bundled binaryen (Cargo.toml), so run
   # wasm-opt the way the job does — without it the tarball is ~16 % larger
   pnpm --package=binaryen dlx wasm-opt -O3 \
     -o crates/pincel-wasm/pkg/pincel_wasm_bg.wasm \
        crates/pincel-wasm/pkg/pincel_wasm_bg.wasm
   cd crates/pincel-wasm/pkg
   npm pkg set "files[]=LICENSE-MIT" "files[]=LICENSE-APACHE"
   npm login   # a two-hour session token, confirmed with 2FA
   npm publish --access public
   ```

   `--access public` is required: a scoped package is private by default.
   Check what goes up with `npm pack --dry-run` first — seven files, about
   400 kB.
2. **Add the trusted publisher.** npmjs.com → the package → Settings →
   Trusted publisher → GitHub Actions, organization/repository
   `amigo-labs/pincel`, workflow **`release-please.yml`**, no
   environment.

   Not `release.yml`, although that is the file holding the `npm
   publish`: npm validates the **entry workflow of the run**, and an
   automatic release enters through `release-please.yml`, which calls
   `release.yml` with `workflow_call`. npm's own
   [troubleshooting](https://docs.npmjs.com/trusted-publishers#troubleshooting)
   spells this out, and it allows one trusted publisher per package
   ([npm/documentation#1755](https://github.com/npm/documentation/issues/1755)
   asks for more). npm does not verify the entry when it is saved — a
   wrong workflow filename surfaces only on the next publish. An entry
   that has not seen a successful publish **expires after two days**, so
   add it when a release is actually due; otherwise delete it, recreate
   it and release again.
3. **Set the repository variable `PUBLISH_NPM` to `true`** (Settings →
   Secrets and variables → Actions → Variables). Without it `publish-npm`
   is skipped, so a release never fails over npm while the trusted
   publisher is not in place.

From then on every release merged through a release PR publishes the
package at the crate version, with a provenance attestation npm attaches
on its own. The OIDC exchange needs `id-token: write` in `publish-npm`
**and** at the call site in `release-please.yml`; a called workflow's
jobs never hold more than the caller grants. npm >= 11.5.1 and Node >=
22.14 are required — the job installs `npm@latest` over the runner
image's npm for that.

A **manual run** of `release.yml` (Actions → Release → Run workflow, the
rebuild path for an existing tag) skips `publish-npm`: the run's entry
workflow is then `release.yml`, an identity the one trusted publisher
cannot match, so the publish could only fail. Push that version with the
by-hand sequence of step 1 instead.

### Web deploy (Cloudflare)

The web editor is deployed by the release, and only by it
(`docs/specs/pincel.md` §15, 2026-11-11): the `web` job builds the
editor (`base: '/'`, into `ui/dist/`), `scripts/web-site.sh` adds the OCR
models (`ocr/`) and `cloudflare/` (`_redirects`, `_headers`, `404.html`,
`app/sw.js`), and the job zips that site as `pincel-web.zip`. After the
release is published, `deploy-web` unpacks exactly that zip into
`ui/dist/` and runs `wrangler deploy` (root `wrangler.toml`, Worker
`amigo-pincel`). The web app therefore always carries the version of the
desktop app.

The Worker serves the editor at **https://pincel.amigo-labs.dev/**; the
old marketing pages (`/features`, `/download`, `/about`, `/embed`,
`/de/…`) redirect to **https://amigo-labs.dev/pincel/**, built from
`docs/site/` (issue #141). The editor's old path `/app/` redirects to `/`,
except `/app/sw.js`: browsers refuse a redirected service-worker script,
so that file is a stand-in worker that removes the old `/app/` precache,
unregisters itself and sends installed copies to `/`. The manifest keeps
the id `/app/`, so those copies stay the same installed app; their
IndexedDB data belongs to the origin and is kept.

One-time setup:

1. Secrets `CLOUDFLARE_API_TOKEN` (an API token with *Account → Workers
   Scripts → Edit*) and `CLOUDFLARE_ACCOUNT_ID` in the repository or the
   organization. Without them `deploy-web` fails with a message and the
   site stays as it was.
2. Disconnect Cloudflare's Git integration from the `amigo-pincel` Worker
   (dashboard → Workers → amigo-pincel → Settings → Build), so pushes to
   `main` no longer deploy. `wrangler.toml` has no build step any more, so
   a build it still started would only fail.
3. `pincel.amigo-labs.dev` stays the *Custom Domain* of the `amigo-pincel`
   Worker (Settings → Domains & Routes).

A deploy between releases (say, a fix to `cloudflare/_headers`): run
`release.yml` by hand for the latest tag; it rebuilds and deploys that
tag. The Tauri build uses the same root base (`ui/vite.config.ts`) and
no service worker.

The wasm optimization step fetches the pinned `binaryen` release (not
Ubuntu's apt package, which breaks wasm-bindgen's externref table) and runs
`wasm-opt -O3` explicitly on both wasm packages. wasm-pack's own bundled
`wasm-opt` is disabled in both crates' `Cargo.toml` because it downloads
binaryen from GitHub at build time, which fails in sandboxed / firewalled
runners.
