# Pincel — Pixel-Art and Image Editor

> **Status:** Draft, Specification v0.1
> **Type:** Living Document
> **Last updated:** 2026-09-06
> **Owner:** Daniel Rück / amigo-labs

---

## 1. Goals & Non-Goals

### 1.1 Goals

Pincel is a pixel-art and image editor in one app: a pixel-art editor at the feature level of Aseprite, focused on **game asset creation**, and next to it a general-purpose, paint.net-style image editor for photos, screenshots, mockups and artwork. It ships as:

- A **standalone Progressive Web App** (PWA, installable, offline-capable)
- A **native desktop app** via Tauri (sharing the same UI codebase)

The two builds share one Svelte UI and the same Rust cores. The native build adds OS file-system integration via Tauri commands; the PWA uses File System Access API with download fallback.

**Two modes (since 2026-09-06).** The app hosts two editors behind one shell: **Pixel mode** (this spec — sprites, frames, palettes, tilemaps, `.aseprite`) and **Image mode**, the general-purpose paint.net-style editor formerly shipped as the sister project `amigo-fineliner` (its tool set is §5.4; its crates live in this workspace as `pincel-image-core` / `pincel-image-wasm`, and the archived sibling's `docs/specs/fineliner.md` holds its original design notes). The mode is a property of the open document: `.aseprite` opens in Pixel mode, PNG / JPEG / WebP / BMP / GIF / TIFF open in Image mode, and the New dialog offers both. The two Rust cores stay separate (different document models and compositing semantics); they share the effects crate, the Svelte shell, file I/O, persistence, PWA and Tauri layers. See §15 (2026-09-06, "Two cores, one shell").

### 1.2 Engine Interop Strategy

Pincel does **not** integrate as a library or plugin into `amigo-engine`. Instead, interop is achieved via the Aseprite file format:

- Pincel reads and writes `.aseprite` files
- `amigo_assets` already imports Aseprite files and supports hot-reloading
- The user opens a file in Pincel, edits it, saves it; the running engine instance reloads automatically

This keeps both projects fully decoupled. Pincel works for Amigo Engine users *and* for anyone else using the Aseprite ecosystem (Godot, LDtk, Unity, custom engines).

### 1.3 Non-Goals (Phase 1)

- No proprietary file format. `.aseprite` is Pixel mode's only source-of-truth format; Image mode keeps layers in OpenRaster (`.ora`).
- No Lua scripting / Aseprite extension API compatibility.
- No plugin system.
- No collaborative / multi-user editing.
- No 3D, no vector graphics, no high-bit-depth (HDR) painting.
- No atlas / sprite-sheet packing — `amigo_assets` does this; Pincel only exports flat PNG sheets when explicitly requested.

---

## 2. Architecture Overview

### 2.1 Workspace Structure

```
amigo-pincel/
├── crates/
│   ├── pincel-core/             Rust library: document model, tools, codecs, compose()
│   ├── aseprite-writer/         Rust library: standalone, publishable, MIT/Apache-2.0
│   └── pincel-wasm/             Rust crate: wasm-bindgen layer, cdylib
├── ui/                          Svelte 5 + Vite + Tailwind 4 + shadcn-svelte
│   ├── src/
│   │   ├── lib/
│   │   │   ├── core/            wasm import + typed API wrappers
│   │   │   ├── render/          WebGPU + Canvas2D adapters
│   │   │   ├── tools/           Tool input handlers (mouse/touch → core)
│   │   │   ├── components/      Panels, dialogs, toolbar, timeline
│   │   │   └── stores/          Svelte 5 runes for app state
│   │   └── routes/
│   ├── static/
│   ├── service-worker.ts
│   └── manifest.webmanifest
├── src-tauri/                   Tauri 2 native shell, uses pincel-core directly
│   ├── src/
│   └── tauri.conf.json
├── docs/
│   └── specs/
│       └── pincel.md            ← this document
├── Cargo.toml                   Workspace root
└── README.md
```

The UI build is consumed by both PWA and Tauri. Tauri loads the same Vite output via its built-in dev server / bundled assets. Native-only features (true file-system access, OS dialogs, recent-files registry) are exposed as Tauri commands that the UI feature-detects at runtime.

### 2.2 High-Level Diagram

```
┌──────────────────────────────────────────────────────────────┐
│                      UI Layer (Svelte 5)                     │
│                                                              │
│  Toolbar │ Canvas Viewport │ Layers │ Timeline │ Palette │   │
│          │                 │ Tilesets │ Slices │             │
│          │                 │                                 │
│          ▼                                                   │
│  ┌───────────────┐         ┌──────────────────┐              │
│  │ Render Adapter│◄────────│ WASM API (typed) │              │
│  │ WebGPU/Canvas2│         └──────────────────┘              │
│  └───────────────┘                  │                        │
└─────────────────────────────────────┼────────────────────────┘
                                      ▼
┌──────────────────────────────────────────────────────────────┐
│                   pincel-core (Rust)                         │
│                                                              │
│  Document ── Layers (Image│Tilemap│Group)                    │
│           ── Frames ── Cels                                  │
│           ── Palette ── Tilesets ── Slices ── Tags           │
│                                                              │
│  Tools (Pencil, Bucket, Line, …) ──► Commands                │
│                                          │                   │
│  Command Bus ◄─────────────── Undo/Redo Stack                │
│                                                              │
│  compose(viewport, zoom) ──► RGBA Buffer                     │
│                                                              │
│  Codec ── aseprite-loader (read) ── aseprite-writer (write)  │
│        ── png export                                         │
└──────────────────────────────────────────────────────────────┘
```

### 2.3 Crate Responsibilities

**`pincel-core`** — pure Rust, `no_std`-compatible where possible (currently `std`-only, but no platform-specific I/O). Knows nothing about files-on-disk or rendering APIs. Codec functions take `Read`/`Write` traits. Render output is a `Vec<u8>` RGBA buffer plus metadata (dirty rect, viewport transform).

**`aseprite-writer`** — independent crate, designed to be published to crates.io alongside (and complementing) `aseprite-loader` / `asefile`. Implements the Aseprite v1.3 format spec for writing. Round-trip tests against `aseprite-loader` ensure compliance.

**`pincel-wasm`** — thin wrapper, exposes `pincel-core` to JS via `wasm-bindgen`. Owns the document state in Rust memory. JS calls methods, receives RGBA buffer views (zero-copy where possible) and event notifications.

**`ui/`** — Svelte 5 application. Imports `pincel-wasm` package built via `wasm-pack`. Uses Svelte 5 runes (`$state`, `$derived`, `$effect`) for reactive state. The render adapter translates document buffers into WebGPU textures or Canvas2D `ImageData` depending on capability detection.

**`src-tauri/`** — Tauri 2 shell. Depends on `pincel-core` directly (no WASM round-trip for native I/O). Exposes Tauri commands for native FS, OS dialogs, recent files, and "open with…" association.

---

## 3. Document Model

The Pincel document model is **isomorphic to the Aseprite v1.3 file format**. Every concept maps cleanly to a chunk type in `.aseprite`. This is a deliberate constraint: it guarantees round-trip fidelity and avoids a translation layer.

### 3.1 Top-Level Types

```rust
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    pub color_mode: ColorMode,
    pub layers: Vec<Layer>,           // Z-order: index 0 is bottom
    pub frames: Vec<Frame>,           // sequential
    pub palette: Palette,
    pub tilesets: Vec<Tileset>,
    pub tags: Vec<Tag>,                // animation tags
    pub slices: Vec<Slice>,
    pub metadata: Metadata,
}

pub enum ColorMode {
    Rgba,                              // 32 bpp
    Indexed { transparent_index: u8 }, // 8 bpp + palette
    Grayscale,                         // 16 bpp (V+A) — rendering Phase 1, editing Phase 2
}
```

### 3.2 Layers

```rust
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub kind: LayerKind,
    pub visible: bool,
    pub editable: bool,
    pub blend_mode: BlendMode,
    pub opacity: u8,                   // 0..=255
    pub parent: Option<LayerId>,       // for group nesting
}

pub enum LayerKind {
    Image,
    Tilemap { tileset_id: TilesetId },
    Group,
}
```

`Sprite.layers` is flat and bottom-first; a group's subtree is one contiguous run right after the group header. `MoveLayer` / `ReorderLayer` move a layer among its siblings; `MoveLayerTo { layer, target, place: Above | Below | Into }` moves it (with its subtree) across groups — next to `target`, sharing its parent, or into the `target` group as its top child — keeping that run contiguous (§15, 2026-10-12).

Cels are stored separately, keyed by `(LayerId, FrameIndex)`:

```rust
pub struct Cel {
    pub layer: LayerId,
    pub frame: FrameIndex,
    pub position: (i32, i32),          // top-left in sprite coords
    pub opacity: u8,
    pub data: CelData,
}

pub enum CelData {
    Image(PixelBuffer),                // RGBA8 or indexed
    Tilemap {
        grid_w: u32,
        grid_h: u32,
        tiles: Vec<TileRef>,
    },
    Linked(FrameIndex),                // points to another cel in same layer
}

pub struct TileRef {
    pub tile_id: u32,                  // index into Tileset
    pub flip_x: bool,
    pub flip_y: bool,
    pub rotate_90: bool,
}
```

`Linked` cels are an Aseprite optimization: identical content across frames is stored once. Pincel must preserve linkage on read and may optionally create links on write (Phase 1: write expanded only; Phase 2: link-on-write).

### 3.3 Frames

```rust
pub struct Frame {
    pub duration_ms: u16,              // per-frame, Aseprite native
}
```

Frame-level data is intentionally minimal. Per-frame cel data lives in the `Cel` map. Slice keys (per-frame slice geometry) are stored on the `Slice` itself, not the frame.

### 3.4 Tilesets

```rust
pub struct Tileset {
    pub id: TilesetId,
    pub name: String,
    pub tile_size: (u32, u32),         // e.g. (16, 16)
    pub tiles: Vec<TileImage>,         // tile 0 is the empty tile
    pub base_index: i32,               // typically 1; tile 0 = empty
    pub external_file: Option<PathRef>,// Aseprite supports shared tilesets
}

pub struct TileImage {
    pub pixels: PixelBuffer,
}
```

Aseprite tile 0 is conventionally the "empty" tile. Pincel keeps this convention to maintain compatibility.

### 3.5 Slices

Slices are named rectangles overlaid on the sprite, optionally per-frame-keyed.

```rust
pub struct Slice {
    pub id: SliceId,
    pub name: String,
    pub color: Rgba,                   // visual color in editor
    pub keys: Vec<SliceKey>,           // sorted by frame
}

pub struct SliceKey {
    pub frame: FrameIndex,             // first frame this key applies to
    pub bounds: Rect,
    pub center: Option<Rect>,          // 9-patch inner rect (optional)
    pub pivot: Option<(i32, i32)>,     // pivot point (optional)
}
```

A slice key applies from its `frame` until the next key's `frame`. This is the Aseprite semantics; do not reinvent it.

### 3.6 Tags

```rust
pub struct Tag {
    pub name: String,
    pub from: FrameIndex,
    pub to: FrameIndex,
    pub direction: TagDirection,
    pub color: Rgba,
    pub repeats: u16,                  // 0 = infinite
}

pub enum TagDirection {
    Forward,
    Reverse,
    Pingpong,
    PingpongReverse,
}
```

Tags are essential for `amigo_animation`'s state-machine consumption. The state machine identifies states by tag name; ensure tag names are validated as identifier-like in the editor (warn on whitespace/special chars).

### 3.7 Palette

```rust
pub struct Palette {
    pub colors: Vec<PaletteEntry>,     // up to 256 for indexed mode
}

pub struct PaletteEntry {
    pub rgba: Rgba,
    pub name: Option<String>,          // Aseprite supports named entries
}
```

A new Pixel-mode document starts with the **DB32** palette (DawnBringer 32, Aseprite's default). The palette is editable through undoable commands: recolour an entry (`SetPaletteColor`, drags merge), append (`AddPaletteEntry`, max 256), remove (`RemovePaletteEntry`) and reorder (`MovePaletteEntry`). In RGBA documents the palette is a swatch set no pixel references; in indexed documents removing or reordering would repaint pixels, so those two are refused until indexed painting lands (Phase 2).

The Palette panel also loads a **preset** — DB32, DB16, PICO-8, Game Boy (four greens), NES (54-colour 2C02 table) — and imports / exports the **GIMP palette** format (`.gpl`: `GIMP Palette` header, optional `Name:` / `Columns:`, `#` comments, `R G B name` rows, at most 256 entries). Both replace the whole palette through one undoable `ReplacePalette`, refused on indexed sprites for the same reason as remove / reorder.

Next to `.gpl` the panel reads and writes Lospec **`.hex`** (one `RRGGBB` per line), **JASC `.pal`** (`JASC-PAL`, `0100`, a count, `R G B [A]` rows) and **PNG palette images** (every distinct non-transparent colour in reading order; exported as a one-row strip of 1 px or 8 px cells) — `codec::palette_formats`, wasm `importPalette` / `exportPalette`. Import detects the format by content (PNG signature → `GIMP Palette` → `JASC-PAL` → hex), so the file extension does not matter; a file without colours, with an unreadable colour line or with more than 256 colours is refused and leaves the palette unchanged. `importGpl` / `exportGpl` stay for the npm API, deprecated (Decision Log 2026-10-29).

Shift+click in the Palette panel selects the contiguous range from the selected entry to the clicked one as the Pencil's shading ramp. The range is transient UI state, never part of the document: a plain click, adding / removing / moving an entry and a preset or import clear it, a recolour keeps it (`shading-ink.md`).

---

## 4. Render Pipeline

### 4.1 The `compose()` Contract

`pincel-core` provides a single composition entry point:

```rust
pub fn compose(
    sprite: &Sprite,
    cels: &CelMap,
    request: &ComposeRequest,
) -> ComposeResult;

pub struct ComposeRequest {
    pub frame: FrameIndex,
    pub viewport: Rect,                // in sprite coordinates
    pub zoom: u32,                     // integer zoom, 1..=64
    pub onion_skin: Option<OnionSkin>,
    pub include_layers: LayerFilter,   // visible-only by default
    pub overlays: Overlays,            // grid, slices, selection marquee
    pub dirty_hint: Option<Rect>,      // for incremental repaint
}

pub struct ComposeResult {
    pub pixels: Vec<u8>,               // RGBA8, len = vp.w*vp.h*4*zoom²
    pub width: u32,                    // viewport.w * zoom
    pub height: u32,
    pub generation: u64,               // monotonic, for the UI to detect staleness
}
```

The function is **pure** with respect to inputs and **must not allocate per-pixel**. It uses pre-allocated scratch buffers stored on the document for compositing. Layer compositing applies blend modes in z-order, then the result is upscaled by zoom (nearest-neighbor) and overlays are drawn on top.

### 4.2 Compositing Strategy

- Convert indexed pixels to RGBA at composite time (palette lookup)
- Apply per-cel opacity and blend mode bottom-up
- Group layers fold their children into a temporary buffer, then blend that buffer into the parent
- Tilemap cels expand to image data via tileset lookup, with flip/rotate flags applied during expansion
- Onion skin renders previous frame at user-defined alpha (default 0.3) tinted red, next frame tinted blue

### 4.3 Dirty-Rect Optimization (Phase 1.5, not blocking MVP)

The document tracks dirty rectangles per-cel. `compose()` accepts a `dirty_hint` and returns only the changed region. The UI render adapter then uploads a sub-rect to the GPU texture instead of the full frame. Skip in initial MVP; revisit when 512×512+ canvases feel sluggish.

### 4.4 UI Render Adapter

The render adapter lives in TypeScript under `ui/src/lib/render/`. Two backends:

**WebGPU backend (`render/webgpu.ts`)**
- Capability detection: `'gpu' in navigator && await navigator.gpu.requestAdapter() !== null`
- Single full-screen quad pipeline, sampling a 2D texture
- Texture upload via `device.queue.writeTexture()` with the RGBA buffer view exposed by `pincel-wasm`
- For pixel-perfect rendering, core composes at the exact zoom (nearest-neighbor in CPU) and GPU just blits. This avoids subpixel sampling artifacts.

**Canvas2D backend (`render/canvas2d.ts`)**
- Used as fallback or when WebGPU is unavailable (Safari pre-GA, restrictive enterprise)
- `ImageData` from the RGBA buffer, drawn via `putImageData`
- Pan/zoom managed by core (same compose contract); Canvas2D does no scaling

A common interface abstracts both:

```typescript
interface CanvasRenderer {
  resize(w: number, h: number): void;
  draw(rgba: Uint8ClampedArray, w: number, h: number): void;
  destroy(): void;
}
```

The adapter chooses the backend at startup; users can force Canvas2D via a setting (debug toggle).

### 4.5 Performance budgets

The budgets are contracts (Decision Log 2026-10-29): every performance change states before → after on the benchmark it targets, a budget once met may not regress by more than 10 %, and benchmarks run outside the 60 s PR gate. The benchmarks, the browser performance script (`ui/e2e-perf/`) and the budget check are specified in `docs/specs/performance-benchmarks.md`; the owning spec is the one whose change is expected to meet the budget.

**Reference machine ("mid laptop"):** a 4-core / 8-thread x86 laptop of the 2021 class (i5-1135G7 / Ryzen 5 5500U class), 16 GB RAM, "balanced" power plan, current stable Chrome. **"4G":** Lighthouse's Slow 4G throttling — 150 ms RTT, 1.6 Mbps down, 750 kbps up. CPU is not throttled.

| Scenario | Budget | Owning spec |
| -------- | ------ | ----------- |
| Brush dab, Image, 3840×2160, 10 layers, any zoom: dab latency (pointer event received → draw call) | ≤ 16 ms | `performance-image-cache` |
| Pan / zoom, Image 4K 10 layers | 60 fps, no recompose while panning | `performance-image-cache` |
| Full recompose, Image 4K 10 layers (wasm, mid laptop) | ≤ 100 ms, off the input path | `performance-image-kernel`, `performance-build-simd` |
| Pixel: pencil drag on 256×256 at zoom 32 | 60 fps, dab latency (pointer event received → draw call) ≤ 8 ms | `performance-input-path` |
| Open a 4K PNG | ≤ 1 s to first paint | measured first; `performance-image-open` if missed |
| Effect preview (Gaussian r = 10) on 4K | proxy ≤ 100 ms, full result ≤ 500 ms, UI never blocks | `performance-background-jobs` |
| Autosave and export of a 4K multi-layer doc | zero UI jank (no frame > 50 ms) | `performance-background-jobs` |
| Cold start (no cache) → start screen interactive | ≤ 1.5 s mid laptop / 4G; warm ≤ 0.5 s | `performance-build-simd` |
| Memory, 4K × 10 layers with 50 undo steps, as `WebAssembly.Memory` `buffer.byteLength` | ≤ 1 GB | `performance-image-undo-memory` |
| Live selection transform drag preview (scale / rotate handle drag), Image 4K, 2048² selection: pointer move → presented frame | ≤ 33 ms (p95) | `image-transform-handles` |
| Move Layer drag preview, Image 4K, 10 layers: pointer move → presented frame | ≤ 33 ms (p95) | `image-move-layer-preview` |

**Regression guard.** On the reference machine the budget check runs in *budget mode*: a budget that has never been met is `pending` and does not fail; from the first run that meets it, a value more than 10 % over it fails. On CI runners it runs in *baseline mode*: each runner is compared with its own last recorded numbers, and more than 10 % worse fails; the budgets are not checked there.

---

## 5. Tool System

### 5.1 Tool Trait

```rust
pub trait Tool {
    fn id(&self) -> ToolId;
    fn cursor(&self, ctx: &ToolContext) -> CursorShape;

    fn on_press(&mut self, pt: PixelPoint, mods: Mods, ctx: &mut ToolContext)
        -> Option<Command>;
    fn on_drag(&mut self, pt: PixelPoint, mods: Mods, ctx: &mut ToolContext)
        -> Option<Command>;
    fn on_release(&mut self, pt: PixelPoint, mods: Mods, ctx: &mut ToolContext)
        -> Option<Command>;
}
```

Tools never mutate the document directly. They emit `Command`s. The command bus applies them and pushes onto the undo stack.

### 5.2 Phase 1 Tool Set (Pixel mode)

| Tool | Behavior |
|------|----------|
| Pencil | Freehand stroke with a square or round brush of size 1–8 (`[` / `]`), hold Shift = constrain to 0/45/90°, optional pixel-perfect (drops L-corner pixels at size 1, off by default); one stroke is one `PencilStroke` undo entry |
| Pencil ink | Simple (paints the color) or Shading: each touched pixel whose color before the stroke is exactly ramp entry *i* becomes entry *i* + 1 (left button) or *i* − 1 (right button), clamped to the ramp, once per stroke; other colors stay. The ramp is the Palette panel's Shift+click range, else the whole palette (§3.7). A fresh session starts Simple (`shading-ink.md`) |
| Eraser | Clears to transparent (RGBA) or transparent-index (Indexed); shares the Pencil's size, shape and pixel-perfect setting |
| Bucket | Paint-fill, contiguous (default) or all-matching, tolerance 0 in MVP |
| Gradient | Shares the Bucket's `G` group. A drag fills the selection (or the target cel, never grown) with a ramp from the foreground color at the start to the background color at the end — linear or radial, dithered with a Bayer 2×2 / 4×4 / 8×8 threshold or split hard at the middle — so only those two colors are written; one `DrawDitherGradient` undo entry. The `t` math is shared with Image mode through `pincel-effects` (`dithered-gradient.md`) |
| Line | Bresenham line between press and release |
| Rectangle | Outline + filled variants, hold Shift = square |
| Ellipse | Midpoint algorithm, outline + filled, hold Shift = circle |
| Eyedropper | Sets foreground color from canvas pixel; hold Alt with any tool for temporary eyedropper |
| Move | Pans canvas with space-drag; moves selection content if active |
| Selection (Rect) | Marquee selection with marching-ants overlay |
| Tilemap Stamp | In tilemap layer: places selected tile from tileset at grid cell |
| Slice Tool | Drags out a new slice rect, drag corners to resize, double-click for properties (name, 9-patch center, pivot) |

### 5.3 Tileset Editor Sub-Mode

When the active layer is a Tilemap, the UI exposes a Tileset Panel showing all tiles in the layer's tileset. Clicking a tile enters "edit tile" sub-mode: the canvas shows that single tile at high zoom, normal image tools (Pencil, Eraser, etc.) operate on it. Returning to the tilemap view auto-updates all instances of that tile in the layer.

Auto-tile-detection (Aseprite's "Auto" mode where painting on the tilemap layer at tile resolution either reuses or creates tiles) is **deferred to Phase 2**. Phase 1 supports manual tile placement and explicit tile editing.

### 5.4 Image mode tool set

Image mode is the paint.net-style editor (§1.1). Its tools live in `crates/pincel-image-core/src/tools/`; the rail, options bar and keys are §9.2 and §9.4. Where a key appears in both modes it means the same thing; a tool only one mode has keeps its key to itself.

| Tool | Key | Behavior |
|------|-----|----------|
| Move | `V` | Three variants: the whole layer, the selected pixels (lifted, leaving transparency, composited back at the offset), or the selection outline alone |
| Pan | `H` | Drags the viewport. The same gesture as Space-drag and middle-drag, as a rail button |
| Zoom | `Z` | Click steps in, Alt+click out; a drag frames the area to fill the viewport |
| Marquee | `M` | Rectangle and ellipse selection, with a feather radius |
| Lasso | `Q` | Freehand and polygonal; the polygon closes on the first vertex, a double-click or Enter |
| Magic Wand | `W` | Contiguous or global color selection with a tolerance, sampling the layer or the composite |
| Brush | `B` | Hard round / soft round / flat tip, size, hardness, opacity, pressure size / opacity, nib angle following tilt |
| Eraser | `E` | To transparent, or to the background color |
| Recolor | `R` | A brush that writes only where it finds the background color, within a tolerance, and paints the foreground there |
| Smudge | `S` | Carries the color under the tip along the stroke. Strength governs how far: 0 changes nothing, 1 drags one color the whole way |
| Clone Stamp | `C` | Ctrl / ⌘+click (or *Set source*) sets a source; strokes copy the pixels at the offset fixed by the first stroke, from the layer or the composite as they were at the press (feature spec `clone-stamp.md`) |
| Paint Bucket | `G` | Flood fill, contiguous or global, with a tolerance, sampling the layer or the composite |
| Gradient | `N` | Linear / reflected / radial / conical / diamond / spiral (clockwise, counter-clockwise) ramp along the drag, in the Color or Transparency channel |
| Eyedropper | `I` | Samples 1 / 3 / 5 / 11 / 31 px from the layer or the composite |
| Line / Curve | `L` | A line through up to 64 points (control points added on the live line, a smooth curve through them), Round / Flat / Arrow caps per end, with the shape style (width, five dash patterns, anti-alias); feature spec `image-shapes-curves.md` |
| Shapes | `U` | Rectangle, rounded rectangle, ellipse, regular polygon, triangle, diamond, star, block arrow, heart and callout, as outline / fill / both; feature spec `image-shapes-curves-shapes.md` |
| Text | `T` | Rasterised on commit, with alignment, faux bold / italic and anti-alias |

All selection modes combine with Shift (add), Alt (subtract) and both (intersect), and every pixel tool is bounded by the active selection, feathered edges included.

**Copy, Cut and Paste** (both modes, Decision Log 2026-10-29; feature spec `copy-cut-paste.md`). Edit ▸ Copy (Ctrl+C / ⌘C) puts the active layer's pixels inside the selection's bounding box on the system clipboard as PNG — the whole layer without a selection; pixels outside the selection are transparent, feathered edges scale alpha by coverage. Copy Merged takes the same region from the composite of the visible layers; Cut (Ctrl+X / ⌘X) copies and then clears the pixels in one undo step. In Pixel mode an image layer copies its own cel on the current frame (indexed cels through the palette), a group or tilemap its rendered pixels; Cut on a group or tilemap is refused. Pincel also keeps the last copy in-app (pixels, canvas origin, source document), used when the system write failed or the clipboard holds no image. Edit ▸ Paste (Ctrl+V / ⌘V) puts the clipboard image on a new layer above the active one in one undo step: Pincel's own copy pasted into the document it came from lands where it was copied from; anything else at the canvas position at the top-left of the visible viewport, clamped to non-negative coordinates and, on an axis where it fits, shifted to lie fully inside. When the image is wider or taller than the canvas, a dialog asks first, like paint.net: *Expand canvas* grows the canvas to cover it at its position (anchored top-left, within the mode's size limits), *Keep canvas size* crops it to the canvas, *Cancel* drops it. Pasting into an indexed Pixel sprite is refused with a notice (indexed painting is Phase 2). File ▸ Import PNG as layer is the same single-step paste, on top of the stack at the origin.

Not implemented: custom or textured brushes. Selection arithmetic beyond the four modes (saving a selection, transforming one) is Phase 2 (§13).

---

## 6. Command / Undo System

### 6.1 Command Pattern

```rust
pub trait Command: Send {
    fn apply(&mut self, doc: &mut Sprite, cels: &mut CelMap);
    fn revert(&mut self, doc: &mut Sprite, cels: &mut CelMap);
    fn merge(&mut self, next: &Self) -> bool { false }
}
```

`merge` returns true if the next command of the same kind can be coalesced (e.g., consecutive pencil strokes within the same press-drag-release sequence become one undo entry).

### 6.2 History

Linear undo stack with a configurable cap (default 100 entries). No branching history in MVP. On document save, the history is **not** cleared — the user can undo across saves until app close. Optional: persist history into the `.aseprite` user-data chunk for cross-session undo (Phase 2).

### 6.3 Diff Granularity

Image-cel commands store **dirty-rect deltas** (the bounding box of changed pixels plus before/after pixel data for that rect), not full cel snapshots. This keeps memory bounded for large canvases. Tilemap commands store affected `(grid_x, grid_y) → (old_tile, new_tile)` lists.

---

## 7. File I/O

### 7.1 Aseprite Read

Use **`aseprite-loader`** (`docs.rs/aseprite-loader`) as the primary parser. Rationale: zero-copy, MIT/Apache, actively maintained, supports format v1.3 including tilemaps and slices.

A thin adapter in `pincel-core::codec::aseprite_read` translates parser output into Pincel's `Sprite` model. Unsupported chunks (custom user-data extensions, future Aseprite versions) are preserved as opaque blobs and round-tripped on save (`unknown_chunks: Vec<RawChunk>` on each carrier type).

Fields Pincel does not edit but must not lose on open → save (implemented 2026-10-11): the header's pixel aspect ratio and grid (`Metadata::pixel_ratio` / `grid`; `color_count` is re-derived from the palette size), layer flag bits beyond visible / editable (`Layer::extra_flags`), the cel z-index (`Cel::z_index`, stored but not yet applied by `compose()`), and user data — text note, colour and property maps — on the sprite, layers, cels and tags (`UserData`). Property maps are kept as the opaque on-disk block (`UserData::properties`, read by a small chunk walk of our own, written back verbatim); a tag direction byte above 3 is kept in `Tag::raw_direction`, plays as forward and is written back until the direction is edited. The External Files chunk (`0x2008`) is kept as `Metadata::external_files` (type byte as read); user data on a tileset and on its tiles as `Tileset::user_data` / `tile_user_data` (sparse by tile id); a slice's note text and property maps as `Slice::user_data`, next to its overlay `color`. Still open: *resolving* an external palette or tileset (a tileset stored only in another file is still refused on open, Phase 2) and the general opaque-chunk mechanism above.

### 7.2 Aseprite Write

Implemented in the **`aseprite-writer`** crate (see Section 8). `pincel-core::codec::aseprite_write` produces a byte stream consumable by `Write`.

### 7.3 PNG Export

Two modes:

- **Single frame**: current frame composited and saved as PNG
- **Sprite sheet**: all frames laid out in a grid (rows/cols configurable, packed left-to-right top-to-bottom by default)

Sprite-sheet export emits an optional sidecar JSON describing frame durations, tags, and slice rects. Format follows Aseprite's `--data` JSON output for ecosystem compatibility (LDtk, Phaser, etc. consume this format).

Both take an integer scale 1–10 (feature spec `scaled-export.md`, Decision Log 2026-10-29): the frame or sheet is composed at zoom 1 and upscaled nearest-neighbour, capped at 16384 px per edge; the sheet JSON describes the scaled sheet as Aseprite's `--scale` does (geometry ×N, `meta.scale` `"1"`). The wasm `exportPng` / `exportAtlas` take the scale as an optional trailing argument.

### 7.4 Engine Build Pipeline

Pincel does **not** export to `.ait` directly. The engine's existing `amigo_assets` pipeline reads `.aseprite` files and produces engine-internal formats. Pincel's only contract with the engine is: produce a valid `.aseprite` file at a known location.

### 7.5 Animated export

Pixel mode exports an animation (all frames, or one tag played in its direction) as **APNG** or **GIF** (feature spec `animated-export.md`, Decision Log 2026-10-29). Every frame is composed at zoom 1 over the full canvas, upscaled by an integer nearest-neighbour factor 1–10 (16384 px per-edge cap, shared with `scaled-export.md`) and encoded one at a time, so memory stays bounded by one scaled frame plus the output.

- **APNG** (`png` 0.18): keeps the `.png` extension; full-canvas frames with `dispose_op = None` and `blend_op = Source`, delay `duration_ms / 1000`, play count 0 for forever.
- **GIF** (`gif` 0.14): one 8-bit palette per frame, exact when the frame's opaque colours plus one transparent entry fit 256 entries, quantized otherwise; alpha below 128 is transparent; delay in hundredths of a second, at least 2; disposal to background. A loop count N means N plays in total (NETSCAPE2.0 loop count N − 1, no block for N = 1, 0 for forever).

Animated WebP and video are deferred (no encoder in the workspace).

### 7.6 Image-mode save

Save writes back to the opened file in its own format (PNG, JPEG, lossless WebP, BMP, TIFF — detected from the content at open), under its own name, through its FSA handle / Tauri path when there is one. A document with more than one layer, a hidden layer, or a layer whose opacity or blend mode would be lost, first asks "Flatten image?" (*Flatten*, *Save as .ora…*, *Cancel*, "Don't ask again for this document"); Flatten writes the flattened composite and the open document keeps its layers. JPEG asks its quality once per document. GIF and formats without an encoder go to Save As with a notice. New documents and opened `.ora` files save as OpenRaster. Save As offers every writable format. Decision Log 2026-10-29; feature spec `save-original-format.md`.

Image mode also opens 8-bit RGB Photoshop files (`.psd`) with an in-crate reader (`pincel-image-core/src/codec/psd.rs`): raster layers at their bounds with name, opacity, blend mode and visibility, section dividers as groups, unrepresentable content dropped with one notice, and the flattened composite when the layer section is unusable. PSB, 16 / 32-bit and non-RGB files are rejected. PSD is never written: Save goes to Save As with `.ora` preselected. Decision Log 2026-10-29; feature spec `psd-import.md`.

---

## 8. Crate: `aseprite-writer`

A standalone, publishable Rust crate. Lives in the Pincel workspace but has no Pincel dependencies — it exposes the Aseprite types directly.

### 8.1 Goals

- Implement Aseprite v1.3 file format **writing**
- Spec source: <https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md>
- License: MIT OR Apache-2.0 (matches `aseprite-loader`)
- Round-trip tested against `aseprite-loader`: read file → re-write → read again → assert equivalent

### 8.2 API Sketch

```rust
pub struct AseFile { /* matches loader's data model */ }

pub fn write<W: Write>(file: &AseFile, out: &mut W) -> Result<(), WriteError>;

pub struct WriteOptions {
    pub compression: Compression,      // Zlib (default), None
    pub link_identical_cels: bool,     // optimize file size (Phase 2)
}
```

### 8.3 Required Chunks (Phase 1)

| Chunk | Hex | Purpose |
|-------|-----|---------|
| Old Palette | 0x0004 | Compatibility (legacy palette) |
| Layer | 0x2004 | Layer metadata |
| Cel | 0x2005 | Image and tilemap cel data |
| Color Profile | 0x2007 | sRGB declaration |
| External Files | 0x2008 | Reference external tilesets |
| Tags | 0x2018 | Animation tags |
| Palette | 0x2019 | Modern palette with names + alpha |
| Slice | 0x2022 | Slice rectangles + 9-patch + pivot |
| Tileset | 0x2023 | Tile pixel data |
| User Data | 0x2020 | Round-trip preservation |

Compression: Zlib for cel pixel data (matches Aseprite default). Use the `flate2` crate.

### 8.4 Test Strategy

- Fixture-based: a `tests/fixtures/` directory with diverse `.aseprite` files (RGBA, indexed, with tilemaps, with slices, with linked cels, with all blend modes)
- For each fixture: load with `aseprite-loader`, write with `aseprite-writer`, load again, assert structural equality
- Property-based fuzzing (via `proptest`) on randomly-generated documents for serialization robustness
- A separate test verifies the actual Aseprite application can open Pincel-written files (manual gate, run before each release)

---

## 9. UI Architecture

### 9.1 Stack

- **Svelte 5** with runes (`$state`, `$derived`, `$effect`) for reactivity
- **Vite** as bundler
- **Tailwind 4** for styling
- **shadcn-svelte** for components (copied into project, not a runtime dependency)
- **wasm-pack** to build `pincel-wasm` as an npm-importable package

### 9.2 Layout

```text
┌────────────────────────────────────────────────────────────────────────┐
│ App bar: Pincel · File Edit Select Image Layer [Frame] Effects         │
│   Adjustments View [Tools] [Help] · undo / redo ·  search · panels     │
├────────────────────────────────────────────────────────────────────────┤
│ Tab bar: one tab per open document (mode icon, name ●, close) · New    │
├──────┬────────────────────────────────────────────────┬────────────────┤
│ Tool │ Options bar: variants of the active tool group │  Colors        │
│ rail │ + that tool's options                          ├────────────────┤
│      ├────────────────────────────────────────────────┤  Palette       │
│      │                                                ├────────────────┤
│      │            Canvas viewport                     │ Layers|History │
│      │           (WebGPU / Canvas2D)                  ├────────────────┤
│      ├────────────────────────────────────────────────┤ Preview|Tiles… │
│      │ Timeline: transport · frames · tags · onion    │ [Generate|Asst]│
├──────┴────────────────────────────────────────────────┴────────────────┤
│ Status: notice or tool · pointer · doc size · frame · [− zoom ▾ +]     │
└────────────────────────────────────────────────────────────────────────┘
```

The frame runs from general to specific, top to bottom: app, document, tool, canvas, status (`frame-layout`, Decision Log 2026-11-25). The app bar holds the menus, Undo / Redo, a command search control (the Ctrl+K palette) and the panels toggle — no document name, unsaved marker or mode badge: the tab shows them. App bar, tab bar and status bar span the window. The status bar is the same in both modes: a notice or the active tool's name, the pointer position, the document size, the frame (Pixel) and the zoom control, whose value opens a list (Fit to Window, the powers of two in the mode's range). On a phone there is no status bar and the zoom control floats over the canvas corner. The macOS desktop app, which draws no menus, puts the tabs into the app bar's row. Version and render backend are in the About dialog.

Both modes share this frame (`ui/src/lib/components/layout/`); Image mode lists the panels and menus it has (Colors, Layers and History, in the desktop app also Generate and Assistant; no Frame menu, no timeline). Panels are collapsible and their collapse state and sidebar visibility persist per mode (IndexedDB prefs). View ▸ Panels switches each panel on and off, the Timeline included, and Reset Panels brings all of them back in their first-use state (`panel-visibility`); which panels are removed is stored with the layout. The sidebar holds fixed blocks (`sidebar-tab-groups`): Colors and Palette (Pixel) are single panels, the others are tabs of a group — Layers | History, Preview | Tilesets | Slices (Pixel) and, in the desktop app, Generate | Assistant. A group's header is a tab list with a collapse control; only the active tab's panel is on the page, the others stay mounted and keep their state; the active tab and the collapse state persist per mode. On first use Layers and the Assistant are the active tabs and Preview | Tilesets | Slices is collapsed. The phone's bottom sheet keeps one tab per panel. The tool rail groups variants of one tool — the six shapes, the two marquee shapes, the two lasso kinds — behind one button; the options bar shows the group's variants as a segmented control, so no variant needs a long-press; a right-click, a 500 ms hold or Shift+F10 on a group button also opens a flyout listing the variants (`tool-variant-flyout`). Thin separators split the rail into sections — navigate, select, paint, fill & color, draw, and in Pixel mode sprite (Stamp, Slice) — from one group-id → section map shared by both modes (`ui/src/lib/components/layout/tools.ts`); each mode lists its groups so that a section's groups sit together. Icons are inline SVG strokes (`ui/src/lib/components/icons/`), colors come from one set of `pc-*` theme tokens. Buttons share one look (`.panel-btn` and `Button.svelte`: default, primary, ghost, danger; hover, pressed, focus, disabled, busy), a toggle that is on and the active tool share the accent state, and one tooltip layer shows every `title` in the theme with its shortcut as a keycap (Decision Log 2026-11-10). A Help menu (About Pincel, and in the desktop app the updater's manual check and its auto-install toggle) closes the bar wherever the OS draws no native menu bar — the web build and the Windows / Linux desktop app. On macOS the frame draws no menus at all: the native menu bar mirrors them, with About and the updater in its App menu (§11.3, `macos-native-menu`).

**Responsive layout.** The frame restructures at Tailwind's `sm` / `lg` widths:

| Window | Menus | Tools | Panels |
|--------|-------|-------|--------|
| ≥ 1024 px (desktop) | menu bar | vertical rail | docked sidebar, toggleable |
| 640–1023 px (tablet) | menu bar (scrolls if needed) | vertical rail | drawer over the canvas |
| < 640 px (phone) | ☰ sheet with every menu | horizontal strip at the bottom | bottom sheet, one tab per panel (timeline included) |

**Preview panel.** Pixel mode only, the first tab of the Preview | Tilesets | Slices group below Layers | History, which starts collapsed: the animation at 1×, 2×, 4× or Fit, played on its own loop (play / pause in the panel header) through the timeline's loop tag and frame durations, while the main canvas stays on the current frame and keeps taking strokes. Paused, it shows the current frame. It composites through wasm `composeFrame(frame, zoom, false)`, so it never shows onion-skin ghosts, and recomposes only when the shown frame or the document changes; collapsing the panel stops its playback (`docs/specs/animation-preview.md`, Decision Log 2026-10-29).

**Layers panel.** Both modes render the same panel (`ui/src/lib/components/layers/`): each row has a drag grip (pointer events, so it works with touch and pen; arrow keys on a focused grip), visibility, lock, a thumbnail, the name and a rename button; the active layer's opacity and blend mode sit below the list. Pixel mode lists layers as a tree — a group's header above its indented children — tags tilemap / group rows, and lets a drag cross groups: the outer quarters of a row drop above / below it, a group's middle drops into it (Alt+← / → on a grip: out of / into a group); Layer ▸ New Group adds an empty group. A locked layer — or one inside a locked group — refuses pixel edits with a status-bar notice. Layer ▸ Rename… opens the same rename dialog in both modes.

**Colors.** Both modes have a foreground and a background color. The left button paints with the foreground, the right button with the background (pencil, fill, line, shapes; the eyedropper samples into whichever button it was pressed with); filled shapes use the other color for their interior. `X` swaps, `D` resets to black / white; right-clicking a palette swatch sets the background. A click on a swatch opens Pincel's own color picker in a popover (S/V area, hue and alpha sliders, `#RRGGBB[AA]` hex, R / G / B / A fields, the mode's recent colors), the same in both modes and on every OS; both colors carry alpha in both modes (`color-picker`).

The layout above is the Pixel-mode editor. It is mounted by a thin shell (`ui/src/App.svelte`) that also owns the start screen (New pixel sprite / New image / Open / Recents — the two New cards open in place as an accordion with the canvas size and Create, no dialog on top), the New-document dialog with a mode choice (File ▸ New… from an editor), an "Open like this on startup" checkbox on each New card and in the New dialog (at most one mode at a time: the next launch skips the start screen and opens an empty document of that mode and size), a New image size taken from the image on the clipboard when there is one (like paint.net), file-type detection on open, and the Tauri menu bridge. Image mode mounts its own editor (`ui/src/modes/image/`) in the same slot; only one editor is mounted at a time, so the two keyboard maps never overlap.

### 9.3 WASM Boundary Contract

**State stays in Rust.** The UI never holds a serialized document. It calls thin methods:

```typescript
import init, { Document } from '@amigo-labs/pincel-wasm';

await init();
const doc = new Document(64, 64);
doc.applyTool('pencil', x, y, 0xff0000ff); // 0xRRGGBBAA, single pixel
doc.beginStroke(tool, color, size, shape, pixelPerfect); // Pencil / Eraser gesture
doc.setStrokeMirror(axisX2, axisY2);      // optional symmetry axes (half pixels), before the first strokeTo
doc.setStrokeWrap(wrapX, wrapY);           // optional tiled-mode wrapping, before the first strokeTo
doc.strokeTo(x, y, pressure);             // per pointer sample (pressure optional); one undo entry
doc.strokeToBatch(xy, pressure);          // all samples of one animation frame (Int32Array x0,y0,…; Float32Array, empty = full)
doc.endStroke();                           // on pointer-up
const frame = doc.compose(0, 1);           // frame index, zoom 1..=64
//  ^ frame.pixels is a fresh Uint8Array copy (RGBA8, row-major) on each read
```

Every byte getter (`ComposeFrame.pixels`, `saveAseprite()`, `exportPng()`, `AtlasExport.png`) returns a fresh copy. JS can change it without affecting the document or later reads.

The UI pulls events via:

```typescript
const events = doc.drainEvents();
// event kinds: dirty-rect, dirty-canvas, selection-changed (new kinds are only appended)
```

A Pencil / Eraser press-drag-release is one gesture: `beginStroke(tool, color, size, shape, pixelPerfect)` (`tool` `"pencil"` / `"eraser"`, `size` 1–8, `shape` `"square"` / `"round"`) starts it, `strokeTo(x, y, pressure?)` stamps the brush along the straight line from the previous point (out-of-canvas pixels are skipped; an optional pen pressure 0–1 scales each stamp to max(1, round(size × p)), interpolated between points, absent = 1), and `endStroke()` closes it. The whole gesture is one `PencilStroke` command and one undo entry (Decision Log 2026-10-29). Shift constraint is resolved in the UI before the point is sent. Before the first `strokeTo`, `setStrokeMirror(axisX2?, axisY2?)` mirrors the gesture across a vertical and / or horizontal axis in half pixels (column x mirrors to axisX2 − 1 − x) and `setStrokeWrap(x, y)` wraps it across the canvas edges for tiled mode; a stamp on the canvas outside the target cel grows the cel within the same undo entry (feature spec `symmetry-tiled-mode`, Decision Log 2026-10-29).

`drainEvents()` is called every frame (RAF-driven). Stores update from events; views re-render via Svelte reactivity. The full package contract, including errors and the event fields, is the feature spec `docs/specs/wasm-npm-api.md`.

### 9.4 Input Handling

Mouse and pen input is captured with the full `PointerEvent` API (pressure, tilt, pointer-type) on the stage — the canvas and the editor area around it — so a selection gesture can start beside the canvas and still reach its edge pixels; tools that change pixels ignore a press that starts off the canvas (`pixel-selection-move` AC-21 – AC-24, `image-editing` AC-29 – AC-32). Touch input is supported with two-finger pan/zoom. Keyboard shortcuts are defined in a single `shortcuts.ts` map (`ui/src/lib/shell/shortcuts.ts`) that mirrors Aseprite's defaults where reasonable and is shared by both modes: the same key means the same thing in Pixel and Image mode, menus and tooltips print their hints from it, and each editor binds the actions it has. Tool keys select a tool group and repeated presses cycle its variants: `V` move, `M` marquee, `Q` lasso, `W` magic wand, `B` pencil / brush, `E` eraser, `G` fill, `I` eyedropper, `L` line, `U` shapes, `T` text, and in Image mode `H` pan, `Z` zoom, `R` recolor, `S` smudge, `N` gradient (§5.4). A key a mode has no group for does nothing there rather than meaning something else. Bare `+` / `-` / `0` / `1` zoom in, out, to fit and to 1:1; Space-drag pans; `[` / `]` resize the brush; `,` / `.` / Enter step and play frames. Help ▸ Keyboard Shortcuts and `Ctrl+/` (⌘/ on macOS) open an overview of every shortcut and pointer gesture of the current mode, generated from the same map plus the actions and tool groups the editor binds, so it can't drift from the keys (`ui/src/lib/shell/shortcut-list.ts`, feature spec `shortcut-overview`). The same dialog rebinds any action or tool-group key (Change, Reset, Reset all, JSON export / import; feature spec `power-user-shortcuts-keymap`): user overrides sit on top of the defaults in the IndexedDB pref `keymap`, stored with the platform-neutral `mod`, and every hint, tooltip and key handler reads the effective map; rebound native-menu actions reach the macOS menu through `set_menu_accelerators`. On macOS the desktop app's native menu owns the accelerators it shows — every ⌘ / ⌃ / ⌥ chord of a mirrored editor entry, and open / save / export / undo / redo / the shortcut overview also while a text field has focus — so they never fire twice (`macos-native-menu`); on Windows, Linux and the web the editors bind them themselves. The gate is `hasNativeMenu()` (`ui/src/lib/platform/`), not `isTauri()`.

Default keymap (Ctrl is ⌘ on macOS; feature specs `power-user-shortcuts-coverage`, `shortcut-overview`, `pixel-grid`). No default is a chord a browser tab cannot capture (Ctrl+N / T / W with or without Shift, Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+R, F5); keys only the desktop app can take are bound only there. Chords whose typed character depends on the layout (Shift+digit, Alt+[ / ], Alt+N, Ctrl+Alt+E, which Windows reports as AltGr) match the physical key (`KeyboardEvent.code`). Action chords are matched before tool keys, so Shift+N / H / V never select a tool group.

| Area | Action | Keys | Modes |
| ---- | ------ | ---- | ----- |
| File | Open / Save / Save As | Ctrl+O / Ctrl+S / Ctrl+Shift+S | both |
| File | Export (PNG) / Export Sprite Sheet | Ctrl+E / Ctrl+Alt+E | both / Pixel |
| Edit | Undo / Redo | Ctrl+Z / Ctrl+Shift+Z, Ctrl+Y | both |
| Edit | Cut / Copy / Paste / Paste as New Image | Ctrl+X / Ctrl+C / Ctrl+V / Ctrl+Alt+V | both |
| Edit | Delete selection | Delete, Backspace | both |
| Select | Select All / Deselect / Invert | Ctrl+A / Ctrl+D / Ctrl+Shift+I | both |
| Layer | New / Duplicate / Delete layer | Shift+N / Ctrl+J / Ctrl+Shift+Delete | both |
| Layer | Merge Down | Ctrl+Shift+E | both |
| Layer | Select layer above / below | Alt+↑ / Alt+↓ | both |
| Layer | Flip layer horizontally / vertically | Shift+H / Shift+V | both |
| Image | Rotate image 90° CW / CCW | Ctrl+R / Ctrl+Shift+R (desktop app only) | both |
| Frame | New frame / previous / next / play | Alt+N / `,` / `.` / Enter | Pixel |
| View | Zoom in / out / fit / 1:1 | `+` / `-` / `0` / `1` | both |
| View | Grid / pixel grid | Ctrl+' / Ctrl+Shift+' | Pixel |
| View | Toggle UI (tool rail, options bar, panels) | Tab while the canvas stage has focus | both |
| Help | Keyboard Shortcuts | Ctrl+/ | both |
| Help | Command palette: search every menu command and tool, with its shortcut (`power-user-shortcuts-palette`) | Ctrl+K | both |
| Colors | Swap / default colors | X / D | both |
| Colors | Next / previous palette color | Alt+] / Alt+[ | Pixel |
| Brush | Smaller / larger | `[` / `]` | both |
| Brush | Opacity 10 % … 90 % / 100 % | Shift+1 … Shift+9 / Shift+0 | Image |
| Tools | Tool groups | the letters above | per mode |

Touch and pen have no keyboard, so the editor frame shows two latching toggles, Shift and Alt, on touch-first devices (and once a touch or pen pointer touches the stage). Tool code asks `shiftHeld(e)` / `altHeld(e)` (`ui/src/lib/shell/modifiers.svelte.ts`), so a latched toggle and a held key mean the same: Shift squares shapes, snaps lines and Pixel-mode Pencil / Eraser strokes to 45°, adds to a selection; Alt subtracts; both intersect.

Pincel honours "reduce motion" (Decision Log 2026-10-29, feature spec `reduced-motion.md`): while the system asks for `prefers-reduced-motion: reduce` (followed live) or Edit ▸ Settings… ▸ Reduce motion is checked (an IndexedDB pref that can only add the request, never force motion on), the selection outline and the other marching outlines stand still and UI transitions and animations finish instantly; frame playback and the animation preview are content and keep running. Both editors and the shell read one flag, `motion.reduced` in `ui/src/lib/motion.svelte.ts`.

### 9.5 Language

The UI ships in six languages: English, German, Spanish, Japanese, French and Portuguese (Brazil) (`en`, `de`, `es`, `ja`, `fr`, `pt-BR`; docs/specs/more-languages.md). Strings live in a typed dictionary under `ui/src/lib/i18n/` — `en.ts` defines every key, other locales are typed against it so a missing translation fails the type check — and components read them through `t(key, params)`, which follows the reactive locale. Count messages use a small ICU subset, `{n, plural, one {# file} other {# files}}`, resolved with the locale's plural rules (`Intl.PluralRules`); percentages, decimals and dates shown as text use `Intl` in the active locale (`percent`, `decimal`, `dateTime`). The first launch follows the browser language list: the first entry matching a supported locale by full tag, then by base language (any `pt-*` → `pt-BR`), else English; the choice made on the start screen or under Edit ▸ Settings… ▸ Language is stored in the IndexedDB `prefs` store and wins from then on. The macOS desktop app rebuilds its native menu in the same language (`set_menu_language`, labels in `src-tauri/src/menu_labels.rs`, English for an unknown code); on Windows and Linux there is no native menu and the command is a no-op. File formats, layer names and other document content are never translated.

---

## 10. PWA-Specific

### 10.1 Service Worker

`vite-plugin-pwa` with the `injectManifest` strategy. The service worker precaches the WASM bundle, UI assets, and Tailwind CSS. Documents are NOT cached by the service worker — they live in IndexedDB. The desktop app registers no service worker: its assets ship inside the binary, and WebView2 cannot update a worker served from Tauri's custom protocol (Decision Log 2026-10-30).

### 10.2 File System

- **Modern browsers (Chrome, Edge, Opera)**: File System Access API (`showOpenFilePicker`, `showSaveFilePicker`). User grants per-file or per-directory access; Pincel can save in place.
- **Firefox / Safari**: download fallback. Open via `<input type="file">`, save via `Blob` + anchor download.
- **Capability detection**: feature-flag the UI; show "Save" vs "Save As (download)" labels accordingly.

### 10.3 Persistence

- **IndexedDB**: autosave snapshots every 30 seconds, recent-files registry, settings/preferences
- Each document gets a stable UUID; autosave snapshots are keyed by `(doc_uuid, timestamp)`
- On open, Pincel checks for unsaved changes from a previous session and offers recovery
- Both modes run the same session (`ui/src/lib/idb/autosave-session.svelte.ts`): a clean document (undo depth at the last save) is never written; a save or a fresh open drops the document's snapshots; a **recovered document counts as unsaved** and keeps its snapshot until the user saves; discarding the last listed snapshot closes the Recovery dialog
- Exception (§7.6): an Image-mode Save that flattens a layered document into its file marks the document saved but does not drop its snapshot — it writes a fresh one, so recovery still restores every layer

### 10.4 Threading

Initial MVP: single-threaded WASM. `compose()` runs on the main thread. Acceptable up to ~512×512 canvases at zoom ≤ 16.

Phase 2: move heavy operations (full-canvas compose, large-area paint-fill, filters) to a Web Worker via `comlink`. Requires `SharedArrayBuffer` for zero-copy texture upload, which requires COOP/COEP headers on the hosting. Document this in deployment notes.

---

## 11. Tauri-Specific

### 11.1 Stack

Tauri 2, WebView2 / WKWebView / WebKitGTK depending on platform. The bundled UI is the same Vite output as the PWA build; Tauri loads it from `dist/`.

### 11.2 Native Commands

Defined in `src-tauri/src/commands.rs`:

```rust
#[tauri::command]
async fn open_file(path: String) -> Result<DocumentDto, String>;

#[tauri::command]
async fn save_file(path: String, doc: DocumentDto) -> Result<(), String>;

#[tauri::command]
async fn recent_files() -> Vec<RecentFile>;

#[tauri::command]
async fn show_open_dialog() -> Option<String>;

#[tauri::command]
async fn show_save_dialog(suggested_name: String) -> Option<String>;
```

The native build uses these instead of the File System Access API. `pincel-core` is a direct Cargo dependency of `src-tauri/`, so commands can call codec functions without WASM round-trip.

### 11.3 OS Integration

- File-association: register `.aseprite` and `.ase` (with user opt-in on first launch)
- Recent-files in OS jump lists (Windows) / dock menu (macOS)
- Native menu bar **on macOS only** — there it is the screen's menu bar, not a second row inside the window, and the App menu with Quit / About is a platform requirement. Windows and Linux show the in-app menu bar alone (Help included). On macOS the native bar is the *only* menu bar: while an editor tab shows, it lists the App menu (About, Check for Updates…, Settings…, Services, Hide, Quit), the active editor's menus mirrored from the renderer's menu data, then Help; the editor's top bar keeps title, mode badge and quick buttons but draws no menus. The start screen keeps a fixed native menu (feature spec `macos-native-menu`, Decision Log 2026-11-18). Both Help menus open the Keyboard Shortcuts overview (§9.4); the native item carries the ⌘/ accelerator.

### 11.4 Capability Detection in UI

```typescript
function isTauri(): boolean {
  if (typeof window === 'undefined') return false; // SSR guard
  const w = window as Window & {
    __TAURI_INTERNALS__?: unknown;
    __TAURI__?: unknown;
  };
  return (
    typeof w.__TAURI_INTERNALS__ !== 'undefined' ||
    typeof w.__TAURI__ !== 'undefined'
  );
}

const fs = isTauri() ? tauriFsAdapter : webFsAdapter;
```

Single FS interface, two adapters. UI never branches on platform beyond this.

Tauri 2 exposes the runtime as `__TAURI_INTERNALS__`; the legacy
`__TAURI__` global is checked only as a v1 fallback. `typeof … !==
'undefined'` is used instead of `'x' in window` so the check reports
false when the property exists but the runtime hasn't populated it
yet. The probe lives in
[`ui/src/lib/platform/index.ts`](../../ui/src/lib/platform/index.ts).

---

## 12. Engine Integration Path

No code-level integration. Workflow:

1. Developer runs `cargo run` on their Amigo Engine game
2. Developer opens `assets/sprites/player.aseprite` in Pincel
3. Edits, saves
4. `amigo_assets` hot-reload watcher detects file change
5. Engine reloads the sprite, animation state machine picks up new tag data, tilemap layer updates, slices update collision rects

This requires no Pincel awareness in the engine. The contract is the file format.

If hot-reload coupling needs to be tighter in the future (e.g., live-editing while the game runs in a window next to Pincel), the engine could expose a local WebSocket that Pincel pushes change-notifications to. Out of scope for Phase 1.

---

## 13. Phase 2 Scope

Documented here so they're not forgotten and so Phase 1 designs accommodate them.

### 13.1 Selection Tools

- Lasso (free-form polygon selection)
- Magic Wand (contiguous-color selection with tolerance)
- Selection arithmetic (add, subtract, intersect via modifiers)

### 13.2 Auto-Tilemap Mode

Painting on a tilemap layer at tile-grid resolution either reuses an existing matching tile or creates a new one. Detection: hash each (tile_w × tile_h) area after a stroke; compare against tileset; auto-link or auto-create.

### 13.3 Custom Brushes

User defines a brush from a selection rect. Brush is stored on the document (Aseprite user-data chunk) or globally (preferences). Pencil tool uses brush instead of single-pixel stamp.

### 13.4 Filters

- Drop Shadow
- Hue/Saturation/Lightness shift
- Color replace

All implemented as commands that produce a new cel state, undoable.

### 13.5 Scripting

If scripting is added later, follow the **amigo-downloader plugin pattern**:

- **rquickjs** (QuickJS-NG bindings) as the embedded JS engine
- **SWC** for TypeScript transpilation at plugin-load time
- Plugins are TypeScript files declaring an entry point — for Pincel, this would be e.g. `transform(sprite, options) → sprite` for batch processing, or `export(sprite) → bytes` for custom export formats
- Heavy work stays in Rust; plugins are orchestration only — they call host APIs to do the actual pixel manipulation, mirroring how downloader plugins call host APIs for HTTP/parsing
- Host-API surface is small and explicit: `getLayer`, `getCel`, `setPixel`, `addLayer`, `addFrame`, etc. No raw memory access.

This is **explicitly not Aseprite-Lua-script-compatible**. Aseprite scripts use a Lua API; reimplementing that surface in JS is not a goal. Pincel scripting is a fresh, smaller API designed for the patterns Pincel users actually need (batch export, palette manipulation, asset-pipeline hooks).

Decision deferred until a concrete need arises. No scripting infrastructure ships in Phase 1.

### 13.6 Animation Enhancements

- Per-tag repeat counts UI
- Pingpong direction visualization on timeline
- Cel linking on write (file size optimization)
- Inbetweening / tweening helpers (Phase 3 maybe — not classic pixel-art workflow)

### 13.7 Collaborative / Cloud

Out of scope indefinitely. Local-first by design.

---

## 14. Open Questions

1. **Indexed-mode rendering performance**: composing indexed → RGBA per frame is acceptable up to N×N. What is N before we need a palette-LUT-on-GPU path? (Benchmark in Phase 1.)
2. **Linked-cel write strategy**: do we always expand on write (simpler, larger files) or detect identical cels and link (smaller files, more complex writer)? Defer; see Phase 2.
3. ~~**PWA deployment target**~~ — resolved 2026-10-11: `https://pincel.amigo-labs.dev/app/` on Cloudflare Workers (see §15). COOP/COEP stay unset until a feature needs `SharedArrayBuffer`; they would go in `cloudflare/_headers` scoped to `/app/*`. Since 2026-10-13 one Worker serves site and editor, since 2026-11-09 the editor only (§15).
4. **Tauri auto-update**: Tauri 2's update plugin requires a signed-update server. Do we run one, or push releases via GitHub-Releases-only and require manual update?
5. **Touch/pen UX on tablets**: iPad with Apple Pencil is a real target for pixel art. PWA-on-iPad gives us pen pressure via `PointerEvent`. Tauri-on-iPad doesn't exist (Tauri mobile is Android-first; iOS support is alpha). Decide whether iPad is "PWA only" officially.
6. **Images beyond 64 Mpx**: the Image core lives in 32-bit wasm (4 GB address space) in both builds, and a job holds the document plus its snapshot and copies, so documents stay at or below about 64 Mpx. Larger images would need documents that live natively in the desktop app or wasm Memory64. Out of scope until someone needs it (`performance-desktop-jobs`, 2026-11-11).

---

## 15. Decision Log

| Date | Decision | Rationale |
|------|----------|-----------|
| 2026-05-07 | `.aseprite` as source-of-truth format | Engine already imports it; ecosystem interop; no proprietary lock-in |
| 2026-05-07 | No engine code coupling | Hot-reload via file format is sufficient and cleaner |
| 2026-05-07 | UI: Svelte 5 + Tailwind 4 + shadcn-svelte | Component coverage without lock-in; matches amigo-downloader stack |
| 2026-05-07 | Render: WebGPU + Canvas2D fallback in TypeScript | Avoids wgpu-rs WASM bloat; native browser APIs; small adapter surface |
| 2026-05-07 | `aseprite-writer` as separate publishable crate | Gap in Rust ecosystem; useful beyond Pincel |
| 2026-05-07 | Tilemap and Slice support in Phase 1 | Critical for game-asset workflow with `amigo_tilemap` and 9-patch / collision use-cases |
| 2026-05-07 | Scripting deferred; if needed later, downloader pattern (rquickjs + SWC + TS) | Consistent with amigo-labs tooling; out-of-scope for Phase 1 |
| 2026-05-07 | Document state lives exclusively in Rust memory; canvas / WebGPU is render-target only | Avoids the architectural failure mode that forced Piskel into a multi-year rewrite (Piskel #1245). Browser canvas anti-fingerprinting (Brave today, others tomorrow) corrupts pixel readbacks; in-memory state is immune. |
| 2026-05-07 | `pincel-wasm` ships as npm-importable package with documented public API from Phase 1 | Embedding is a recurring Piskel community ask (#1229, #1246). Designing the boundary in early avoids retrofit. |
| 2026-05-26 | §11.4 `isTauri` check accepts both `__TAURI_INTERNALS__` (Tauri 2) and `__TAURI__` (Tauri 1) | The spec originally specified only `__TAURI__`, but Tauri 2 renamed the global. The shipping implementation in `ui/src/lib/platform/index.ts` accepts both so the same probe works against either runtime. Spec aligned with the implementation. |
| 2026-05-31 | Add `@webgpu/types` as a UI devDependency (M12.5) | Type-only, dev-only, W3C `gpuweb`-maintained. TypeScript's bundled `lib.dom` still omits WebGPU types, so the §4.4 WebGPU adapter can't typecheck without it. No runtime bundle impact. |
| 2026-05-31 | Layer reorder (M13) is a sibling block-swap, group-atomic | `MoveLayer { Up \| Down }` swaps a layer's whole subtree with the adjacent sibling's subtree, so a group moves with its children and no layer crosses a group boundary. Preserves the flat-Vec contiguity invariant that `validate_layer_order` enforces, keeping write round-trips lossless. Cross-group / arbitrary drag-and-drop reorder is deferred (needs reparenting + a richer command). **Superseded 2026-10-12 by `MoveLayerTo`.** |
| 2026-07-09 | `compose()` skips group layers and propagates group visibility to children | A group entry in the flat layer Vec carries no pixels; erroring on it made every grouped file unrenderable. Hiding a group hides its subtree (Aseprite semantics). Group opacity / blend-mode folding (render children into a temp buffer) stays Phase 2 (folding superseded 2026-10-29). |
| 2026-07-09 | `compose()` implements all separable blend modes; the four non-separable HSL modes (Hue / Saturation / Color / Luminosity) render as Normal until Phase 2 | Files using Multiply/Screen/etc. previously opened but failed compose entirely. Separable modes are cheap per-channel functions under the W3C compositing formula; pixel-exact parity with Aseprite's fixed-point blender is explicitly out of scope (values assert against our own integer formula). HSL modes need lum/sat clip helpers and are rare — Normal fallback keeps the file usable. |
| 2026-07-09 | Pencil/eraser strokes merge into one undo entry, delimited by `Bus::seal()` / wasm `endStroke()` | One `SetPixel` per pixel flooded the 100-entry history cap mid-stroke and made undo peel single pixels. `SetPixel` batches writes and merges while unsealed; the UI seals on pointerup, and `undo()`/`redo()` seal so a new stroke never merges into restored history. |
| 2026-08-20 | Add the `png` crate (0.18) as a `pincel-core` dependency for the §7.3 PNG export | Export needs a real PNG encoder — deflate streams, per-chunk CRCs, IHDR/IDAT framing. Hand-rolling that inside `pincel-core` would be a second codec to maintain with no upside. `png` is the de-facto Rust choice (MIT OR Apache-2.0, `image-rs`-maintained), compiles for `wasm32-unknown-unknown`, and its only transitive deps are `crc32fast` / `flate2` / `miniz_oxide` (already in the tree via `aseprite-loader`) plus `fdeflate`. Encoder-only in the library; the decoder is used in tests to read back what we wrote. |
| 2026-09-06 | Fineliner feature parity: vendor `fineliner-effects` into this workspace as `crates/pincel-effects` (no `pincel-core` dependency, `thiserror` only) | The sister project `amigo-fineliner` is on a maintenance hold with the stated plan of becoming one mode of a unified app; its effect / adjustment set (blur ×4, sharpen ×2, distort ×3, noise ×2, nine colour adjustments) is the first block of that parity work. A git dependency on the private sibling repo would break `wasm-pack` and CI without extra credentials, so the crate is copied verbatim (pixel math unchanged; `as_chunks` reverted to `chunks_exact` for the 1.85 MSRV). Effects run per cel via an undoable whole-buffer command in `pincel-core`, keeping the effects crate platform- and document-free. |
| 2026-09-06 | Add `ab_glyph` (0.2) to `pincel-core` for the Text tool; the caller supplies the font bytes, and the app ships Liberation Sans (SIL OFL 1.1) | Fineliner parity block: text is rasterised to pixels on commit (no vector layer), mirroring Fineliner's ADR-012. `ab_glyph` is pure Rust, wasm-safe and has a tiny dependency tree (`ab_glyph_rasterizer`, `owned_ttf_parser`); core never touches the file system or system fonts, so §5.1's no-platform-deps rule holds. Bold / italic are synthesised (smear / shear) because Phase 1 ships one face. The same font is committed as a core test fixture. |
| 2026-09-06 | Two cores, one shell: `fineliner-core` and `fineliner-wasm` (from `amigo-fineliner@01eef70`) join this workspace unchanged in name; `pincel-effects` serves both cores and `fineliner-effects` is retired; one Svelte shell hosts Pixel and Image mode and lazy-loads the mode's wasm module. Inherited runtime deps: `uuid` (v4 + `js` backend), `image` 0.25 (png/jpeg/webp/bmp/gif/tiff, no default features), `serde`, `serde_json`, `serde-wasm-bindgen`, `js-sys`, `web-sys`, `console_error_panic_hook`; dev deps `ts-rs`, `insta`, `proptest`. MSRV 1.85 → 1.88. | The user wants one app with a pixel-art mode and a paint.net-style image mode. The two cores are not two views of one model: Pincel's `Sprite` is sparse per-cel storage with frames / palette / tilesets / slices and u8 sRGB blending for Aseprite parity; Fineliner's `Document` is a dense canvas-sized layer stack with f32 linear-light blending, a 999-layer / 32767 px envelope and a JSON `CommandSpec` wasm ABI with ts-rs-generated TypeScript. Merging them means one side rewrites its compositor and undo system; keeping both behind one shell preserves every shipped behaviour and test (728 + 282 Rust tests) and costs one extra lazily-loaded wasm bundle. Copying instead of `git subtree` keeps the Pincel tree free of Fineliner's workflows / deploy config; history stays in the archived repo. The effects crate is the one genuine fork (pixel math identical), so it is deduplicated first. MSRV 1.88 lets the vendored code use `slice::as_chunks` as upstream does. |
| 2026-10-11 | Production host: the marketing site at `https://pincel.amigo-labs.dev/` (Worker `amigo-pincel`, Custom Domain) and the editor at `https://pincel.amigo-labs.dev/app/` (Worker `pincel-app`, route `pincel.amigo-labs.dev/app*`). The web build uses Vite `base: '/app/'` and emits into `ui/dist/app/`; the Tauri build keeps base `/`. | Resolves §14 Q3 and website-spec §14 Q1. One hostname keeps the website-spec decision "`/app` as a route, not a separate subdomain" (2026-05-07) and gives the PWA a stable `/app/` scope. Two Workers instead of one combined deploy keep the editor's Rust/wasm build out of Cloudflare's Git-integration image; a Workers route runs before a Custom Domain on the same host, so the split needs no proxy Worker. Workers static assets match the full request path, hence the nested `dist/app/` output. |
| 2026-10-11 | Add `@playwright/test` (1.56.1, exact pin) as a `ui/` dev dependency; e2e specs under `ui/e2e/` run in the CI `ui` job against `vite preview` | §7.4 names Playwright and the M5 exit criterion asks for interaction tests; until now the smoke runs were ad-hoc session scripts that never reached the repo. Dev-only (never in the bundle). Exact pin because each Playwright release is bound to one Chromium build: the local sandbox ships that build preinstalled, CI downloads the matching one. |
| 2026-10-11 | Onion-skin math (§4.2): each neighbour frame is composited alone, every colour channel is moved halfway to the tint (`(c + tint) / 2`; previous = red `#ff0000`, next = blue `#0000ff`), and it is blended source-over *under* the current frame at `alpha · (n − k + 1) / n` for distance `k` of `n` requested frames (farthest first). No wrap-around at the sequence ends. `RenderError::OnionSkinUnsupported` is removed. | §4.2 fixes colours and the 0.3 default alpha but not how tint and alpha combine. A half-way mix keeps the neighbour's shading legible (a full replace turns every frame into a flat silhouette), and a linear fade is what Aseprite does for multi-frame onion skins, so artists read depth the way they expect. Compositing neighbours with the same layer filter and viewport reuses `composite_visible_layers` unchanged and keeps dirty-rect composes correct. |
| 2026-10-11 | New Pixel-mode documents seed the DB32 palette; palettes are editable (recolour / add / remove / reorder) through undoable commands, with remove / reorder refused on indexed sprites | Chosen by the user over PICO-8 / DB16 / none. DB32 is Aseprite's default, so a sprite started in Pincel looks familiar in Aseprite and vice versa, and 32 hues cover game-asset ramps without being overwhelming. Pixels reference palette indices only in indexed mode, which Pincel cannot paint yet; refusing structural edits there keeps a palette tweak from silently recolouring an imported indexed file. |
| 2026-10-11 | Rename `fineliner-core` → `pincel-image-core` and `fineliner-wasm` → `pincel-image-wasm` (npm link name, wasm file `pincel_image_wasm_bg.wasm`, CI / release paths follow) | `amigo-fineliner` is archived and Image mode is part of Pincel; the crate names were the last place the product split showed. `pincel-image-*` mirrors the user-facing mode name. Attribution comments that say where code came from keep the old names. |
| 2026-10-11 | Image-mode project format is **OpenRaster** (`.ora`): ZIP with uncompressed `mimetype`, `stack.xml`, a PNG per layer, `mergedimage.png`, `Thumbnails/thumbnail.png`; opacity / visibility / `svg:*` blend ops / Krita's `edit-locked` / `selected` map the layer properties. New dependency `zip` 9 (`default-features = false`, `deflate-flate2` only → crc32fast, flate2 (already in the tree), indexmap, memchr, typed-path); `stack.xml` is read and written by a small in-crate attribute reader, no XML crate. Image-mode autosave stores the same bytes. | Chosen by the user over a bespoke container and MessagePack + zstd: `.ora` opens directly in GIMP, Krita and MyPaint, so a layered Pincel image is never locked into Pincel. Fineliner's planned `.fln` (ADR-004) was never implemented, so there is nothing to migrate. The pure-Rust deflate backend keeps the wasm build working; stack.xml's flat, attribute-only shape does not justify an XML parser dependency. |
| 2026-10-11 | One effect wire format for both modes: `pincel-image-wasm` takes `apply_effect` / `preview_effect(handle, layer, name, params: Float64Array)` parsed by `pincel_effects::EffectSpec::from_params`, and both editors build their menus and dialogs from `ui/src/lib/effects/catalog.ts`. The image core's JSON `EffectSpec`, its ts-rs mirror and the Image-mode catalogs / dialog are removed. | The two catalogs drove the same pixel math through two encodings and had drifted: Pixel mode sent Levels / Curves points in 0–255 where the effect expects [0, 1] (fixed in the shared catalog's `toParams`). One table, one dialog and one parser leave nothing to drift. Image mode loses its one-click Curves presets in exchange for the editable 5-point Curves dialog. |
| 2026-10-11 | One editor frame for both modes: Pixel mode moves onto the menu bar / tool rail / options bar / collapsible panels / status bar Image mode already had (`ui/src/lib/components/layout/`), with one theme, one inline-SVG icon set and one `shortcuts.ts` keymap. The frame is responsive (docked sidebar ≥ 1024 px, drawer 640–1023 px, phone: ☰ menu, bottom tool strip, panel bottom sheet). Pixel mode gains a background color (right button, filled-shape interior, `X` / `D`) and the lasso moves from `M` to `Q` in both modes. No new dependencies. | The two editors had grown apart: Pixel mode was two rows of text buttons over four equal panel columns (on a phone the canvas did not show at all), Image mode a docked layout with emoji icons. One frame makes the modes feel like one app and puts the responsive work in one place. Icons are hand-drawn rather than an icon package to stay dependency-free and to cover Pixel-only tools (tile stamp, slice). `Q` for the lasso (Aseprite's key) frees `M` for the marquee shapes alone and replaces Image mode's `L`, which collides with Pixel mode's line. The background color follows Aseprite and paint.net and Image mode's existing behaviour. |
| 2026-10-12 | UI language: own typed DE/EN dictionary (`ui/src/lib/i18n/`), no i18n dependency; browser language by default, user choice persisted in IndexedDB; the Tauri menu takes its labels from a Rust table switched by `set_menu_language` | About 700 short strings, no plural-heavy or right-to-left needs: a `Record<MessageKey, string>` per locale gives compile-time completeness checks for free, adds no bundle weight beyond the strings, and keeps CLAUDE.md §9's no-new-dependency rule. Revisit if a third locale with complex plural rules arrives. |
| 2026-10-12 | Pixel layers get a lock and drag-reorder: `SetLayerEditable` flips the existing `Layer::editable` (Aseprite flag `0x2`), `Sprite::layer_locked` folds in the parent groups, and every wasm edit path refuses a locked target; `ReorderLayer { layer, target }` runs `MoveLayer` steps as one undo entry and never leaves the layer's group. Thumbnails come from `compose()` with `LayerFilter::Only` (the layer plus its subtree), nearest-downscaled in wasm | Matches Image mode's panel without new document state; the lock already round-trips through `.aseprite`. Reusing `MoveLayer` keeps the group-contiguity invariant (2026-05-31 row) for free. Image mode had a lock flag with no effect; `pincel-image-wasm` now refuses pixel edits and effects on a locked layer too |
| 2026-10-12 | On-screen Shift / Alt toggles for touch and pen, read through `shiftHeld` / `altHeld` | iPad has no keyboard; latching toggles are the smallest stand-in that keeps one code path for keys and touch. Shown only on coarse pointers or after a touch / pen event, so desktop chrome is unchanged |
| 2026-10-12 | Pen pressure in Image mode: `PressureDynamics { size, opacity }` on `Brush`, `pressure: Vec<f32>` per point in `PencilStroke` / `EraserStroke` (empty = full), linear interpolation along a segment, dab radius floor 0.5 px | Spec §17.4 promised pressure from the start; scaling per dab inside the existing rasterizer needs no new command or undo shape, and old command JSON stays valid. Pixel mode is excluded on purpose |
| 2026-10-12 | Image-mode effects honour the selection: `pincel_image_core::masked_region(before, after, mask)` blends the effect result into the layer by per-pixel coverage (`before + (after − before)·cov/255`, so feathered edges mix proportionally) and crops the undo delta to the mask's bounding box; `apply_effect` returns `false` (no undo entry) when the selection is empty, and the preview uses the same blend | Pixel mode already confined effects to the marquee; Image mode ignored it. Blending by coverage instead of a binary in / out makes feathered selections behave as in paint.net, and the bounding-box delta keeps undo memory proportional to the selection rather than the canvas |
| 2026-10-12 | Palette presets and `.gpl`: `PalettePreset { Db32, Db16, Pico8, GameBoy, Nes }` with `Palette::preset`, `codec::gpl::{read_gpl, write_gpl}` (thiserror `GplError`) and one `ReplacePalette` command; wasm `setPalettePreset` / `importGpl` / `exportGpl` / `palettePresetNames`. No new dependency | `.gpl` is the palette format Aseprite, GIMP, Krita and Lospec all read and write, so it is the one exchange format worth supporting; the five presets cover the common retro targets. A single replace command makes a preset or import one undo step instead of N entry edits |
| 2026-10-12 | One autosave / recovery session for both editors (`AutosaveSession`, §10.3), and Pixel-mode editor state moves into `ui/src/modes/pixel/stores/editor.svelte.ts` with its logic in plain modules beside `PixelEditor.svelte` | The two editors had diverged on four details (clean-document writes, the document-swap race, recovered-document dirtiness, discard closing the dialog); one class settles each once, in the safer direction. The store / module split mirrors Image mode and brings the 3 000-line component down to markup, keys and mount wiring, with no behaviour change (the full e2e suite gates every step) |
| 2026-10-12 | Layers move across groups: `MoveLayerTo { layer, target, place: Above \| Below \| Into }` cuts the layer's contiguous subtree, re-parents its root and splices it back next to (or into) the target; one undo entry; refused into its own subtree or `Into` a non-group. Supersedes the 2026-05-31 sibling-only rule, keeps its contiguity invariant. Pixel's panel lists layers as a tree (header above children) | Drag into / out of groups was the one layer operation Aseprite users would miss. Cut-and-splice of the whole run keeps every descendant's parent and the invariant `validate_layer_order` checks, so `.aseprite` round-trips stay lossless (tested). The tree order puts the drop line where the layer lands; the old reversed flat list showed a group's header below its children |
| 2026-10-12 | Aseprite user-data property maps are kept as opaque bytes (`UserData::properties`, read by our own chunk walk, written verbatim by `aseprite-writer`); tag directions > 3 survive as `Tag::raw_direction` and `AnimationDirection::Other(u8)` | Pincel never edits properties, and `aseprite-loader` 0.4.2's typed parse mis-reads nested maps (it expects a key `DWORD` the spec does not have), so a byte copy is both simpler and exact — §7.1 already prescribes opaque preservation. A side field keeps `TagDirection` exhaustive for playback, the sheet exporter and the wasm string mapping |
| 2026-10-12 | Pen tilt in Image mode: `Brush::angle` (flat tip, degrees, default 45 = the old fixed nib) and `follow_tilt`; per-point `azimuth` travels with pressure as `PenSamples`, `null` / NaN where the pen reports no tilt; the nib angle interpolates the short way round mod 180° | Azimuth is what styluses report reliably (twist is rare); the flat nib is the one tip it visibly changes. Mod-180 interpolation because a flat nib is symmetric, so it never spins through 90° between two samples. Round tips ignore it; Pixel mode stays tilt-free like it stays pressure-free |
| 2026-10-13 | The last Aseprite round-trip gaps close by keeping the data, not interpreting it: External Files entries as a list on `Metadata`, tileset and tile user data on `Tileset` (tiles sparse in a `BTreeMap` by id), slice note and properties on `Slice` beside the overlay colour; our raw chunk walk reads the External Files chunk, the writer emits it first in frame 0 | Pincel edits none of it, so a faithful copy is the whole requirement. A sparse map keeps tile data aligned without touching every `TileImage` and without any command having to maintain it (tiles are only appended). `aseprite-loader` 0.4.2 cannot name entry type 3 (its `Unknown` variant shares the discriminant), which is why the type byte is read from the raw chunk |
| 2026-10-13 | One Worker serves `pincel.amigo-labs.dev`: the marketing site at `/` and the editor at `/app/`, both static assets of `amigo-pincel` (root `wrangler.toml`). Cloudflare's Git integration runs `scripts/cf-build.sh`, which installs Rust + wasm-pack, builds the site into `website/build/` and the editor (release wasm) into `ui/dist/app/`, then copies the latter to `website/build/app/`. Supersedes the two-Worker split of 2026-10-11: `ui/wrangler.toml` (`pincel-app`) and the secret-guarded `deploy-web` release job are removed. | The repo is already connected to Cloudflare; the split needed extra API-token secrets nobody had set, so `/app/` never went live, and PR previews could not show the editor at all. One build makes every preview URL carry the editor and needs no secrets. The cost is Rust in Cloudflare's build image, which `amigo-fineliner` already did the same way (its `scripts/cf-build.sh`); the build takes a few minutes. |
| 2026-10-26 | Releases as in amigo-blinzel: release-please keeps a release PR open on `main` (one workspace version in `Cargo.toml`, `ui/package.json`, `src-tauri/tauri.conf.json`; `CHANGELOG.md` from Conventional Commits, which replace the `[crate] action` messages, CLAUDE.md §2.4). Merging it tags `v<version>` and creates a draft; `release.yml` builds the web bundle and the Tauri installers (Windows x64, macOS universal, Linux x64), SHA256SUMS and the updater's `latest.json`, then publishes. The first release is 1.0.0. The desktop app updates itself silently through `tauri-plugin-updater` (new dependency): one check a day, 10 s after start, signature checked against the Tauri updater key, installed for the next start (Windows: when the app exits); Help menu "Check for Updates…" and "Install Updates Automatically" (`updater.json` in the app config dir). Debug builds and Linux .deb / .rpm installs don't update. Supersedes the push-to-main patch releases and the manual `release-desktop` workflow. | One release flow for the amigo apps; a changelog and a reviewable version bump instead of a tag per push; installers and update manifest published together, so no updater sees a release without its files. The Tauri plugin instead of blinzel's own WinHTTP / Ed25519 updater, because Pincel is a Tauri app and the plugin already downloads, verifies and swaps per platform. Its minisign signature replaces blinzel's signed SHA256SUMS (those stay, unsigned). Not ported: blinzel's rollback after three failed starts (no Tauri mechanism); .deb / .rpm would need root, so they stay with the package manager. |
| 2026-10-26 | Desktop setup and start-up as in amigo-blinzel, without its resident mode / tray (closing ends the app). Windows: Tauri's NSIS setup per user without admin, English / German by system language, `/S` silent, hooks (`src-tauri/windows/hooks.nsh`) that register Capabilities / RegisteredApplications / OpenWithProgids and open Default apps after a first interactive install; winget templates in `packaging/winget/`. Linux: `pincel --install` / `--uninstall` from the AppImage (`~/.local/share/pincel`, `~/.local/bin/pincel`, desktop entry, MIME, icons); only that copy updates itself. Start: window hidden on the app background until the page has loaded (≤ 400 ms), second start unminimizes and focuses. | Same install and start-up experience across the amigo apps. Tauri's NSIS setup instead of blinzel's own setup dialog: it already does per-user install, shortcuts, uninstall entry and silent mode, the hooks add what it lacks (Default apps listing). Resident mode and tray were explicitly not wanted. No Windows version gate (blinzel requires 11 24H2 for its Direct3D path; WebView2 runs on 10 1809+). |
| 2026-10-27 | Updater signing key: the one password-protected key of amigo-labs' desktop apps (minisign `5C882412026EA1D4`, organization secrets `TAURI_SIGNING_PRIVATE_KEY` / `_PASSWORD`, shared with amigo-downloader) replaces Pincel's own key (`313783124C4CF977`) from 1.1.1. `release.yml` checks the key ID of every signature against `plugins.updater.pubkey` before publishing. | One key and one rotation for all of the organization's Tauri apps. The switch needed no transition release: no copy of 1.0.1 / 1.1.0 had been downloaded. `tauri build` signs with any key the secret holds, so a mismatch (e.g. a repository secret shadowing the organization's) would otherwise ship updates nobody can install. |
| 2026-10-27 | The organization's updater key is replaced by a new password-protected pair, minisign `3098504C1538B8F6` (same organization secrets; amigo-downloader gets the same public key). 1.1.2 is the first release signed with it; v1.1.1 stays an unpublished draft. | The password for `5C882412026EA1D4` did not match its key in the organization secrets (1.1.1's builds failed with "Wrong password for that key"), and no app had shipped an update signed with it, so a fresh pair, tested before it was stored, cost nothing. |
| 2026-10-27 | `compose()` renders the four non-separable HSL modes (Hue / Saturation / Color / Luminosity) with the W3C compositing-and-blending definitions: `Lum` = 0.3·R + 0.59·G + 0.11·B, `SetLum` / `ClipColor` / `Sat` / `SetSat` in `f64`, the blend term rounded half away from zero, then the same alpha compositing as the separable modes. Supersedes the 2026-07-09 "render as Normal until Phase 2". | A `.aseprite` with a Color or Luminosity layer looked different in Pincel than in Aseprite, which uses the same definitions and weights. The modes are a few pure functions, not a Phase 2 feature. Aseprite pixel-exact parity stays out of scope (its fixed-point rounding differs); tests pin values from an independent float64 implementation and the luminance invariants. |
| 2026-10-27 | The native menu bar is macOS-only: a `NATIVE_MENU` const (`cfg!(target_os = "macos")`) gates `app.set_menu` in `setup()` and turns the `set_recent_menu` / `set_menu_language` commands into no-ops elsewhere, so the renderer keeps one code path. Windows and Linux show only the in-app menu bar, which gains a Help menu (About Pincel, and under Tauri "Check for Updates…" / "Install Updates Automatically") and File ▸ Open Recent in Image mode. `hasNativeMenu()` (`ui/src/lib/platform/`) replaces `isTauri()` as the gate that leaves `NATIVE_MENU_ACTIONS` to the menu. | Windows and Linux showed two menu bars stacked, the in-app one a superset of the native one: M11.3 installed the native menu on every platform and the one-frame rebuild (2026-10-11) rendered the in-app bar without asking the host. macOS cannot drop its menu — the menu bar belongs to the screen rather than the window, the App menu is a platform requirement, and WKWebView routes Cmd+C / V through Edit ▸ Copy / Paste; WebView2 and WebKitGTK handle those chords in the renderer, as they already do in the web build, so the predefined items are not missed there. Everything the native menu was the only access to moves into the in-app bar, so no platform loses a feature. `cfg!` rather than `#[cfg]` because CI builds the desktop shell on Linux only: an attribute would stop type-checking the macOS path entirely, and would need ~10 annotations plus a `dead_code` allow on `RecentMenuItem`. |
| 2026-10-27 | Image mode gains Gradient, Recolor and Smudge, and the tool rail lists Line, the four shapes, Pan, Zoom and the two selection moves as their own buttons. The set is written down in §5.4 — the first tool spec Image mode has in this repository. | The rail showed ten buttons against paint.net's nineteen, and some of the gap was not even missing code: `Shape::Line` existed with `L` bound in the shared keymap and no group to select, the shapes were a dropdown where §9.2 asks for rail variants, and pan and zoom were gestures a tablet had no way to reach. Gradient, Recolor and Smudge were genuinely absent — `STATUS.md` listed them as deliberately not ported when Fineliner's own M13 never shipped. A clone stamp stays out: it needs a source anchor that survives the stroke and a second cursor, which is a UI problem of its own. Image mode's tools had no spec in this repository at all — the code's `spec §16.2` comments point at the archived sibling's `fineliner.md` — so §5.4 states the set, and §5.2 is retitled as Pixel mode's. |
| 2026-10-27 | The wasm layer is published as `@amigo-labs/pincel-wasm` (crate and directory keep the name `pincel-wasm`; the npm name comes from `wasm-pack --scope amigo-labs`), and `publish-npm` authenticates through npm's OIDC trusted publishing instead of `NPM_TOKEN`, gated by the repository variable `PUBLISH_NPM`. The trusted publisher names `release-please.yml`, the entry workflow of an automatic release, rather than the `release.yml` that holds the `npm publish`; a manual `workflow_dispatch` rebuild therefore skips the npm step. The first version is published by hand once, because a trusted publisher is configured in the package's own settings. | `publish-npm` failed for 1.1.0 and 1.3.0 with `404 Not Found - PUT …/pincel-wasm`, npm's answer when the identity may not publish the package. npm revoked every classic token in December 2025 and now steers automation to granular "Read and write (stage only)" tokens, which may not publish a version at all; direct publishing through bypass-2FA tokens ends in January 2027. Trusted publishing needs no secret, so nothing can leak from the workflow, and npm attaches a provenance attestation on its own. npm validates the entry workflow of the run and allows one trusted publisher per package (npm/documentation#1755), so the reusable `release.yml` cannot be the registered identity and the two publish paths cannot both be covered — the automatic one wins, the manual one falls back to the by-hand sequence. The scope matches every other package of the organization and the name was still free to choose, nothing having been published yet; `@amigo-labs/pincel` stays reserved for the embed package of §17.5. |
| 2026-10-28 | Each New card on the start screen, and the New dialog, carries an "Open like this on startup" checkbox. Ticking it stores `{ mode, width, height }` under the IndexedDB pref `autoNew` (one mode at a time, ticking one card clears the other); on the next launch the shell reads it before drawing anything and opens an empty document of that mode and size instead of the start screen. A file the OS hands over at launch (`open-file`) still replaces that empty document. | Users who always start the same way skip a click. The checkbox has to sit in the New dialog too: with autostart on the start screen never shows, so File ▸ New… is where it gets switched off again. |
| 2026-10-28 | A New image (start-screen card and New dialog) defaults to the size of the image on the clipboard, like paint.net. The size is read when the card or dialog opens, through the async Clipboard API and `createImageBitmap` (no canvas readback); a size the user already typed is kept. The unprompted read only runs where the Permissions API knows `clipboard-read` (Chromium, the Windows WebView2 build) and hasn't denied it; elsewhere the defaults stay. Pixel sprites keep 64×64. | Firefox, Safari and WebKitGTK show a paste prompt for every unprompted clipboard read, which would pop up each time a New card opens. Chromium asks once and remembers the answer. |
| 2026-10-28 | Image mode pastes a clipboard image as a new layer (§5.4), as one `PasteLayer` command that also grows the canvas when the user chose *Expand canvas*. The wasm layer takes the encoded bytes through `paste_layer(handle, bytes, expand)`, not through the JSON `CommandSpec`. Ctrl+V is served by the browser's `paste` event (no permission), Edit ▸ Paste by the async Clipboard API. | paint.net pastes into the current layer as a floating, movable selection; that needs selection transforms, which are Phase 2 (§13). A new layer keeps the paste separate and movable with the Move tool, and matches paint.net's Paste into New Layer. Expand + paste in one command keeps it one undo step. Encoded bytes in JSON would bloat the spec channel and its generated TypeScript mirror. |
| 2026-10-28 | Tool icons stay monochrome (`pc-muted`, the active tool on the accent); the rail tells tools apart by section separators and by distinct silhouettes instead of per-tool colors. Smudge loses its hand (it sat next to Pan's), Gradient becomes a ramp instead of bars, the tilemap Stamp a rubber stamp instead of a grid (next to Slice's grid). Image mode's Fill moves behind Smudge so the paint and fill & color sections are contiguous; the order relative to Pixel mode is unchanged. | Colored chrome next to the canvas biases color judgement (simultaneous contrast), which is why Aseprite, Krita, Photoshop, Affinity and Photopea keep a neutral UI; the accent would also stop being the one signal for the active tool, and color alone fails color-blind users. Grouping and shape carry the distinction without those costs. |
| 2026-10-29 | Pixel mode exports animations as APNG through the existing `png` 0.18 and as GIF through `gif` 0.14 (already in the lockfile via `image`), with one 8-bit palette per GIF frame, alpha threshold 128 and a delay of at least 2 cs; animated WebP is deferred because `image-webp` encodes still images only. | Pixel art is shared as animated GIFs, and both encoders are already compiled into the workspace, so no new crate enters the lockfile. |
| 2026-10-29 | Pixel mode gets a docked Preview side panel (no floating window), and the public wasm API adds `composeFrame(frame, zoom, onion)` while `compose(frame, zoom)` stays unchanged and delegates to it. | Watching while drawing needs an onion-free compose, and an added method keeps the §17.5 npm surface backward compatible. |
| 2026-10-29 | Both modes replace `<input type="color">` with an own CSS-only color picker (HSV area, hue / alpha sliders, `#RRGGBB[AA]` hex, RGBA fields, 12 recent colors per mode in IndexedDB), persist fg / bg alpha per mode, and paint in Image mode with alpha = color alpha × tool opacity. | Native pickers differ per OS and cannot set alpha; gradients instead of a `<canvas>` keep §17.1, and no dependency is needed. |
| 2026-10-29 | Both modes Copy / Cut / Copy Merged / Paste through the async Clipboard API as PNG, backed by an in-app record (pixels, origin, source document) for failed writes and paste-in-place; a paste lands at the copy origin in its source document and otherwise at the viewport top-left clamped into the canvas, and Pixel paste is one `PasteLayer` command that Import PNG as layer also uses. | Every competitor has clipboard editing, PNG is the one image format browsers, WebViews and other apps exchange, and one command gives paste and import a single undo step. |
| 2026-10-29 | The linear / radial gradient parameter math `t(px, py)` moves from `pincel-image-core` into `pincel-effects`, and Pixel mode gains a dithered Gradient tool (fg → bg, Bayer 2×2 / 4×4 / 8×8 or a hard split, no new colors) in the `G` fill group. | The two cores stay separate (2026-09-06), and one copy of the math keeps both gradients in step. |
| 2026-10-29 | A first-run tour with an in-house engine (`ui/src/lib/tour/`, ARIA-anchored, no library) is offered by a start-screen banner and a one-time hint per editor and never auto-starts, and two CC0 samples (`slime.aseprite`, `postcard.ora`, at most 100 KB each) ship in `ui/public/samples/` and are precached. | It needs no dependency (AGENTS.md §9), and users who came to open a file are not blocked. |
| 2026-10-29 | Image mode gets layer groups that mirror pincel-core (`LayerKind::Group`, `parent`, contiguous subtree in the flat Vec, `MoveLayerTo`), composite in isolation (§4.2) and store a 0×0 pixel buffer; Pixel mode's 2026-07-09 rule is unaffected. | The shared layers panel and the tree invariant are already proven in Pixel mode, and isolation matches ORA's `isolation="isolate"`. |
| 2026-10-29 | `compose()` renders Indexed sprites (palette lookup, transparent index, background flag) and Grayscale sprites (V, V, V, A) in Phase 1, while painting, codec support and conversion for both stay Phase 2. | §4.2 already prescribes conversion at composite time, and Grayscale rendering is one pure expansion, as the 2026-10-27 HSL entry argued. |
| 2026-10-29 | `compose()` follows linked cels (the target's data, position and cel opacity) and folds a group's opacity and blend mode by compositing its subtree into a temporary buffer when the group is not 255 / Normal, while a 255 / Normal group passes its children through; this supersedes the folding part of 2026-07-09. | Real `.aseprite` files use both, and §4.2 already describes the fold. |
| 2026-10-29 | The UI ships en, de, es, ja, fr and pt-BR, with plural messages through an in-house `tn(key, count)` on `Intl.PluralRules` (`_one` / `_other` keys, ja `_other` only), numbers through `Intl.NumberFormat` and every `pt*` tag mapped to `pt-BR`; this revisits 2026-10-12 and still adds no i18n dependency. | The built-in Intl APIs cover the plural and number rules of these locales. |
| 2026-10-29 | The effect catalog gains a `color` parameter kind that travels as one `f64` slot holding `0xRRGGBBAA` as an integer (exact below 2^53), extending the 2026-10-11 wire format without a version bump; `EffectSpec::from_params` rejects non-integer or out-of-range values. | It keeps one positional `Float64Array` for every effect. |
| 2026-10-29 | Outline (inside / outside / both) moves from the §13.4 Phase 2 filters into Phase 1 as a `pincel-effects` effect. | Effects already ship in Phase 1 (2026-09-06), and the outline is one stateless function. |
| 2026-10-29 | Palette import / export gains Lospec `.hex`, JASC `.pal` and PNG strips (`codec::palette_formats`, no dependency); import detects the format by content (PNG signature → `GIMP Palette` → `JASC-PAL` → hex), a PNG with more than 256 distinct colours is an error, and wasm adds `importPalette` / `exportPalette` while `importGpl` / `exportGpl` stay, deprecated. | Most pixel-art palettes are shared on Lospec in these formats, and keeping the old functions avoids breaking the public npm API (§17.5). |
| 2026-10-29 | Pixel mode draws a pixel grid (zoom ≥ 8) and a custom grid on the UI overlay canvas; grid size and offset are sprite state (`Metadata::grid`, `.aseprite` header) edited by an undoable `SetGrid` command, while show flags, line colour and opacity are IndexedDB prefs. | The header already round-trips the geometry and has no colour field, and view toggles are not document state. |
| 2026-10-29 | Pixel Pencil and Eraser strokes become one `PencilStroke` command driven by the wasm gesture API `beginStroke(tool, color, size, shape, pixelPerfect)` / `strokeTo(x, y)` / `endStroke()`, with brush sizes 1–8 (square / round) and pixel-perfect; `applyTool` stays for single pixels. | Pixel-perfect needs the whole stroke in one command, which per-pixel `SetPixel` merging can't give. |
| 2026-10-29 | Pen pressure scales the Pixel-mode Pencil / Eraser stamp size to max(1, round(N · p)), interpolated per Bresenham step, behind an opt-in Size checkbox that is on by default like Image mode, and wasm `strokeTo(x, y, pressure?)` gains an optional `pressure` (`Option<f32>`, absent = 1); this supersedes "Pixel mode is excluded on purpose" (2026-10-12). | `pixel-pencil` brings sizes 1–8, so there is now something to scale, and an optional argument keeps the npm API non-breaking. |
| 2026-10-29 | Image mode opens 8-bit RGB PSD files (layers, groups, opacity, blend mode, visibility) with an in-crate reader, rejects PSB, 16 / 32-bit and non-RGB files, drops unrepresentable content with one notice and never writes PSD, so saves go to `.ora`. | It needs no dependency, and a partial import beats none. |
| 2026-10-29 | Pincel honours `prefers-reduced-motion` and an in-app View ▸ Reduce Motion option (IndexedDB pref): selection and marching outlines are static and UI transitions and animations finish instantly, while frame playback and the animation preview are content and keep running. | WCAG 2.3.3, and a single shared `motion` flag (`ui/src/lib/motion.svelte.ts`) serves both editors and the tour. |
| 2026-10-29 | RotSprite downscales by a block-centre sample: Scale2x ×3, then a nearest-neighbour rotation sampled at each output pixel's inverse-rotated centre, with no ×8 rotated buffer. | It is deterministic, needs no tie-breaking and no ×8 rotated buffer, and mirrors Aseprite's parallelogram sampling. |
| 2026-10-29 | RotSprite lives in `pincel-core` beside `Raster` as pure functions and moves to `pincel-effects` only if Image mode adopts it. | It works on `Raster` and changes bounds, unlike the same-size buffer effects in `pincel-effects`, and Image mode does not need it yet. |
| 2026-10-29 | Image-mode Save writes back to the opened file in its own format (PNG, JPEG, lossless WebP, BMP, TIFF), flattening layered documents in the file only, asking JPEG quality once per document and sending GIF and formats without an encoder to Save As with a notice, while autosave stays ORA; this deliberately differs from paint.net, which flattens the document. | Screenshot editing must update the opened file without destroying the document's layers. |
| 2026-10-29 | MCP speaks JSON-RPC 2.0 through an in-house newline-delimited stdio loop (no `rmcp`); `pincel-mcp` keeps tokio out and pins one MCP protocol revision. | The surface is small (initialize, tools/*, resources/*, ping), and `rmcp` would add tokio and an SDK that follows a fast-moving protocol. |
| 2026-10-29 | Agent tools live in one platform-free crate `pincel-agent` (over `pincel-core` / `pincel-image-core`, no I/O), hosted by the new binary `pincel-mcp` (stdio) and later by the desktop app (live mode); `mcp.md` is superseded by the `mcp-*` feature specs. | Two new crates and a public tool surface must go on record (CLAUDE.md §3.3). |
| 2026-10-29 | The Image `CommandSpec` and its `run_command` dispatch move to `pincel-image-core::command::spec`, with the TS export behind an optional feature `ts` that `pincel-image-wasm` enables in its dev-dependency. | The core already depends on serde, so this is the smallest move both `pincel-agent` and the wasm crate can call, with no new crate. |
| 2026-10-29 | Live MCP is desktop-only and off by default; it serves Streamable HTTP on 127.0.0.1 with a random 256-bit bearer token, tools run in the webview's wasm via `agentCall`, and WebMCP is the later option for the PWA. | Local agents only, no LAN exposure, and documents live in the webview (§9.3), so no tool is implemented twice. |
| 2026-10-29 | The live MCP endpoint runs on `hyper` 1.x (`server`, `http1`) plus `hyper-util` 0.1 (`tokio`), which become direct dependencies of `pincel-tauri` and are already transitive through the updater plugin. | It adds no new crate to `Cargo.lock`, is MIT-licensed, and runs on Tauri's existing tokio runtime. |
| 2026-10-29 | Heavy one-shot jobs run in one dedicated Web Worker with its own wasm instance, using typed postMessage requests and responses with job ids and transferable ArrayBuffers, while painting, layers and the viewport stay on the main thread (supersedes the §10.4 comlink / SharedArrayBuffer sketch). | No new dependency and no cross-origin isolation, and the protocol is a handful of message types. |
| 2026-10-29 | Performance budgets (§4.5) are contracts: every performance change states before → after, a budget once met may not regress by more than 10 %, and benchmarks run outside the 60 s PR gate. | The other performance-* specs all cite these budgets, so they need one binding table. |
| 2026-10-29 | Both wasm modules are built with `+simd128`; minimum browsers are Chrome/Edge 91, Firefox 89 and Safari 16.4, and older browsers get an "unsupported browser" notice. | These are the first releases with fixed-width wasm SIMD enabled by default, and a scalar fallback build would double CI and bundle work. |
| 2026-10-29 | One interactive engine (wasm) in both builds; the desktop app adds a native job backend for one-shot jobs (`rayon` 1.x behind a `parallel` feature of `pincel-effects` / `pincel-image-core`, enabled only by `pincel-tauri`; AVX2 by runtime detection), and the document never moves native. | Per-frame IPC is slower than in-webview wasm, and the feature keeps rayon out of the wasm builds and the cores free of platform dependencies. |
| 2026-10-29 | Default keymap per the §9.4 table; browser-reserved chords never get a default; Ctrl+R / Ctrl+Shift+R are desktop-only; Merge Down takes Ctrl+Shift+E and Export Sheet moves from Ctrl+Shift+E to Ctrl+Alt+E (web keymap and native macOS menu). | Owner decision: Merge Down follows the established Ctrl+E / Ctrl+Shift+E pairing, and Ctrl+Alt+E is free, not browser-reserved and keeps Export Sheet next to Export. |
| 2026-10-29 | Rebound native-menu actions are pushed to the macOS menu via a new Tauri command `set_menu_accelerators`, which rebuilds the menu as `set_menu_language` does. | The rebuild path already exists, and the native menu keeps showing the correct chord. |
| 2026-10-29 | Pixel PNG / sheet export takes an integer nearest-neighbour scale 1–10 (optional trailing wasm arg); sheet JSON geometry is scaled with the image; output capped at 16384 px per edge. | The §17.5 public npm API changes and needs a record. |
| 2026-10-29 | Pixel Pencil gets an Ink option (Simple / Shading); the shading ramp is a Shift+click contiguous palette range (transient UI state), the whole palette without one; each pixel steps once per stroke. | `Ink` is a new public stroke field on the npm-facing API. |
| 2026-10-29 | Pencil / Eraser strokes take optional `mirror { axis_x2, axis_y2 }` (half-pixel axes) and `wrap { x, y }`, applied in the core so a stroke stays one undo entry; Line, shapes and Bucket neither mirror nor wrap; tiled mode is session-only view state. | These are new fields on the npm-facing stroke API. |
| 2026-10-29 | Two-finger tap = Undo, three-finger tap = Redo (touches within 150 ms, ≤ 10 CSS px, lifted within 300 ms, pinch ±2 %); View ▸ Touch Gestures (on by default, IndexedDB pref); pen eraser end erases per stroke; Apple Pencil squeeze / double-tap are not exposed to Safari web apps. | The values were already fixed in the `tablet-gestures` ACs; only the record was missing. |
| 2026-10-29 | Playwright also tests `website/`: `@playwright/test` (exact pin, same version as `ui/`) becomes a `website/` devDependency, with specs under `website/e2e/` run against `vite preview` of the static build in the CI `website` job. | The tool is already approved and used in this repo (2026-10-11), and one browser harness covers the HTML, SEO and JS-driven ACs of `website` and `website-comparison`. |
| 2026-10-29 | §9.3 describes the built WASM boundary: every byte getter (`ComposeFrame.pixels`, `saveAseprite`, `exportPng`, `AtlasExport.png`) returns a fresh `Uint8Array` copy, not a zero-copy view into wasm memory, and the event kinds are `dirty-rect`, `dirty-canvas` and `selection-changed`, with new kinds only appended. | This matches the package as built and as specified in `wasm-npm-api` (AC-09, AC-13, AC-14, AC-17). A copy cannot be invalidated when wasm memory grows, and the earlier event list (`layer-changed`, `palette-changed`, `undo-pushed`) was never built. |
| 2026-10-29 | Image-mode Soft Light follows W3C Compositing-1, not Pegtop: for `cs > 0.5` it is `cb + (2·cs − 1)·(D(cb) − cb)` with the piecewise `D(cb)`; for `cs ≤ 0.5` both formulas agree. | Every other Image-mode blend mode already follows W3C, as do ORA's `svg:soft-light` and the `image-editing` spec (AC-02); the Pegtop variant inherited from `amigo-fineliner` composited light sources differently from other editors. A bug fix, not a new mode. |
| 2026-10-29 | `pincel-core` gains `CommandBatch` (several commands as one atomic undo entry, `AnyCommand::Batch`), `PutCel` (insert a whole cel, `AnyCommand::PutCel`), `PatchCel` (swap one cel-local rectangle, `AnyCommand::PatchCel`), `AddEmptyCel` (seed a transparent cel holding only its geometry, `AnyCommand::AddEmptyCel`), `Bus::last` and `Sprite::paint_target_layer` (the editor's paint-target rule); the agent tools commit a pixel edit as the bounding box of the before / after diff in one `PatchCel`, and `PutCel` only for cels whose content is new (frame clones). | One MCP call must be exactly one undo step that restores the document byte for byte and changes nothing on failure, and §6.3 keeps undo memory to dirty-rect deltas rather than full cel snapshots. |
| 2026-10-30 | The desktop build disables `vite-plugin-pwa` (no service worker), and the Tauri shell deletes WebView2's `Service Worker` store at start-up | WebView2 fails to fetch a worker script from `http://tauri.localhost`, so the worker an earlier desktop build registered never updated and kept serving its first cached bundle: 1.5.0 showed an old UI without the Help menu's About and update entries. The binary embeds its assets, so the desktop app loses nothing; the cleanup leaves IndexedDB (documents, recents, prefs) alone. |
| 2026-10-30 | The desktop app receives file drops through Tauri's native drag-drop event (`getCurrentWebview().onDragDropEvent`) with file paths, read by `read_file_bytes`; the browser keeps HTML5 `drop` events. One helper in `ui/src/lib/fs` hides the difference from the start screen and both editors | Tauri 2 enables native drag-drop by default, which on Windows can keep HTML5 file drops from reaching the page; turning it off would give `File` objects without paths, so a dropped document could not save back to its file or appear in Open Recent |
| 2026-11-01 | The macOS app and disk image are signed with amigo-labs' self-signed code signing certificate (organization secrets `MACOS_SIGNING_CERT` / `MACOS_SIGNING_CERT_PASSWORD`, shared with amigo-blinzel), passed to `tauri build` as `APPLE_SIGNING_IDENTITY`; still no CA certificate: no Authenticode, no notarization. Without the secrets the app stays ad hoc signed | Follows amigo-blinzel's plan (its `docs/PLAN.md` §10). An ad hoc signature changes with every build, so macOS asks again after each update for what the user allowed (folder access); a stable self-signed identity keeps it. Gatekeeper's first-launch warning stays, and the updater's minisign signature remains the proof of origin |
| 2026-11-01 | The owner's Vectorizer (`daniel-rck/Vectorizer`, raster → SVG: Potrace, colour reduction, Otsu, despeckle) is ported into this workspace as the crate `crates/pincel-trace` (no `pincel-core` dependency, `thiserror` only, workspace licence MIT OR Apache-2.0), gains a pixel-exact mode, and is proven against a golden corpus from Vectorizer `32dd6c8`; its only product is an SVG export, the result never enters the document. The Vectorizer repository is deleted once Pincel covers it (`vectorize-core`, `vectorize-dialog`) | The code is the owner's own, so it needs no licence notice. One pure crate serves both modes, the desktop app, the agent tools and the CLI, as `pincel-effects` does since the Fineliner merge (2026-09-06); copying the TypeScript into `ui/` would put logic in the UI and leave it without unit tests. Feature spec `vectorize-core.md` |
| 2026-11-01 | SVG export dialog: `pincel-wasm` and `pincel-image-wasm` depend on `pincel-trace` and each expose a `Vectorizer` class built from the export's source image inside Rust; it traces with a mode number and a flat `Float64Array` of options and returns the SVG and its counts. One shared Svelte dialog behind File ▸ Export ▸ SVG… in both editors | The UI mounts one editor and loads one wasm module, so each module needs the binding; building the source image in Rust avoids copying a full composite through JavaScript on every preview, and the flat vector follows the effects' wire format (2026-10-11) without a JSON dependency. Feature spec `vectorize-dialog.md` |
| 2026-11-04 | The effect catalog follows paint.net's menu structure: Effects ▸ Artistic, Blurs, Color, Distort, Noise, Object, Photo, Render, Stylize, plus a flat Adjustments menu, entries sorted by their translated name. Each catalog entry lists the modes it appears in; Pixel mode shows only effects that keep pixels hard-edged or work on colours (adjustments, noise, pixelate, quantize, morphology, outline, …), Image mode shows all. The filter is UI only — both cores and the agent tools keep accepting every wire name. Every algorithm is written clean-room from paint.net's documented behaviour; matching its pixels is not a goal. New parameter kinds angle, point, random seed and linked pair are UI kinds over the existing flat `f64` wire slots | The owner wants every paint.net effect and adjustment, but blurs and photo filters create in-between colours that break a pixel-art palette. paint.net is closed source since 3.36, so nothing can be ported; its official docs describe behaviour and parameters. Keeping the wire format means no core, wasm or agent change for the restructure. Feature spec `effect-catalog-v2.md` and the six effect specs after it |
| 2026-11-04 | The effect UI becomes a panel docked at the top of the right sidebar (drawer and bottom-sheet tab in the smaller layouts) instead of a floating box; the docked sidebar gets a splitter (240–560 px, default 288 px) whose width persists per mode in the IndexedDB layout prefs. While an effect is open the other panels and drawing tools are inert, zoom and pan stay available. Amends 2026-10-11 "One effect wire format" (its floating dialog) | The floating box could not be moved or resized and covered the canvas where the preview is judged; docking uses the layout both editors already share (`EditorFrame`) and works the same on phones. Feature spec `effect-panel.md` |
| 2026-11-04 | Several documents per editor: the mounted editor holds a list of tabs, each with its own document, undo history, file, unsaved state, view and selection; tool, colours and panel layout are shared. Tabs never mix modes: a same-mode document opens as a tab, another-mode document replaces the session (all tabs) after the unsaved-changes prompt, which lists every unsaved tab. Still exactly one editor mounted; each tab has its own autosave snapshot. Amends 2026-09-06 "Two cores, one shell" (one document per session) | The owner wants several images open in tabs and chose tabs within one mode. Both cores already hold several documents (Image handles, Pixel `Document` instances), so tabs stay inside the editor and the shell, routing and wasm loading per mode stay as they are. Feature spec `document-tabs.md` |
| 2026-11-04 | Tabs mix both modes (supersedes "Several documents per editor" of the same day): one tab bar holds Pixel and Image documents; each mode's editor keeps the tabs of its mode, at most one editor per mode is mounted and only the active tab's editor is visible and receives input; a mode's editor and wasm module load with its first document and are released with its last; tools and colours stay per mode. Opening a document never replaces another, so the unsaved-changes prompt only guards closing a tab or the desktop window | Owner changed the plan ("Mach die Tabs doch gemischt"). Keeping both editors mounted preserves each editor's state without serializing it, and loading a mode on demand keeps a single-mode session as light as before. Feature spec `document-tabs.md` (revision) |
| 2026-11-05 | The desktop app reads the system clipboard natively with the official `tauri-plugin-clipboard-manager` (Rust crate + `@tauri-apps/plugin-clipboard-manager`, read-image permission only) to offer a clipboard image on the start screen at launch and on focus (`copy-cut-paste` AC-27 – AC-33). | The webview's Clipboard API needs a user action on macOS and Linux; the plugin is Tauri's own and keeps the capability model. The PWA keeps reading only on a paste action. The owner approved the new dependency. |
| 2026-11-05 | MCP tool parity: every document-changing capability of the editor gets an MCP tool in `pincel-agent` (five feature specs `mcp-parity-*`; view state excluded). One tool name per capability across both modes: a tool works on every mode whose editor offers the capability and fails with the mode error elsewhere; the Pixel-only duplicates `selection.set_rect` / `selection.clear` give way to `select.*`, without aliases. | Agents should reach everything a user can do, and one name per capability keeps the tool list small and unambiguous for models; `tools/list` is read on every connect, so a rename costs clients nothing. |
| 2026-11-05 | History entries carry a kind from the core: every undo / redo step of `pincel-core` (`Bus`) and `pincel-image-core` (`UndoStack`) reports a kind id from a fixed, documented list per core (a merged or batched step reports the kind of the action that made it); `pincel-wasm` and `pincel-image-wasm` expose the kinds of the undo and redo history and a multi-step jump; the UI translates each kind (`history.<kind>`). | The History panel (`history-panel.md`) needs a name per step. Names from the core cover every path that adds steps (tools, menus, MCP, batches) and cannot drift from what the command did; a name passed in by the UI would leave non-UI steps unnamed. |
| 2026-11-05 | Image-mode live objects (shapes, line, gradient, text, selection transforms) are drawn into their layer at every change; `pincel-image-core` keeps their settings beside the document on the command bus, not in `.ora`; each edit is an undo step, commit folds them into one, Escape cancels and removes them, Enter (Ctrl+Enter for text) commits, any other command or active-layer change commits first; `pincel-image-wasm` adds begin / edit / commit / cancel / query. | One undo stack and one render path: save, autosave, export, effects, MCP and the History panel see exactly what the canvas shows, as in paint.net. Specs `image-live-objects`, `image-live-objects-ui`, `image-live-text`, `image-transform-handles`. |
| 2026-11-05 | Image mode gets selection transforms (scale and rotate with handles, Layer ▸ Rotate / Zoom); this lifts §5.4's "transforming a selection is Phase 2" for Image mode; §4.5 gains a budget of ≤ 33 ms per live transform update (4K document, 2048² selection). | paint.net parity is an owner priority; Pixel mode keeps its translate-only Move. |
| 2026-11-05 | `pincel-image-wasm` exposes the text layout (line boxes, caret positions) of a live text. | The caret and the glyphs must come from one layout (`image-live-text`). |
| 2026-11-05 | Image Line becomes Line / Curve (centripetal Catmull-Rom through 2–64 points, caps Round / Flat / Arrow, five dash patterns); the Shapes group gains triangle, diamond, star, block arrow, heart and callout, oriented by the drag. | The spline follows the drag (touch too); one tool and one MCP `draw.shape` type per capability (`image-shapes-curves`). |
| 2026-11-05 | Image mode gains a Clone Stamp (key C): Ctrl / ⌘+click or a Set-source toggle sets the source; aligned offset; each stroke samples the source as it was at the press, from the current layer or the composite; the source is per-tab tool state; MCP `draw.clone`. Reverses 2026-10-27 "clone stamp stays out". | paint.net parity; the stroke-start snapshot makes the result independent of pointer-event batching. |
| 2026-11-05 | Palette exchange codecs (`.gpl`, `.hex`, `.pal`, PNG) move from `pincel-core` into a new platform-free crate `pincel-palette` used by both cores; Image mode's Colors-panel palette is app state in IndexedDB, not document state. | Image mode loads and saves palettes like paint.net; one copy of the codecs keeps both modes reading a file the same way. |
| 2026-11-05 | Text tools use installed fonts: the PWA through Local Font Access (`queryLocalFonts`) or font files the user adds (kept in IndexedDB), the desktop app and `pincel-mcp` through `fontdb` (new dependency, MIT / Apache, pure Rust); the cores keep taking font bytes plus a face index (`registerFont(bytes, faceIndex?)`). | The cores stay platform-free; text stays pixels, so documents carry no font reference (`system-fonts`). |
| 2026-11-05 | `pincel-core` gains `Sprite::combine_selection` (the Pixel editor's replace / add / subtract / intersect rule) and `selection::{layer_canvas, composite_canvas}` (the Magic Wand's sample buffers), moved out of `pincel-wasm`, which keeps thin wrappers. | `pincel-agent` runs natively and must reach the same selection behaviour as the editor (`mcp-parity-selection-transform`); this follows the phase-0 precedent of `Sprite::paint_target_layer` (2026-10-29). |
| 2026-11-05 | Fill Selection's default key: Backspace on Windows / Linux, Option+Backspace on macOS, where Backspace stays Delete Selection; MCP `select.fill`. | paint.net parity without taking the Mac's only delete key. |
| 2026-11-05 | Image rulers, pixel grid (zoom ≥ 400 %) and units are view state drawn over the canvas: no undo step, nothing in files, no MCP tool; stored per user in IndexedDB; units use the document's DPI (default 96) through a read-only wasm getter; rulers toggle with Ctrl+Alt+R in the desktop app only. | View decoration is not document state; Ctrl+R is Rotate on desktop and reload in the browser. |
| 2026-11-05 | Image mode opens TGA, DDS (BC1–3) and ICO and writes TGA and ICO through the `image` 0.25 features `tga`, `dds`, `ico`; JPEG XL through `jxl-oxide` (decode) and `zune-jpegxl` (lossless encode); AVIF decode through `rav1d` + `avif-parse` only if a spike builds it for wasm within the +2.0 MB budget of the Image wasm module, otherwise AVIF stays unsupported; no AVIF encode. All dependencies approved by the owner. | paint.net parity with pure-Rust, wasm-safe codecs and a bounded bundle size (`image-formats-more`, `-modern`). |
| 2026-11-05 | File ▸ Print… (Image mode only) prints a print-only rendering of the PNG-encoded composite through `window.print()` / the webview's print. | No canvas readback (§17.1); one path for PWA and desktop (`image-formats-more-print`). |
| 2026-11-05 | MCP `doc.save` writes Image documents back in their own format (PNG / JPEG / WebP / BMP / TIFF) like the editor's Save; flattening that would lose something needs `flatten: true`. Supersedes `mcp-headless-image` AC-20. | Parity with the editor without losing layers silently when no user is present (`mcp-parity-export`). |
| 2026-11-05 | Pixel selection combine, wand sampling and paste / copy-target logic move from `pincel-wasm` into `pincel-core` as public API with thin wasm wrappers. | `pincel-agent` must run the editor's own selection and clipboard logic natively, as the 2026-10-29 phase-0 move did (`mcp-parity-selection-transform`). |
| 2026-11-05 | The Pixel pencil's dab-latency budget (§4.5, ≤ 8 ms) is measured from the page receiving the pointer event to the draw call, not to the next frame that starts after the draw; the browser performance script reports it as `dab-draw-latency`. The Image brush budget kept "pixels on screen" until 2026-11-06 (next entry). | Owner: the budget covers the work Pincel controls; Chrome dispatches `pointermove` aligned to the frame, so the wait for the next frame after a draw (up to one frame) is outside the app's reach (`performance-input-path` AC-04). |
| 2026-11-06 | The Image brush budget (§4.5, ≤ 16 ms) is measured like the Pixel pencil's: from the page receiving the pointer event to the draw call (`image-brush-4k` › `dab-draw-latency-p95`). | Owner, 2026-11-05: the presented-frame latency stayed over 16 ms (p95 32.3 ms on the reference machine), and the rest of it — the frame-aligned dispatch and the wait for the presenting frame — is not work the render cache owns (`performance-image-cache` AC-03). |
| 2026-11-05 | The effect UI becomes a small movable dialog over the canvas area (docked to the bottom edge below 640 px); while it is open the rest of the UI is dimmed and inert, the canvas is not and keeps zoom and pan; the panel position persists per mode in the IndexedDB layout prefs. The sidebar splitter stays. Amends 2026-11-04 "The effect UI becomes a panel docked at the top of the right sidebar". | Owner: the docked panel was misleading, because the tools beside it looked usable but were inert. A dialog with a dimmed surrounding shows the modal state; dragging answers the 2026-11-04 complaint that the old box covered the preview. Feature spec `effect-panel.md` |
| 2026-11-06 | PixelAssist, an in-app AI chat (desktop only): the Assistant panel starts an agent CLI the user has installed (Claude Code, Codex CLI, Gemini CLI, opencode) as a child process per answer; the CLI runs the model loop and reaches Pincel only through the live MCP endpoint (`mcp-live-desktop`) with a token issued for that chat, configured so that its only tools are Pincel's plus web search. Pincel contains no LLM client, API key or account handling. Tools that return pixel data are hidden from cloud models until the user allows it per chat. Amends §13.7 (local-first): the app itself still sends nothing to a cloud; a cloud model is reached only through the user's own CLI, and image data only after that opt-in | The owner wants to chat with an agent that edits the image. The 96 agent tools and the live endpoint already exist or are specced; the CLIs bring model choice (local models through opencode), login and the tool loop, so Pincel adds a panel and a process instead of a provider stack. A prompt rule cannot guarantee privacy; hiding the pixel tools can. Feature specs `ai-chat-panel`, `ai-chat-clis` |
| 2026-11-06 | Generative images through ComfyUI (desktop only): `pincel-tauri` talks to a ComfyUI server (found locally, started from an existing installation, a custom URL, or the managed install) over its HTTP API with `reqwest` and its WebSocket with `tokio-tungstenite` (new dependency, MIT / Apache-2.0, pure Rust, approved by the owner); `reqwest` is already in `Cargo.lock` through the updater plugin. Built-in workflow templates use ComfyUI core nodes only. `gen.image` / `gen.models` are host tools of the desktop live endpoint, not part of `pincel-agent`, which stays free of I/O; headless `pincel-mcp` does not offer them. Results are proposals until the user applies one as a new layer (one undo step); in Pixel mode they are scaled to the target and mapped to the palette of indexed sprites. Lifts "generative image models" from the out-of-scope lists of `mcp-headless-pixel` and `mcp-live-desktop` for the desktop app | The owner wants Pincel to paint with a local image model, from a panel and from the chat. ComfyUI is the common local backend (krita-ai-diffusion builds on it); talking to it from Rust keeps the webview's CSP closed. Host tools keep the platform-free agent crate platform-free. Feature specs `comfyui-connect`, `comfyui-generate`, `comfyui-generate-pixel` |
| 2026-11-06 | Managed ComfyUI install: on request Pincel downloads, at runtime and into a folder the user picks, a pinned `uv`, Python 3.12 through `uv`, a pinned ComfyUI release, PyTorch for CUDA (NVIDIA on Windows / Linux) or MPS (Apple Silicon), and model packages from a fixed catalog (SDXL base, SD 1.5, Flux.1 schnell, an SDXL pixel-art LoRA) pinned by URL and SHA-256, each license shown and accepted before its download. No ComfyUI, Python or model file ships with Pincel. Downloads and extraction use `reqwest`, `sha2`, `zip`, `flate2`, `tar` — all already in `Cargo.lock` through the updater plugin, now direct dependencies of `pincel-tauri`; processes start through `std::process` | ComfyUI and krita-ai-diffusion (whose managed server is the model for this approach) are GPL-3.0, Pincel is MIT OR Apache-2.0: ComfyUI stays a separate program reached over HTTP and no plugin code is copied. `uv` resolves Python and the right PyTorch build per platform, so Pincel ships no Python. Feature spec `comfyui-install` |
| 2026-11-06 | The public wasm API of `pincel-wasm` adds `rotateLayer(angle, method)`, `previewRotate(angle, method, zoom)`, `rotateInputSize()` and `rotspriteMaxSide()` for Layer ▸ Rotate… (`docs/specs/rotsprite.md`); `method` is `nearest` or `rotsprite`, and no existing method changes. | The dialog needs a one-step rotation, a preview that leaves the document and history alone, and the input size to show the RotSprite cap notice before Apply; added methods keep the §17.5 npm surface backward compatible. |
| 2026-11-08 | OCR (text recognition) as a Rust port of Tesseract's LSTM recognizer in a new workspace crate `pincel-ocr`: a pure library (no platform dependencies, no file I/O) that reads Tesseract's `tessdata_fast` 4.1.0 models (int8 LSTM) and decodes without dictionaries in v1, plus its own simplified page layout for screenshots and prints. `pincel-image-wasm` depends on it; v1 surfaces it only in Image mode (Tools ▸ Recognize Text…). The German and English models are committed to the repository and served from Pincel's website at a versioned URL, downloaded on first use, checked against a pinned SHA-256 and stored in IndexedDB; they are not part of the PWA precache or the installer. `pincel-ocr` is licensed Apache-2.0 only (not `MIT OR Apache-2.0`) and carries Tesseract's NOTICE, because it is a derivative work of Tesseract. Feature specs `ocr-recognizer`, `ocr-page`, `ocr-dialog` | The owner wants OCR in Pincel rather than in amigo-blinzel (an editor works with the text; the viewer stays a viewer). Owner chose a port over `tesseract.js` (UI-only, unreachable for MCP / CLI) and over `ocrs` (own models, weaker German): one engine for every surface with Tesseract's mature models, following the `pincel-trace` precedent (2026-11-01). Downloading on first use keeps the PWA and installer small for users who never use OCR; the own website keeps the PWA free of third-party requests (§13.7) |
| 2026-11-09 | Retire the marketing site (`website/`) in favour of amigo-labs.dev/pincel (issue #141), superseding the site half of 2026-10-11 "Production host": the org site `amigo-labs/website` builds Pincel's pages from this repository's `docs/site/` (checked by `.github/workflows/site-data.yml`). `pincel.amigo-labs.dev` keeps only the editor at `/app/`; its old pages answer with 301 redirects (`cloudflare/_redirects`: `/embed` → `/pincel/embed/`, `/about` → `/pincel/about/`, everything else → `/pincel/`, German pages to `/de/pincel/…`), and `scripts/cf-build.sh` builds `ui/` only. `website-spec.md`, `website.md` and `website-comparison.md` are superseded. | One site for all amigo-labs projects instead of a second SvelteKit app to keep in step; the editor URL that installed PWAs use stays the same. |
| 2026-11-10 | One button language for both modes: `.panel-btn` (app.css) gets a pressed state, a `danger` variant for actions that lose work, a primary fill of `#2563eb` and a busy state; toggles that are on and the active tool share one accent state (`.btn-on`). Text buttons go through `ui/src/lib/components/Button.svelte` (variant, busy, icon, shortcut keycap); markup that still writes the classes keeps the same look. One tooltip layer (`ui/src/lib/shell/TooltipLayer.svelte`) replaces the OS tooltip for every element with a `title`: themed, shortcut as keycap, no tooltip on touch. The `title` attribute stays in the markup and is only parked while the tooltip shows. No new dependencies. | No button answered a press, white on the accent `#3b82f6` reached only 3.7:1, Don't Save / Discard looked like any other button, and a toggle that was on used a grey one step from hover while the tool rail used the accent. OS tooltips come late, look foreign and bury the shortcut in brackets. Keeping `title` as the source keeps every component and the e2e locators (`getByTitle`) as they are; a press, a key or a scroll restores it at once. |
| 2026-11-11 | `rustls` 0.23 (`default-features = false`, `ring` provider) as a direct `pincel-tauri` dependency, approved by the owner; already in `Cargo.lock` through the updater plugin, no new crate. `pincel-tauri` installs it once as the process-wide crypto provider | `reqwest` is compiled with `rustls-no-provider` (through `tauri-plugin-updater`) and panics when a client is built without a process-wide provider; the updater installs one only inside its own check. Serves `comfyui-connect` HTTPS (custom URLs) and the downloads of `comfyui-install` / `comfyui-generate` |
| 2026-11-11 | The live MCP endpoint is a small HTTP/1.1 server on `std::net` (a thread per connection, JSON responses, keep-alive) instead of `hyper` / `hyper-util`, superseding the HTTP-library half of 2026-10-29; its tokens and session ids come from the standard library's OS-seeded hash keys. Both wasm modules depend on `pincel-agent` for `agentCall`, `pincel-tauri` on `pincel-agent` and `pincel-mcp` (docs/specs/mcp-live-desktop.md, Decisions). | hyper 1.x needs tokio's `TcpListener` and `http-body-util` as further direct dependencies the 2026-10-29 approval did not cover, and a token needs an RNG crate; one local route with small JSON bodies needs neither, so the endpoint adds no dependency at all. |
| 2026-11-11 | Update choice in the desktop app, the same in amigo-blinzel and amigo-krake: on the first start of a copy that can update itself a question offers "Install automatically (recommended)", "Notify me when an update is available" and "Never check for updates"; the choice is changed later in the About dialog, which shows the version and every update option. "Notify" checks once a day like "automatic" but only announces a new version (Install / Later, once per version). Nobody asked means automatic: closing the question without a choice, a silent Windows install, and copies from earlier versions (their stored on / off is kept). The Help menu's Install Updates Automatically checkbox goes away; Check for Updates… stays. Amends 2026-10-26 ("updates itself silently"). Feature spec `desktop-app` AC-22 to AC-30. | The owner wants users to decide how an app changes itself, asked once and alike in all amigo-labs apps. A first-start question works on every platform, while an installer page would exist only on Windows (macOS has no installer, Linux installs from the command line). "Notify" serves users who want to know before a version changes; automatic stays the default and the recommendation because silent updates are what keeps most copies current. |
| 2026-11-11 | The web editor moves from `pincel.amigo-labs.dev/app/` to the root `pincel.amigo-labs.dev/`, and is deployed only by a release: `release.yml` builds the site (`scripts/web-site.sh`: the editor with `base: '/'`, the OCR models, `cloudflare/`), attaches it as `pincel-web.zip` and deploys exactly that zip with `wrangler deploy` (secrets `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`); Cloudflare's Git integration no longer builds every push (`scripts/cf-build.sh` and `[build]` in `wrangler.toml` removed). Installed PWAs keep working: the manifest keeps the old `id` `/app/`, `/app/` answers with a 301 to `/`, and `/app/sw.js` is a stand-in worker that removes the old `/app/` cache, unregisters itself and sends its windows to `/`. Amends 2026-10-11 "Production host" and 2026-11-09. | The owner wants the app at the domain's root (the documentation lives at amigo-labs.dev/pincel, so `/app/` separates nothing any more) and the web app at the same version as the desktop app. The same origin keeps every IndexedDB store (autosave, recents, prefs, fonts, OCR models). A plain redirect of `/app/sw.js` would not work: browsers refuse a redirected service-worker script, so the old worker would keep serving its first cached bundle (the desktop-app Gotcha). Deploying the release zip, not a rebuild, ships the files the release tested. |

| 2026-11-11 | The desktop app's native job backend takes its data over a loopback HTTP endpoint of the Tauri process (`127.0.0.1`, random port, random bearer token, only the app's own `Origin` and `Host`, written on `std::net` without a new dependency), which the Web Worker `fetch`es (request body the snapshot, response the result); Tauri `invoke` carries only the endpoint's address. Approved by the owner. | `invoke` moves bulk bytes at about 18 MB/s on WebView2 and blocks the page meanwhile, so the native backend lost to the worker at every size (performance-desktop-jobs); a fetch from the worker keeps the bytes off the main thread and goes through the browser's network stack. |
| 2026-11-11 | `libm` 0.2 (MIT OR Apache-2.0) is a dependency of `pincel-effects` and `pincel-image-core`; their transcendental float functions (`exp`, `sin`, `cos`, `tan`, `powf`, `ln`, `hypot`, `atan2`, …) call it instead of `std`. Approved by the owner. | `std` uses Rust's `libm` port on wasm32 but the OS math library natively, which rounds differently in the last bit (up to a quarter of the results on Windows); calling `libm` everywhere makes native output bit-identical to the browser's without changing the browser's. |
| 2026-11-11 | `multiversion` (MIT OR Apache-2.0) dispatches the native job kernels to an AVX2 build at runtime, optional behind `pincel-effects`' `parallel` feature, so the wasm builds never link it and the code has no `unsafe` of its own. Approved by the owner. | AVX2 by runtime detection needs an `unsafe` call into a `#[target_feature]` function; the dispatch crate keeps that out of the workspace's code, and a blanket `target-cpu` would drop pre-2013 x86 CPUs. |
| 2026-11-12 | The UI ships in six locales (en, de, es, ja, fr, pt-BR) with the own typed dictionaries kept (2026-10-12 "Own DE/EN dictionary" revisited, as it asked for a third locale with other plural rules): count messages take a small ICU subset, `{n, plural, one {…} other {…}}`, resolved with `Intl.PluralRules`, and numbers, percentages and dates with `Intl.NumberFormat` / `DateTimeFormat` — no i18n dependency. | The browser's `Intl` already carries every locale's plural rules and number formats; a library would add a runtime dependency for what one small formatter (`ui/src/lib/i18n/format.ts`) does, and the dictionaries stay type-checked against `en.ts`. |
| 2026-11-13 | The desktop app's native job backend is removed (`performance-desktop-jobs` dropped): the loopback job endpoint, the native job runner and the UI's native routing go; Image jobs run in the Web Worker (with its main-thread fallback) in both builds. Supersedes the native-backend parts of the 2026-10-29 engine row and the 2026-11-11 loopback row. `libm` stays (native builds such as `pincel-mcp` must still compute the browser's bytes); the `parallel` feature (`rayon`, the `multiversion` AVX2 row kernels) stays in `pincel-effects` / `pincel-image-core`, but no build enables it any more. Owner decision. | Measured on the idle reference machine, the SIMD worker is as fast as or faster than the native backend at every size, transfer included (Gaussian r 10 at 3840×2160: 592 vs 606 ms; encodes slower natively throughout; a 10-layer 4K blur 749 vs 8629 ms), so no crossover exists and nothing ran natively; a dormant second backend is code, tests and a loopback server for no gain. |
| 2026-11-13 | Transform drag preview: during a drag of the Move tools' transform box the editor draws the lifted selection content through the box's affine map with a canvas transform, over the composite with the hole the lift leaves (both handed over once by the core when the drag starts), and the core applies the transform once when the drag ends. The core applies a live transform when a drag ends and at every quality change, not at every pointer move; the §4.5 budget row measures the drag preview (pointer move → presented frame, ≤ 33 ms p95). Amends 2026-11-05 (selection transforms) and the owner decision of `image-transform-handles` "the core applies the live transform at every change". | Owner: a full-resolution core apply per pointer move measured 381 ms p95 for a 2048² selection on the 4K 10-layer document (147 ms natively for the core alone), and no CPU path reaches 33 ms. The undo model stays: one step per finished drag, folded on commit. During a drag the preview shows the content over the composite at the layer's opacity; the layers above and the blend mode apply again on release. Feature spec `image-transform-handles` AC-07, AC-20, AC-23 |
| 2026-11-15 | Pincel takes the shared amigo app theme: colours for a dark and a light palette, type, spacing, radii and component classes come from amigo-labs/website (`theme/`, written into `ui/src/theme/` by its `scripts/theme.ts` and checked by the Site data workflow), and the only colour Pincel owns is its accent, `accent` in `docs/site/project.yml` (`#29adff`), split there into roles. Dark stays the default; Light and System are a setting. The workspace around the document follows the palette. Inter is the UI font, bundled through the new dependency `@fontsource-variable/inter` (latin subset). The `pc-*` tokens of §9.2 become aliases of the shared tokens (`amigo-theme`), and the controls move onto the shared components (`amigo-theme-controls`). | Owner decision: every amigo app has the same look and differs only in its accent. One source in the website, where the brand colours and the app icons already come from, keeps six apps from drifting apart; generated files plus a CI check need no package registry and work for the Rust apps too. A light mode was in the backlog and comes with the shared palette. Bundling Inter gives the same type on every OS and offline; the system font would differ per platform. Dark as the default leaves every existing user's Pincel as it is. |
| 2026-11-15 | AI upscaling through ComfyUI (desktop app, Image mode): Image ▸ AI Upscale… runs an upscale model over the composite with the core nodes `UpscaleModelLoader` and `ImageUpscaleWithModel`, enlarges the document and adds the result as a new layer (one undo step); an optional refine pass repaints the result in overlapping tiles, each an ordinary image-to-image job. The tiles are planned, cut and blended by `pincel-image-core`, which `pincel-tauri` now links (a workspace crate, no new external dependency); no custom node is used. The managed install's catalog gains Real-ESRGAN x4plus (BSD-3-Clause) under `models/upscale_models`. `gen.upscale` is a host tool of the desktop live endpoint like `gen.image`, and `gen.models` also lists upscale models; with refine, `gen.upscale` measures the `gen.*` time limit per finished tile. Takes "upscaling" off the backlog of the 2026-11-06 ComfyUI entry | Owner request, pointing to a comparison of a photo and its two-pass upscale (model upscale, then generative detail). Core nodes keep every stock ComfyUI usable (2026-11-06); cutting and blending tiles in the core makes the seams testable without a GPU, and doing it in the backend keeps tiles off the slow IPC path. Real-ESRGAN's license allows commercial use and its file downloads without login. Feature specs `ai-upscale`, `ai-upscale-refine` |
| 2026-11-16 | Generation reviewer: with "Review" on in the Generate panel, Pincel starts a second agent CLI (the `ai-chat-clis` adapters) per review step in a **review session** of the desktop live endpoint with its own per-step token, whose only tools are host tools that read that review job (variants, input, mask, prompts, lessons) and submit its result (scores, revised prompt, lesson list); no document tools, web search, files or shell. Lessons are kept app-wide per model family as local app data. Image data reaches a cloud reviewer only after the user allows it per CLI and model. Applies to the Generate panel only, not to `gen.image` from the chat | The owner wants generations to improve over time through a second agent that judges them. Reusing the CLI adapters keeps Pincel free of an LLM client (2026-11-06 PixelAssist); a session that can only read its job and submit a verdict cannot change the document, and a structured submit tool works for every CLI. Feature spec `generation-self-improvement` |
| 2026-11-16 | Generation info: a layer made from a generated variant keeps its generation info (prompt, negative prompt, model, LoRA and its strength, strength, seed; `comfyui-generation-info`). Image mode adds an optional field to `pincel-image-core`'s `Layer` and writes it to OpenRaster as attributes in a `pincel` XML namespace on the layer's `<layer>` element, which other OpenRaster readers ignore; a file without them reads as before. Pixel mode adds no field and no chunk: the info is the layer's Aseprite user-data text in a fixed `Label: value` form, so `.aseprite`, the snapshot and Aseprite itself already carry it. Owner, 2026-11-16. |
| 2026-11-16 | Agent stroke batches: `draw.strokes` paints a list of `draw.stroke` strokes on one target layer as one undo step, in both modes (at most 1000 strokes / 100 000 points per call; one invalid item fails the whole call). It is the same capability as `draw.stroke`, offered in bulk, and the one exception to "one tool name per capability" (2026-11-05). Image strokes also take per-point `pressure` with the editor's Pressure → Size / Opacity switches (`agent-painting`). | Painting a picture stroke by stroke takes hundreds to thousands of strokes; one call per stroke costs a round trip and an undo step each, and a painting pass should undo as one step in live mode. Tapering strokes need pressure, which the core already supports. |
| 2026-11-17 | Animated images open in Pixel mode: a GIF, WebP or PNG with more than one frame asks on open between "animation (Pixel mode)" and "first frame (Image mode)"; `pincel-core` decodes all frames (GIF via `gif`, APNG via `png`, both already dependencies) and gains `image-webp` (0.2, pure Rust, already in the lockfile through `image`) as a new direct dependency for animated WebP (`animated-image-import`). Sprite sheets import into a new Pixel document through a grid with a detected suggestion (`sprite-sheet-import`). | Pixel mode already has frames, durations and APNG / GIF export, Image mode has no frames; asking keeps today's first-frame behaviour one click away. `image-webp` is the decoder `image` itself uses, so it adds no new code to the build, and decoding in Rust (not the browser's `ImageDecoder`) works in WKWebView and in `pincel-mcp`. |
| 2026-11-18 | macOS shows the native menu bar only (feature spec `macos-native-menu`). While an editor tab shows, the renderer serializes the active editor's `MenuDef[]` (per entry an id, label, enabled, checked, separator, submenu and a native accelerator for ⌘ / ⌃ / ⌥ chords) and pushes it with one Tauri command, `set_editor_menu`; the shell builds App menu + those menus + Help and routes a click back through the existing `menu` event by entry id, where a renderer-side table holds the `run` closures. `null` restores the fixed start-screen menu. The editors leave every chord the native menu currently binds to it (`nativeMenuOwns`, now driven by the pushed tree instead of a fixed set). While a text field has focus the tree swaps Cut / Copy / Paste / Select All for AppKit's predefined items and binds only the formerly native-owned chords. The in-window menu bar is not rendered where `hasNativeMenu()` holds. Extends 2026-10-27. | Two menu bars on macOS, the in-window one a superset (owner request). Mirroring the renderer's menu data keeps one source of truth: the menus, their labels, dimming and check marks are already built per mode, so a second, Rust-side menu definition would drift. Native accelerators for single keys would take keys from text fields (AppKit key equivalents fire before typing), so only modifier chords are bound; text fields keep native cut / copy / paste / select all because WKWebView routes them through those predefined items. |
| 2026-11-18 | Move Layer drag preview (Image mode): during a Move Layer drag, and a Move Selected Pixels drag with no selection, the editor draws the moved layer at the drag offset between the composite of the layers below and the composite of the layers above, all three handed over once by the core when the drag starts; the core applies the move once on release. §4.5 gains the row "Move Layer drag preview, Image 4K, 10 layers: ≤ 33 ms (p95)". | Owner report: the layer only jumped to its place on release. Same approach as the transform-box preview (2026-11-13), split into below / moved / above so the layers above stay on top during the drag. Feature spec `image-move-layer-preview`. |
| 2026-11-18 | Layer overhang (Image mode): a raster layer in `pincel-image-core` stays canvas-sized for every tool, effect and the composite, and keeps the pixels Move Layer pushes past the canvas edge beside it as an optional overhang, so moving the layer back restores them. Undo / redo and OpenRaster (layer image larger than the canvas at a negative or positive `x` / `y`) keep it, up to one canvas size beyond each edge; autosave need not; Canvas Size, Resize, Crop, image and layer rotations / flips, Rotate / Zoom, Merge Down and Flatten discard it. Narrows `image-editing` AC-21 for Move Layer. | Owner, 2026-11-18: pixels dragged out and back were cut off. Layers with their own size and position (Photoshop model) would change every tool, effect, the composite and the codecs; the overhang changes only Move Layer, the layer record and the OpenRaster codec. Feature spec `image-move-layer-offcanvas`. |
| 2026-11-25 | Frame layout (UI refresh, feature spec `frame-layout`): the editor frame is ordered from general to specific, top to bottom — app bar (menus, Undo / Redo, command search, panels toggle), document tabs across the full width with a New button, then tool rail, options bar and canvas, then one status bar across the full width. The app bar no longer shows the document name, the unsaved marker or the mode badge; the tab does. The zoom control moves from the canvas corner into the status bar (it stays over the canvas on phones) and its value opens a list (Fit to Window, Actual Size, fixed steps) instead of fitting on click. Both modes show the same status bar: notice or tool name, pointer position, size, frame (Pixel), zoom; version and render backend move to the About dialog. The macOS desktop app, which draws no menus, puts the tabs into the app bar's row. Amends 2026-10-11 (frame regions), 2026-11-04 (tab bar place) and 2026-11-18 (what the macOS top bar keeps); the breakpoints, menus and keymap stay. | Owner request 2026-11-25: ease of use, logical arrangement, familiar patterns; mock-up approved the same day. Name and mode were shown twice, the options bar stood between a document and its tab, and zoom, undo and status differed in place or content from what Photoshop, paint.net and browsers taught users. |
| 2026-11-25 | Tool rail (UI refresh, for the later feature spec `tool-rail-colors`): the rail ends with a colour well showing the foreground and background colour (click opens the colour picker; swap and reset as in the Colors panel). Both modes list the same groups for the same concept: Pixel mode gains Hand (`H`) and Zoom (`Z`); Fill and Gradient are one group on `G` in both modes, and `N` keeps selecting the gradient directly; Pixel mode's Filled Rectangle and Filled Ellipse variants go, the shape Mode option covers them. Narrows 2026-10-28 ("tool icons stay monochrome"): that rule is about the icons; the well shows the user's own colours, as the Colors panel does. | The colours were only reachable in the sidebar, which can be closed; Photoshop, paint.net and Aseprite keep them at the tools. One set of groups means a key and a place learned in one mode hold in the other. |
| 2026-12-01 | ComfyUI on RunPod Serverless (desktop app), after the owner's project `daniel-rck/h3nry`: "RunPod" is a fifth server choice. With the user's RunPod API key `pincel-tauri` creates a network volume, a generation endpoint and a downloader endpoint (each at most one worker, none always on; idle timeout 3 min by default) and sends the built-in workflows as jobs (`/run`, `/status`, `/cancel`) over `reqwest`. Pincel builds and publishes two container images on GHCR: the generation image (`runpod/worker-comfyui` base, pinned ComfyUI, a handler patch reporting step progress and the GPU) and the downloader image (lists, downloads with SHA-256 check, removes models on the volume). The API key and a Hugging Face token for gated models live in the system keychain through the `keyring` crate (new dependency of `pincel-tauri`, MIT OR Apache-2.0, approved by the owner); the Hugging Face token goes only into the download job. The model catalog gains Juggernaut XL, RealVisXL, Flux.1 dev, SD 3.5 Large and Qwen-Image; built-in workflows gain a variant for models made of separate files (core nodes only); every catalog package shows its strengths | The owner wants stronger models than local GPUs run. Serverless bills per second and keeps nothing running after use, and its endpoints accept only authenticated requests; Pods would bill until stopped and expose ComfyUI without authentication. A downloader endpoint avoids a pod lifecycle. End users cannot use RunPod's build-from-GitHub, so Pincel publishes the images. The keychain keeps secrets out of plain-text files. Feature specs `comfyui-runpod`, `comfyui-runpod-models` |
| 2026-12-23 | Private layers (feature spec `agent-private-layers`): a layer or group carries a `private` mark only the user sets. `pincel-agent` enforces it once, in `call()`, for the chat, live MCP and the headless server: private layers are left out of every composite and export an agent gets, calls that name them or would bake them into another layer are refused, and a tool without a rule is refused. Both cores keep the mark through duplicate, merge and flatten. File formats: `.ora` gains the attribute `pincel:private`; `.aseprite` stores a last line `Pincel: private` in the layer's user-data text | Hiding a layer protects nothing: agents can read single layers and show hidden ones. One checkpoint cannot be forgotten by a new tool. `aseprite-loader` drops unknown layer flag bits, and user-data text survives a save in Aseprite |
---

## 16. Phase 1 Milestones

| # | Milestone | Exit Criterion |
|---|-----------|----------------|
| M1 | `pincel-core` document model + commands + undo/redo, no I/O | Unit-tested command application + revert for image cels; CI green |
| M2 | `aseprite-loader` integration, read fixture set | All test fixtures load into Pincel model without loss |
| M3 | `aseprite-writer` MVP (image layers, palette, frames, tags) | Round-trip test passes for image-only documents |
| M4 | `pincel-wasm` + minimal Svelte UI: open file, view, pencil tool, save | Demo: open `.aseprite`, paint, save, reopen in Aseprite — file is valid |
| M5 | Full tool set (Section 5.2 except Tilemap Stamp + Slice Tool) | Each tool has interaction tests; UX feels native |
| M6 | Tilemap support: read/write, Tilemap layer, Stamp tool, Tileset Panel | Round-trip test for tilemap fixtures; `amigo_assets` loads Pincel-saved tilemap correctly |
| M7 | Slice support: read/write, Slice tool, 9-patch + pivot UI | Round-trip test; engine can read Pincel slices as collision rects |
| M8 | PWA polish: service worker, IndexedDB autosave, recent files | Lighthouse PWA score ≥ 90 |
| M9 | Tauri build: native FS, OS dialogs, menu bar, file association | Installable on Windows + macOS + Linux; opens `.aseprite` files via OS |
| M10 | Performance pass: dirty-rect compose, profiling | 256×256 sprite at zoom 32 maintains 60 fps on M1 / mid-tier Windows |

Estimated Phase 1 effort: 3–4 months solo with focused work; longer with the `aseprite-writer` work being more thorough than minimal.

---

## 17. Lessons from Prior Art (Piskel)

Piskel is the closest peer to Pincel: web-based, open-source, sprite-and-animation-focused. It has 12.4k GitHub stars, ran for ~14 years, and entered a multi-year modernization effort starting 2026. Reading its issue tracker is a gift — both for what to avoid and for what users have begged for over a decade.

### 17.1 Architectural Anti-Pattern: Canvas as Source of Truth

Piskel issue **#1245** ("Move Away from Canvas as Data Source") documents that Piskel uses `<canvas>` elements as the authoritative pixel store: layer compositing runs through canvas APIs, file imports go via canvas-draw-then-readback, exports re-render from canvas. This worked for 14 years until browser anti-fingerprinting started "nudging" canvas pixel values. Brave broke first; other browsers will follow. Piskel's stated solution direction is exactly the architecture Pincel ships with on day one:

- Pixel state in pure memory (`Vec<u8>`, owned by `pincel-core`)
- All compositing manual, in Rust
- Canvas / WebGPU treated as render-target only, never a data source

This is encoded in the `compose()` contract (Section 4) and is non-negotiable. **Never read pixels back from the canvas.** If a feature seems to require it, it's the wrong design.

### 17.2 Stack Validation

Piskel issue **#1246** ("Piskel modernization") describes the migration the Piskel team is currently running:

- Build system → Vite
- JS → TypeScript
- IIFEs / namespaces → ES modules
- E2E → Playwright
- Goal: ship as an importable npm library

This is precisely the Pincel stack as specified in Sections 9 and 11. Pincel starts where Piskel hopes to arrive after multi-year migration. No design changes needed; this is validation.

### 17.3 Recurring Feature Requests → Pincel Mappings

These have been requested for years in Piskel's tracker. Pincel should accommodate them by design, not as afterthoughts.

| Piskel Issue | Request | Pincel Approach |
|--------------|---------|-----------------|
| #1264 | Rotate / flip selection | Phase 2 selection ops; Aseprite has it, free with format compatibility |
| #1243 | Text tool | Phase 2; bitmap-font rendering, optional |
| #1234 | Bucket fill across multiple frames | First-class `FrameScope { Current, AllFrames, TagRange, Selection }` modifier on every applicable tool / command |
| #1232 | Better downscaling / resize quality | Configurable resampling: Nearest, Scale2x/3x/4x, hqx, RotSprite |
| #1229 | npm-package / embeddable | Section 15 decision; `pincel-wasm` is a documented public API from Phase 1 |
| #681 | JSON export | Section 7.3; sprite-sheet sidecar JSON in Aseprite `--data` format for ecosystem compat |
| #661 | CLI args (open file from terminal) | Tauri build supports this natively; UI receives `initial-file` event on launch |
| #636 | Pixel grid display option | Standard view toggle; on by default at zoom ≥ 8 |
| #562 | Bigger canvases | No artificial limit; document model is bounded only by available memory |
| #403 | Align to center | Sprite-level transform commands (rotate, flip, align, trim) |
| #402 | Tiling / seamless mode | Phase 2; Aseprite-style canvas wrap-around for seamless authoring |
| #658 | Better camera / pan ergonomics | Standard: space-drag, middle-click-drag, mouse-wheel-zoom-to-cursor |
| #762 | Better UI space usage | No persistent top-banner / account chrome; panels collapsible and dock-tabbable (Section 9.2) |

### 17.4 Mobile / Tablet Support

Piskel README states: *"There is no support for mobile."* This is a self-imposed limitation rooted in event-handling assumptions made in 2012. The pixel-art community on iPad with Apple Pencil is large and underserved.

Pincel's input layer uses the modern `PointerEvent` API end-to-end, capturing pen pressure, tilt, and pointer-type from day one (Section 9.4). Two-finger pan/zoom is part of the standard input handling, not a tablet special case; a two-finger tap undoes and a three-finger tap redoes (Edit ▸ Settings… ▸ Touch gestures, on by default), and a pen's eraser end erases for that stroke without changing the selected tool (docs/specs/tablet-gestures.md). On-screen Shift / Alt toggles stand in for the keyboard (§9.4). In Image mode the brush and eraser read stylus pressure per sample (coalesced events included) and scale the dab size and / or opacity, each switchable in the tool options; mouse and touch paint at full pressure. The flat tip has an angle (default 45°) and, with "Tilt turns the nib" on, follows the stylus azimuth per sample (Pointer Events `azimuthAngle`, else `tiltX` / `tiltY`); an upright pen or one without tilt uses the angle. In Pixel mode the Pencil and Eraser scale their stamp size to max(1, round(N × p)) behind the same on-by-default "Size" option, interpolated per Bresenham step; Pixel-mode tools scale stamp size only, never opacity (Decision Log 2026-10-29). Pincel's PWA build is the reference target for iPad — Tauri-on-iPad is not a supported path (Tauri mobile is Android-first, iOS support is alpha).

This means Pincel should design its tool palette and shortcut layout to be **usable without keyboard modifiers**. Long-press for context menus, on-screen modifier keys (the Aseprite mobile pattern), pinch-to-zoom. Validate this in M5 (full tool set milestone).

### 17.5 Embeddability as a Phase-1 Concern

Repeated Piskel requests for "Piskel as a React component" (#1229) and "Piskel as a JS library" (#1246 stated goal) show this is a real recurring need. Game engines, level editors, and asset-pipeline tools want an embedded pixel editor, not a separate app.

`pincel-wasm` ships with a stable, documented public API from Phase 1 (M4 acceptance):

```typescript
// Public package surface
import { Pincel, ColorMode, ToolId } from '@amigo-labs/pincel';

const pincel = await Pincel.create({
  width: 64,
  height: 64,
  colorMode: ColorMode.Rgba,
  // ... options
});

pincel.mount(htmlElementForCanvas);
pincel.openFile(asepriteBytes);
const bytes = await pincel.saveAseprite();

pincel.on('change', () => {/* … */});
pincel.on('save', (bytes) => {/* … */});
```

The Pincel app itself is then a thin shell on top of this same package. This is a deliberate constraint: if the public API is sufficient to build the app, it's sufficient for embedders.

---

## 18. Competitive landscape

Snapshot as of 2026-10-28, checked against vendor sites, docs, release pages and app stores (§18.6). GIMP and Photoshop are left out on purpose: Pincel doesn't compete with full-scale photo suites. §17 covers Piskel's architecture in depth; this section compares features and positioning.

Legend: ✓ yes · ✗ no · ~ partial (see note) · ? unverified. An entry marked \* comes from prior knowledge and was not re-checked in this pass. Re-check before quoting any of it externally; several of these tools ship monthly.

### 18.1 Pixel-art editors — platforms and business

| Tool | Win | Mac | Linux | Web | iPad | Android | Price / license | Latest release | Scripting | Embeddable |
|------|-----|-----|-------|-----|------|---------|-----------------|----------------|-----------|------------|
| **Pincel** | ✓ | ✓ | ✓ | ✓ PWA, offline | ~ PWA | ~ PWA | Free, MIT OR Apache-2.0 | active | ✗ (§13.5) | ✓ npm `@amigo-labs/pincel-wasm` |
| Aseprite | ✓ | ✓ | ✓ | ✗ | ✗ | ✗ | $19.99 one-time; source-available EULA | 1.3.18.6, 2026-09 | ✓ Lua + extensions | ~ CLI batch |
| LibreSprite | ✓ | ✓ | ✓ | ~ old online build | ✗ | ~ old APK | Free, GPL-2.0 (pre-EULA Aseprite fork) | 1.3, 2026-10 | ✓ JavaScript | ✗\* |
| Pixelorama | ✓ | ✓ | ✓ | ✓ | ✗ | ✓ APK | Free, MIT | 1.2.3, 2026-09 | ✓ extensions, shaders | ~ CLI export |
| Piskel | ✓ | ✓ | ✓ | ✓ | ✗ | ✗ | Free, Apache-2.0 | 0.15.0, 2018 (master still gets fixes) | ✗\* | ✗\* |
| Lospec Pixel Editor | ✗ | ✗ | ✗ | ✓ desktop browsers | ✗ | ✗ | Free, GPL-3.0 | discontinued (last commit 2024-06) | ✗ | ✗ |
| Pro Motion NG | ✓ | ? | ? | ✗ | ✗ | ✗ | Free edition + $19; proprietary | V8.0.11, 2025-02 | ~ plugin interface | ? |
| Pyxel Edit | ✓ | ✓ | ✗ | ✗ | ✗ | ✗ | Paid beta; proprietary | no dated release found | ? | ✗ |
| Pixaki 4 | ✗ | ✗ | ✗ | ✗ | ✓ | ✗ | $20 one-time (Pro); proprietary | 4.6, 2025-02 | ✗? | ✗ |
| Resprite | ✓ | ✓ | ✓ (since 2026-10) | ✗ | ✓ | ✓ | Trial, then subscription or $19.99; proprietary | 1.32.6, 2026-10 | ? | ✗? |

### 18.2 Pixel-art editors — features

| Tool | Layers / groups / blend | Timeline / onion / tags | Tilemap | Slices / 9-patch | Indexed | `.aseprite` R/W | Pixel-perfect | Adjustments / filters | Magic wand | Text | Pen pressure | PSD |
|------|---|---|---|---|---|---|---|---|---|---|---|---|
| **Pincel** | ✓ / ✓ / ✓ | ✓ / ✓ / ✓ | ✓ | ✓ / ✓ + pivot | ~ read / write, painting Phase 2 | ✓ native (RGBA) | ✓ | ✓ (shared `pincel-effects`) | ✓ | ✓ | ✓ | ~ (read, 8-bit RGB, Image mode) |
| Aseprite | ✓ / ✓ / ✓ | ✓ / ✓ / ✓ (tag groups) | ✓ | ✓ / ✓ + pivot | ✓ | ✓ native | ✓ | ~ hue/sat, brightness, curves\* | ✓\* | ✓ | ✓ | ✗ (extensions may add it) |
| LibreSprite | ✓ / ✗ / ?\* | ✓ / ✓ / ✓\* | ✗\* | ✗\* | ✓\* | ~ old format, groups flattened | ✓\* | ~\* | ✓\* | ✓ | ✓ | ✗\* |
| Pixelorama | ✓ / ✓ / ✓ | ✓ / ✓ / ✓ (+ keyframes) | ✓ rect / iso / hex, autotile | ✗ (re-checked 2026-11-05) | ✓ | ✓ import / ✓ export (1.2.2) | ✓ | ~ curves, HSV, gradient map, layer effects | ✓\* | ✓ | ✓ | ✓ import |
| Piskel | ✓ / ✗\* / ✗\* | ✓ / ✓ / ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✓\* | ✗ | ✗ | ✗ |
| Pro Motion NG | ✓ / ✓ / ? | ✓ / ✓ / ? | ✓ | ? | ✓ | ? | ✓ | ? | ? | ✓ bitmap fonts | ✓ | ? |
| Pixaki 4 | ✓ / ✓ / ✓ | ✓ / ✓ / ? | ? | ? | ? | ✓ (Pro) | ✓ | ? | ~ colour select | ? | ? | ✓ layered (Pro) |
| Resprite | ✓ / ? / ✓ + clipping masks, layer styles | ✓ / ✓ / ? | ✓ (Tiled `.tmx` / `.tsx`) | ? | ? | ✓ / ✓ | ✓ | ~ HSV, brightness / contrast, sharpen | ? | ✓ TTF / OTF + pixel fonts | ✓ | ✓ / ✓ |

Lospec and Pyxel Edit are left out of the feature table: neither publishes a feature list that could be checked, and Lospec is discontinued.

**Re-checked 2026-11-05 for the website's comparison tables** (`website-comparison`), against the tools' source code (shallow clones of `piskelapp/piskel` master, `Orama-Interactive/Pixelorama` master at v1.2.5-dev, `PintaProject/Pinta` master at 3.2) and the vendor docs below. Two columns §18.2 does not carry:

| Tool | Animated export | Custom brushes | Scripting | Embeddable |
|------|-----------------|----------------|-----------|------------|
| **Pincel** | ✓ GIF / APNG (Pixel mode) | ✗ (Phase 2) | ✗ | ✓ npm |
| Aseprite | ~ GIF (and PNG sequences); no APNG (aseprite.org/docs/exporting) | ✓ | ✓ Lua | ~ CLI batch |
| Pixelorama | ✓ GIF, APNG, video (README; `src/Autoload/Export.gd`) | ✓ image brushes (`src/Autoload/Import.gd`) | ✓ extensions | ~ CLI export only |
| Piskel | ~ GIF only (`GifExportController.js`; no APNG exporter) | ✗ (pen sizes only; no brush code) | ✗ (none in `src/js`) | ✗ (no embedding API documented) |

Piskel's master has no pixel-perfect mode, no pen pressure, no animation tags, no indexed mode and no `.aseprite` reader or writer (none in `src/js`); its last commit is 2026-11-04. Pixelorama has a pixel-perfect option and pen pressure (`src/Tools/BaseDraw.gd`), `.aseprite` import and export (`AsepriteParser.gd`, `AsepriteExporter.gd`) and PSD import (`PhotoshopParser.gd`), but no user slices.

### 18.3 Image editors — platforms and business

| Tool | Win | Mac | Linux | Web | iPad | Android | Price / license | Latest release | Scripting / plugins | Embeddable |
|------|-----|-----|-------|-----|------|---------|-----------------|----------------|---------------------|------------|
| **Pincel** | ✓ | ✓ | ✓ | ✓ PWA, offline | ~ PWA | ~ PWA | Free, MIT OR Apache-2.0 | active | ✗ | ✓ npm (Pixel core) |
| Paint.NET | ✓ | ~ Wine (5.2 beta) | ~ Wine (5.2 beta) | ✗ | ✗ | ✗ | Free (paid Store version); proprietary | 5.1.12, 2026-03; 5.2 beta 2026-10 | ✓ .NET effect / FileType plugins | ✗ |
| Pinta | ✓ | ✓ | ✓ | ✗ | ✗ | ✗ | Free, MIT | 3.1.2, 2026-04 | ✓ add-ins | ✗ |
| Photopea | browser | browser | browser | ✓ works offline once loaded | browser | browser | Free with ads; Premium subscription; proprietary | continuous | ✓ scripts / actions | ✓ iframe + JSON API |
| Pixlr E | ~ desktop app | ? | ✗ | ✓ | ~ Express app | ~ Express app | Free tier; Plus / Premium subscriptions; proprietary | continuous | ✗\* | ? |
| miniPaint | ✗ | ✗ | ✗ | ✓ self-hostable | browser | browser | Free, MIT | 4.14.3, 2026-04 (maintenance) | ~ | ✓ iframe, no formal API |
| Krita | ✓ | ✓ | ✓ | ✗ | ✗ | ✓ (5.x) | Free, GPL-3.0 (paid store builds) | 5.3.4.1 / 6.0.4, 2026-09/10 | ✓ Python\* | ✗ |
| Affinity (Canva) | ✓ | ✓ | ✗ | ✗ | ~ announced | ✗ | Free for individuals since 2025-10-30 (Canva account; AI needs Canva Premium); proprietary | 3.3, 2026-09 | ✓ JavaScript (3.3) | ✗ |

### 18.4 Image editors — features

| Tool | Layers / groups / blend | Adjustments / filters | Magic wand | Text | Pen pressure | PSD | Animation | Pixel-art features |
|------|---|---|---|---|---|---|---|---|
| **Pincel** | ✓ / ✓ / ✓ | ✓ | ✓ | ✓ | ✓ size, opacity, tilt | ~ (read, 8-bit RGB) | ✓ in Pixel mode | ✓ Pixel mode (tilemaps, slices, palettes, `.aseprite`) |
| Paint.NET | ✓ / ✗ (folders planned for 6.0, 2027) / ✓ 14 modes | ✓ levels, curves, hue/sat | ✓ | ✓ simple | ✓ (5.0) | ~ third-party plugin (PSD plugin 2.5.0, 2016) | ✗ | ✗ |
| Pinta | ✓ / ✗ / ✓ | ✓ levels, curves, effects | ✓ | ✓ | ✗ (brush has a pressure TODO only) | ✗ (ORA, JPEG, TGA, Netpbm, GdkPixbuf formats) | ✗ | ✗ |
| Photopea | ✓ / ✓ folders / ✓ | ✓ | ✓ | ✓ | ✓ | ✓ core feature | ~ frames via layer names, no onion skin | ✗ |
| Pixlr E | ✓ / ✓ / ✓ | ✓ levels, curves, hue/sat | ✓ | ✓ | ✓ | ~ simple PSDs only | ✗ | ✗ |
| miniPaint | ✓ / ✗\* / ✓ | ~ basic adjustments + effects | ✓ | ✓ | ? | ? | ~ animated GIF export | ✗ |
| Krita | ✓ / ✓ / ✓ | ✓ | ✓\* | ✓ | ✓ | ✓\* | ✓ timeline, onion skin | ~ no indexed mode |
| Affinity | ✓ / ✓ / ✓ | ✓ | ✓\* | ✓ | ✓\* | ✓ layers kept | ✗\* | ✗ |

### 18.5 Positioning

**What nobody else combines.** No tool in §18.1–18.4 pairs an Aseprite-class sprite editor with a paint.net-class image editor in one app. And none runs the same build as a native desktop app (Windows, macOS, Linux) and as an offline-capable PWA. The two core arguments:

- **paint.net has no Mac, Linux or web build.** Its 5.2 Wine support is experimental.
- **Aseprite has no browser or tablet build.** Pincel's PWA covers the browser and the iPad.

Embedding through npm is a third differentiator (§17.5). Photopea's iframe API is the only comparable offer, and it is closed source with paid white-labelling.

**Closest competitors and the risks they carry.**

| Competitor | Why it matters | What Pincel answers with |
|------------|----------------|--------------------------|
| Pixelorama | Free, MIT, web + desktop + Android. Since 1.2.2 it writes `.aseprite` too, and it already has indexed painting, autotiling, layer effects and PSD import. The closest overall match. | Native `.aseprite` as the source of truth (not an import / export path), slices with 9-patch + pivot, a full image editor beside it, an embeddable core |
| Resprite | The fastest-moving commercial tool: every platform, `.aseprite` + PSD read / write, Tiled tilemaps, layer styles | Free and open source, a browser build, an image mode |
| Aseprite | The reference for pixel features and Lua scripting | Same file format, browser + tablet reach, an image mode |
| Photopea | The strongest image editor in the browser, PSD-centred | No ads, native desktop builds, pixel-art mode, open source |
| Paint.NET 5.2 / Pinta 3 | The paint.net feature set on Windows (Paint.NET) and on Mac / Linux (Pinta, MIT) | Pixel-art mode, a browser build, tablet input |

**Gaps the comparison exposes** (candidates for later phases, not commitments; each has a feature spec under `docs/specs/`, indexed in `docs/specs/README.md` together with a backlog of smaller gaps):

- **Pixel-perfect pencil stroke.** Shipped (`pixel-pencil`, 2026-11).
- **Indexed painting, autotiling, scripting.** Already listed in §13.
- **PSD import.** Pixelorama, Resprite, Pixaki and Photopea have it; Pincel opens 8-bit RGB PSD files in Image mode (read only, feature spec `psd-import.md`) but not Krita files.
- **Layer groups in Image mode.** Shipped (`image-layer-groups`, 2026-11).

### 18.6 Sources

- aseprite.org (release notes, docs, buy, FAQ) and github.com/aseprite/aseprite/releases
- github.com/Orama-Interactive/Pixelorama (README, releases) and pixelorama.org
- github.com/LibreSprite/LibreSprite/releases and libresprite.github.io
- github.com/piskelapp/piskel (source, master 2026-11-04)
- github.com/lospec/pixel-editor
- cosmigo.com and the Pro Motion NG Steam page
- pyxeledit.com
- pixaki.com and its App Store listing
- resprite.fengeon.com (docs, release notes) and the Resprite Steam page
- paint.net (features, roadmap, blog, doc/latest/BlendModes.html) and the Paint.NET forum's "Photoshop PSD file plugin" thread
- github.com/PintaProject/Pinta (source, master 3.2) and pinta-project.com
- photopea.com/learn (layers, advanced-selecting, introduction on offline use) and photopea.com/api
- pixlr.com (pricing, editor, desktop)
- github.com/viliusle/miniPaint
- krita.org (download, release notes)
- affinity.studio, AppleInsider (2025-10-30, Affinity goes free) and CG Channel (2026-09, Affinity 3.3)

---

*End of specification v0.1. This is a living document — amend in place via PR; significant decisions go in Section 15.*
