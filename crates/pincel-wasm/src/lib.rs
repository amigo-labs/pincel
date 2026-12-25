//! WebAssembly bindings for Pincel.
//!
//! This crate is the `wasm-bindgen` / `wasm-pack` target that exposes the
//! `pincel-core` document model to JavaScript. The boundary contract lives
//! in `docs/specs/pincel.md` §9.3 (`Document.new`, `applyTool`, `compose`,
//! `drainEvents`) and the public-package surface in §17.5
//! (`Pincel.create`, `openFile`, `saveAseprite`, `on('change' | 'save')`).
//!
//! Phase 1 / CLAUDE.md M6 lands the surface incrementally. The current
//! cut covers `Document::new` (with a default-layer / cel bootstrap),
//! opening / saving Aseprite byte buffers, full-canvas
//! `Document::compose`, basic dimension getters, `applyTool` with a
//! Pencil routed through the command bus, JS-facing `undo` / `redo` /
//! `undoDepth` / `redoDepth`, and `drainEvents` driven by a bounded
//! ring buffer (M6.4).
//!
//! Errors cross the boundary as `Result<_, String>`; `wasm-bindgen` maps
//! `String` Errs to a thrown JS exception. This keeps the surface
//! testable on the host target — `JsError::new` panics outside of
//! `wasm32-unknown-unknown` because it imports JS-side machinery.

mod agent;
mod animation;
mod clipboard;
mod effects;
mod events;
mod generate;
mod gradient;
mod grid;
mod history;
mod import;
mod layer_ops;
mod rotate;
mod selection_ops;
mod shapes;
mod sheet_import;
mod stroke;
mod text;
mod timeline;
mod transforms;
mod vectorize;

pub use animation::AnimationInfo;
pub use clipboard::CopiedImage;
pub use effects::effect_names;
pub use events::Event;
pub use layer_ops::blend_mode_names;
pub use sheet_import::{SheetSummary, SpriteSheet};
pub use text::register_font;
pub use vectorize::{VectorizeResult, Vectorizer};

use events::EventQueue;
use pincel_core::HistoryKind;
use pincel_core::{
    AddFrame, AddLayer, AddPaletteEntry, AddSlice, AddTile, AddTilemapLayer, AddTileset,
    AsepriteReadOutput, AtlasOptions, Bus, Cel, CelData, CelMap, ClearRegion, ColorMode,
    ComposeRequest, DrawEllipse, DrawLine, DrawRectangle, FillRegion, Frame, FrameIndex, Layer,
    LayerId, LayerKind, MoveDirection, MoveLayer, MovePaletteEntry, MoveSelectionContent,
    OnionSkin, Palette, PaletteEntry, PalettePreset, PixelBuffer, PlaceTile, Rect, RemoveLayer,
    RemovePaletteEntry, RemoveSlice, ReplacePalette, Rgba, SetLayerName, SetLayerVisible,
    SetPaletteColor, SetPixel, SetSliceKey, SetTilePixel, Slice, SliceId, SliceKey, Sprite,
    TileImage, TileRef, Tileset, TilesetId, aseprite_sheet_json, compose, export_atlas_png,
    export_frame_png_scaled, palette_to_png, read_aseprite, read_gpl, read_palette, write_aseprite,
    write_gpl, write_hex, write_jasc_pal,
};
use wasm_bindgen::prelude::*;

/// Identifier of the default layer that [`Document::new`] seeds.
const DEFAULT_LAYER_ID: LayerId = LayerId::new(0);

/// Owned Pincel document — the [`Sprite`] plus its detached cel store —
/// exposed as a JS class.
///
/// State lives entirely in Rust memory (spec §15, "canvas-as-source-of-
/// truth" anti-pattern). JS holds an opaque handle and pulls renders /
/// byte buffers across the boundary.
#[wasm_bindgen]
pub struct Document {
    sprite: Sprite,
    cels: CelMap,
    bus: Bus,
    events: EventQueue,
    /// Layer the UI has selected as the paint target (M13.3b). `None`
    /// falls back to the lowest-z image layer; a non-image / unknown
    /// selection also falls back. See [`Document::paint_target_layer`].
    active_layer: Option<LayerId>,
    /// Frame the UI is currently viewing and editing. All pixel paths
    /// (pencil/eraser, line, rect, ellipse, bucket, move-selection)
    /// target this frame. Set via [`Document::set_current_frame`];
    /// starts at frame 0 for every fresh / opened document.
    current_frame: FrameIndex,
    /// Onion-skin settings applied by [`Document::compose`]; `None` is
    /// off. View state, not part of the document. See
    /// [`Document::set_onion_skin`].
    onion_skin: Option<OnionSkin>,
    /// The Pencil / Eraser gesture between `beginStroke` and `endStroke`.
    stroke: Option<stroke::LiveStroke>,
    /// Counts this document in [`open_document_count`] while it lives.
    _live: LiveDocument,
}

impl Document {
    /// A document over an already-built sprite and its cels, with empty
    /// history, frame 0 current and no view state.
    pub(crate) fn from_parts(sprite: Sprite, cels: CelMap) -> Self {
        Self {
            sprite,
            cels,
            bus: Bus::new(),
            events: EventQueue::new(),
            active_layer: None,
            current_frame: FrameIndex::new(0),
            onion_skin: None,
            stroke: None,
            _live: LiveDocument::new(),
        }
    }
}

thread_local! {
    /// Documents constructed and not yet dropped (freed from JS).
    static LIVE_DOCUMENTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Counts one live [`Document`] for [`open_document_count`].
struct LiveDocument;

impl LiveDocument {
    fn new() -> Self {
        LIVE_DOCUMENTS.with(|n| n.set(n.get().saturating_add(1)));
        Self
    }
}

impl Drop for LiveDocument {
    fn drop(&mut self) {
        LIVE_DOCUMENTS.with(|n| n.set(n.get().saturating_sub(1)));
    }
}

/// Number of [`Document`]s alive in this module (created and not yet
/// freed). A diagnostic: tests check that closing a tab frees its document
/// (docs/specs/document-tabs.md AC-16).
#[wasm_bindgen(js_name = openDocumentCount)]
pub fn open_document_count() -> u32 {
    LIVE_DOCUMENTS.with(std::cell::Cell::get)
}

#[wasm_bindgen]
impl Document {
    /// Create an empty RGBA document with the given canvas dimensions.
    ///
    /// The fresh document is bootstrapped so it is paintable out of the
    /// box: one image layer named `"Layer 1"` (id `0`), one transparent
    /// image cel sized to the canvas at frame `0`, and the DB32 palette
    /// (spec §3.7, Decision Log 2026-10-11). The
    /// single 100 ms frame makes the round-trip through
    /// `aseprite-writer` / `aseprite-loader` produce a parseable file.
    ///
    /// Returns `Err(String)` when the sprite builder rejects the input
    /// — today the only failure mode is a zero `width` or `height`. The
    /// error string comes from `pincel_core`'s `Display` impl and is
    /// not part of the public JS contract.
    #[wasm_bindgen(constructor)]
    pub fn new(width: u32, height: u32) -> Result<Document, String> {
        let sprite = Sprite::builder(width, height)
            .color_mode(ColorMode::Rgba)
            .add_layer(Layer::image(DEFAULT_LAYER_ID, "Layer 1"))
            .add_frame(Frame::new(100))
            .palette(Palette::db32())
            .build()
            .map_err(|e| format!("failed to build sprite: {e}"))?;
        let mut cels = CelMap::new();
        cels.insert(Cel::image(
            DEFAULT_LAYER_ID,
            FrameIndex::new(0),
            PixelBuffer::empty(width, height, ColorMode::Rgba),
        ));
        Ok(Self {
            sprite,
            cels,
            bus: Bus::new(),
            events: EventQueue::new(),
            active_layer: None,
            current_frame: FrameIndex::new(0),
            onion_skin: None,
            stroke: None,
            _live: LiveDocument::new(),
        })
    }

    /// Parse an Aseprite v1.3 byte stream into a [`Document`].
    ///
    /// Mirrors `pincel_core::read_aseprite`. Surfaced to JS as
    /// `Document.openAseprite(bytes)`.
    #[wasm_bindgen(js_name = openAseprite)]
    pub fn open_aseprite(bytes: &[u8]) -> Result<Document, String> {
        let AsepriteReadOutput { sprite, cels } =
            read_aseprite(bytes).map_err(|e| format!("failed to open Aseprite: {e}"))?;
        Ok(Self::from_parts(sprite, cels))
    }

    /// Serialize this document to an Aseprite v1.3 byte vector.
    ///
    /// The returned `Box<[u8]>` is materialized as a freshly-allocated
    /// `Uint8Array` on the JS side. Round-trip parity with
    /// `aseprite-loader` is covered by the
    /// `pincel-core::codec::aseprite_codec` integration suite.
    #[wasm_bindgen(js_name = saveAseprite)]
    pub fn save_aseprite(&self) -> Result<Box<[u8]>, String> {
        let mut buf = Vec::new();
        write_aseprite(&self.sprite, &self.cels, &mut buf)
            .map_err(|e| format!("failed to save Aseprite: {e}"))?;
        Ok(buf.into_boxed_slice())
    }

    /// Encode one frame as an RGBA8 PNG.
    ///
    /// Mirrors `pincel_core::export_frame_png`: the frame is composed at
    /// zoom 1 over the full canvas with the default `Visible` layer filter
    /// and no overlays, then encoded. The returned `Box<[u8]>` is
    /// materialized as a freshly-allocated `Uint8Array` on the JS side.
    ///
    /// `frame` is a 0-based frame index. Errors surface the underlying
    /// `pincel-core` message: an out-of-range frame, or a sprite the
    /// renderer refuses (non-RGBA color mode, non-`Normal` blend mode,
    /// group layer, linked cel).
    ///
    /// `scale` (optional, default 1) upscales the PNG by an integer factor
    /// 1–10 with nearest-neighbour (docs/specs/scaled-export.md); scale 1
    /// and no scale give the same bytes. A scale outside 1–10 or an output
    /// edge above 16384 px is an error naming the limit.
    #[wasm_bindgen(js_name = exportPng)]
    pub fn export_png(&self, frame: u32, scale: Option<u32>) -> Result<Box<[u8]>, String> {
        let bytes = export_frame_png_scaled(
            &self.sprite,
            &self.cels,
            FrameIndex::new(frame),
            scale.unwrap_or(1),
        )
        .map_err(|e| format!("failed to export PNG: {e}"))?;
        Ok(bytes.into_boxed_slice())
    }

    /// Pack frames into a grid atlas PNG and return it with its manifest.
    ///
    /// Mirrors `pincel_core::export_atlas_png`. `columns` is the requested
    /// grid width in cells, clamped down to the number of exported frames;
    /// rows are derived. `tag`, when given, restricts the export to the
    /// frames of that animation tag — pass `undefined` / `null` to export
    /// every frame.
    ///
    /// The result carries the PNG bytes and the manifest as a JSON string
    /// (`AtlasExport.png` / `AtlasExport.manifest`); the manifest lists each
    /// frame's source rect so an engine can slice the atlas apart.
    /// `AtlasExport.data` is the same sheet described in Aseprite's
    /// `--data` JSON (frame durations, tags, slices — spec §7.3), whose
    /// `meta.image` names `image_name` (default `"sheet.png"`). Errors
    /// surface the underlying `pincel-core` message: zero columns, an
    /// unknown tag, a frameless sprite, or anything the renderer refuses.
    ///
    /// `scale` (optional, default 1) upscales the sheet by an integer
    /// factor 1–10 with nearest-neighbour; the manifest and the `--data`
    /// JSON describe the scaled sheet (`meta.scale` stays `"1"`, as
    /// Aseprite's `--scale`). A scale outside 1–10 or a sheet edge above
    /// 16384 px is an error naming the limit (docs/specs/scaled-export.md).
    #[wasm_bindgen(js_name = exportAtlas)]
    pub fn export_atlas(
        &self,
        columns: u32,
        tag: Option<String>,
        image_name: Option<String>,
        scale: Option<u32>,
    ) -> Result<AtlasExport, String> {
        let mut opts = AtlasOptions::new(columns).with_scale(scale.unwrap_or(1));
        opts.tag = tag;
        let output = export_atlas_png(&self.sprite, &self.cels, &opts)
            .map_err(|e| format!("failed to export atlas: {e}"))?;
        let image = image_name.unwrap_or_else(|| "sheet.png".to_owned());
        Ok(AtlasExport {
            data: aseprite_sheet_json(&self.sprite, &output.manifest, &image),
            manifest: output.manifest.to_json(),
            png: output.png,
        })
    }

    /// Canvas width in pixels.
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.sprite.width
    }

    /// Canvas height in pixels.
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.sprite.height
    }

    /// Number of layers in the document, including invisible ones.
    #[wasm_bindgen(getter, js_name = layerCount)]
    pub fn layer_count(&self) -> u32 {
        self.sprite.layers.len() as u32
    }

    /// Numeric id of the layer at z-index `index` (`0` = bottom-most).
    /// Errors when `index` is out of range.
    #[wasm_bindgen(js_name = layerIdAt)]
    pub fn layer_id_at(&self, index: u32) -> Result<u32, String> {
        self.sprite
            .layers
            .get(index as usize)
            .map(|l| l.id.0)
            .ok_or_else(|| format!("layer index {index} out of range"))
    }

    /// Display name of the named layer, or an empty string when
    /// `layer_id` is unknown. Pair with [`Document::layer_kind`] to
    /// detect missing layers.
    #[wasm_bindgen(js_name = layerName)]
    pub fn layer_name(&self, layer_id: u32) -> String {
        self.sprite
            .layer(LayerId::new(layer_id))
            .map(|l| l.name.clone())
            .unwrap_or_default()
    }

    /// Discriminant for the kind of layer at `layer_id`:
    /// `"image"`, `"tilemap"`, `"group"`, or `""` when unknown. Lets
    /// JS code decide whether a layer accepts pixel paint vs. tile
    /// placement.
    #[wasm_bindgen(js_name = layerKind)]
    pub fn layer_kind(&self, layer_id: u32) -> String {
        match self.sprite.layer(LayerId::new(layer_id)).map(|l| &l.kind) {
            Some(LayerKind::Image) => "image".to_string(),
            Some(LayerKind::Tilemap { .. }) => "tilemap".to_string(),
            Some(LayerKind::Group) => "group".to_string(),
            None => String::new(),
        }
    }

    /// Tileset id bound to the named tilemap layer. Returns `0` when
    /// `layer_id` is unknown or the layer is not a tilemap — callers
    /// should pair with [`Document::layer_kind`] to disambiguate the
    /// "tileset 0" case from "not a tilemap".
    #[wasm_bindgen(js_name = layerTilesetId)]
    pub fn layer_tileset_id(&self, layer_id: u32) -> u32 {
        match self.sprite.layer(LayerId::new(layer_id)).map(|l| &l.kind) {
            Some(LayerKind::Tilemap { tileset_id }) => tileset_id.0,
            _ => 0,
        }
    }

    /// Whether the named layer is visible. Returns `false` when
    /// `layer_id` is unknown — pair with [`Document::layer_kind`] to
    /// disambiguate a hidden layer from a missing one.
    #[wasm_bindgen(js_name = layerVisible)]
    pub fn layer_visible(&self, layer_id: u32) -> bool {
        self.sprite
            .layer(LayerId::new(layer_id))
            .map(|l| l.visible)
            .unwrap_or(false)
    }

    /// Opacity (`0..=255`) of the named layer, or `0` when unknown.
    #[wasm_bindgen(js_name = layerOpacity)]
    pub fn layer_opacity(&self, layer_id: u32) -> u8 {
        self.sprite
            .layer(LayerId::new(layer_id))
            .map(|l| l.opacity)
            .unwrap_or(0)
    }

    /// Set the paint target layer (M13.3b). Pixel tools (pencil, eraser,
    /// line, rect, ellipse, bucket, move-selection) write to this layer
    /// when it exists and is an image layer; otherwise they fall back to
    /// the lowest-z image layer. Pass any id — validation happens lazily
    /// at paint time so selecting a group / tilemap row never errors.
    #[wasm_bindgen(js_name = setActiveLayer)]
    pub fn set_active_layer(&mut self, layer_id: u32) {
        self.active_layer = Some(LayerId::new(layer_id));
    }

    /// The layer pixel tools will actually paint into right now, after
    /// the active-layer / image-layer fallback resolves. Returns the
    /// numeric id, or `u32::MAX` when the document has no image layer.
    #[wasm_bindgen(js_name = paintTargetLayer)]
    pub fn paint_target_layer_id(&self) -> u32 {
        self.paint_target_layer().map(|l| l.0).unwrap_or(u32::MAX)
    }

    /// Move the named layer one sibling position toward the top of the
    /// stack (higher z-index), carrying its whole subtree (group-atomic).
    /// Routes through the undo bus and emits a `dirty-canvas` event.
    /// Errors when the layer is unknown or already topmost among its
    /// siblings ([`MoveLayer`](pincel_core::MoveLayer)).
    #[wasm_bindgen(js_name = moveLayerUp)]
    pub fn move_layer_up(&mut self, layer_id: u32) -> Result<(), String> {
        self.move_layer(layer_id, MoveDirection::Up)
    }

    /// Move the named layer one sibling position toward the bottom of the
    /// stack (group-atomic). See [`Document::move_layer_up`].
    #[wasm_bindgen(js_name = moveLayerDown)]
    pub fn move_layer_down(&mut self, layer_id: u32) -> Result<(), String> {
        self.move_layer(layer_id, MoveDirection::Down)
    }

    /// Set the named layer's visibility flag, routed through the undo bus.
    /// Hidden layers drop out of the composite, so this emits a
    /// `dirty-canvas` event. Errors when `layer_id` is unknown.
    #[wasm_bindgen(js_name = setLayerVisible)]
    pub fn set_layer_visible(&mut self, layer_id: u32, visible: bool) -> Result<(), String> {
        let cmd = SetLayerVisible::new(LayerId::new(layer_id), visible);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to set layer visibility: {e}"))?;
        if let Some(ev) = Event::from_dirty(self.bus.last_dirty_region()) {
            self.events.push(ev);
        }
        Ok(())
    }

    /// Rename the named layer, routed through the undo bus. The name is
    /// metadata only (no repaint), so no dirty event is emitted. Errors
    /// when `layer_id` is unknown.
    #[wasm_bindgen(js_name = renameLayer)]
    pub fn rename_layer(&mut self, layer_id: u32, name: &str) -> Result<(), String> {
        let cmd = SetLayerName::new(LayerId::new(layer_id), name);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to rename layer: {e}"))?;
        Ok(())
    }

    /// Add a new empty image layer on top of the stack and return its
    /// id. The id is `max(existing ids) + 1` (or `0` when empty), the
    /// same monotonic scheme as [`Self::add_tileset`] / [`Self::add_slice`].
    ///
    /// No cel is seeded — the drawing tools auto-create an empty cel on
    /// first paint via [`Document::ensure_paint_cel`], so a fresh layer
    /// composes as transparent and becomes paintable the moment a tool
    /// touches it. Routes an [`AddLayer`] through the undo bus (undo
    /// removes the layer, redo restores it) and emits `dirty-canvas`.
    ///
    /// Errors when the layer-id space is exhausted or the bus rejects
    /// the insert.
    #[wasm_bindgen(js_name = addLayer)]
    pub fn add_layer(&mut self, name: &str) -> Result<u32, String> {
        let new_id = match self.sprite.layers.iter().map(|l| l.id.0).max() {
            None => 0,
            Some(u32::MAX) => return Err("layer id space exhausted".to_string()),
            Some(m) => m + 1,
        };
        let layer = Layer::image(LayerId::new(new_id), name);
        let cmd = AddLayer::on_top(layer);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to add layer: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(new_id)
    }

    /// Remove the layer `layer_id` (and, if it is a group, its whole
    /// subtree) along with the cels those layers own, routed through the
    /// undo bus as one [`RemoveLayer`] step (undo restores the layer(s)
    /// and cels at their original z-position).
    ///
    /// If the removed layer was the active paint target — directly or as
    /// a child of a removed group — the active layer is cleared so the
    /// paint-target fallback resolves again. Emits `dirty-canvas`. Errors
    /// when `layer_id` is unknown.
    #[wasm_bindgen(js_name = removeLayer)]
    pub fn remove_layer(&mut self, layer_id: u32) -> Result<(), String> {
        let cmd = RemoveLayer::new(LayerId::new(layer_id));
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to remove layer: {e}"))?;
        // Drop a now-dangling active-layer reference (covers both the
        // directly-removed layer and any child of a removed group).
        if let Some(active) = self.active_layer
            && self.sprite.layer(active).is_none()
        {
            self.active_layer = None;
        }
        self.events.push(Event::dirty_canvas());
        Ok(())
    }

    /// Number of frames in the document.
    #[wasm_bindgen(getter, js_name = frameCount)]
    pub fn frame_count(&self) -> u32 {
        self.sprite.frames.len() as u32
    }

    /// Frame the UI is currently viewing / editing (0-based). All paint
    /// paths target it. See [`Document::set_current_frame`].
    #[wasm_bindgen(getter, js_name = currentFrame)]
    pub fn current_frame(&self) -> u32 {
        self.current_frame.0
    }

    /// Switch the current frame. Rejects an index at or past
    /// `frameCount`. Enqueues a `dirty-canvas` event so the UI
    /// recomposes onto the newly-selected frame.
    #[wasm_bindgen(js_name = setCurrentFrame)]
    pub fn set_current_frame(&mut self, frame: u32) -> Result<(), String> {
        if frame >= self.frame_count() {
            return Err(format!(
                "frame {frame} out of range (frameCount {})",
                self.frame_count()
            ));
        }
        self.current_frame = FrameIndex::new(frame);
        self.events.push(Event::dirty_canvas());
        Ok(())
    }

    /// Append a new frame with the given duration (milliseconds) and
    /// return its 0-based index. Cels are not seeded — every layer shows
    /// transparent on the new frame until painted, at which point the
    /// drawing tools auto-create the cel (see
    /// [`Document::ensure_paint_cel`]). Routes an [`AddFrame`] through
    /// the undo bus (undo drops the frame, redo restores it) and emits
    /// `dirty-canvas`. Does not change the current frame — the caller
    /// decides whether to step to it via [`Self::set_current_frame`].
    #[wasm_bindgen(js_name = addFrame)]
    pub fn add_frame(&mut self, duration_ms: u16) -> Result<u32, String> {
        let new_index = self.sprite.frames.len() as u32;
        let cmd = AddFrame::append(Frame::new(duration_ms));
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to add frame: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(new_index)
    }

    /// Composite the requested frame at the given integer zoom over the
    /// full sprite canvas, with the default `Visible` layer filter, no
    /// overlays, and the onion skin configured via
    /// [`Document::set_onion_skin`].
    ///
    /// Mirrors `pincel_core::compose` with [`ComposeRequest::full`] —
    /// viewport, layer-filter, onion-skin, and overlay knobs land in a
    /// follow-up sub-task once the UI surfaces a need.
    ///
    /// `frame` is a 0-based frame index. `zoom` must be `1..=64`.
    /// Output dimensions are `width * zoom` × `height * zoom` and the
    /// pixel buffer is row-major non-premultiplied RGBA8.
    pub fn compose(&self, frame: u32, zoom: u32) -> Result<ComposeFrame, String> {
        self.compose_frame(frame, zoom, true)
    }

    /// [`Document::compose`] with the onion skin chosen per call: `onion =
    /// true` applies the configured onion skin (the same bytes as
    /// `compose`), `onion = false` leaves it out whatever
    /// [`Document::set_onion_skin`] says — for an animation preview that
    /// must never show ghosts (docs/specs/animation-preview.md).
    #[wasm_bindgen(js_name = composeFrame)]
    pub fn compose_frame(
        &self,
        frame: u32,
        zoom: u32,
        onion: bool,
    ) -> Result<ComposeFrame, String> {
        self.compose_impl(frame, zoom, None, onion)
    }

    /// Composite a sub-rect of the sprite at the given integer zoom.
    ///
    /// Drives `pincel_core::compose` with a `dirty_hint` of
    /// `(dx, dy, dw, dh)` in sprite coords. The returned `ComposeFrame`
    /// is sized to `intersect(viewport, dirty_hint).{width,height} *
    /// zoom`, and its `dirtyX` / `dirtyY` getters report the sprite-
    /// coord origin so the UI knows where in the on-screen canvas to
    /// blit the sub-region. An empty intersection returns an empty
    /// frame (zero width / height, zero-length `pixels`).
    ///
    /// Mirrors the `dirty-rect` event the UI listens to — pass that
    /// event's `(x, y, width, height)` directly.
    #[wasm_bindgen(js_name = composeDirty)]
    pub fn compose_dirty(
        &self,
        frame: u32,
        zoom: u32,
        dx: i32,
        dy: i32,
        dw: u32,
        dh: u32,
    ) -> Result<ComposeFrame, String> {
        self.compose_impl(frame, zoom, Some(Rect::new(dx, dy, dw, dh)), true)
    }

    /// Shared body of [`Document::compose_frame`] / [`Document::compose_dirty`]:
    /// a full-canvas request at `zoom`, optionally narrowed by a
    /// `dirty_hint` rect, with or without the configured onion skin.
    fn compose_impl(
        &self,
        frame: u32,
        zoom: u32,
        dirty_hint: Option<Rect>,
        onion: bool,
    ) -> Result<ComposeFrame, String> {
        let mut request = ComposeRequest::full(
            FrameIndex::new(frame),
            self.sprite.width,
            self.sprite.height,
        );
        request.zoom = zoom;
        request.dirty_hint = dirty_hint;
        request.onion_skin = if onion { self.onion_skin } else { None };
        let mut pixels = Vec::new();
        let result = compose(&self.sprite, &self.cels, &request, &mut pixels)
            .map_err(|e| format!("failed to compose: {e}"))?;
        Ok(ComposeFrame {
            width: result.width,
            height: result.height,
            dirty_x: result.dirty_rect.x,
            dirty_y: result.dirty_rect.y,
            pixels,
        })
    }

    /// Apply a tool action at sprite coordinates `(x, y)` with the
    /// given non-premultiplied RGBA color, routed through the command
    /// bus.
    ///
    /// `color` is `0xRRGGBBAA` (red in the high byte, alpha in the
    /// low byte). Supported `tool_id`s:
    ///
    /// - `"pencil"` — writes `color` to the target pixel.
    /// - `"eraser"` — writes fully transparent RGBA(0,0,0,0) to the
    ///   target pixel; the `color` argument is ignored (spec §5.2:
    ///   "Clears to transparent (RGBA) or transparent-index
    ///   (Indexed)").
    ///
    /// Both tools emit a [`SetPixel`] on the active layer / frame:
    /// today the active layer is the lowest-z `LayerKind::Image`
    /// layer (the bootstrapped `"Layer 1"` for fresh documents) and
    /// the active frame is `0`. Group / tilemap layers in an opened
    /// document are skipped so the user never paints into a layer
    /// that cannot accept pixels. Errors propagate from the
    /// underlying command (out-of-bounds pixel, missing cel, …).
    ///
    /// Spec §9.3 calls for a richer options struct (`button`, `mods`,
    /// `phase`, brush size). Positional args today; an options struct
    /// lands when more tools ship.
    #[wasm_bindgen(js_name = applyTool)]
    pub fn apply_tool(&mut self, tool_id: &str, x: i32, y: i32, color: u32) -> Result<(), String> {
        let rgba = match tool_id {
            "pencil" => Rgba::from_u32(color),
            "eraser" => Rgba::TRANSPARENT,
            _ => return Err(format!("unknown tool: {tool_id}")),
        };
        let layer = self.edit_target_layer()?;
        let frame = self.current_frame;
        self.ensure_paint_cel(layer, frame);
        let cmd = SetPixel::new(layer, frame, x, y, rgba);
        let kind = if tool_id == "eraser" {
            HistoryKind::Eraser
        } else {
            HistoryKind::Pencil
        };
        self.bus
            .execute_as(kind, cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to apply {tool_id}: {e}"))?;
        self.events
            .push(Event::dirty_rect(layer.0, frame.0, x, y, 1, 1));
        Ok(())
    }

    /// Rasterize a 1-pixel-wide Bresenham line between sprite-space
    /// `(x0, y0)` and `(x1, y1)` with the given non-premultiplied RGBA
    /// color, routed through the command bus as a single
    /// [`DrawLine`](pincel_core::DrawLine).
    ///
    /// `color` is packed as `0xRRGGBBAA` (matching
    /// [`Self::apply_tool`]). The line targets the same active
    /// layer / frame as the pencil — today the lowest-z
    /// `LayerKind::Image` layer and frame `0`. Pixels that fall
    /// outside the target cel are skipped silently per the natural
    /// drawing-tool clipping semantics; only a missing image layer
    /// or a tilemap-only document surfaces as an error here.
    ///
    /// The emitted `dirty-rect` event covers the line's axis-aligned
    /// bounding box in sprite space. UI consumers that need pixel-
    /// exact dirty regions can replay Bresenham themselves.
    #[wasm_bindgen(js_name = applyLine)]
    pub fn apply_line(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        color: u32,
    ) -> Result<(), String> {
        let rgba = Rgba::from_u32(color);
        let layer = self.edit_target_layer()?;
        let frame = self.current_frame;
        self.ensure_paint_cel(layer, frame);
        let cmd = DrawLine::new(layer, frame, x0, y0, x1, y1, rgba);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to apply line: {e}"))?;
        let bbox = endpoint_bbox(x0, y0, x1, y1);
        self.events.push(Event::dirty_rect(
            layer.0, frame.0, bbox.0, bbox.1, bbox.2, bbox.3,
        ));
        Ok(())
    }

    /// Rasterize an axis-aligned rectangle between sprite-space corners
    /// `(x0, y0)` and `(x1, y1)` with the given non-premultiplied RGBA
    /// color, routed through the command bus as a single
    /// [`DrawRectangle`](pincel_core::DrawRectangle).
    ///
    /// `fill == false` writes the 1-pixel border; `fill == true` writes
    /// every pixel in the interior (border included). `color` is packed
    /// as `0xRRGGBBAA` (matching [`Self::apply_tool`]). The command
    /// targets the same active layer / frame as the pencil — today the
    /// lowest-z `LayerKind::Image` layer and frame `0`. Pixels outside
    /// the target cel are skipped silently per the natural drawing-tool
    /// clipping semantics; only a missing image layer surfaces as an
    /// error here. Endpoint order does not matter — the underlying
    /// command normalizes to min / max corners before rasterizing.
    ///
    /// The emitted `dirty-rect` event covers the rectangle's
    /// axis-aligned bounding box in sprite space.
    #[wasm_bindgen(js_name = applyRectangle)]
    pub fn apply_rectangle(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        color: u32,
        fill: bool,
    ) -> Result<(), String> {
        let rgba = Rgba::from_u32(color);
        let layer = self.edit_target_layer()?;
        let frame = self.current_frame;
        self.ensure_paint_cel(layer, frame);
        let cmd = DrawRectangle::new(layer, frame, (x0, y0), (x1, y1), fill, rgba);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to apply rectangle: {e}"))?;
        let bbox = endpoint_bbox(x0, y0, x1, y1);
        self.events.push(Event::dirty_rect(
            layer.0, frame.0, bbox.0, bbox.1, bbox.2, bbox.3,
        ));
        Ok(())
    }

    /// Rasterize the ellipse inscribed in the bbox of sprite-space
    /// corners `(x0, y0)` and `(x1, y1)` with the given non-premultiplied
    /// RGBA color, routed through the command bus as a single
    /// [`DrawEllipse`](pincel_core::DrawEllipse).
    ///
    /// `fill == false` walks the rim; `fill == true` emits the full
    /// disk (rim + interior). `color` is packed as `0xRRGGBBAA`
    /// (matching [`Self::apply_tool`]). The command targets the same
    /// active layer / frame as the pencil — today the lowest-z
    /// `LayerKind::Image` layer and frame `0`. Pixels outside the
    /// target cel are skipped silently per the natural drawing-tool
    /// clipping semantics; only a missing image layer surfaces as an
    /// error here. Endpoint order does not matter — the underlying
    /// command normalizes to min / max corners before rasterizing.
    ///
    /// The emitted `dirty-rect` event covers the bbox in sprite space.
    #[wasm_bindgen(js_name = applyEllipse)]
    pub fn apply_ellipse(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        color: u32,
        fill: bool,
    ) -> Result<(), String> {
        let rgba = Rgba::from_u32(color);
        let layer = self.edit_target_layer()?;
        let frame = self.current_frame;
        self.ensure_paint_cel(layer, frame);
        let cmd = DrawEllipse::new(layer, frame, (x0, y0), (x1, y1), fill, rgba);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to apply ellipse: {e}"))?;
        let bbox = endpoint_bbox(x0, y0, x1, y1);
        self.events.push(Event::dirty_rect(
            layer.0, frame.0, bbox.0, bbox.1, bbox.2, bbox.3,
        ));
        Ok(())
    }

    /// Flood-fill the contiguous region of pixels matching the seed pixel
    /// at sprite-space `(x, y)` with the given non-premultiplied RGBA
    /// color, routed through the command bus as a single
    /// [`FillRegion`](pincel_core::FillRegion).
    ///
    /// The fill is 4-connected with tolerance 0 — only pixels that match
    /// the seed's exact RGBA are replaced. `color` is packed as
    /// `0xRRGGBBAA` (matching [`Self::apply_tool`]). The command targets
    /// the same active layer / frame as the pencil — today the lowest-z
    /// `LayerKind::Image` layer and frame `0`. Painting the seed color
    /// over itself, or seeding outside the target cel, leaves the pixel
    /// buffer unchanged but the command still joins the bus and emits
    /// `dirty-canvas` for undo-symmetry with the other paint tools.
    ///
    /// The emitted `dirty-canvas` event reflects that a bucket fill can
    /// affect any subset of the cel — the UI's RAF loop coalesces the
    /// event into a single recompose.
    #[wasm_bindgen(js_name = applyBucket)]
    pub fn apply_bucket(&mut self, x: i32, y: i32, color: u32) -> Result<(), String> {
        let rgba = Rgba::from_u32(color);
        let layer = self.edit_target_layer()?;
        let frame = self.current_frame;
        self.ensure_paint_cel(layer, frame);
        let cmd = FillRegion::new(layer, frame, x, y, rgba);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to apply bucket: {e}"))?;
        if let Some(ev) = Event::from_dirty(self.bus.last_dirty_region()) {
            self.events.push(ev);
        }
        Ok(())
    }

    /// Sample the composited color at sprite coordinates `(x, y)` on the
    /// given frame. Returns the packed non-premultiplied RGBA8 value as
    /// `0xRRGGBBAA` (matching [`Self::apply_tool`]).
    ///
    /// Implements spec §5.2 — "Eyedropper: Sets foreground color from
    /// canvas pixel". The sample comes from `compose()` with the default
    /// `Visible` layer filter, so what the user sees is what they pick:
    /// hidden layers do not contribute, and transparent pixels yield
    /// `0x00000000`. Coordinates outside the sprite canvas are not
    /// rejected — they fall outside every cel's intersection and yield
    /// transparent, matching the natural read-only semantics.
    ///
    /// Errors propagate from `compose()`: unknown frame index,
    /// unsupported color mode (indexed / grayscale), etc.
    #[wasm_bindgen(js_name = pickColor)]
    pub fn pick_color(&self, frame: u32, x: i32, y: i32) -> Result<u32, String> {
        let mut request = ComposeRequest::full(
            FrameIndex::new(frame),
            self.sprite.width,
            self.sprite.height,
        );
        request.viewport = Rect::new(x, y, 1, 1);
        let mut pixels = Vec::new();
        compose(&self.sprite, &self.cels, &request, &mut pixels)
            .map_err(|e| format!("failed to pick color: {e}"))?;
        debug_assert_eq!(pixels.len(), 4);
        Ok(u32::from_be_bytes([
            pixels[0], pixels[1], pixels[2], pixels[3],
        ]))
    }

    /// Revert the most recent command. Returns `true` if a command was
    /// undone, `false` when the undo stack was empty.
    ///
    /// On a successful undo the reverted command's
    /// [`DirtyRegion`](pincel_core::DirtyRegion) is translated into the
    /// matching event: `dirty-rect` for paint commands that carry a
    /// precise sub-rect (SetPixel, DrawLine, …), `dirty-canvas` for
    /// structural commands that haven't been refined yet (M12.3
    /// follow-up).
    pub fn undo(&mut self) -> bool {
        let undone = self.bus.undo(&mut self.sprite, &mut self.cels);
        self.clamp_current_frame();
        if undone && let Some(ev) = Event::from_dirty(self.bus.last_dirty_region()) {
            self.events.push(ev);
        }
        undone
    }

    /// Re-apply the most recently undone command. Returns `true` if a
    /// command was redone. Errors propagate from the underlying
    /// command (e.g. a redo whose target cel was deleted).
    ///
    /// On a successful redo a dirty event derived from the redone
    /// command's region is enqueued, same translation rules as
    /// [`Document::undo`].
    pub fn redo(&mut self) -> Result<bool, String> {
        let redone = self
            .bus
            .redo(&mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to redo: {e}"))?;
        self.clamp_current_frame();
        if redone && let Some(ev) = Event::from_dirty(self.bus.last_dirty_region()) {
            self.events.push(ev);
        }
        Ok(redone)
    }

    /// Close the current paint gesture: the next command pushed onto the
    /// undo bus starts a fresh entry instead of merging into the last one.
    /// The UI calls this on pointer-up / pointer-cancel so consecutive
    /// pencil / eraser strokes stay separate undo steps while the pixels
    /// *within* one drag coalesce into a single entry. Idempotent; calling
    /// it with no stroke in flight is harmless.
    #[wasm_bindgen(js_name = endStroke)]
    pub fn end_stroke(&mut self) {
        self.stroke = None;
        self.bus.seal();
    }

    /// Identifies the document's content along its history: it moves with every change,
    /// and undo / redo bring back the number of the state they restore. The document is
    /// unsaved while it differs from the one at the last save.
    #[wasm_bindgen(getter, js_name = stateId)]
    pub fn state_id(&self) -> u32 {
        self.bus.state_id()
    }

    /// Number of commands available to undo.
    #[wasm_bindgen(getter, js_name = undoDepth)]
    pub fn undo_depth(&self) -> u32 {
        self.bus.undo_depth() as u32
    }

    /// Number of commands available to redo.
    #[wasm_bindgen(getter, js_name = redoDepth)]
    pub fn redo_depth(&self) -> u32 {
        self.bus.redo_depth() as u32
    }

    /// Drain queued events and return them in FIFO order. The internal
    /// buffer is cleared on every call.
    ///
    /// The UI is expected to call this once per RAF tick (spec §9.3).
    /// The buffer is bounded with drop-oldest semantics; a UI that
    /// stops draining (e.g. a backgrounded tab) cannot grow it without
    /// limit.
    #[wasm_bindgen(js_name = drainEvents)]
    pub fn drain_events(&mut self) -> Vec<Event> {
        self.events.drain()
    }

    /// Replace the active marquee selection with the given sprite-space
    /// rect. An empty rect (`width == 0` or `height == 0`) clears the
    /// selection instead of storing a degenerate marquee — matches
    /// [`pincel_core::Sprite::set_selection`] and the Aseprite
    /// "zero-width drag = no selection" affordance.
    ///
    /// Always enqueues a `selection-changed` event, even when the new
    /// rect matches the previous one — the UI's RAF coalescer collapses
    /// the duplicate, and the symmetric "every write emits" contract
    /// matches the other paint methods. Selection state is not part of
    /// the undo stack in the M7.8 slice (see spec §5.2).
    #[wasm_bindgen(js_name = setSelection)]
    pub fn set_selection(&mut self, x: i32, y: i32, width: u32, height: u32) {
        let rect = Rect::new(x, y, width, height);
        self.sprite.set_selection(rect);
        let event = match self.sprite.selection {
            Some(r) => Event::selection_changed(r.x, r.y, r.width, r.height),
            None => Event::selection_changed(0, 0, 0, 0),
        };
        self.events.push(event);
    }

    /// Drop the active marquee selection. No-op when no selection is
    /// active; always enqueues a `selection-changed` event with zeroed
    /// numeric fields so the UI can repaint without per-call state
    /// tracking.
    #[wasm_bindgen(js_name = clearSelection)]
    pub fn clear_selection(&mut self) {
        self.sprite.clear_selection();
        self.events.push(Event::selection_changed(0, 0, 0, 0));
    }

    /// Clear the pixels inside the active marquee selection to transparent
    /// on the active paint layer / current frame, routed through the undo
    /// bus as a [`ClearRegion`]. The marquee itself stays put (Aseprite's
    /// Delete behavior). Returns `true` when a selection was present and
    /// the command ran, `false` when there was nothing to delete. Errors
    /// only when the document has no paintable image layer.
    #[wasm_bindgen(js_name = deleteSelection)]
    pub fn delete_selection(&mut self) -> Result<bool, String> {
        let Some(sel) = self.sprite.selection else {
            return Ok(false);
        };
        if sel.is_empty() {
            return Ok(false);
        }
        let layer = self.edit_target_layer()?;
        let frame = self.current_frame;
        let cmd = ClearRegion::new(layer, frame, sel).masked();
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to delete selection: {e}"))?;
        if let Some(ev) = Event::from_dirty(self.bus.last_dirty_region()) {
            self.events.push(ev);
        }
        Ok(true)
    }

    /// `true` when a non-empty marquee selection is active. See
    /// [`pincel_core::Sprite::has_selection`].
    #[wasm_bindgen(getter, js_name = hasSelection)]
    pub fn has_selection(&self) -> bool {
        self.sprite.has_selection()
    }

    /// Sprite-space `x` of the active selection, or `0` when no
    /// selection is active. Pair with [`Self::has_selection`] to
    /// distinguish "selection at (0, 0)" from "no selection".
    #[wasm_bindgen(getter, js_name = selectionX)]
    pub fn selection_x(&self) -> i32 {
        self.sprite.selection.map_or(0, |r| r.x)
    }

    /// Sprite-space `y` of the active selection, or `0` when no
    /// selection is active.
    #[wasm_bindgen(getter, js_name = selectionY)]
    pub fn selection_y(&self) -> i32 {
        self.sprite.selection.map_or(0, |r| r.y)
    }

    /// Width of the active selection in pixels, or `0` when no
    /// selection is active.
    #[wasm_bindgen(getter, js_name = selectionWidth)]
    pub fn selection_width(&self) -> u32 {
        self.sprite.selection.map_or(0, |r| r.width)
    }

    /// Height of the active selection in pixels, or `0` when no
    /// selection is active.
    #[wasm_bindgen(getter, js_name = selectionHeight)]
    pub fn selection_height(&self) -> u32 {
        self.sprite.selection.map_or(0, |r| r.height)
    }

    /// Translate the pixels inside the active marquee selection by
    /// sprite-space `(delta_x, delta_y)`. Routed through the command
    /// bus as a single
    /// [`MoveSelectionContent`](pincel_core::MoveSelectionContent) so
    /// undo / redo restore both pixels and the selection rect.
    ///
    /// The command targets the same active layer / frame as the other
    /// paint surfaces — today the lowest-z `LayerKind::Image` layer and
    /// frame `0`. Source pixels are cleared to transparent, copied to
    /// the translated cel-local position (pixels whose destination
    /// falls outside the cel buffer are dropped — Phase 1 does not
    /// auto-grow), and `Sprite::selection` is updated to the
    /// translated rect.
    ///
    /// Emits both a `dirty-canvas` event (the move can affect any
    /// subset of the cel) and a `selection-changed` event with the
    /// translated rect so the UI repaints the marching ants at the
    /// new position. A `(0, 0)` delta is accepted and joins the
    /// undo bus so the UI can commit a no-move drag uniformly.
    /// Errors propagate from the command bus — missing selection,
    /// missing image layer, unsupported color mode, etc.
    #[wasm_bindgen(js_name = applyMoveSelection)]
    pub fn apply_move_selection(&mut self, delta_x: i32, delta_y: i32) -> Result<(), String> {
        let layer = self.edit_target_layer()?;
        let frame = self.current_frame;
        let cmd = MoveSelectionContent::new(layer, frame, delta_x, delta_y);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to move selection: {e}"))?;
        if let Some(ev) = Event::from_dirty(self.bus.last_dirty_region()) {
            self.events.push(ev);
        }
        let event = match self.sprite.selection {
            Some(r) => Event::selection_changed(r.x, r.y, r.width, r.height),
            None => Event::selection_changed(0, 0, 0, 0),
        };
        self.events.push(event);
        Ok(())
    }

    // ---- M8.6: tilemap surface ----------------------------------------

    /// Number of tilesets in the document.
    #[wasm_bindgen(getter, js_name = tilesetCount)]
    pub fn tileset_count(&self) -> u32 {
        self.sprite.tilesets.len() as u32
    }

    /// Numeric id of the tileset at the given position in
    /// `Sprite::tilesets` (`0..tilesetCount`). Tileset ids are assigned
    /// by [`Document::add_tileset`] and survive the codec round-trip, so
    /// they may be non-contiguous after an `openAseprite`.
    ///
    /// Errors when `index` is out of range.
    #[wasm_bindgen(js_name = tilesetIdAt)]
    pub fn tileset_id_at(&self, index: u32) -> Result<u32, String> {
        self.sprite
            .tilesets
            .get(index as usize)
            .map(|t| t.id.0)
            .ok_or_else(|| format!("tileset index {index} out of range"))
    }

    /// Tile width of the named tileset, or `0` if `tileset_id` is
    /// unknown.
    #[wasm_bindgen(js_name = tilesetTileWidth)]
    pub fn tileset_tile_width(&self, tileset_id: u32) -> u32 {
        self.sprite
            .tileset(TilesetId::new(tileset_id))
            .map(|t| t.tile_size.0)
            .unwrap_or(0)
    }

    /// Tile height of the named tileset, or `0` if `tileset_id` is
    /// unknown.
    #[wasm_bindgen(js_name = tilesetTileHeight)]
    pub fn tileset_tile_height(&self, tileset_id: u32) -> u32 {
        self.sprite
            .tileset(TilesetId::new(tileset_id))
            .map(|t| t.tile_size.1)
            .unwrap_or(0)
    }

    /// Number of tile images stored in the named tileset. By Aseprite
    /// convention tile id `0` is the empty / transparent tile and is
    /// usually not stored, so a freshly created tileset starts at `0`.
    /// Returns `0` if `tileset_id` is unknown.
    #[wasm_bindgen(js_name = tilesetTileCount)]
    pub fn tileset_tile_count(&self, tileset_id: u32) -> u32 {
        self.sprite
            .tileset(TilesetId::new(tileset_id))
            .map(|t| t.tile_count() as u32)
            .unwrap_or(0)
    }

    /// Tileset display name. Returns an empty string when `tileset_id`
    /// is unknown — JS code should pair this with a
    /// [`Document::tileset_tile_width`] / `tileset_tile_height` lookup
    /// that returns `0` to detect missing tilesets.
    #[wasm_bindgen(js_name = tilesetName)]
    pub fn tileset_name(&self, tileset_id: u32) -> String {
        self.sprite
            .tileset(TilesetId::new(tileset_id))
            .map(|t| t.name.clone())
            .unwrap_or_default()
    }

    /// RGBA pixel bytes for `tile_id` inside the named tileset.
    ///
    /// The returned buffer is `tile_w * tile_h * 4` bytes of
    /// non-premultiplied RGBA8 in row-major order — the same layout
    /// [`Document::compose`] produces, so it feeds directly into a JS
    /// `ImageData` for canvas painting.
    ///
    /// Errors when `tileset_id` is unknown, when `tile_id` is past the
    /// end of the tileset's stored tiles, or when the tile is not RGBA
    /// (indexed tiles are Phase 2 and need palette resolution before
    /// they cross the boundary). Aseprite convention reserves tile id
    /// `0` as the implicit empty / transparent tile and may not store
    /// it explicitly — callers iterating thumbnails should drive their
    /// loop off [`Document::tileset_tile_count`].
    #[wasm_bindgen(js_name = tilePixels)]
    pub fn tile_pixels(&self, tileset_id: u32, tile_id: u32) -> Result<Vec<u8>, String> {
        let tileset = self
            .sprite
            .tileset(TilesetId::new(tileset_id))
            .ok_or_else(|| format!("unknown tileset id {tileset_id}"))?;
        let tile = tileset
            .tile(tile_id)
            .ok_or_else(|| format!("tile id {tile_id} out of range for tileset {tileset_id}"))?;
        if tile.pixels.color_mode != ColorMode::Rgba {
            return Err(format!(
                "tileset {tileset_id} is not RGBA (got {:?})",
                tile.pixels.color_mode
            ));
        }
        Ok(tile.pixels.data.clone())
    }

    /// Add a new tileset to the document. The id is chosen as
    /// `max(existing ids) + 1` (or `0` when no tilesets exist) so it is
    /// stable across runs and monotonic. Returns the assigned id.
    ///
    /// Routes through the [`AddTileset`] command so the operation joins
    /// the undo / redo bus. The tileset starts with one stored, fully
    /// transparent tile `0` (Aseprite's empty tile), so the first
    /// [`Document::add_tile`] returns id `1` and no user tile is written
    /// as the empty tile (docs/specs/tilemaps.md, Decisions 2026-10-29).
    ///
    /// Errors when `tile_w` or `tile_h` is zero, when the existing id
    /// space is exhausted (an existing tileset already uses `u32::MAX`),
    /// or when the command bus rejects the insert.
    #[wasm_bindgen(js_name = addTileset)]
    pub fn add_tileset(&mut self, name: &str, tile_w: u32, tile_h: u32) -> Result<u32, String> {
        if tile_w == 0 || tile_h == 0 {
            return Err(format!(
                "tile size must be non-zero (got {tile_w}x{tile_h})"
            ));
        }
        let new_id = match self.sprite.tilesets.iter().map(|t| t.id.0).max() {
            None => 0,
            // Detect id-space exhaustion explicitly so the caller sees a
            // clear error rather than a generic duplicate-id from the
            // command bus (`saturating_add(1)` on `u32::MAX` would
            // otherwise collide with the existing tileset).
            Some(u32::MAX) => return Err("tileset id space exhausted".to_string()),
            Some(m) => m + 1,
        };
        let mut tileset = Tileset::new(TilesetId::new(new_id), name, (tile_w, tile_h));
        tileset.tiles.push(TileImage {
            pixels: PixelBuffer::empty(tile_w, tile_h, ColorMode::Rgba),
        });
        let cmd = AddTileset::new(tileset);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to add tileset: {e}"))?;
        Ok(new_id)
    }

    /// Place tile `tile_id` at grid cell `(grid_x, grid_y)` of the
    /// tilemap cel on `(layer, frame)`.
    ///
    /// Flip / rotate flags are not yet surfaced; tiles are placed in
    /// canonical orientation. The UI can wire them up once M8.7 needs
    /// them.
    ///
    /// Emits a `dirty-rect` event covering the single grid cell in
    /// sprite space so the renderer can repaint just the affected
    /// tile rather than the full canvas. Errors propagate from the
    /// underlying [`PlaceTile`] command (missing cel, non-tilemap cel,
    /// out-of-bounds grid coords).
    #[wasm_bindgen(js_name = placeTile)]
    pub fn place_tile(
        &mut self,
        layer: u32,
        frame: u32,
        grid_x: u32,
        grid_y: u32,
        tile_id: u32,
    ) -> Result<(), String> {
        let layer_id = LayerId::new(layer);
        let frame_idx = FrameIndex::new(frame);
        if self.sprite.layer_locked(layer_id) {
            return Err(format!("layer {layer} is locked"));
        }
        // Resolve the parent layer's tile size before mutating so the
        // dirty-rect we emit always reflects the on-disk geometry, not
        // a post-mutation fiction.
        let tile_size = self.resolve_tile_size(layer_id)?;
        let cmd = PlaceTile::new(layer_id, frame_idx, grid_x, grid_y, TileRef::new(tile_id));
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to place tile: {e}"))?;
        let dirty_x = (grid_x as i64) * i64::from(tile_size.0);
        let dirty_y = (grid_y as i64) * i64::from(tile_size.1);
        // Clamp to i32 — sprite-space coordinates are i32 in the event
        // schema. An overflow here only happens for astronomically
        // large grids that can't be rendered anyway.
        let dirty_x = i32::try_from(dirty_x).unwrap_or(i32::MAX);
        let dirty_y = i32::try_from(dirty_y).unwrap_or(i32::MAX);
        self.events.push(Event::dirty_rect(
            layer,
            frame,
            dirty_x,
            dirty_y,
            tile_size.0,
            tile_size.1,
        ));
        Ok(())
    }

    /// Resolve the layer pixel tools should write to: the active layer
    /// when it exists and is an image layer, else the lowest-z image
    /// layer (legacy behavior). Errors only when the document has no
    /// image layer at all.
    fn paint_target_layer(&self) -> Result<LayerId, String> {
        self.sprite
            .paint_target_layer(self.active_layer)
            .ok_or_else(|| "document has no paintable image layer".to_string())
    }

    /// [`Self::paint_target_layer`] for an edit: refused while that layer
    /// or a group it is nested in is locked (spec §3.2 `editable`).
    fn edit_target_layer(&self) -> Result<LayerId, String> {
        let layer = self.paint_target_layer()?;
        if self.sprite.layer_locked(layer) {
            return Err(format!("layer {} is locked", layer.0));
        }
        Ok(layer)
    }

    /// Ensure an image cel exists at `(layer, frame)` so the drawing
    /// tools have a buffer to paint into. A freshly added layer
    /// ([`Document::add_layer`]) or frame ([`Document::add_frame`]) has
    /// no cel yet; without this the paint commands would fail with
    /// `MissingCel`. The seeded cel is an empty (transparent) RGBA
    /// buffer sized to the canvas at origin, matching the bootstrap cel
    /// from [`Document::new`].
    ///
    /// The insert is intentionally *not* routed through the undo bus: an
    /// empty cel is visually a no-op (it composes to nothing), so undoing
    /// the paint stroke that triggered it and leaving the empty cel in
    /// place is harmless and matches Aseprite's auto-cel behavior. Re-
    /// painting reuses the same cel.
    fn ensure_paint_cel(&mut self, layer: LayerId, frame: FrameIndex) {
        if self.cels.get(layer, frame).is_none() {
            self.cels.insert(Cel::image(
                layer,
                frame,
                PixelBuffer::empty(self.sprite.width, self.sprite.height, ColorMode::Rgba),
            ));
        }
    }

    /// Shared body for [`Document::move_layer_up`] /
    /// [`Document::move_layer_down`]: run a [`MoveLayer`] through the bus
    /// and drain its dirty region into the event queue.
    fn move_layer(&mut self, layer_id: u32, direction: MoveDirection) -> Result<(), String> {
        let cmd = MoveLayer::new(LayerId::new(layer_id), direction);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to move layer: {e}"))?;
        if let Some(ev) = Event::from_dirty(self.bus.last_dirty_region()) {
            self.events.push(ev);
        }
        Ok(())
    }

    /// Look up the `tile_size` of the tileset bound to `layer`. Used
    /// by [`Document::place_tile`] to size the emitted dirty-rect.
    fn resolve_tile_size(&self, layer: LayerId) -> Result<(u32, u32), String> {
        let layer_ref = self
            .sprite
            .layer(layer)
            .ok_or_else(|| format!("unknown layer id {layer:?}"))?;
        let tileset_id = match layer_ref.kind {
            LayerKind::Tilemap { tileset_id } => tileset_id,
            _ => return Err(format!("layer {} is not a tilemap layer", layer.0)),
        };
        self.sprite
            .tileset(tileset_id)
            .map(|t| t.tile_size)
            .ok_or_else(|| {
                format!(
                    "layer {} references unknown tileset {}",
                    layer.0, tileset_id.0
                )
            })
    }

    // ---- M8.7c: tilemap-layer creation -------------------------------

    /// Add a new tilemap layer bound to `tileset_id` and seed it with
    /// an empty tilemap cel on every existing frame, sized to the
    /// canvas (`grid_w = ceil(width / tile_w)`,
    /// `grid_h = ceil(height / tile_h)`). Returns the new layer's id.
    ///
    /// Routes through the [`AddTilemapLayer`] command so the layer
    /// and its seeded cels are inserted as one undoable unit — undo
    /// removes both, redo restores both. Returns the new layer id.
    ///
    /// Errors when the tileset id is unknown, when the existing
    /// layer-id space is exhausted, or when the underlying command
    /// rejects the insert.
    #[wasm_bindgen(js_name = addTilemapLayer)]
    pub fn add_tilemap_layer(&mut self, name: &str, tileset_id: u32) -> Result<u32, String> {
        let ts = self
            .sprite
            .tileset(TilesetId::new(tileset_id))
            .ok_or_else(|| format!("unknown tileset id {tileset_id}"))?;
        let (tile_w, tile_h) = ts.tile_size;
        if tile_w == 0 || tile_h == 0 {
            return Err(format!(
                "tileset {tileset_id} has invalid tile size {tile_w}x{tile_h}"
            ));
        }
        let new_layer_id = match self.sprite.layers.iter().map(|l| l.id.0).max() {
            None => 0,
            Some(u32::MAX) => return Err("layer id space exhausted".to_string()),
            Some(m) => m + 1,
        };
        let grid_w = self.sprite.width.div_ceil(tile_w);
        let grid_h = self.sprite.height.div_ceil(tile_h);
        let tile_count = (grid_w as usize) * (grid_h as usize);
        let layer_id = LayerId::new(new_layer_id);
        let layer = Layer::tilemap(layer_id, name, TilesetId::new(tileset_id));
        let seeded: Vec<Cel> = (0..self.sprite.frames.len())
            .map(|f| Cel {
                layer: layer_id,
                frame: FrameIndex::new(f as u32),
                position: (0, 0),
                opacity: 255,
                data: CelData::Tilemap {
                    grid_w,
                    grid_h,
                    tiles: vec![TileRef::EMPTY; tile_count],
                },
                user_data: None,
                z_index: 0,
            })
            .collect();
        let cmd = AddTilemapLayer::new(layer, seeded);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to add tilemap layer: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(new_layer_id)
    }

    // ---- M8.7d: per-tile pixel write ---------------------------------

    /// Write a single pixel into `tileset.tiles[tile_id].pixels`.
    /// Routed through the [`SetTilePixel`] command so the edit joins
    /// the undo bus.
    ///
    /// `color` is packed as `0xRRGGBBAA`. Coordinates are tile-local
    /// (`0..tile_w` × `0..tile_h`). Emits a `dirty-canvas` event so
    /// the UI repaints — per-tile dirty events land alongside the
    /// dirty-rect refinement in M12.
    ///
    /// Errors when the tileset id is unknown, the tile id is past the
    /// stored range, or the coordinates fall outside the tile.
    #[wasm_bindgen(js_name = setTilePixel)]
    pub fn set_tile_pixel(
        &mut self,
        tileset_id: u32,
        tile_id: u32,
        x: u32,
        y: u32,
        color: u32,
    ) -> Result<(), String> {
        let rgba = Rgba::from_u32(color);
        let cmd = SetTilePixel::new(TilesetId::new(tileset_id), tile_id, x, y, rgba);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to set tile pixel: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(())
    }

    /// Append an empty (transparent) tile image to the named tileset
    /// and return the new tile id. The tile is sized to the tileset's
    /// `tile_size` and starts fully transparent RGBA so a fresh tile
    /// can be edited via [`Document::set_tile_pixel`] immediately
    /// without first crossing the boundary again to learn the size.
    ///
    /// Routes an [`AddTile`] command through the undo bus, so the
    /// insertion is undoable and executing it clears the redo stack
    /// (a stale redo could otherwise replay onto a diverged tileset).
    /// Errors when the tileset id is unknown.
    #[wasm_bindgen(js_name = addTile)]
    pub fn add_tile(&mut self, tileset_id: u32) -> Result<u32, String> {
        let tileset = self
            .sprite
            .tilesets
            .iter()
            .find(|t| t.id.0 == tileset_id)
            .ok_or_else(|| format!("unknown tileset id {tileset_id}"))?;
        let new_id = tileset.tiles.len() as u32;
        let cmd = AddTile::new(TilesetId::new(tileset_id));
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to add tile: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(new_id)
    }

    // ---- Palette read surface ---------------------------------------

    /// Number of entries in the document's palette: 32 for a fresh
    /// `Document::new` (DB32), and whatever an opened file stored in its
    /// `0x2019` chunk (see `pincel_core::aseprite_read`), possibly zero.
    #[wasm_bindgen(getter, js_name = paletteCount)]
    pub fn palette_count(&self) -> u32 {
        self.sprite.palette.len() as u32
    }

    /// Color of the palette entry at `index` (`0..paletteCount`),
    /// packed as `0xRRGGBBAA`. Errors when `index` is out of range.
    #[wasm_bindgen(js_name = paletteColor)]
    pub fn palette_color(&self, index: u32) -> Result<u32, String> {
        self.sprite
            .palette
            .colors
            .get(index as usize)
            .map(|e| e.rgba.to_u32())
            .ok_or_else(|| format!("palette index {index} out of range"))
    }

    /// Display name of the palette entry at `index`, or an empty string
    /// when the entry is unnamed. Errors when `index` is out of range so
    /// callers can distinguish "unnamed" from "no such entry".
    #[wasm_bindgen(js_name = paletteName)]
    pub fn palette_name(&self, index: u32) -> Result<String, String> {
        self.sprite
            .palette
            .colors
            .get(index as usize)
            .map(|e| e.name.clone().unwrap_or_default())
            .ok_or_else(|| format!("palette index {index} out of range"))
    }

    /// Recolour palette entry `index` (`0xRRGGBBAA`). Consecutive calls
    /// for the same entry merge into one undo entry until
    /// [`Document::end_stroke`] (colour-picker drags).
    #[wasm_bindgen(js_name = setPaletteColor)]
    pub fn set_palette_color(&mut self, index: u32, color: u32) -> Result<(), String> {
        let cmd = SetPaletteColor::new(index as usize, Rgba::from_u32(color));
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to set palette color: {e}"))?;
        Ok(())
    }

    /// Append a palette entry (`0xRRGGBBAA`) and return its index. One
    /// undo entry. Errors when the palette already holds 256 entries.
    #[wasm_bindgen(js_name = addPaletteEntry)]
    pub fn add_palette_entry(&mut self, color: u32) -> Result<u32, String> {
        self.bus.seal();
        self.bus
            .execute(
                AddPaletteEntry::new(PaletteEntry::new(Rgba::from_u32(color))).into(),
                &mut self.sprite,
                &mut self.cels,
            )
            .map_err(|e| format!("failed to add palette entry: {e}"))?;
        self.bus.seal();
        Ok(self.palette_count() - 1)
    }

    /// Remove palette entry `index`. One undo entry. Refused for indexed
    /// documents, whose pixels reference entries by position.
    #[wasm_bindgen(js_name = removePaletteEntry)]
    pub fn remove_palette_entry(&mut self, index: u32) -> Result<(), String> {
        self.bus.seal();
        self.bus
            .execute(
                RemovePaletteEntry::new(index as usize).into(),
                &mut self.sprite,
                &mut self.cels,
            )
            .map_err(|e| format!("failed to remove palette entry: {e}"))?;
        self.bus.seal();
        Ok(())
    }

    /// Move palette entry `from` to position `to`. One undo entry.
    /// Refused for indexed documents.
    #[wasm_bindgen(js_name = movePaletteEntry)]
    pub fn move_palette_entry(&mut self, from: u32, to: u32) -> Result<(), String> {
        self.bus.seal();
        self.bus
            .execute(
                MovePaletteEntry::new(from as usize, to as usize).into(),
                &mut self.sprite,
                &mut self.cels,
            )
            .map_err(|e| format!("failed to move palette entry: {e}"))?;
        self.bus.seal();
        Ok(())
    }

    /// Replace the palette with the built-in preset `name` (`db32`,
    /// `db16`, `pico8`, `gameboy`, `nes`; see [`palette_preset_names`]).
    /// One undo entry. Refused for indexed documents.
    #[wasm_bindgen(js_name = setPalettePreset)]
    pub fn set_palette_preset(&mut self, name: &str) -> Result<(), String> {
        let preset =
            PalettePreset::from_name(name).ok_or_else(|| format!("unknown palette `{name}`"))?;
        self.replace_palette(Palette::preset(preset))
    }

    /// Replace the palette with a GIMP `.gpl` file's colours and return
    /// how many it holds. One undo entry. Refused for indexed documents.
    ///
    /// Deprecated: use [`Document::import_palette`] (`importPalette`),
    /// which reads `.gpl` and the other palette formats. Kept for the
    /// public npm API (spec §17.5).
    #[wasm_bindgen(js_name = importGpl)]
    pub fn import_gpl(&mut self, text: &str) -> Result<u32, String> {
        let palette = read_gpl(text).map_err(|e| e.to_string())?;
        let count = palette.len() as u32;
        self.replace_palette(palette)?;
        Ok(count)
    }

    /// The palette as a GIMP `.gpl` file called `name` (alpha dropped).
    ///
    /// Deprecated: use [`Document::export_palette`] (`exportPalette`) with
    /// format `gpl`. Kept for the public npm API (spec §17.5).
    #[wasm_bindgen(js_name = exportGpl)]
    pub fn export_gpl(&self, name: &str) -> String {
        write_gpl(&self.sprite.palette, name)
    }

    /// Replace the palette with a palette file's colours and return how
    /// many it holds. The format — GIMP `.gpl`, Lospec `.hex`, JASC `.pal`
    /// or a PNG palette image — is detected from the content, not the file
    /// name (spec §3.7). One undo entry. Refused for indexed documents, for
    /// files without colours and above 256 colours; the palette is then
    /// unchanged.
    #[wasm_bindgen(js_name = importPalette)]
    pub fn import_palette(&mut self, bytes: &[u8]) -> Result<u32, String> {
        let palette = read_palette(bytes).map_err(|e| e.to_string())?;
        let count = palette.len() as u32;
        self.replace_palette(palette)?;
        Ok(count)
    }

    /// The palette as a file: `format` is `gpl` (a GIMP palette called
    /// `name`), `hex` (Lospec), `pal` (JASC) or `png` (a one-row strip of
    /// `cell` × `cell` px swatches). `name` is used only by `gpl`, `cell`
    /// only by `png`. Errors for an unknown format, or a PNG strip of an
    /// empty palette or with `cell` 0.
    #[wasm_bindgen(js_name = exportPalette)]
    pub fn export_palette(&self, format: &str, name: &str, cell: u32) -> Result<Vec<u8>, String> {
        let palette = &self.sprite.palette;
        match format {
            "gpl" => Ok(write_gpl(palette, name).into_bytes()),
            "hex" => Ok(write_hex(palette).into_bytes()),
            "pal" => Ok(write_jasc_pal(palette).into_bytes()),
            "png" => palette_to_png(palette, cell).map_err(|e| e.to_string()),
            other => Err(format!("unknown palette format `{other}`")),
        }
    }

    fn replace_palette(&mut self, palette: Palette) -> Result<(), String> {
        self.bus.seal();
        self.bus
            .execute(
                ReplacePalette::new(palette).into(),
                &mut self.sprite,
                &mut self.cels,
            )
            .map_err(|e| format!("failed to replace palette: {e}"))?;
        self.bus.seal();
        Ok(())
    }

    // ---- M9.4: slice surface ----------------------------------------

    /// Number of slices in the document.
    #[wasm_bindgen(getter, js_name = sliceCount)]
    pub fn slice_count(&self) -> u32 {
        self.sprite.slices.len() as u32
    }

    /// Numeric id of the slice at position `index` in `Sprite::slices`
    /// (`0..sliceCount`). Slice ids survive the codec round-trip and
    /// are assigned by [`Document::add_slice`] using
    /// `max(existing) + 1`, so they may be non-contiguous after an
    /// `openAseprite`. Errors when `index` is out of range.
    #[wasm_bindgen(js_name = sliceIdAt)]
    pub fn slice_id_at(&self, index: u32) -> Result<u32, String> {
        self.sprite
            .slices
            .get(index as usize)
            .map(|s| s.id.0)
            .ok_or_else(|| format!("slice index {index} out of range"))
    }

    /// Display name of the named slice, or an empty string when
    /// `slice_id` is unknown. Pair with [`Self::slice_key_count`] to
    /// detect missing slices (a real slice always has at least one
    /// key — the codec rejects empty key vectors).
    #[wasm_bindgen(js_name = sliceName)]
    pub fn slice_name(&self, slice_id: u32) -> String {
        self.sprite
            .slices
            .iter()
            .find(|s| s.id.0 == slice_id)
            .map(|s| s.name.clone())
            .unwrap_or_default()
    }

    /// Editor-overlay color for the named slice, packed as
    /// `0xRRGGBBAA`. Returns `0` when `slice_id` is unknown.
    #[wasm_bindgen(js_name = sliceColor)]
    pub fn slice_color(&self, slice_id: u32) -> u32 {
        self.sprite
            .slices
            .iter()
            .find(|s| s.id.0 == slice_id)
            .map(|s| s.color.to_u32())
            .unwrap_or(0)
    }

    /// Number of per-frame keys on the named slice. Returns `0` when
    /// `slice_id` is unknown.
    #[wasm_bindgen(js_name = sliceKeyCount)]
    pub fn slice_key_count(&self, slice_id: u32) -> u32 {
        self.sprite
            .slices
            .iter()
            .find(|s| s.id.0 == slice_id)
            .map(|s| s.keys.len() as u32)
            .unwrap_or(0)
    }

    /// Numeric frame at which the key applies. Errors when `slice_id`
    /// or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyFrame)]
    pub fn slice_key_frame(&self, slice_id: u32, key_index: u32) -> Result<u32, String> {
        self.slice_key(slice_id, key_index).map(|k| k.frame.0)
    }

    /// Sprite-space `x` of the key's bounding rectangle. Errors when
    /// `slice_id` or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyX)]
    pub fn slice_key_x(&self, slice_id: u32, key_index: u32) -> Result<i32, String> {
        self.slice_key(slice_id, key_index).map(|k| k.bounds.x)
    }

    /// Sprite-space `y` of the key's bounding rectangle. Errors when
    /// `slice_id` or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyY)]
    pub fn slice_key_y(&self, slice_id: u32, key_index: u32) -> Result<i32, String> {
        self.slice_key(slice_id, key_index).map(|k| k.bounds.y)
    }

    /// Width of the key's bounding rectangle. Errors when `slice_id`
    /// or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyWidth)]
    pub fn slice_key_width(&self, slice_id: u32, key_index: u32) -> Result<u32, String> {
        self.slice_key(slice_id, key_index).map(|k| k.bounds.width)
    }

    /// Height of the key's bounding rectangle. Errors when `slice_id`
    /// or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyHeight)]
    pub fn slice_key_height(&self, slice_id: u32, key_index: u32) -> Result<u32, String> {
        self.slice_key(slice_id, key_index).map(|k| k.bounds.height)
    }

    /// `true` when the key carries a 9-patch center rectangle. Errors
    /// when `slice_id` or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyHasCenter)]
    pub fn slice_key_has_center(&self, slice_id: u32, key_index: u32) -> Result<bool, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.center.is_some())
    }

    /// `x` of the key's 9-patch center, relative to the key's bounds
    /// origin, or `0` when the key has no center. Errors when
    /// `slice_id` or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyCenterX)]
    pub fn slice_key_center_x(&self, slice_id: u32, key_index: u32) -> Result<i32, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.center.map_or(0, |c| c.x))
    }

    /// `y` of the key's 9-patch center, relative to the key's bounds
    /// origin, or `0` when the key has no center.
    #[wasm_bindgen(js_name = sliceKeyCenterY)]
    pub fn slice_key_center_y(&self, slice_id: u32, key_index: u32) -> Result<i32, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.center.map_or(0, |c| c.y))
    }

    /// Width of the key's 9-patch center, or `0` when the key has no
    /// center.
    #[wasm_bindgen(js_name = sliceKeyCenterWidth)]
    pub fn slice_key_center_width(&self, slice_id: u32, key_index: u32) -> Result<u32, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.center.map_or(0, |c| c.width))
    }

    /// Height of the key's 9-patch center, or `0` when the key has no
    /// center.
    #[wasm_bindgen(js_name = sliceKeyCenterHeight)]
    pub fn slice_key_center_height(&self, slice_id: u32, key_index: u32) -> Result<u32, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.center.map_or(0, |c| c.height))
    }

    /// `true` when the key carries a pivot point. Errors when
    /// `slice_id` or `key_index` is out of range.
    #[wasm_bindgen(js_name = sliceKeyHasPivot)]
    pub fn slice_key_has_pivot(&self, slice_id: u32, key_index: u32) -> Result<bool, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.pivot.is_some())
    }

    /// `x` of the key's pivot, relative to the key's bounds origin
    /// (may be negative), or `0` when the key has no pivot.
    #[wasm_bindgen(js_name = sliceKeyPivotX)]
    pub fn slice_key_pivot_x(&self, slice_id: u32, key_index: u32) -> Result<i32, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.pivot.map_or(0, |p| p.0))
    }

    /// `y` of the key's pivot, relative to the key's bounds origin
    /// (may be negative), or `0` when the key has no pivot.
    #[wasm_bindgen(js_name = sliceKeyPivotY)]
    pub fn slice_key_pivot_y(&self, slice_id: u32, key_index: u32) -> Result<i32, String> {
        self.slice_key(slice_id, key_index)
            .map(|k| k.pivot.map_or(0, |p| p.1))
    }

    /// Resolve a slice key by `(slice_id, key_index)`, producing the
    /// shared "slice index out of range" / "slice unknown" errors so
    /// the per-field getters above stay one-liners.
    fn slice_key(&self, slice_id: u32, key_index: u32) -> Result<&SliceKey, String> {
        let slice = self
            .sprite
            .slices
            .iter()
            .find(|s| s.id.0 == slice_id)
            .ok_or_else(|| format!("unknown slice id {slice_id}"))?;
        slice
            .keys
            .get(key_index as usize)
            .ok_or_else(|| format!("slice {slice_id} key index {key_index} out of range"))
    }

    /// Add a new slice to the document with a single key at frame `0`
    /// covering `(x, y, width, height)`. `color` is the
    /// `0xRRGGBBAA` overlay color used by the editor. Returns the
    /// assigned slice id.
    ///
    /// The id is chosen as `max(existing ids) + 1` (or `0` when no
    /// slices exist) so it stays stable across runs and monotonic, in
    /// the same shape as [`Self::add_tileset`]. Routes through the
    /// [`AddSlice`] command so the operation joins the undo / redo bus.
    ///
    /// Errors when the bounds rect is empty (zero width or height),
    /// the id space is exhausted, or the command bus rejects the
    /// insert.
    #[wasm_bindgen(js_name = addSlice)]
    pub fn add_slice(
        &mut self,
        name: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        color: u32,
    ) -> Result<u32, String> {
        if width == 0 || height == 0 {
            return Err(format!(
                "slice bounds must be non-zero (got {width}x{height})"
            ));
        }
        let new_id = match self.sprite.slices.iter().map(|s| s.id.0).max() {
            None => 0,
            Some(u32::MAX) => return Err("slice id space exhausted".to_string()),
            Some(m) => m + 1,
        };
        let slice = Slice {
            id: SliceId::new(new_id),
            name: name.to_string(),
            color: Rgba::from_u32(color),
            keys: vec![SliceKey {
                frame: FrameIndex::new(0),
                bounds: Rect::new(x, y, width, height),
                center: None,
                pivot: None,
            }],
            user_data: None,
        };
        let cmd = AddSlice::new(slice);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to add slice: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(new_id)
    }

    /// Remove the slice identified by `slice_id` from the document.
    /// Routes through the [`RemoveSlice`] command so the operation
    /// joins the undo / redo bus and re-inserts at the same position
    /// on undo. Errors when `slice_id` is unknown.
    #[wasm_bindgen(js_name = removeSlice)]
    pub fn remove_slice(&mut self, slice_id: u32) -> Result<(), String> {
        let cmd = RemoveSlice::new(SliceId::new(slice_id));
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to remove slice: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(())
    }

    /// Upsert a per-frame [`SliceKey`] on the named slice. If the
    /// slice already carries a key for `frame`, the existing key is
    /// replaced; otherwise the new key is inserted at the sorted
    /// position required by the `Slice::keys` ascending-frame
    /// invariant. Routes through the [`SetSliceKey`] command so the
    /// operation joins the undo / redo bus.
    ///
    /// The `center_*` quartet is `Some` on a 9-patch slice and must
    /// be all-set-or-all-unset; passing a partial set surfaces as an
    /// error rather than silently dropping fields. The `pivot_*` pair
    /// works the same way.
    ///
    /// Errors when `slice_id` is unknown, the bounds rect is empty,
    /// the center / pivot quartet is partial, or the command bus
    /// rejects the write.
    // The argument list mirrors the flat JS signature wasm-bindgen exposes
    // (spec §17.5); an args struct would not cross the boundary as cleanly.
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = setSliceKey)]
    pub fn set_slice_key(
        &mut self,
        slice_id: u32,
        frame: u32,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        center_x: Option<i32>,
        center_y: Option<i32>,
        center_width: Option<u32>,
        center_height: Option<u32>,
        pivot_x: Option<i32>,
        pivot_y: Option<i32>,
    ) -> Result<(), String> {
        let center = match (center_x, center_y, center_width, center_height) {
            (None, None, None, None) => None,
            (Some(cx), Some(cy), Some(cw), Some(ch)) => Some(Rect::new(cx, cy, cw, ch)),
            _ => {
                return Err(concat!(
                    "9-patch center requires all four of ",
                    "(center_x, center_y, center_width, center_height)"
                )
                .to_string());
            }
        };
        let pivot = match (pivot_x, pivot_y) {
            (None, None) => None,
            (Some(px), Some(py)) => Some((px, py)),
            _ => return Err("pivot requires both (pivot_x, pivot_y)".to_string()),
        };
        let key = SliceKey {
            frame: FrameIndex::new(frame),
            bounds: Rect::new(x, y, width, height),
            center,
            pivot,
        };
        let cmd = SetSliceKey::new(SliceId::new(slice_id), key);
        self.bus
            .execute(cmd.into(), &mut self.sprite, &mut self.cels)
            .map_err(|e| format!("failed to set slice key: {e}"))?;
        self.events.push(Event::dirty_canvas());
        Ok(())
    }
}

/// Axis-aligned bounding box of two sprite-space points (a line segment
/// or rectangle defined by opposite corners). Returns
/// `(x, y, width, height)` with `width >= 1` and `height >= 1`.
///
/// For endpoint pairs whose span exceeds `u32::MAX` (e.g. `i32::MIN` to
/// `i32::MAX`), the width / height are saturated to `u32::MAX` so the
/// emitted event still satisfies the documented `>= 1` invariant.
fn endpoint_bbox(x0: i32, y0: i32, x1: i32, y1: i32) -> (i32, i32, u32, u32) {
    let min_x = x0.min(x1);
    let min_y = y0.min(y1);
    let max_x = x0.max(x1);
    let max_y = y0.max(y1);
    let w = u32::try_from(i64::from(max_x) - i64::from(min_x) + 1).unwrap_or(u32::MAX);
    let h = u32::try_from(i64::from(max_y) - i64::from(min_y) + 1).unwrap_or(u32::MAX);
    (min_x, min_y, w, h)
}

/// A single composited frame returned to JS.
///
/// `pixels` is `width * height * 4` non-premultiplied RGBA8 bytes in
/// row-major order. Today the `pixels` getter copies the buffer into a
/// fresh `Uint8Array`; spec §9.3 calls for a zero-copy
/// `Uint8ClampedArray` view of WASM memory, which lands once the
/// `js-sys` integration is wired up (M6 follow-up).
/// Ids of the built-in palettes, in menu order (see
/// [`Document::set_palette_preset`]).
#[wasm_bindgen(js_name = palettePresetNames)]
pub fn palette_preset_names() -> Vec<String> {
    PalettePreset::ALL
        .iter()
        .map(|p| p.name().to_owned())
        .collect()
}

#[wasm_bindgen]
pub struct ComposeFrame {
    width: u32,
    height: u32,
    dirty_x: i32,
    dirty_y: i32,
    pixels: Vec<u8>,
}

#[wasm_bindgen]
impl ComposeFrame {
    /// Output buffer width in pixels (`dirty_rect.width * zoom`,
    /// collapsing to `viewport.width * zoom` for full-frame composes).
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Output buffer height in pixels (`dirty_rect.height * zoom`).
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Sprite-coord X origin of the returned sub-rect. `0` for the
    /// full-frame `compose()` path; matches the
    /// `intersect(viewport, dirty_hint).x` from the core
    /// [`ComposeResult::dirty_rect`] for `composeDirty()` — i.e.
    /// clamped to the viewport when the hint extends past the canvas.
    #[wasm_bindgen(getter, js_name = dirtyX)]
    pub fn dirty_x(&self) -> i32 {
        self.dirty_x
    }

    /// Sprite-coord Y origin of the returned sub-rect. See [`Self::dirty_x`]
    /// for the clamp semantics.
    #[wasm_bindgen(getter, js_name = dirtyY)]
    pub fn dirty_y(&self) -> i32 {
        self.dirty_y
    }

    /// Fresh `Uint8Array` copy of the RGBA8 pixel buffer.
    #[wasm_bindgen(getter)]
    pub fn pixels(&self) -> Box<[u8]> {
        self.pixels.clone().into_boxed_slice()
    }
}

/// An exported texture atlas: the PNG bytes plus the manifest that says
/// where each frame landed.
///
/// Compound results cross the boundary as an owned handle with getters
/// (same shape as [`ComposeFrame`]) rather than a plain JS object, so the
/// bytes stay in WASM memory until JS asks for them.
#[wasm_bindgen]
pub struct AtlasExport {
    png: Vec<u8>,
    manifest: String,
    data: String,
}

#[wasm_bindgen]
impl AtlasExport {
    /// Fresh `Uint8Array` copy of the encoded PNG bytes.
    #[wasm_bindgen(getter)]
    pub fn png(&self) -> Box<[u8]> {
        self.png.clone().into_boxed_slice()
    }

    /// The atlas manifest as a JSON string: atlas / cell dimensions, the
    /// grid shape, and one `{frame, x, y, w, h, tag}` entry per exported
    /// frame. Callers `JSON.parse` this.
    #[wasm_bindgen(getter)]
    pub fn manifest(&self) -> String {
        self.manifest.clone()
    }

    /// The sheet in Aseprite's `--data` JSON layout (spec §7.3): the
    /// sidecar file engines that read Aseprite sheets expect.
    #[wasm_bindgen(getter)]
    pub fn data(&self) -> String {
        self.data.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_bootstraps_one_layer_one_frame() {
        let doc = Document::new(64, 48).expect("non-zero dims build");
        assert_eq!(doc.width(), 64);
        assert_eq!(doc.height(), 48);
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.frame_count(), 1);
    }

    #[test]
    fn new_rejects_zero_width() {
        assert!(Document::new(0, 16).is_err());
    }

    #[test]
    fn new_rejects_zero_height() {
        assert!(Document::new(16, 0).is_err());
    }

    #[test]
    fn save_then_open_roundtrips_a_fresh_document() {
        let doc = Document::new(8, 8).expect("dims");
        let bytes = doc.save_aseprite().expect("save ok");
        let reopened = Document::open_aseprite(&bytes).expect("open ok");
        assert_eq!(reopened.width(), 8);
        assert_eq!(reopened.height(), 8);
        assert_eq!(reopened.layer_count(), 1);
        assert_eq!(reopened.frame_count(), 1);
    }

    // ---- Palette read surface ----

    /// A fresh document starts with DB32 (spec §3.7).
    #[test]
    fn fresh_document_seeds_the_db32_palette() {
        let doc = Document::new(8, 8).expect("dims");
        assert_eq!(doc.palette_count(), 32);
        assert_eq!(doc.palette_color(0).unwrap(), 0x0000_00ff);
        assert_eq!(doc.palette_color(21).unwrap(), 0xffff_ffff);
        assert!(doc.palette_color(32).is_err());
        assert!(doc.palette_name(32).is_err());
    }

    #[test]
    fn palette_edits_route_through_undo() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_palette_color(0, 0x1122_33ff).expect("set");
        doc.set_palette_color(0, 0x4455_66ff).expect("set");
        doc.end_stroke();
        assert_eq!(doc.palette_color(0).unwrap(), 0x4455_66ff);
        assert!(doc.undo());
        assert_eq!(doc.palette_color(0).unwrap(), 0x0000_00ff, "merged drag");
        let i = doc.add_palette_entry(0xff00_00ff).expect("add");
        assert_eq!(i, 32);
        doc.move_palette_entry(32, 0).expect("move");
        assert_eq!(doc.palette_color(0).unwrap(), 0xff00_00ff);
        doc.remove_palette_entry(0).expect("remove");
        assert_eq!(doc.palette_count(), 32);
        assert!(doc.undo());
        assert!(doc.undo());
        assert_eq!(doc.palette_color(32).unwrap(), 0xff00_00ff);
    }

    #[test]
    fn palette_getters_read_colors_and_names() {
        use pincel_core::{Palette, PaletteEntry};
        let mut doc = Document::new(8, 8).expect("dims");
        doc.sprite.palette = Palette::from_entries(vec![
            PaletteEntry::with_name(Rgba::new(0x12, 0x34, 0x56, 0x78), "shadow"),
            PaletteEntry::new(Rgba::new(0xff, 0xff, 0xff, 0xff)),
        ]);
        assert_eq!(doc.palette_count(), 2);
        assert_eq!(doc.palette_color(0).unwrap(), 0x1234_5678);
        assert_eq!(doc.palette_color(1).unwrap(), 0xffff_ffff);
        assert_eq!(doc.palette_name(0).unwrap(), "shadow");
        // An unnamed entry reads back as an empty string, distinct from
        // the out-of-range error.
        assert_eq!(doc.palette_name(1).unwrap(), "");
    }

    #[test]
    fn palette_getters_error_out_of_range() {
        use pincel_core::{Palette, PaletteEntry};
        let mut doc = Document::new(8, 8).expect("dims");
        doc.sprite.palette = Palette::from_entries(vec![PaletteEntry::new(Rgba::new(1, 2, 3, 4))]);
        assert!(doc.palette_color(1).is_err());
        assert!(doc.palette_name(1).is_err());
    }

    #[test]
    fn layer_id_at_out_of_range_index_returns_err() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.add_layer("Layer 2").expect("add");
        assert!(doc.layer_id_at(doc.layer_count() - 1).is_ok());
        assert!(doc.layer_id_at(doc.layer_count()).is_err());
        assert!(doc.layer_id_at(u32::MAX).is_err());
    }

    // ---- Layer / frame creation ----

    #[test]
    fn add_layer_appends_and_returns_monotonic_id() {
        let mut doc = Document::new(8, 8).expect("dims");
        // Document::new seeds layer id 0.
        assert_eq!(doc.layer_count(), 1);
        let id = doc.add_layer("Layer 2").expect("add");
        assert_eq!(id, 1);
        assert_eq!(doc.layer_count(), 2);
        // Added on top (highest z-index = last in the Vec).
        assert_eq!(doc.layer_id_at(1).unwrap(), 1);
        assert_eq!(doc.layer_name(1), "Layer 2");
    }

    #[test]
    fn add_layer_is_undoable() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.add_layer("extra").expect("add");
        assert_eq!(doc.layer_count(), 2);
        assert!(doc.undo());
        assert_eq!(doc.layer_count(), 1);
        assert!(doc.redo().expect("redo"));
        assert_eq!(doc.layer_count(), 2);
    }

    #[test]
    fn remove_layer_drops_it_clears_active_and_undoes() {
        let mut doc = Document::new(8, 8).expect("dims");
        let id = doc.add_layer("extra").expect("add");
        doc.set_active_layer(id);
        assert_eq!(doc.layer_count(), 2);
        doc.remove_layer(id).expect("remove");
        assert_eq!(doc.layer_count(), 1);
        // Active target fell back to the surviving image layer (id 0).
        assert_eq!(doc.paint_target_layer_id(), 0);
        // Undo restores the removed layer.
        assert!(doc.undo());
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.layer_name(id), "extra");
    }

    #[test]
    fn remove_layer_rejects_unknown_id() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert!(doc.remove_layer(999).is_err());
    }

    #[test]
    fn add_frame_appends_and_is_undoable() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert_eq!(doc.frame_count(), 1);
        let idx = doc.add_frame(120).expect("add");
        assert_eq!(idx, 1);
        assert_eq!(doc.frame_count(), 2);
        assert!(doc.undo());
        assert_eq!(doc.frame_count(), 1);
    }

    #[test]
    fn paint_auto_creates_cel_on_a_fresh_layer() {
        // A newly added layer has no cel; painting must auto-create one
        // rather than fail with MissingCel.
        let mut doc = Document::new(4, 4).expect("dims");
        let id = doc.add_layer("top").expect("add");
        doc.set_active_layer(id);
        let red = Rgba::new(255, 0, 0, 255).to_u32();
        doc.apply_tool("pencil", 1, 1, red).expect("paint ok");
        // Composited pick reflects the painted pixel on the new layer.
        assert_eq!(doc.pick_color(0, 1, 1).unwrap(), red);
    }

    #[test]
    fn paint_auto_creates_cel_on_a_fresh_frame() {
        let mut doc = Document::new(4, 4).expect("dims");
        let idx = doc.add_frame(100).expect("add");
        doc.set_current_frame(idx).expect("switch");
        let blue = Rgba::new(0, 0, 255, 255).to_u32();
        doc.apply_tool("pencil", 2, 2, blue).expect("paint ok");
        assert_eq!(doc.pick_color(idx, 2, 2).unwrap(), blue);
        // Frame 0 stays clear at that pixel.
        assert_eq!(doc.pick_color(0, 2, 2).unwrap(), 0);
    }

    #[test]
    fn delete_selection_clears_pixels_and_undoes() {
        let mut doc = Document::new(4, 4).expect("dims");
        let red = Rgba::new(255, 0, 0, 255).to_u32();
        doc.apply_tool("pencil", 1, 1, red).expect("paint");
        assert_eq!(doc.pick_color(0, 1, 1).unwrap(), red);
        doc.set_selection(1, 1, 1, 1);
        assert!(doc.delete_selection().expect("delete ran"));
        assert_eq!(doc.pick_color(0, 1, 1).unwrap(), 0, "pixel cleared");
        assert!(doc.undo());
        assert_eq!(doc.pick_color(0, 1, 1).unwrap(), red, "undo restores");
    }

    #[test]
    fn delete_selection_keeps_the_selection_and_adds_one_undo_entry() {
        let mut doc = Document::new(4, 4).expect("dims");
        let red = Rgba::new(255, 0, 0, 255).to_u32();
        doc.apply_tool("pencil", 2, 2, red).expect("paint");
        doc.end_stroke();
        doc.set_selection(1, 1, 2, 3);
        let depth = doc.undo_depth();
        assert!(doc.delete_selection().expect("delete ran"));
        assert_eq!(doc.undo_depth(), depth + 1);
        assert!(doc.has_selection(), "the selection stays");
        assert_eq!(
            (
                doc.selection_x(),
                doc.selection_y(),
                doc.selection_width(),
                doc.selection_height()
            ),
            (1, 1, 2, 3)
        );
    }

    #[test]
    fn delete_selection_without_selection_returns_false() {
        let mut doc = Document::new(4, 4).expect("dims");
        assert!(!doc.delete_selection().expect("no-op ok"));
    }

    #[test]
    fn open_aseprite_rejects_garbage_bytes() {
        let result = Document::open_aseprite(&[0, 1, 2, 3]);
        let err = match result {
            Err(e) => e,
            Ok(_) => panic!("garbage bytes should not parse as a valid Aseprite file"),
        };
        assert!(
            err.starts_with("failed to open Aseprite: aseprite parse failed"),
            "expected a parse error, got {err:?}"
        );
    }

    #[test]
    fn compose_fresh_document_yields_transparent_canvas() {
        let doc = Document::new(4, 3).expect("dims");
        let frame = doc.compose(0, 1).expect("compose ok");
        assert_eq!(frame.width(), 4);
        assert_eq!(frame.height(), 3);
        let pixels = frame.pixels();
        assert_eq!(pixels.len(), 4 * 3 * 4);
        assert!(pixels.iter().all(|&b| b == 0));
    }

    #[test]
    fn compose_honors_integer_zoom() {
        let doc = Document::new(2, 2).expect("dims");
        let frame = doc.compose(0, 4).expect("compose ok");
        assert_eq!(frame.width(), 8);
        assert_eq!(frame.height(), 8);
        assert_eq!(frame.pixels().len(), 8 * 8 * 4);
    }

    #[test]
    fn compose_rejects_unknown_frame() {
        let doc = Document::new(2, 2).expect("dims");
        assert!(doc.compose(7, 1).is_err());
    }

    #[test]
    fn compose_rejects_zoom_zero() {
        let doc = Document::new(2, 2).expect("dims");
        assert!(doc.compose(0, 0).is_err());
    }

    #[test]
    fn compose_rejects_zoom_above_max() {
        let doc = Document::new(2, 2).expect("dims");
        assert!(doc.compose(0, 65).is_err());
    }

    #[test]
    fn compose_dirty_returns_sub_rect_at_sprite_coords() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_tool("pencil", 3, 5, 0x12345678)
            .expect("pencil ok");
        // Ask compose to cover only a 2×2 sub-rect at (2, 4) — should
        // include the painted pixel at (3, 5).
        let frame = doc
            .compose_dirty(0, 1, 2, 4, 2, 2)
            .expect("compose_dirty ok");
        assert_eq!((frame.width(), frame.height()), (2, 2));
        assert_eq!((frame.dirty_x(), frame.dirty_y()), (2, 4));
        let pixels = frame.pixels();
        assert_eq!(pixels.len(), 2 * 2 * 4);
        // (3, 5) is sub-rect local (1, 1).
        assert_eq!(pixel_at(&pixels, 2, 1, 1), [0x12, 0x34, 0x56, 0x78]);
    }

    #[test]
    fn compose_dirty_disjoint_from_viewport_returns_empty_frame() {
        let doc = Document::new(4, 4).expect("dims");
        let frame = doc
            .compose_dirty(0, 1, 100, 100, 4, 4)
            .expect("compose_dirty ok");
        assert_eq!((frame.width(), frame.height()), (0, 0));
        assert_eq!(frame.pixels().len(), 0);
    }

    #[test]
    fn compose_dirty_full_viewport_matches_compose() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 2, 2, 0xff8800ff)
            .expect("pencil ok");
        let full = doc.compose(0, 1).expect("compose ok");
        let hinted = doc
            .compose_dirty(0, 1, 0, 0, 4, 4)
            .expect("compose_dirty ok");
        assert_eq!(
            (full.width(), full.height()),
            (hinted.width(), hinted.height())
        );
        assert_eq!(*full.pixels(), *hinted.pixels());
    }

    fn pixel_at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let off = ((y * width + x) * 4) as usize;
        [
            pixels[off],
            pixels[off + 1],
            pixels[off + 2],
            pixels[off + 3],
        ]
    }

    #[test]
    fn apply_tool_pencil_writes_pixel_into_default_cel() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 1, 2, 0xff0000ff)
            .expect("pencil ok");
        let frame = doc.compose(0, 1).expect("compose ok");
        let pixels = frame.pixels();
        assert_eq!(pixel_at(&pixels, 4, 1, 2), [255, 0, 0, 255]);
        assert_eq!(doc.bus.undo_depth(), 1);
    }

    #[test]
    fn apply_tool_pencil_runs_through_bus_for_undo() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 0, 0, 0x0a141eff)
            .expect("pencil ok");
        doc.end_stroke();
        doc.apply_tool("pencil", 1, 0, 0x28323cff)
            .expect("pencil ok");
        assert_eq!(doc.bus.undo_depth(), 2);
        assert!(doc.bus.undo(&mut doc.sprite, &mut doc.cels));
        let frame = doc.compose(0, 1).expect("compose ok");
        let pixels = frame.pixels();
        assert_eq!(pixel_at(&pixels, 4, 1, 0), [0, 0, 0, 0]);
        assert_eq!(pixel_at(&pixels, 4, 0, 0), [10, 20, 30, 255]);
    }

    /// Two-frame single-layer document, built through the codec since
    /// the wasm surface has no addFrame yet.
    fn two_frame_doc() -> Document {
        let sprite = Sprite::builder(4, 4)
            .add_layer(Layer::image(LayerId::new(0), "bg"))
            .add_frame(Frame::new(100))
            .add_frame(Frame::new(100))
            .build()
            .expect("sprite builds");
        let mut cels = CelMap::new();
        for f in 0..2 {
            cels.insert(Cel::image(
                LayerId::new(0),
                FrameIndex::new(f),
                PixelBuffer::empty(4, 4, ColorMode::Rgba),
            ));
        }
        let mut bytes = Vec::new();
        write_aseprite(&sprite, &cels, &mut bytes).expect("write");
        Document::open_aseprite(&bytes).expect("open")
    }

    #[test]
    fn set_current_frame_routes_painting_to_that_frame() {
        let mut doc = two_frame_doc();
        assert_eq!(doc.frame_count(), 2);
        doc.set_current_frame(1).expect("frame 1 exists");
        assert_eq!(doc.current_frame(), 1);
        doc.apply_tool("pencil", 0, 0, 0xff0000ff).expect("pencil");
        let f1 = doc.compose(1, 1).expect("compose f1");
        assert_eq!(pixel_at(&f1.pixels(), 4, 0, 0), [255, 0, 0, 255]);
        let f0 = doc.compose(0, 1).expect("compose f0");
        assert_eq!(pixel_at(&f0.pixels(), 4, 0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn set_current_frame_rejects_out_of_range() {
        let mut doc = Document::new(4, 4).expect("dims");
        assert!(doc.set_current_frame(1).is_err());
        assert_eq!(doc.current_frame(), 0);
    }

    #[test]
    fn apply_tool_drag_then_end_stroke_is_single_undo_entry() {
        let mut doc = Document::new(4, 4).expect("dims");
        for x in 0..4 {
            doc.apply_tool("pencil", x, 0, 0xffffffff).expect("pencil");
        }
        doc.end_stroke();
        assert_eq!(doc.undo_depth(), 1, "one drag, one entry");
        assert!(doc.undo());
        let frame = doc.compose(0, 1).expect("compose ok");
        assert!(
            frame.pixels().iter().all(|&b| b == 0),
            "whole stroke undone at once"
        );
    }

    #[test]
    fn two_strokes_are_two_undo_entries() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 0, 0, 0xffffffff).expect("pencil");
        doc.apply_tool("pencil", 1, 0, 0xffffffff).expect("pencil");
        doc.end_stroke();
        doc.apply_tool("pencil", 2, 0, 0xffffffff).expect("pencil");
        doc.end_stroke();
        assert_eq!(doc.undo_depth(), 2);
        assert!(doc.undo());
        let frame = doc.compose(0, 1).expect("compose ok");
        let pixels = frame.pixels();
        assert_eq!(pixel_at(&pixels, 4, 2, 0), [0, 0, 0, 0], "stroke 2 undone");
        assert_eq!(
            pixel_at(&pixels, 4, 0, 0),
            [255, 255, 255, 255],
            "stroke 1 intact"
        );
    }

    #[test]
    fn apply_tool_rejects_unknown_tool() {
        let mut doc = Document::new(2, 2).expect("dims");
        let err = doc.apply_tool("paintbrush", 0, 0, 0x000000ff).unwrap_err();
        assert!(err.contains("paintbrush"));
    }

    #[test]
    fn apply_tool_pencil_rejects_out_of_bounds_pixel() {
        let mut doc = Document::new(2, 2).expect("dims");
        assert!(doc.apply_tool("pencil", 10, 10, 0x000000ff).is_err());
    }

    #[test]
    fn apply_tool_eraser_clears_a_previously_painted_pixel() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 2, 1, 0xff0000ff)
            .expect("pencil ok");
        doc.end_stroke();
        doc.apply_tool("eraser", 2, 1, 0x00000000)
            .expect("eraser ok");
        let frame = doc.compose(0, 1).expect("compose ok");
        let pixels = frame.pixels();
        assert_eq!(pixel_at(&pixels, 4, 2, 1), [0, 0, 0, 0]);
        // The eraser gesture is sealed off from the pencil stroke, so it
        // joins the bus as its own entry.
        assert_eq!(doc.bus.undo_depth(), 2);
    }

    #[test]
    fn apply_tool_eraser_ignores_the_color_argument() {
        // The eraser always writes transparent regardless of `color`,
        // so a non-zero color argument must not surface in the cel.
        let mut doc = Document::new(2, 2).expect("dims");
        doc.apply_tool("eraser", 0, 0, 0xff00ffff)
            .expect("eraser ok");
        let frame = doc.compose(0, 1).expect("compose ok");
        assert_eq!(pixel_at(&frame.pixels(), 2, 0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn apply_tool_eraser_emits_dirty_rect() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("eraser", 1, 2, 0x00000000)
            .expect("eraser ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.kind(), "dirty-rect");
        assert_eq!(ev.x(), 1);
        assert_eq!(ev.y(), 2);
        assert_eq!(ev.width(), 1);
        assert_eq!(ev.height(), 1);
    }

    #[test]
    fn apply_tool_eraser_rejects_out_of_bounds_pixel() {
        let mut doc = Document::new(2, 2).expect("dims");
        assert!(doc.apply_tool("eraser", 10, 10, 0x00000000).is_err());
    }

    #[test]
    fn pick_color_returns_painted_pixel() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 2, 1, 0x80aaffff)
            .expect("pencil ok");
        let color = doc.pick_color(0, 2, 1).expect("pick ok");
        assert_eq!(color, 0x80aaffff);
    }

    #[test]
    fn pick_color_returns_zero_on_transparent_pixel() {
        let doc = Document::new(4, 4).expect("dims");
        assert_eq!(doc.pick_color(0, 0, 0).expect("pick ok"), 0);
    }

    #[test]
    fn pick_color_outside_canvas_returns_transparent() {
        // Out-of-canvas reads are well-defined per spec §4.1 (cels
        // clipped to the viewport intersection); the eyedropper
        // surfaces that as transparent rather than an error.
        let doc = Document::new(2, 2).expect("dims");
        assert_eq!(doc.pick_color(0, -5, -5).expect("pick ok"), 0);
        assert_eq!(doc.pick_color(0, 99, 99).expect("pick ok"), 0);
    }

    #[test]
    fn pick_color_rejects_unknown_frame() {
        let doc = Document::new(2, 2).expect("dims");
        assert!(doc.pick_color(7, 0, 0).is_err());
    }

    #[test]
    fn pick_color_does_not_disturb_command_bus() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 0, 0, 0x123456ff)
            .expect("pencil ok");
        let depth_before = doc.bus.undo_depth();
        let _ = doc.pick_color(0, 0, 0).expect("pick ok");
        assert_eq!(doc.bus.undo_depth(), depth_before);
    }

    #[test]
    fn apply_tool_pencil_skips_group_layer_to_find_paintable_image() {
        // `CelData` is already brought in by `super::*` from the
        // top-level import.
        let mut doc = Document::new(2, 2).expect("dims");
        doc.sprite
            .layers
            .insert(0, Layer::group(LayerId::new(99), "folder"));
        doc.apply_tool("pencil", 1, 1, 0xff7f00ff)
            .expect("paints into the image layer behind the group");
        // Compose would reject the group layer (M3 image-only), so read
        // the bootstrapped image cel directly to confirm the paint
        // landed on the right layer.
        let cel = doc
            .cels
            .get(DEFAULT_LAYER_ID, FrameIndex::new(0))
            .expect("default cel still present");
        let CelData::Image(buf) = &cel.data else {
            panic!("expected image cel");
        };
        let off = ((buf.width + 1) * 4) as usize;
        assert_eq!(&buf.data[off..off + 4], &[255, 127, 0, 255]);
    }

    #[test]
    fn apply_tool_pencil_errors_when_no_image_layer_exists() {
        let mut doc = Document::new(2, 2).expect("dims");
        doc.sprite.layers.clear();
        doc.sprite
            .layers
            .push(Layer::group(LayerId::new(7), "folder"));
        let err = doc
            .apply_tool("pencil", 0, 0, 0x000000ff)
            .expect_err("group-only doc has nothing to paint");
        assert!(err.contains("no paintable image layer"));
    }

    #[test]
    fn drain_events_is_empty_on_a_fresh_document() {
        let mut doc = Document::new(4, 4).expect("dims");
        assert!(doc.drain_events().is_empty());
    }

    #[test]
    fn apply_tool_pencil_emits_dirty_rect_for_painted_pixel() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 1, 2, 0xff0000ff)
            .expect("pencil ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.kind(), "dirty-rect");
        assert_eq!(ev.layer(), 0);
        assert_eq!(ev.frame(), 0);
        assert_eq!(ev.x(), 1);
        assert_eq!(ev.y(), 2);
        assert_eq!(ev.width(), 1);
        assert_eq!(ev.height(), 1);
        assert!(doc.drain_events().is_empty());
    }

    #[test]
    fn apply_tool_failure_does_not_emit_an_event() {
        let mut doc = Document::new(2, 2).expect("dims");
        assert!(doc.apply_tool("pencil", 10, 10, 0x000000ff).is_err());
        assert!(doc.drain_events().is_empty());
    }

    #[test]
    fn undo_redo_emit_dirty_rect_for_paint_command_and_track_depth() {
        let mut doc = Document::new(4, 3).expect("dims");
        doc.apply_tool("pencil", 0, 0, 0x123456ff)
            .expect("pencil ok");
        // Drain the paint event so the undo / redo events are isolated.
        let _ = doc.drain_events();

        assert_eq!(doc.undo_depth(), 1);
        assert_eq!(doc.redo_depth(), 0);

        assert!(doc.undo());
        assert_eq!(doc.undo_depth(), 0);
        assert_eq!(doc.redo_depth(), 1);
        // M12.3: SetPixel reports a 1×1 Layer rect, so undo / redo emit
        // `dirty-rect` instead of the old blanket `dirty-canvas`.
        let after_undo = doc.drain_events();
        assert_eq!(after_undo.len(), 1);
        assert_eq!(after_undo[0].kind(), "dirty-rect");
        assert_eq!((after_undo[0].x(), after_undo[0].y()), (0, 0));
        assert_eq!(
            (after_undo[0].width(), after_undo[0].height()),
            (1, 1),
            "SetPixel dirty rect is 1×1 at the target pixel",
        );

        assert!(doc.redo().expect("redo ok"));
        assert_eq!(doc.undo_depth(), 1);
        assert_eq!(doc.redo_depth(), 0);
        let after_redo = doc.drain_events();
        assert_eq!(after_redo.len(), 1);
        assert_eq!(after_redo[0].kind(), "dirty-rect");
    }

    #[test]
    fn undo_on_empty_stack_returns_false_and_emits_nothing() {
        let mut doc = Document::new(2, 2).expect("dims");
        assert!(!doc.undo());
        assert!(doc.drain_events().is_empty());
    }

    #[test]
    fn redo_on_empty_stack_returns_false_and_emits_nothing() {
        let mut doc = Document::new(2, 2).expect("dims");
        assert!(!doc.redo().expect("empty redo is ok"));
        assert!(doc.drain_events().is_empty());
    }

    #[test]
    fn apply_line_writes_pixels_along_horizontal_segment() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_line(1, 3, 4, 3, 0xff8800ff).expect("line ok");
        let frame = doc.compose(0, 1).expect("compose ok");
        let pixels = frame.pixels();
        for x in 1..=4 {
            assert_eq!(pixel_at(&pixels, 8, x, 3), [0xff, 0x88, 0x00, 0xff]);
        }
        assert_eq!(pixel_at(&pixels, 8, 0, 3), [0, 0, 0, 0]);
        assert_eq!(pixel_at(&pixels, 8, 5, 3), [0, 0, 0, 0]);
    }

    #[test]
    fn apply_line_joins_the_undo_bus() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_line(0, 0, 7, 7, 0x112233ff).expect("line ok");
        assert_eq!(doc.undo_depth(), 1);
        assert!(doc.bus.undo(&mut doc.sprite, &mut doc.cels));
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for i in 0..8u32 {
            assert_eq!(pixel_at(&pixels, 8, i, i), [0, 0, 0, 0]);
        }
    }

    #[test]
    fn apply_line_emits_bounding_box_dirty_rect() {
        let mut doc = Document::new(16, 16).expect("dims");
        doc.apply_line(2, 5, 7, 9, 0x00ff00ff).expect("line ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.kind(), "dirty-rect");
        assert_eq!(ev.x(), 2);
        assert_eq!(ev.y(), 5);
        assert_eq!(ev.width(), 6);
        assert_eq!(ev.height(), 5);
    }

    #[test]
    fn apply_line_with_reversed_endpoints_has_positive_bbox() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_line(6, 6, 1, 1, 0x000000ff).expect("line ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.x(), 1);
        assert_eq!(ev.y(), 1);
        assert_eq!(ev.width(), 6);
        assert_eq!(ev.height(), 6);
    }

    #[test]
    fn apply_line_errors_when_no_image_layer_exists() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.sprite.layers.clear();
        doc.sprite
            .layers
            .push(Layer::group(LayerId::new(3), "folder"));
        let err = doc
            .apply_line(0, 0, 1, 1, 0x000000ff)
            .expect_err("group-only doc has nothing to paint");
        assert!(err.contains("no paintable image layer"));
    }

    #[test]
    fn apply_line_single_pixel_writes_one_pixel() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_line(2, 1, 2, 1, 0xabcd01ff).expect("line ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        assert_eq!(pixel_at(&pixels, 4, 2, 1), [0xab, 0xcd, 0x01, 0xff]);
    }

    #[test]
    fn endpoint_bbox_is_positive_for_any_endpoint_order() {
        assert_eq!(endpoint_bbox(0, 0, 3, 5), (0, 0, 4, 6));
        assert_eq!(endpoint_bbox(3, 5, 0, 0), (0, 0, 4, 6));
        assert_eq!(endpoint_bbox(2, 2, 2, 2), (2, 2, 1, 1));
        assert_eq!(endpoint_bbox(-3, -2, 1, 2), (-3, -2, 5, 5));
    }

    #[test]
    fn endpoint_bbox_saturates_at_u32_max_for_extreme_endpoints() {
        // Span of `i32::MAX - i32::MIN + 1 == 2^32` overflows `u32`; the
        // saturating cast clamps to `u32::MAX` so the dirty-rect event
        // still satisfies the `width >= 1` / `height >= 1` invariant.
        let (x, y, w, h) = endpoint_bbox(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert_eq!(x, i32::MIN);
        assert_eq!(y, i32::MIN);
        assert_eq!(w, u32::MAX);
        assert_eq!(h, u32::MAX);
    }

    #[test]
    fn apply_rectangle_outline_writes_only_the_border() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_rectangle(1, 1, 4, 4, 0x335577ff, false)
            .expect("rect ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        // Border pixels.
        for x in 1..=4u32 {
            assert_eq!(pixel_at(&pixels, 8, x, 1), [0x33, 0x55, 0x77, 0xff]);
            assert_eq!(pixel_at(&pixels, 8, x, 4), [0x33, 0x55, 0x77, 0xff]);
        }
        for y in 2..=3u32 {
            assert_eq!(pixel_at(&pixels, 8, 1, y), [0x33, 0x55, 0x77, 0xff]);
            assert_eq!(pixel_at(&pixels, 8, 4, y), [0x33, 0x55, 0x77, 0xff]);
        }
        // Interior stays transparent.
        for y in 2..=3u32 {
            for x in 2..=3u32 {
                assert_eq!(pixel_at(&pixels, 8, x, y), [0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn apply_rectangle_fill_writes_every_pixel_in_the_bbox() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_rectangle(1, 1, 3, 3, 0xff0080ff, true)
            .expect("rect ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for y in 1..=3u32 {
            for x in 1..=3u32 {
                assert_eq!(pixel_at(&pixels, 8, x, y), [0xff, 0x00, 0x80, 0xff]);
            }
        }
        assert_eq!(pixel_at(&pixels, 8, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel_at(&pixels, 8, 4, 4), [0, 0, 0, 0]);
    }

    #[test]
    fn apply_rectangle_joins_the_undo_bus() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_rectangle(0, 0, 7, 7, 0x112233ff, true)
            .expect("rect ok");
        assert_eq!(doc.undo_depth(), 1);
        assert!(doc.bus.undo(&mut doc.sprite, &mut doc.cels));
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for y in 0..8u32 {
            for x in 0..8u32 {
                assert_eq!(pixel_at(&pixels, 8, x, y), [0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn apply_rectangle_emits_bounding_box_dirty_rect() {
        let mut doc = Document::new(16, 16).expect("dims");
        doc.apply_rectangle(2, 5, 7, 9, 0x00ff00ff, false)
            .expect("rect ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.kind(), "dirty-rect");
        assert_eq!(ev.x(), 2);
        assert_eq!(ev.y(), 5);
        assert_eq!(ev.width(), 6);
        assert_eq!(ev.height(), 5);
    }

    #[test]
    fn apply_rectangle_reversed_endpoints_have_positive_bbox() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_rectangle(6, 6, 1, 1, 0x000000ff, true)
            .expect("rect ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.x(), 1);
        assert_eq!(ev.y(), 1);
        assert_eq!(ev.width(), 6);
        assert_eq!(ev.height(), 6);
    }

    #[test]
    fn apply_rectangle_errors_when_no_image_layer_exists() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.sprite.layers.clear();
        doc.sprite
            .layers
            .push(Layer::group(LayerId::new(3), "folder"));
        let err = doc
            .apply_rectangle(0, 0, 1, 1, 0x000000ff, false)
            .expect_err("group-only doc has nothing to paint");
        assert!(err.contains("no paintable image layer"));
    }

    #[test]
    fn apply_rectangle_single_pixel_writes_one_pixel_when_outline() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_rectangle(2, 1, 2, 1, 0xabcd01ff, false)
            .expect("rect ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        assert_eq!(pixel_at(&pixels, 4, 2, 1), [0xab, 0xcd, 0x01, 0xff]);
    }

    #[test]
    fn apply_ellipse_outline_writes_pixels_on_the_rim() {
        let mut doc = Document::new(11, 11).expect("dims");
        doc.apply_ellipse(0, 0, 10, 10, 0x335577ff, false)
            .expect("ellipse ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        // The 11×11 bbox inscribes a circle whose rim hits the four
        // axis-aligned extremes exactly.
        assert_eq!(pixel_at(&pixels, 11, 5, 0), [0x33, 0x55, 0x77, 0xff]);
        assert_eq!(pixel_at(&pixels, 11, 5, 10), [0x33, 0x55, 0x77, 0xff]);
        assert_eq!(pixel_at(&pixels, 11, 0, 5), [0x33, 0x55, 0x77, 0xff]);
        assert_eq!(pixel_at(&pixels, 11, 10, 5), [0x33, 0x55, 0x77, 0xff]);
        // Center is interior, not on the rim.
        assert_eq!(pixel_at(&pixels, 11, 5, 5), [0, 0, 0, 0]);
        // Bbox corners lie outside an inscribed circle.
        assert_eq!(pixel_at(&pixels, 11, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel_at(&pixels, 11, 10, 10), [0, 0, 0, 0]);
    }

    #[test]
    fn apply_ellipse_fill_writes_the_center_and_the_rim() {
        let mut doc = Document::new(11, 11).expect("dims");
        doc.apply_ellipse(0, 0, 10, 10, 0xff0080ff, true)
            .expect("ellipse ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        // Center and axis extremes are filled.
        assert_eq!(pixel_at(&pixels, 11, 5, 5), [0xff, 0x00, 0x80, 0xff]);
        assert_eq!(pixel_at(&pixels, 11, 5, 0), [0xff, 0x00, 0x80, 0xff]);
        assert_eq!(pixel_at(&pixels, 11, 0, 5), [0xff, 0x00, 0x80, 0xff]);
        // Bbox corners stay transparent — they sit outside the circle.
        assert_eq!(pixel_at(&pixels, 11, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel_at(&pixels, 11, 10, 10), [0, 0, 0, 0]);
    }

    #[test]
    fn apply_ellipse_joins_the_undo_bus() {
        let mut doc = Document::new(11, 11).expect("dims");
        doc.apply_ellipse(0, 0, 10, 10, 0x112233ff, true)
            .expect("ellipse ok");
        assert_eq!(doc.undo_depth(), 1);
        assert!(doc.bus.undo(&mut doc.sprite, &mut doc.cels));
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for y in 0..11u32 {
            for x in 0..11u32 {
                assert_eq!(pixel_at(&pixels, 11, x, y), [0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn apply_ellipse_emits_bounding_box_dirty_rect() {
        let mut doc = Document::new(16, 16).expect("dims");
        doc.apply_ellipse(2, 5, 7, 9, 0x00ff00ff, false)
            .expect("ellipse ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.kind(), "dirty-rect");
        assert_eq!(ev.x(), 2);
        assert_eq!(ev.y(), 5);
        assert_eq!(ev.width(), 6);
        assert_eq!(ev.height(), 5);
    }

    #[test]
    fn apply_ellipse_reversed_endpoints_have_positive_bbox() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_ellipse(6, 6, 1, 1, 0x000000ff, true)
            .expect("ellipse ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        let ev = events[0];
        assert_eq!(ev.x(), 1);
        assert_eq!(ev.y(), 1);
        assert_eq!(ev.width(), 6);
        assert_eq!(ev.height(), 6);
    }

    #[test]
    fn apply_ellipse_errors_when_no_image_layer_exists() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.sprite.layers.clear();
        doc.sprite
            .layers
            .push(Layer::group(LayerId::new(3), "folder"));
        let err = doc
            .apply_ellipse(0, 0, 1, 1, 0x000000ff, false)
            .expect_err("group-only doc has nothing to paint");
        assert!(err.contains("no paintable image layer"));
    }

    #[test]
    fn apply_ellipse_single_pixel_writes_one_pixel() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_ellipse(2, 1, 2, 1, 0xabcd01ff, false)
            .expect("ellipse ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        assert_eq!(pixel_at(&pixels, 4, 2, 1), [0xab, 0xcd, 0x01, 0xff]);
    }

    #[test]
    fn apply_bucket_fills_a_blank_canvas() {
        let mut doc = Document::new(4, 3).expect("dims");
        doc.apply_bucket(0, 0, 0x336699ff).expect("bucket ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for y in 0..3u32 {
            for x in 0..4u32 {
                assert_eq!(pixel_at(&pixels, 4, x, y), [0x33, 0x66, 0x99, 0xff]);
            }
        }
        assert_eq!(doc.undo_depth(), 1);
    }

    #[test]
    fn apply_bucket_stops_at_color_boundaries() {
        // Paint a vertical line down column 2 first, then bucket-fill from
        // the left half. The right half (including the line) stays
        // unchanged.
        let mut doc = Document::new(4, 3).expect("dims");
        for y in 0..3i32 {
            doc.apply_tool("pencil", 2, y, 0x0000ffff)
                .expect("pencil ok");
        }
        doc.apply_bucket(0, 0, 0xff0000ff).expect("bucket ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for y in 0..3u32 {
            assert_eq!(pixel_at(&pixels, 4, 0, y), [0xff, 0x00, 0x00, 0xff]);
            assert_eq!(pixel_at(&pixels, 4, 1, y), [0xff, 0x00, 0x00, 0xff]);
            assert_eq!(pixel_at(&pixels, 4, 2, y), [0x00, 0x00, 0xff, 0xff]);
            assert_eq!(pixel_at(&pixels, 4, 3, y), [0, 0, 0, 0]);
        }
    }

    #[test]
    fn apply_bucket_emits_dirty_rect_event() {
        let mut doc = Document::new(4, 3).expect("dims");
        // Filling the all-transparent canvas from (0,0) hits every
        // pixel, so the dirty rect covers the full canvas.
        doc.apply_bucket(0, 0, 0x336699ff).expect("bucket ok");
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind(), "dirty-rect");
        assert_eq!((events[0].x(), events[0].y()), (0, 0));
        assert_eq!((events[0].width(), events[0].height()), (4, 3));
    }

    #[test]
    fn apply_bucket_joins_the_undo_bus() {
        let mut doc = Document::new(4, 3).expect("dims");
        doc.apply_bucket(0, 0, 0x336699ff).expect("bucket ok");
        assert_eq!(doc.undo_depth(), 1);
        assert!(doc.bus.undo(&mut doc.sprite, &mut doc.cels));
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for y in 0..3u32 {
            for x in 0..4u32 {
                assert_eq!(pixel_at(&pixels, 4, x, y), [0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn apply_bucket_errors_when_no_image_layer_exists() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.sprite.layers.clear();
        doc.sprite
            .layers
            .push(Layer::group(LayerId::new(3), "folder"));
        let err = doc
            .apply_bucket(0, 0, 0x000000ff)
            .expect_err("group-only doc has nothing to paint");
        assert!(err.contains("no paintable image layer"));
    }

    #[test]
    fn apply_bucket_outside_canvas_is_a_noop_without_undo_step() {
        // Out-of-canvas seeds do not raise (matching pickColor's natural
        // semantics) — the underlying FillRegion treats them as no-op,
        // and a fill that writes no pixel adds no undo step.
        let mut doc = Document::new(2, 2).expect("dims");
        doc.apply_bucket(10, 10, 0xff0000ff).expect("bucket ok");
        assert_eq!(doc.undo_depth(), 0);
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        for y in 0..2u32 {
            for x in 0..2u32 {
                assert_eq!(pixel_at(&pixels, 2, x, y), [0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn fresh_document_has_no_selection() {
        let doc = Document::new(8, 8).expect("dims");
        assert!(!doc.has_selection());
        assert_eq!(doc.selection_x(), 0);
        assert_eq!(doc.selection_y(), 0);
        assert_eq!(doc.selection_width(), 0);
        assert_eq!(doc.selection_height(), 0);
    }

    #[test]
    fn set_selection_stores_and_exposes_the_rect() {
        let mut doc = Document::new(16, 16).expect("dims");
        doc.set_selection(3, 4, 5, 6);
        assert!(doc.has_selection());
        assert_eq!(doc.selection_x(), 3);
        assert_eq!(doc.selection_y(), 4);
        assert_eq!(doc.selection_width(), 5);
        assert_eq!(doc.selection_height(), 6);
    }

    #[test]
    fn set_selection_emits_selection_changed_with_new_bounds() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_selection(1, 2, 3, 4);
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind(), "selection-changed");
        assert_eq!(events[0].x(), 1);
        assert_eq!(events[0].y(), 2);
        assert_eq!(events[0].width(), 3);
        assert_eq!(events[0].height(), 4);
    }

    #[test]
    fn set_selection_with_empty_rect_clears_and_emits_zeros() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_selection(2, 2, 5, 5);
        let _ = doc.drain_events();
        doc.set_selection(2, 2, 0, 5);
        assert!(!doc.has_selection());
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind(), "selection-changed");
        assert_eq!(events[0].x(), 0);
        assert_eq!(events[0].y(), 0);
        assert_eq!(events[0].width(), 0);
        assert_eq!(events[0].height(), 0);
    }

    #[test]
    fn clear_selection_drops_the_rect_and_emits_zeros() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_selection(0, 0, 4, 4);
        let _ = doc.drain_events();
        doc.clear_selection();
        assert!(!doc.has_selection());
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind(), "selection-changed");
        assert_eq!(events[0].width(), 0);
        assert_eq!(events[0].height(), 0);
    }

    #[test]
    fn clear_selection_emits_event_even_when_no_prior_selection() {
        // Matches the apply_bucket-style "every write emits" contract;
        // the UI's RAF loop coalesces duplicates.
        let mut doc = Document::new(4, 4).expect("dims");
        doc.clear_selection();
        let events = doc.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind(), "selection-changed");
    }

    #[test]
    fn selection_is_not_undoable_in_the_m7_8_slice() {
        // Selection state is intentionally outside the undo stack — see
        // Sprite::selection docs. A paint between two
        // selection changes confirms undo only rewinds the paint.
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_selection(1, 1, 4, 4);
        doc.apply_tool("pencil", 0, 0, 0xff0000ff)
            .expect("pencil ok");
        let _ = doc.drain_events();
        assert!(doc.undo());
        assert!(doc.has_selection(), "undo should not affect selection");
        assert_eq!(doc.selection_width(), 4);
    }

    #[test]
    fn set_selection_off_canvas_round_trips_through_getters() {
        // Mirrors the pincel-core behavior: the model does not clip
        // selections to the canvas; the UI / future commands do.
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_selection(-3, -2, 100, 100);
        assert!(doc.has_selection());
        assert_eq!(doc.selection_x(), -3);
        assert_eq!(doc.selection_y(), -2);
        assert_eq!(doc.selection_width(), 100);
        assert_eq!(doc.selection_height(), 100);
    }

    #[test]
    fn apply_move_selection_translates_pixels_and_selection() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_tool("pencil", 1, 1, 0xff0000ff)
            .expect("pencil ok");
        doc.set_selection(1, 1, 1, 1);
        let _ = doc.drain_events();
        doc.apply_move_selection(3, 2).expect("move ok");
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        assert_eq!(pixel_at(&pixels, 8, 1, 1), [0, 0, 0, 0]);
        assert_eq!(pixel_at(&pixels, 8, 4, 3), [0xff, 0, 0, 0xff]);
        assert_eq!(doc.selection_x(), 4);
        assert_eq!(doc.selection_y(), 3);
    }

    #[test]
    fn apply_move_selection_emits_dirty_rect_and_selection_events() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_selection(2, 2, 2, 2);
        let _ = doc.drain_events();
        doc.apply_move_selection(1, 0).expect("move ok");
        let events = doc.drain_events();
        let kinds: Vec<String> = events.iter().map(|e| e.kind()).collect();
        // selection (2,2,2,2) translated by (1,0) → bbox = (2,2,3,2).
        assert!(kinds.iter().any(|k| k == "dirty-rect"));
        assert!(kinds.iter().any(|k| k == "selection-changed"));
        let dirty = events.iter().find(|e| e.kind() == "dirty-rect").unwrap();
        assert_eq!(
            (dirty.x(), dirty.y(), dirty.width(), dirty.height()),
            (2, 2, 3, 2)
        );
    }

    #[test]
    fn apply_move_selection_without_selection_errors() {
        let mut doc = Document::new(8, 8).expect("dims");
        let err = doc
            .apply_move_selection(1, 1)
            .expect_err("no selection should error");
        assert!(err.contains("no active selection"));
    }

    #[test]
    fn apply_move_selection_joins_the_undo_bus() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_tool("pencil", 1, 1, 0xff0000ff)
            .expect("pencil ok");
        doc.set_selection(1, 1, 1, 1);
        doc.apply_move_selection(2, 0).expect("move ok");
        assert_eq!(doc.undo_depth(), 2);
        assert!(doc.bus.undo(&mut doc.sprite, &mut doc.cels));
        // Selection rect is restored (selection IS undoable through this
        // command — the command stores prior_selection in its state).
        assert_eq!(doc.selection_x(), 1);
        assert_eq!(doc.selection_y(), 1);
        let pixels = doc.compose(0, 1).expect("compose ok").pixels();
        assert_eq!(pixel_at(&pixels, 8, 1, 1), [0xff, 0, 0, 0xff]);
        assert_eq!(pixel_at(&pixels, 8, 3, 1), [0, 0, 0, 0]);
    }

    #[test]
    fn apply_move_selection_zero_delta_still_joins_bus() {
        // A (0, 0) drag is a valid commit — it still pushes a command
        // onto the bus and emits a selection-changed event so the UI
        // path is uniform with non-zero deltas.
        let mut doc = Document::new(8, 8).expect("dims");
        doc.set_selection(2, 2, 1, 1);
        let _ = doc.drain_events();
        doc.apply_move_selection(0, 0).expect("move ok");
        assert_eq!(doc.undo_depth(), 1);
        assert_eq!(doc.selection_x(), 2);
        assert_eq!(doc.selection_y(), 2);
    }

    #[test]
    fn apply_move_selection_errors_when_no_image_layer_exists() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.set_selection(0, 0, 2, 2);
        doc.sprite.layers.clear();
        doc.sprite
            .layers
            .push(Layer::group(LayerId::new(3), "folder"));
        let err = doc
            .apply_move_selection(1, 0)
            .expect_err("group-only doc has nothing to paint");
        assert!(err.contains("no paintable image layer"));
    }

    // ---- M8.6: tilemap surface tests ----------------------------------

    fn doc_with_tilemap_layer() -> (Document, LayerId, FrameIndex) {
        // 8x8 canvas with a 2x2 tilemap layer (layer id 1) bound to a
        // freshly-added tileset. The tile size matches the M8.5 round-
        // trip fixtures so dirty rects line up at (0,0) - (2,2).
        let mut doc = Document::new(8, 8).expect("dims");
        let ts_id = doc.add_tileset("ts", 2, 2).expect("addTileset");
        let layer_id = LayerId::new(1);
        let layer = Layer::tilemap(layer_id, "tiles", TilesetId::new(ts_id));
        doc.sprite.layers.push(layer);
        let frame = FrameIndex::new(0);
        doc.cels.insert(Cel {
            layer: layer_id,
            frame,
            position: (0, 0),
            opacity: 255,
            data: CelData::Tilemap {
                grid_w: 2,
                grid_h: 2,
                tiles: vec![TileRef::EMPTY; 4],
            },
            user_data: None,
            z_index: 0,
        });
        // Drain the events the bootstrap produced so the per-test
        // assertions can match the per-method emissions exactly.
        let _ = doc.drain_events();
        (doc, layer_id, frame)
    }

    #[test]
    fn add_tileset_returns_zero_for_first_tileset_and_increments() {
        let mut doc = Document::new(4, 4).expect("dims");
        assert_eq!(doc.tileset_count(), 0);
        let first = doc.add_tileset("a", 8, 8).expect("addTileset a");
        assert_eq!(first, 0);
        let second = doc.add_tileset("b", 16, 16).expect("addTileset b");
        assert_eq!(second, 1);
        assert_eq!(doc.tileset_count(), 2);
    }

    #[test]
    fn add_tileset_stores_transparent_tile_zero() {
        // tilemaps.md AC-01: a tileset created in the UI holds one empty
        // tile, id 0, fully transparent and of the tileset's tile size.
        let mut doc = Document::new(4, 4).expect("dims");
        let id = doc.add_tileset("ground", 3, 2).expect("addTileset");
        assert_eq!(doc.tileset_tile_count(id), 1);
        let bytes = doc.tile_pixels(id, 0).expect("tile 0 is stored");
        assert_eq!(bytes.len(), 3 * 2 * 4);
        assert!(bytes.iter().all(|b| *b == 0), "tile 0 is transparent");
    }

    #[test]
    fn add_tileset_rejects_zero_tile_size() {
        let mut doc = Document::new(4, 4).expect("dims");
        let err = doc.add_tileset("zero", 0, 8).unwrap_err();
        assert!(err.contains("tile size"));
    }

    #[test]
    fn add_tileset_joins_undo_bus() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.add_tileset("x", 8, 8).expect("addTileset");
        assert!(doc.undo_depth() >= 1);
        assert!(doc.undo());
        assert_eq!(doc.tileset_count(), 0);
    }

    #[test]
    fn add_tileset_rejects_exhausted_id_space() {
        // Inject a tileset with id `u32::MAX` directly so the next
        // `add_tileset` call has nowhere to go. The detection runs
        // before the command bus executes, so the call surfaces a
        // clearer error than a generic duplicate-id collision.
        let mut doc = Document::new(4, 4).expect("dims");
        doc.sprite
            .tilesets
            .push(Tileset::new(TilesetId::new(u32::MAX), "max", (1, 1)));
        let err = doc.add_tileset("overflow", 1, 1).unwrap_err();
        assert!(
            err.contains("id space exhausted"),
            "expected exhaustion error, got: {err}"
        );
    }

    #[test]
    fn tileset_getters_round_trip_dimensions_and_name() {
        let mut doc = Document::new(4, 4).expect("dims");
        let id = doc.add_tileset("ground", 16, 16).expect("addTileset");
        assert_eq!(doc.tileset_count(), 1);
        assert_eq!(doc.tileset_id_at(0).unwrap(), id);
        assert_eq!(doc.tileset_name(id), "ground");
        assert_eq!(doc.tileset_tile_width(id), 16);
        assert_eq!(doc.tileset_tile_height(id), 16);
        // The stored empty tile 0.
        assert_eq!(doc.tileset_tile_count(id), 1);
    }

    #[test]
    fn tileset_getters_return_defaults_for_unknown_id() {
        let doc = Document::new(4, 4).expect("dims");
        assert_eq!(doc.tileset_tile_width(99), 0);
        assert_eq!(doc.tileset_tile_height(99), 0);
        assert_eq!(doc.tileset_tile_count(99), 0);
        assert_eq!(doc.tileset_name(99), "");
        assert!(doc.tileset_id_at(0).is_err());
    }

    #[test]
    fn place_tile_routes_through_command_bus_and_emits_dirty_rect() {
        let (mut doc, layer_id, frame_idx) = doc_with_tilemap_layer();
        doc.place_tile(layer_id.0, frame_idx.0, 1, 0, 1)
            .expect("placeTile");
        // Cel updated.
        let cel = doc
            .cels
            .get(layer_id, frame_idx)
            .expect("tilemap cel present");
        let CelData::Tilemap { tiles, .. } = &cel.data else {
            panic!("expected tilemap cel");
        };
        assert_eq!(tiles[1].tile_id, 1);
        // Dirty-rect covers the single cell at (1,0) * (2,2) = (2,0,2,2).
        let events = doc.drain_events();
        assert_eq!(events.len(), 1, "expected exactly one dirty event");
        assert_eq!(events[0].kind(), "dirty-rect");
        assert_eq!(events[0].layer(), layer_id.0);
        assert_eq!(events[0].frame(), frame_idx.0);
        assert_eq!(events[0].x(), 2);
        assert_eq!(events[0].y(), 0);
        assert_eq!(events[0].width(), 2);
        assert_eq!(events[0].height(), 2);
    }

    #[test]
    fn place_tile_joins_undo_bus() {
        let (mut doc, layer_id, frame_idx) = doc_with_tilemap_layer();
        let depth_before = doc.undo_depth();
        doc.place_tile(layer_id.0, frame_idx.0, 0, 0, 1)
            .expect("placeTile");
        assert_eq!(doc.undo_depth(), depth_before + 1);
        assert!(doc.undo());
        let cel = doc.cels.get(layer_id, frame_idx).unwrap();
        let CelData::Tilemap { tiles, .. } = &cel.data else {
            panic!("expected tilemap cel");
        };
        // Undo restored the prior TileRef::EMPTY.
        assert_eq!(tiles[0].tile_id, 0);
    }

    #[test]
    fn place_tile_rejects_non_tilemap_layer() {
        let mut doc = Document::new(4, 4).expect("dims");
        // Layer 0 is the bootstrap image layer.
        let err = doc.place_tile(0, 0, 0, 0, 1).unwrap_err();
        assert!(
            err.contains("not a tilemap layer"),
            "expected layer-kind error, got: {err}"
        );
    }

    #[test]
    fn place_tile_rejects_out_of_grid_coords() {
        let (mut doc, layer_id, frame_idx) = doc_with_tilemap_layer();
        let err = doc
            .place_tile(layer_id.0, frame_idx.0, 5, 5, 1)
            .unwrap_err();
        assert!(
            err.contains("place tile") || err.contains("coord") || err.contains("bounds"),
            "expected coord-bounds error, got: {err}"
        );
    }

    #[test]
    fn tile_pixels_returns_rgba_buffer_for_stored_tile() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("t", 2, 2).expect("addTileset");
        // Tile 0 is the stored empty tile; seed tile 1 directly on the
        // underlying tileset. We use the raw `sprite.tilesets` field
        // rather than `addTile` + `setTilePixel` so the assertions
        // exercise the read path in isolation from those write methods.
        let tileset = doc
            .sprite
            .tilesets
            .iter_mut()
            .find(|t| t.id.0 == ts_id)
            .expect("freshly added tileset is reachable");
        let mut tile1 = PixelBuffer::empty(2, 2, ColorMode::Rgba);
        tile1.data.copy_from_slice(&[
            0xFF, 0x00, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
            0xFF, 0xFF,
        ]);
        tileset.tiles.push(TileImage { pixels: tile1 });

        let bytes0 = doc.tile_pixels(ts_id, 0).expect("tile 0 pixels");
        assert_eq!(bytes0.len(), 2 * 2 * 4);
        assert!(bytes0.iter().all(|b| *b == 0));

        let bytes1 = doc.tile_pixels(ts_id, 1).expect("tile 1 pixels");
        assert_eq!(bytes1[0..4], [0xFF, 0x00, 0x00, 0xFF]);
        assert_eq!(bytes1[12..16], [0xFF, 0xFF, 0xFF, 0xFF]);
    }

    #[test]
    fn tile_pixels_rejects_unknown_tileset() {
        let doc = Document::new(4, 4).expect("dims");
        let err = doc.tile_pixels(99, 0).unwrap_err();
        assert!(err.contains("unknown tileset"), "got: {err}");
    }

    #[test]
    fn tile_pixels_rejects_tile_id_past_end() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("empty", 8, 8).expect("addTileset");
        // A fresh tileset stores only the empty tile 0, so tile 1 is
        // past the end.
        let err = doc.tile_pixels(ts_id, 1).unwrap_err();
        assert!(err.contains("out of range"), "got: {err}");
    }

    #[test]
    fn add_tilemap_layer_creates_layer_and_seeds_cel_sized_to_canvas() {
        let mut doc = Document::new(8, 6).expect("dims");
        let ts_id = doc.add_tileset("g", 4, 4).expect("addTileset");
        let _ = doc.drain_events();
        let new_layer = doc
            .add_tilemap_layer("tiles", ts_id)
            .expect("addTilemapLayer");
        // Layer registered with correct kind.
        assert_eq!(doc.layer_kind(new_layer), "tilemap");
        assert_eq!(doc.layer_name(new_layer), "tiles");
        assert_eq!(doc.layer_tileset_id(new_layer), ts_id);
        // Cel seeded for frame 0 with grid = ceil(8/4) x ceil(6/4) = 2x2.
        let cel = doc
            .cels
            .get(LayerId::new(new_layer), FrameIndex::new(0))
            .expect("tilemap cel seeded");
        let CelData::Tilemap {
            grid_w,
            grid_h,
            tiles,
        } = &cel.data
        else {
            panic!("expected tilemap cel");
        };
        assert_eq!((*grid_w, *grid_h), (2, 2));
        assert_eq!(tiles.len(), 4);
        assert!(tiles.iter().all(|t| t.tile_id == 0));
        // Emits dirty-canvas so the UI repaints.
        let events = doc.drain_events();
        assert!(events.iter().any(|e| e.kind() == "dirty-canvas"));
    }

    #[test]
    fn add_tilemap_layer_rejects_unknown_tileset() {
        let mut doc = Document::new(4, 4).expect("dims");
        let err = doc.add_tilemap_layer("x", 99).unwrap_err();
        assert!(err.contains("unknown tileset"), "got: {err}");
    }

    #[test]
    fn add_tilemap_layer_joins_undo_bus() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("g", 4, 4).expect("addTileset");
        let depth = doc.undo_depth();
        let new_layer = doc
            .add_tilemap_layer("tiles", ts_id)
            .expect("addTilemapLayer");
        assert_eq!(doc.undo_depth(), depth + 1);
        assert!(doc.undo());
        // After undo the tilemap layer is gone; only the bootstrap
        // image layer remains. Seeded cels must come with the layer
        // — otherwise reusing the layer id later would surface stale
        // tilemap data (Copilot review on PR #28).
        assert_eq!(doc.layer_count(), 1);
        assert!(
            doc.cels
                .get(LayerId::new(new_layer), FrameIndex::new(0))
                .is_none(),
            "undo must drop seeded tilemap cels"
        );
    }

    #[test]
    fn set_tile_pixel_writes_and_emits_dirty_canvas() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("t", 2, 2).expect("addTileset");
        let tile_id = doc.add_tile(ts_id).expect("addTile");
        let _ = doc.drain_events();
        doc.set_tile_pixel(ts_id, tile_id, 1, 1, 0xFF00_00FFu32)
            .expect("setTilePixel");
        let bytes = doc.tile_pixels(ts_id, tile_id).expect("tilePixels");
        // (1,1) offset in a 2x2 RGBA buffer = (1*2 + 1) * 4 = 12.
        assert_eq!(bytes[12..16], [0xFF, 0x00, 0x00, 0xFF]);
        let events = doc.drain_events();
        assert!(events.iter().any(|e| e.kind() == "dirty-canvas"));
    }

    #[test]
    fn set_tile_pixel_joins_undo_bus() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("t", 2, 2).expect("addTileset");
        let tile_id = doc.add_tile(ts_id).expect("addTile");
        let depth = doc.undo_depth();
        doc.set_tile_pixel(ts_id, tile_id, 0, 0, 0xFFFF_FFFFu32)
            .expect("setTilePixel");
        assert_eq!(doc.undo_depth(), depth + 1);
        assert!(doc.undo());
        let bytes = doc.tile_pixels(ts_id, tile_id).expect("tilePixels");
        assert!(bytes.iter().all(|b| *b == 0), "undo restored transparent");
    }

    #[test]
    fn layer_kind_distinguishes_image_tilemap_unknown() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("t", 2, 2).expect("addTileset");
        let tilemap_id = doc.add_tilemap_layer("tm", ts_id).expect("addTilemapLayer");
        // Bootstrap image layer is id 0.
        assert_eq!(doc.layer_kind(0), "image");
        assert_eq!(doc.layer_kind(tilemap_id), "tilemap");
        assert_eq!(doc.layer_kind(99), "");
    }

    #[test]
    fn add_tile_appends_transparent_tile() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("t", 2, 2).expect("addTileset");
        assert_eq!(doc.tileset_tile_count(ts_id), 1);
        // Ids count up from 1; tile 0 is the stored empty tile.
        let tile_id = doc.add_tile(ts_id).expect("addTile");
        assert_eq!(tile_id, 1);
        assert_eq!(doc.tileset_tile_count(ts_id), 2);
        assert_eq!(doc.add_tile(ts_id).expect("addTile"), 2);
        let bytes = doc.tile_pixels(ts_id, tile_id).expect("tilePixels");
        assert_eq!(bytes.len(), 2 * 2 * 4);
        assert!(bytes.iter().all(|b| *b == 0));
    }

    #[test]
    fn add_tile_joins_undo_bus() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("t", 2, 2).expect("addTileset");
        let depth = doc.undo_depth();
        doc.add_tile(ts_id).expect("addTile");
        assert_eq!(doc.undo_depth(), depth + 1);
        assert_eq!(doc.tileset_tile_count(ts_id), 2);
        assert!(doc.undo());
        assert_eq!(doc.tileset_tile_count(ts_id), 1);
        assert!(doc.redo().expect("redo"));
        assert_eq!(doc.tileset_tile_count(ts_id), 2);
    }

    #[test]
    fn add_tile_clears_redo_stack() {
        let mut doc = Document::new(4, 4).expect("dims");
        let ts_id = doc.add_tileset("t", 2, 2).expect("addTileset");
        doc.add_tile(ts_id).expect("addTile 1");
        assert!(doc.undo(), "undo the first tile");
        assert_eq!(doc.tileset_tile_count(ts_id), 1);
        // A fresh execute must drop the pending redo entry.
        doc.add_tile(ts_id).expect("addTile again");
        assert!(
            !doc.redo().expect("redo"),
            "redo stack cleared by the new command"
        );
        assert_eq!(doc.tileset_tile_count(ts_id), 2);
    }

    /// The tile id at grid cell `(x, y)` of a tilemap cel.
    fn grid_tile(doc: &Document, layer: u32, frame: u32, x: u32, y: u32) -> u32 {
        let cel = doc
            .cels
            .get(LayerId::new(layer), FrameIndex::new(frame))
            .expect("tilemap cel");
        let CelData::Tilemap { grid_w, tiles, .. } = &cel.data else {
            panic!("expected tilemap cel");
        };
        tiles[(y * grid_w + x) as usize].tile_id
    }

    #[test]
    fn place_tile_refuses_a_locked_layer_or_one_in_a_locked_group() {
        // tilemaps.md AC-15.
        let mut doc = Document::new(8, 8).expect("dims");
        let ts = doc.add_tileset("t", 4, 4).expect("addTileset");
        let tile = doc.add_tile(ts).expect("addTile");
        let layer = doc.add_tilemap_layer("tm", ts).expect("addTilemapLayer");
        let group = doc.add_group("g").expect("addGroup");
        doc.move_layer_to(layer, group, "into").expect("into group");
        let _ = doc.drain_events();

        let refused = |doc: &mut Document| {
            let depth = doc.undo_depth();
            let err = doc.place_tile(layer, 0, 1, 1, tile).unwrap_err();
            assert!(err.contains("locked"), "got: {err}");
            assert_eq!(grid_tile(doc, layer, 0, 1, 1), 0, "cell unchanged");
            assert_eq!(doc.undo_depth(), depth, "no undo entry");
            assert!(doc.drain_events().is_empty(), "nothing repaints");
        };

        doc.set_layer_editable(layer, false).expect("lock layer");
        refused(&mut doc);
        doc.set_layer_editable(layer, true).expect("unlock layer");
        doc.set_layer_editable(group, false).expect("lock group");
        refused(&mut doc);
        doc.set_layer_editable(group, true).expect("unlock group");
        doc.place_tile(layer, 0, 1, 1, tile)
            .expect("unlocked: placed");
        assert_eq!(grid_tile(&doc, layer, 0, 1, 1), tile);
    }

    #[test]
    fn an_edited_tile_shows_in_every_cell_that_references_it() {
        // tilemaps.md AC-18: two tilemap layers on one tileset, two
        // frames, the tile placed in a different cell of each layer and
        // frame; one pixel edit of the tile reaches all four places.
        let mut doc = Document::new(8, 8).expect("dims");
        let ts = doc.add_tileset("t", 4, 4).expect("addTileset");
        let tile = doc.add_tile(ts).expect("addTile");
        doc.add_frame(100).expect("addFrame");
        let lower = doc.add_tilemap_layer("lower", ts).expect("lower");
        let upper = doc.add_tilemap_layer("upper", ts).expect("upper");
        let places = [
            (lower, 0, 0, 0),
            (upper, 0, 1, 1),
            (lower, 1, 1, 0),
            (upper, 1, 0, 1),
        ];
        for (layer, frame, gx, gy) in places {
            doc.place_tile(layer, frame, gx, gy, tile)
                .expect("placeTile");
        }
        for (_, frame, gx, gy) in places {
            let (x, y) = (gx as i32 * 4 + 2, gy as i32 * 4 + 3);
            assert_eq!(doc.pick_color(frame, x, y).expect("pick"), 0);
        }

        doc.set_tile_pixel(ts, tile, 2, 3, 0xFF00_00FF)
            .expect("setTilePixel");
        for (_, frame, gx, gy) in places {
            let (x, y) = (gx as i32 * 4 + 2, gy as i32 * 4 + 3);
            assert_eq!(
                doc.pick_color(frame, x, y).expect("pick"),
                0xFF00_00FF,
                "frame {frame} cell ({gx}, {gy})"
            );
        }
        // A cell without the tile stays empty.
        assert_eq!(doc.pick_color(0, 4 + 2, 3).expect("pick"), 0);
    }

    // ---- M9.4 slice surface ------------------------------------------

    #[test]
    fn add_slice_appends_with_single_key_at_frame_zero() {
        let mut doc = Document::new(32, 32).expect("dims");
        let id = doc
            .add_slice("hitbox", 4, 5, 6, 7, 0x80a0c0ff)
            .expect("addSlice");
        assert_eq!(id, 0);
        assert_eq!(doc.slice_count(), 1);
        assert_eq!(doc.slice_id_at(0).expect("slice 0"), 0);
        assert_eq!(doc.slice_name(0), "hitbox");
        assert_eq!(doc.slice_color(0), 0x80a0c0ff);
        assert_eq!(doc.slice_key_count(0), 1);
        assert_eq!(doc.slice_key_frame(0, 0).expect("frame"), 0);
        assert_eq!(doc.slice_key_x(0, 0).expect("x"), 4);
        assert_eq!(doc.slice_key_y(0, 0).expect("y"), 5);
        assert_eq!(doc.slice_key_width(0, 0).expect("w"), 6);
        assert_eq!(doc.slice_key_height(0, 0).expect("h"), 7);
        assert!(!doc.slice_key_has_center(0, 0).expect("center?"));
        assert!(!doc.slice_key_has_pivot(0, 0).expect("pivot?"));
    }

    #[test]
    fn add_slice_assigns_monotonic_ids() {
        let mut doc = Document::new(8, 8).expect("dims");
        let a = doc.add_slice("a", 0, 0, 1, 1, 0xff).expect("a");
        let b = doc.add_slice("b", 0, 0, 1, 1, 0xff).expect("b");
        let c = doc.add_slice("c", 0, 0, 1, 1, 0xff).expect("c");
        assert_eq!((a, b, c), (0, 1, 2));
    }

    #[test]
    fn add_slice_rejects_zero_size() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert!(doc.add_slice("z", 0, 0, 0, 4, 0xff).is_err());
        assert!(doc.add_slice("z", 0, 0, 4, 0, 0xff).is_err());
    }

    #[test]
    fn add_slice_joins_undo_bus() {
        let mut doc = Document::new(8, 8).expect("dims");
        let _ = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        assert_eq!(doc.undo_depth(), 1);
        assert!(doc.undo());
        assert_eq!(doc.slice_count(), 0);
    }

    #[test]
    fn remove_slice_drops_and_undo_restores() {
        let mut doc = Document::new(8, 8).expect("dims");
        let id = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        doc.remove_slice(id).expect("remove");
        assert_eq!(doc.slice_count(), 0);
        assert!(doc.undo());
        assert_eq!(doc.slice_count(), 1);
        assert_eq!(doc.slice_id_at(0).expect("slice 0"), id);
    }

    #[test]
    fn remove_slice_rejects_unknown_id() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert!(doc.remove_slice(99).is_err());
    }

    #[test]
    fn set_slice_key_replaces_existing_frame_zero_key() {
        let mut doc = Document::new(16, 16).expect("dims");
        let id = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        doc.set_slice_key(id, 0, 1, 2, 8, 9, None, None, None, None, None, None)
            .expect("set");
        assert_eq!(doc.slice_key_count(id), 1);
        assert_eq!(doc.slice_key_x(id, 0).expect("x"), 1);
        assert_eq!(doc.slice_key_y(id, 0).expect("y"), 2);
        assert_eq!(doc.slice_key_width(id, 0).expect("w"), 8);
        assert_eq!(doc.slice_key_height(id, 0).expect("h"), 9);
    }

    #[test]
    fn set_slice_key_inserts_new_frame_in_sorted_order() {
        let mut doc = Document::new(16, 16).expect("dims");
        // SliceKey::frame can land on any frame index — keys do not
        // require the frame to exist on the sprite, only that the
        // command bus accept the ascending-order invariant. Insert
        // out-of-order and assert the sorted result.
        let id = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        doc.set_slice_key(id, 2, 5, 5, 4, 4, None, None, None, None, None, None)
            .expect("set 2");
        doc.set_slice_key(id, 1, 2, 2, 4, 4, None, None, None, None, None, None)
            .expect("set 1");
        assert_eq!(doc.slice_key_count(id), 3);
        let frames: Vec<u32> = (0..doc.slice_key_count(id))
            .map(|i| doc.slice_key_frame(id, i).expect("f"))
            .collect();
        assert_eq!(frames, vec![0, 1, 2]);
    }

    #[test]
    fn set_slice_key_carries_center_and_pivot() {
        let mut doc = Document::new(32, 32).expect("dims");
        let id = doc.add_slice("s", 0, 0, 16, 16, 0xff).expect("add");
        doc.set_slice_key(
            id,
            0,
            0,
            0,
            16,
            16,
            Some(4),
            Some(4),
            Some(8),
            Some(8),
            Some(2),
            Some(3),
        )
        .expect("set");
        assert!(doc.slice_key_has_center(id, 0).expect("center?"));
        assert_eq!(doc.slice_key_center_x(id, 0).expect("cx"), 4);
        assert_eq!(doc.slice_key_center_width(id, 0).expect("cw"), 8);
        assert!(doc.slice_key_has_pivot(id, 0).expect("pivot?"));
        assert_eq!(doc.slice_key_pivot_x(id, 0).expect("px"), 2);
        assert_eq!(doc.slice_key_pivot_y(id, 0).expect("py"), 3);
    }

    #[test]
    fn set_slice_key_rejects_partial_center_quartet() {
        let mut doc = Document::new(16, 16).expect("dims");
        let id = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        // 3-of-4 center fields is rejected as "partial".
        let err = doc
            .set_slice_key(
                id,
                0,
                0,
                0,
                4,
                4,
                Some(1),
                Some(1),
                Some(2),
                None,
                None,
                None,
            )
            .expect_err("partial center");
        assert!(err.contains("9-patch"));
    }

    #[test]
    fn set_slice_key_rejects_partial_pivot_pair() {
        let mut doc = Document::new(16, 16).expect("dims");
        let id = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        let err = doc
            .set_slice_key(id, 0, 0, 0, 4, 4, None, None, None, None, Some(1), None)
            .expect_err("partial pivot");
        assert!(err.contains("pivot"));
    }

    #[test]
    fn set_slice_key_rejects_unknown_slice() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert!(
            doc.set_slice_key(99, 0, 0, 0, 4, 4, None, None, None, None, None, None)
                .is_err()
        );
    }

    #[test]
    fn set_slice_key_rejects_empty_bounds() {
        let mut doc = Document::new(8, 8).expect("dims");
        let id = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        assert!(
            doc.set_slice_key(id, 0, 0, 0, 0, 4, None, None, None, None, None, None)
                .is_err()
        );
    }

    #[test]
    fn slice_getters_return_defaults_for_unknown_ids() {
        let doc = Document::new(8, 8).expect("dims");
        assert_eq!(doc.slice_count(), 0);
        assert_eq!(doc.slice_name(99), "");
        assert_eq!(doc.slice_color(99), 0);
        assert_eq!(doc.slice_key_count(99), 0);
        assert!(doc.slice_id_at(0).is_err());
        assert!(doc.slice_key_frame(99, 0).is_err());
    }

    #[test]
    fn slice_key_getters_reject_out_of_range_key_index() {
        let mut doc = Document::new(8, 8).expect("dims");
        let id = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        assert_eq!(doc.slice_key_count(id), 1);
        assert!(doc.slice_key_frame(id, 0).is_ok());
        assert!(doc.slice_key_frame(id, 1).is_err());
        assert!(doc.slice_key_x(id, 1).is_err());
        assert!(doc.slice_key_y(id, 1).is_err());
        assert!(doc.slice_key_width(id, 1).is_err());
        assert!(doc.slice_key_height(id, 1).is_err());
        assert!(doc.slice_key_has_center(id, 1).is_err());
        assert!(doc.slice_key_center_x(id, 1).is_err());
        assert!(doc.slice_key_center_y(id, 1).is_err());
        assert!(doc.slice_key_center_width(id, 1).is_err());
        assert!(doc.slice_key_center_height(id, 1).is_err());
        assert!(doc.slice_key_has_pivot(id, 1).is_err());
        assert!(doc.slice_key_pivot_x(id, 1).is_err());
        assert!(doc.slice_key_pivot_y(id, u32::MAX).is_err());
    }

    #[test]
    fn add_slice_emits_dirty_canvas_event() {
        let mut doc = Document::new(8, 8).expect("dims");
        let _ = doc.add_slice("s", 0, 0, 4, 4, 0xff).expect("add");
        let events = doc.drain_events();
        assert!(events.iter().any(|e| e.kind() == "dirty-canvas"));
    }

    // ---- PNG export surface tests --------------------------------------

    use pincel_core::{Tag, export_frame_png};

    /// The eight-byte PNG file signature.
    const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

    /// A document with `frames` transparent frames on the bootstrapped
    /// layer. `Document` has no `addFrame` binding yet, so the extra frames
    /// and their cels are pushed straight onto the owned state.
    fn doc_with_frames(width: u32, height: u32, frames: u32) -> Document {
        let mut doc = Document::new(width, height).expect("dims");
        for i in 1..frames {
            doc.sprite.frames.push(Frame::new(100));
            doc.cels.insert(Cel::image(
                DEFAULT_LAYER_ID,
                FrameIndex::new(i),
                PixelBuffer::empty(width, height, ColorMode::Rgba),
            ));
        }
        doc
    }

    #[test]
    fn export_png_returns_bytes_with_png_signature() {
        let doc = Document::new(4, 3).expect("dims");
        let bytes = doc.export_png(0, None).expect("export ok");
        assert_eq!(&bytes[..8], &PNG_SIGNATURE);
    }

    #[test]
    fn export_png_matches_core_export() {
        let doc = Document::new(5, 2).expect("dims");
        let expected = export_frame_png(&doc.sprite, &doc.cels, FrameIndex::new(0))
            .expect("core export ok")
            .into_boxed_slice();
        assert_eq!(doc.export_png(0, None).expect("export ok"), expected);
    }

    #[test]
    fn export_png_reflects_painted_pixels() {
        let mut doc = Document::new(4, 4).expect("dims");
        let blank = doc.export_png(0, None).expect("export ok");
        doc.apply_tool("pencil", 1, 1, 0xff00_00ff).expect("paint");
        let painted = doc.export_png(0, None).expect("export ok");
        assert_ne!(blank, painted);
    }

    #[test]
    fn export_png_rejects_unknown_frame() {
        let doc = Document::new(4, 4).expect("dims");
        let err = doc.export_png(9, None).expect_err("frame 9 does not exist");
        assert!(err.starts_with("failed to export PNG"), "message: {err}");
    }

    #[test]
    fn export_atlas_packs_every_frame_into_the_requested_grid() {
        let doc = doc_with_frames(4, 2, 3);
        let atlas = doc.export_atlas(2, None, None, None).expect("export ok");
        assert_eq!(&atlas.png()[..8], &PNG_SIGNATURE);
        // 3 frames over 2 columns → 2 rows, so 8x4 pixels.
        let manifest = atlas.manifest();
        assert!(
            manifest.starts_with(
                "{\"width\":8,\"height\":4,\"columns\":2,\"rows\":2,\
                 \"frameWidth\":4,\"frameHeight\":2,\"frames\":["
            ),
            "manifest: {manifest}"
        );
        assert!(
            manifest.contains("{\"frame\":2,\"x\":0,\"y\":2,\"w\":4,\"h\":2,\"tag\":null}"),
            "manifest: {manifest}"
        );
    }

    #[test]
    fn export_atlas_data_is_aseprite_sheet_json() {
        let doc = doc_with_frames(4, 2, 3);
        let atlas = doc
            .export_atlas(3, None, Some("hero.png".into()), None)
            .expect("export ok");
        let data = atlas.data();
        assert!(data.contains("\"filename\":\"hero 2\""), "data: {data}");
        assert!(data.contains("\"image\":\"hero.png\""), "data: {data}");
        assert!(data.contains("\"duration\":"), "data: {data}");
    }

    // Scaled export (docs/specs/scaled-export.md).

    #[test]
    fn export_png_without_scale_matches_scale_one_and_core() {
        let mut doc = Document::new(5, 3).expect("dims");
        doc.apply_tool("pencil", 1, 1, 0xff00_00ff).expect("paint");
        let plain = doc.export_png(0, None).expect("export ok");
        assert_eq!(doc.export_png(0, Some(1)).expect("export ok"), plain);
        let core = export_frame_png(&doc.sprite, &doc.cels, FrameIndex::new(0)).expect("core");
        assert_eq!(plain, core.into_boxed_slice());
    }

    #[test]
    fn export_png_scale_4_of_4x4_is_16x16() {
        let doc = Document::new(4, 4).expect("dims");
        let bytes = doc.export_png(0, Some(4)).expect("export ok");
        assert_eq!(&bytes[16..24], &[0, 0, 0, 16, 0, 0, 0, 16]);
    }

    #[test]
    fn export_png_scale_out_of_range_returns_err_naming_range() {
        let doc = Document::new(4, 4).expect("dims");
        for scale in [0, 11] {
            let err = doc.export_png(0, Some(scale)).expect_err("refused");
            assert!(err.contains("1–10"), "message: {err}");
        }
    }

    #[test]
    fn export_png_scaled_past_16384_returns_err_naming_limit() {
        let doc = Document::new(1639, 1).expect("dims");
        let err = doc.export_png(0, Some(10)).expect_err("refused");
        assert!(err.contains("16384"), "message: {err}");
    }

    #[test]
    fn export_atlas_scale_scales_png_manifest_and_data() {
        let doc = doc_with_frames(4, 2, 3);
        let atlas = doc
            .export_atlas(2, None, Some("hero.png".into()), Some(2))
            .expect("export ok");
        let png = atlas.png();
        assert_eq!(&png[16..24], &[0, 0, 0, 16, 0, 0, 0, 8]);
        let data = atlas.data();
        assert!(
            data.contains("\"size\":{\"w\":16,\"h\":8},\"scale\":\"1\""),
            "data: {data}"
        );
        assert!(
            data.contains("\"frame\":{\"x\":8,\"y\":0,\"w\":8,\"h\":4}"),
            "data: {data}"
        );
        let err = doc
            .export_atlas(2, None, None, Some(11))
            .err()
            .expect("refused");
        assert!(err.contains("1–10"), "message: {err}");
    }

    #[test]
    fn export_atlas_without_scale_matches_scale_one() {
        let doc = doc_with_frames(4, 2, 3);
        let plain = doc.export_atlas(2, None, None, None).expect("export ok");
        let one = doc.export_atlas(2, None, None, Some(1)).expect("export ok");
        assert_eq!(plain.png(), one.png());
        assert_eq!(plain.manifest(), one.manifest());
        assert_eq!(plain.data(), one.data());
    }

    #[test]
    fn export_atlas_clamps_columns_to_frame_count() {
        let doc = Document::new(3, 3).expect("dims");
        let manifest = doc
            .export_atlas(8, None, None, None)
            .expect("export ok")
            .manifest();
        assert!(
            manifest.starts_with("{\"width\":3,\"height\":3,\"columns\":1,\"rows\":1,"),
            "manifest: {manifest}"
        );
    }

    #[test]
    fn export_atlas_with_tag_exports_only_that_tags_frames() {
        let mut doc = doc_with_frames(2, 2, 4);
        doc.sprite
            .tags
            .push(Tag::new("walk", FrameIndex::new(1), FrameIndex::new(2)));
        let manifest = doc
            .export_atlas(4, Some("walk".to_string()), None, None)
            .expect("export ok")
            .manifest();
        assert!(
            manifest.starts_with("{\"width\":4,\"height\":2,\"columns\":2,\"rows\":1,"),
            "manifest: {manifest}"
        );
        assert!(manifest.contains("\"frame\":1,"), "manifest: {manifest}");
        assert!(manifest.contains("\"frame\":2,"), "manifest: {manifest}");
        assert!(!manifest.contains("\"frame\":0,"), "manifest: {manifest}");
        assert!(!manifest.contains("\"frame\":3,"), "manifest: {manifest}");
        assert!(
            manifest.contains("\"tag\":\"walk\""),
            "manifest: {manifest}"
        );
    }

    #[test]
    fn export_atlas_rejects_zero_columns() {
        let doc = Document::new(4, 4).expect("dims");
        let err = match doc.export_atlas(0, None, None, None) {
            Err(e) => e,
            Ok(_) => panic!("a zero column count should be rejected"),
        };
        assert!(err.starts_with("failed to export atlas"), "message: {err}");
    }

    #[test]
    fn export_atlas_rejects_unknown_tag() {
        let doc = Document::new(4, 4).expect("dims");
        let err = match doc.export_atlas(1, Some("nope".to_string()), None, None) {
            Err(e) => e,
            Ok(_) => panic!("an unknown tag name should be rejected"),
        };
        assert!(err.contains("not found"), "message: {err}");
    }

    #[test]
    fn exports_leave_out_onion_skin_and_hidden_layers() {
        const RED: [u8; 4] = [255, 0, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        const CLEAR: [u8; 4] = [0; 4];
        let buffer = |pixels: [[u8; 4]; 2]| {
            let mut buf = PixelBuffer::empty(2, 1, ColorMode::Rgba);
            buf.data = pixels.concat();
            buf
        };
        // Frame 0: red at (0, 0); frame 1: empty; frame 2: blue at (1, 0).
        let mut doc = doc_with_frames(2, 1, 3);
        for (frame, pixels) in [(0, [RED, CLEAR]), (2, [CLEAR, BLUE])] {
            doc.cels.insert(Cel::image(
                DEFAULT_LAYER_ID,
                FrameIndex::new(frame),
                buffer(pixels),
            ));
        }
        // A hidden green layer over every frame.
        let mut hidden = Layer::image(LayerId::new(1), "hidden");
        hidden.visible = false;
        doc.sprite.layers.push(hidden);
        for frame in 0..3 {
            doc.cels.insert(Cel::image(
                LayerId::new(1),
                FrameIndex::new(frame),
                buffer([[0, 255, 0, 255]; 2]),
            ));
        }
        doc.set_onion_skin(true, 1, 1, 255, 255);
        // The editor view of frame 1 does show both neighbours.
        let view = doc.compose(1, 1).expect("compose");
        assert!(view.pixels.iter().any(|&b| b != 0), "onion skin is on");

        let png =
            pincel_core::import_png(&doc.export_png(1, None).expect("export ok")).expect("png");
        assert_eq!((png.width, png.height), (2, 1));
        assert_eq!(png.rgba, [CLEAR, CLEAR].concat());

        let atlas = doc.export_atlas(3, None, None, None).expect("export ok");
        let sheet = pincel_core::import_png(&atlas.png()).expect("png");
        assert_eq!((sheet.width, sheet.height), (6, 1));
        assert_eq!(sheet.rgba, [RED, CLEAR, CLEAR, CLEAR, CLEAR, BLUE].concat());
    }

    #[test]
    fn compose_frame_without_onion_ignores_onion_settings() {
        const RED: [u8; 4] = [255, 0, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        const CLEAR: [u8; 4] = [0; 4];
        // Frame 0: red at (0, 0); frame 1: blue at (1, 0).
        let mut doc = doc_with_frames(2, 1, 2);
        for (frame, pixels) in [(0, [RED, CLEAR]), (1, [CLEAR, BLUE])] {
            let mut buf = PixelBuffer::empty(2, 1, ColorMode::Rgba);
            buf.data = pixels.concat();
            doc.cels
                .insert(Cel::image(DEFAULT_LAYER_ID, FrameIndex::new(frame), buf));
        }
        let plain = doc.compose(1, 2).expect("compose").pixels;
        doc.set_onion_skin(true, 1, 1, 255, 255);
        let onion = doc.compose(1, 2).expect("compose").pixels;
        assert_ne!(onion, plain, "compose applies the onion skin");
        let with = doc.compose_frame(1, 2, true).expect("compose").pixels;
        assert_eq!(with, onion, "composeFrame(onion = true) equals compose");
        let without = doc.compose_frame(1, 2, false).expect("compose");
        assert_eq!((without.width, without.height), (4, 2));
        assert_eq!(without.pixels, plain, "no ghosts without onion");
    }

    #[test]
    fn export_atlas_of_a_single_frame_document_matches_frame_export() {
        // A 1x1 grid atlas is the same image as the single-frame export.
        let doc = Document::new(6, 4).expect("dims");
        let atlas = doc.export_atlas(1, None, None, None).expect("export ok");
        assert_eq!(atlas.png(), doc.export_png(0, None).expect("export ok"));
    }

    // ---- M13.2: layer reorder surface ---------------------------------

    /// 8x8 doc with three top-level image layers (ids 0,1,2 bottom→top).
    /// Id 0 is the `Document::new` default; 1 and 2 are pushed on top.
    fn doc_with_three_layers() -> Document {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.sprite.layers.push(Layer::image(LayerId::new(1), "l1"));
        doc.sprite.layers.push(Layer::image(LayerId::new(2), "l2"));
        doc
    }

    fn layer_ids(doc: &Document) -> Vec<u32> {
        doc.sprite.layers.iter().map(|l| l.id.0).collect()
    }

    #[test]
    fn move_layer_up_reorders_and_emits_event() {
        let mut doc = doc_with_three_layers();
        doc.move_layer_up(1).expect("move up");
        assert_eq!(layer_ids(&doc), vec![0, 2, 1]);
        let events = doc.drain_events();
        assert!(events.iter().any(|e| e.kind() == "dirty-canvas"));
    }

    #[test]
    fn move_layer_down_reorders() {
        let mut doc = doc_with_three_layers();
        doc.move_layer_down(2).expect("move down");
        assert_eq!(layer_ids(&doc), vec![0, 2, 1]);
    }

    #[test]
    fn move_layer_round_trips_through_undo() {
        let mut doc = doc_with_three_layers();
        doc.move_layer_up(0).expect("move up");
        assert_eq!(layer_ids(&doc), vec![1, 0, 2]);
        assert!(doc.undo());
        assert_eq!(layer_ids(&doc), vec![0, 1, 2]);
    }

    #[test]
    fn move_layer_at_edge_errors() {
        let mut doc = doc_with_three_layers();
        let err = doc.move_layer_up(2).expect_err("top layer can't move up");
        assert!(err.contains("edge"), "got: {err}");
        assert_eq!(layer_ids(&doc), vec![0, 1, 2], "document untouched");
    }

    #[test]
    fn move_unknown_layer_errors() {
        let mut doc = doc_with_three_layers();
        assert!(doc.move_layer_down(99).is_err());
    }

    #[test]
    fn paint_target_resolves_active_image_layer() {
        let mut doc = doc_with_three_layers();
        // No active layer → lowest-z image layer (the default, id 0).
        assert_eq!(doc.paint_target_layer_id(), 0);
        doc.set_active_layer(2);
        assert_eq!(doc.paint_target_layer_id(), 2);
    }

    #[test]
    fn paint_target_falls_back_for_non_image_or_unknown_active() {
        let mut doc = Document::new(8, 8).expect("dims");
        doc.sprite.layers.push(Layer::group(LayerId::new(5), "grp"));
        // A group layer can't take pixels → fall back to image layer 0.
        doc.set_active_layer(5);
        assert_eq!(doc.paint_target_layer_id(), 0);
        // Unknown id → fall back too.
        doc.set_active_layer(99);
        assert_eq!(doc.paint_target_layer_id(), 0);
    }

    #[test]
    fn pencil_paints_into_active_layer_cel() {
        // Two image layers, each with its own cel. Painting with layer 1
        // active must land on layer 1, leaving the default layer 0 clear.
        let mut doc = Document::new(4, 4).expect("dims");
        doc.sprite.layers.push(Layer::image(LayerId::new(1), "top"));
        doc.cels.insert(Cel::image(
            LayerId::new(1),
            FrameIndex::new(0),
            PixelBuffer::empty(4, 4, ColorMode::Rgba),
        ));
        doc.set_active_layer(1);
        doc.apply_tool("pencil", 1, 1, 0x0a141eff).expect("pencil");

        let on_active = doc
            .cels
            .get(LayerId::new(1), FrameIndex::new(0))
            .expect("active cel");
        let on_default = doc
            .cels
            .get(LayerId::new(0), FrameIndex::new(0))
            .expect("default cel");
        match (&on_active.data, &on_default.data) {
            (CelData::Image(active), CelData::Image(default)) => {
                // RGBA8 row-major; byte offset of pixel (1,1) in a
                // 4-wide buffer: (y * width + x) * 4 = (4 + 1) * 4.
                let idx = (4 + 1) * 4;
                assert_eq!(
                    &active.data[idx..idx + 4],
                    &[10, 20, 30, 255],
                    "active layer 1 received the pixel"
                );
                assert_eq!(
                    &default.data[idx..idx + 4],
                    &[0, 0, 0, 0],
                    "default layer 0 stayed transparent"
                );
            }
            _ => panic!("expected image cels"),
        }
    }

    #[test]
    fn set_layer_visible_toggles_and_undoes() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert!(doc.layer_visible(0));
        doc.set_layer_visible(0, false).expect("hide");
        assert!(!doc.layer_visible(0));
        let events = doc.drain_events();
        assert!(events.iter().any(|e| e.kind() == "dirty-canvas"));
        assert!(doc.undo());
        assert!(doc.layer_visible(0), "undo restores visibility");
    }

    #[test]
    fn set_layer_visible_unknown_errors() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert!(doc.set_layer_visible(99, false).is_err());
    }

    #[test]
    fn rename_layer_updates_name_and_undoes() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert_eq!(doc.layer_name(0), "Layer 1");
        doc.rename_layer(0, "ground").expect("rename");
        assert_eq!(doc.layer_name(0), "ground");
        assert!(doc.undo());
        assert_eq!(doc.layer_name(0), "Layer 1");
    }

    #[test]
    fn rename_layer_unknown_errors() {
        let mut doc = Document::new(8, 8).expect("dims");
        assert!(doc.rename_layer(99, "x").is_err());
    }

    #[test]
    fn layer_visibility_and_opacity_getters() {
        let doc = Document::new(8, 8).expect("dims");
        // The default layer is visible and fully opaque.
        assert!(doc.layer_visible(0));
        assert_eq!(doc.layer_opacity(0), 255);
        // Unknown ids report the documented defaults.
        assert!(!doc.layer_visible(99));
        assert_eq!(doc.layer_opacity(99), 0);
    }

    #[test]
    fn layer_id_getters_return_defaults_for_unknown_id() {
        let doc = Document::new(8, 8).expect("dims");
        assert_eq!(doc.layer_name(99), "");
        assert_eq!(doc.layer_kind(99), "");
        assert_eq!(doc.layer_tileset_id(99), 0);
        assert!(!doc.layer_visible(99));
        assert_eq!(doc.layer_opacity(99), 0);
        assert_eq!(doc.layer_depth(99), 0);
        assert!(!doc.layer_locked(99));
        assert!(doc.layer_editable(99));
        assert_eq!(doc.layer_blend_mode(99), "normal");
        assert_eq!(doc.layer_parent(99), None);
    }

    #[test]
    fn layer_thumbnail_rejects_unknown_layer_or_frame() {
        let doc = Document::new(8, 8).expect("dims");
        assert!(doc.layer_thumbnail(0, 0, 16).is_ok());
        assert!(doc.layer_thumbnail(99, 0, 16).is_err());
        assert!(doc.layer_thumbnail(0, 1, 16).is_err());
    }

    #[test]
    fn palette_presets_and_gpl_round_trip_through_undo() {
        let mut doc = Document::new(4, 4).expect("dims");
        assert_eq!(doc.palette_count(), 32);
        assert!(palette_preset_names().contains(&"pico8".to_owned()));
        doc.set_palette_preset("gameboy").expect("preset");
        assert_eq!(doc.palette_count(), 4);
        let gpl = doc.export_gpl("GB");
        assert!(gpl.starts_with("GIMP Palette\nName: GB"));
        assert!(doc.undo());
        assert_eq!(doc.palette_count(), 32);
        assert_eq!(doc.import_gpl(&gpl).expect("import"), 4);
        assert_eq!(doc.palette_color(0).expect("entry"), 0x0f380fff);
        assert!(doc.set_palette_preset("vga").is_err());
        assert!(doc.import_gpl("nope").is_err());
    }

    #[test]
    fn import_gpl_invalid_file_returns_err_and_keeps_palette() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.add_palette_entry(0x1234_5680).expect("add");
        let colors = |d: &Document| -> Vec<(u32, String)> {
            (0..d.palette_count())
                .map(|i| (d.palette_color(i).unwrap(), d.palette_name(i).unwrap()))
                .collect()
        };
        let before = colors(&doc);
        let too_many = format!("GIMP Palette\n{}", "1 2 3\n".repeat(257));
        for text in [
            "JASC-PAL\n0100\n1\n0 0 0\n",
            "0 0 0 Black\n",
            "GIMP Palette\n0 0 0 Black\n1 2\n",
            "GIMP Palette\n0 0 300\n",
            "GIMP Palette\nred green blue\n",
            too_many.as_str(),
        ] {
            assert!(doc.import_gpl(text).is_err(), "accepted {text:?}");
            assert_eq!(colors(&doc), before, "palette changed by {text:?}");
        }
        // Nothing reached the undo stack: undo takes back the add.
        assert!(doc.undo());
        assert_eq!(doc.palette_count(), 32);
    }

    // ---- Palette formats (docs/specs/palette-formats.md) ----

    fn palette_rgba(doc: &Document) -> Vec<u32> {
        (0..doc.palette_count())
            .map(|i| doc.palette_color(i).expect("entry"))
            .collect()
    }

    #[test]
    fn import_palette_detects_every_format_by_content() {
        let mut doc = Document::new(4, 4).expect("dims");
        let strip = pincel_core::encode_png(&[1, 2, 3, 255, 4, 5, 6, 255], 2, 1).expect("png");
        let cases: [(&[u8], &[u32]); 4] = [
            (
                b"#FF0000\r\n; c\r\n00ff00\r\n0000ff\r\n123456\r\n",
                &[0xff0000ff, 0x00ff00ff, 0x0000ffff, 0x123456ff],
            ),
            (
                b"JASC-PAL\n0100\n2\n1 2 3\n4 5 6 128\n",
                &[0x010203ff, 0x04050680],
            ),
            (b"GIMP Palette\n9 8 7 x\n", &[0x090807ff]),
            (&strip, &[0x010203ff, 0x040506ff]),
        ];
        for (bytes, want) in cases {
            assert_eq!(
                doc.import_palette(bytes).expect("import"),
                want.len() as u32
            );
            assert_eq!(palette_rgba(&doc), want);
        }
    }

    #[test]
    fn import_palette_is_one_undo_step() {
        let mut doc = Document::new(4, 4).expect("dims");
        let before = palette_rgba(&doc);
        assert_eq!(doc.import_palette(b"ff0000\n00ff00\n").expect("import"), 2);
        assert!(doc.undo());
        assert_eq!(palette_rgba(&doc), before);
        assert!(doc.redo().expect("redo"));
        assert_eq!(palette_rgba(&doc), [0xff0000ff, 0x00ff00ff]);
    }

    #[test]
    fn import_palette_invalid_file_returns_err_and_keeps_palette() {
        let mut doc = Document::new(4, 4).expect("dims");
        let before = palette_rgba(&doc);
        let too_many_hex = "000000\n".repeat(257);
        let pixels: Vec<u8> = (0..257u32)
            .flat_map(|i| [i as u8, (i >> 8) as u8, 0, 255])
            .collect();
        let too_many_png = pincel_core::encode_png(&pixels, 257, 1).expect("png");
        let clear_png = pincel_core::encode_png(&[0, 0, 0, 0], 1, 1).expect("png");
        let cases: [(&[u8], &str); 7] = [
            (b"ff0000\nnope\n", "line 2"),
            (b"JASC-PAL\n0100\n1\n1 2 300\n", "line 4"),
            (too_many_hex.as_bytes(), "more than 256"),
            (&too_many_png, "not a palette image"),
            (b"", "no colours found"),
            (b"JASC-PAL\n0100\n0\n", "no colours found"),
            (&clear_png, "no colours found"),
        ];
        for (bytes, msg) in cases {
            let err = doc.import_palette(bytes).expect_err("refused");
            assert!(err.contains(msg), "{err:?} lacks {msg:?}");
            assert_eq!(palette_rgba(&doc), before);
        }
        assert!(!doc.undo(), "nothing reached the undo stack");
    }

    #[test]
    fn import_palette_on_indexed_sprite_is_refused_for_every_format() {
        let mut doc = Document::new(2, 2).expect("dims");
        doc.sprite.color_mode = ColorMode::Indexed {
            transparent_index: 0,
        };
        let before = palette_rgba(&doc);
        let strip = pincel_core::encode_png(&[1, 2, 3, 255], 1, 1).expect("png");
        let files: [&[u8]; 4] = [
            b"ff0000\n",
            b"JASC-PAL\n0100\n1\n1 2 3\n",
            b"GIMP Palette\n1 2 3\n",
            &strip,
        ];
        for bytes in files {
            assert!(doc.import_palette(bytes).is_err());
            assert_eq!(palette_rgba(&doc), before);
        }
        assert!(doc.import_gpl("GIMP Palette\n1 2 3\n").is_err());
    }

    #[test]
    fn export_palette_writes_each_format() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.import_palette(b"ff0044\n00ff00\n").expect("import");
        let text = |format: &str| {
            String::from_utf8(doc.export_palette(format, "Mine", 1).expect("export")).expect("utf8")
        };
        assert_eq!(text("hex"), "ff0044\n00ff00\n");
        let pal = text("pal");
        assert_eq!(
            pal.lines().collect::<Vec<_>>(),
            ["JASC-PAL", "0100", "2", "255 0 68", "0 255 0"]
        );
        assert_eq!(text("gpl"), doc.export_gpl("Mine"));
        for cell in [1u32, 8] {
            let png = doc.export_palette("png", "", cell).expect("png");
            let img = pincel_core::import_png(&png).expect("decodes");
            assert_eq!((img.width, img.height), (2 * cell, cell));
        }
        assert!(doc.export_palette("aco", "", 1).is_err());
        assert!(doc.export_palette("png", "", 0).is_err());
    }

    // ---- Drawing tools (docs/specs/pixel-drawing-tools.md) ----

    /// RGBA of `(x, y)` in the cel of `layer` on frame 0.
    fn cel_px(doc: &Document, layer: u32, x: u32, y: u32) -> [u8; 4] {
        let cel = doc
            .cels
            .get(LayerId::new(layer), FrameIndex::new(0))
            .expect("cel exists");
        let CelData::Image(buf) = &cel.data else {
            panic!("expected image cel");
        };
        let off = ((y * buf.width + x) * 4) as usize;
        [
            buf.data[off],
            buf.data[off + 1],
            buf.data[off + 2],
            buf.data[off + 3],
        ]
    }

    /// One press-drag-release gesture of the UI's Pencil / Eraser path
    /// (size 1, square): `beginStroke`, `strokeTo` per point, `endStroke`.
    fn drag(doc: &mut Document, tool: &str, color: u32, pts: &[(i32, i32)]) -> Result<(), String> {
        doc.begin_stroke(tool, color, 1, "square", false)?;
        for &(x, y) in pts {
            doc.stroke_to(x, y, None)?;
        }
        doc.end_stroke();
        Ok(())
    }

    #[test]
    fn eraser_drag_is_one_undo_entry_and_keeps_the_stroke_before_it() {
        let mut doc = Document::new(4, 4).expect("dims");
        drag(&mut doc, "pencil", 0xff0000ff, &[(0, 1), (3, 1)]).expect("pencil");
        // The eraser gets the foreground colour like every paint call and
        // still clears to fully transparent.
        drag(&mut doc, "eraser", 0xff0000ff, &[(0, 1), (1, 1), (2, 1)]).expect("eraser");
        assert_eq!(doc.undo_depth(), 2, "pencil stroke + eraser stroke");
        for x in 0..3 {
            assert_eq!(cel_px(&doc, 0, x as u32, 1), [0, 0, 0, 0], "erased");
        }
        assert_eq!(
            cel_px(&doc, 0, 3, 1),
            [255, 0, 0, 255],
            "not under the eraser"
        );
        assert!(doc.undo());
        for x in 0..4 {
            assert_eq!(
                cel_px(&doc, 0, x, 1),
                [255, 0, 0, 255],
                "whole eraser stroke undone, pencil stroke intact"
            );
        }
    }

    #[test]
    fn pick_color_composites_the_visible_layers_only() {
        let mut doc = Document::new(4, 4).expect("dims");
        doc.apply_tool("pencil", 1, 1, 0xff0000ff).expect("bottom");
        doc.end_stroke();
        let top = doc.add_layer("top").expect("add");
        doc.set_active_layer(top);
        doc.apply_tool("pencil", 1, 1, 0x0000ff80)
            .expect("half-transparent top");
        doc.end_stroke();
        let [r, g, b, a] = doc.pick_color(0, 1, 1).expect("pick").to_be_bytes();
        assert!(
            (120..=135).contains(&r) && (120..=135).contains(&b),
            "blend {r} {b}"
        );
        assert_eq!((g, a), (0, 255));
        doc.set_layer_visible(top, false).expect("hide top");
        assert_eq!(doc.pick_color(0, 1, 1).expect("pick"), 0xff0000ff);
        doc.set_layer_visible(top, true).expect("show top");
        doc.set_layer_visible(0, false).expect("hide bottom");
        assert_eq!(doc.pick_color(0, 1, 1).expect("pick"), 0x0000ff80);
    }

    #[test]
    fn every_paint_tool_creates_a_canvas_sized_cel_on_a_fresh_layer_or_frame() {
        type Paint = fn(&mut Document) -> Result<(), String>;
        let tools: [(&str, Paint); 9] = [
            ("pencil", |d| drag(d, "pencil", 0x00ff00ff, &[(4, 2)])),
            ("pencil pixel", |d| d.apply_tool("pencil", 4, 2, 0x00ff00ff)),
            ("line", |d| d.apply_line(4, 2, 4, 2, 0x00ff00ff)),
            ("rectangle", |d| {
                d.apply_rectangle(4, 2, 4, 2, 0x00ff00ff, true)
            }),
            ("ellipse", |d| d.apply_ellipse(4, 2, 4, 2, 0x00ff00ff, true)),
            ("shape", |d| {
                d.apply_shape("rectangle", 4, 2, 4, 2, "fill", 1, 0, 0x00ff00ff, 0.0)
            }),
            ("bucket", |d| d.apply_bucket(4, 2, 0x00ff00ff)),
            ("eraser", |d| drag(d, "eraser", 0x00ff00ff, &[(4, 2)])),
            ("eraser pixel", |d| d.apply_tool("eraser", 4, 2, 0x00ff00ff)),
        ];
        for (name, paint) in tools {
            for fresh_frame in [false, true] {
                let mut doc = Document::new(5, 3).expect("dims");
                let (layer, frame) = if fresh_frame {
                    let f = doc.add_frame(100).expect("frame");
                    doc.set_current_frame(f).expect("switch");
                    (0, f)
                } else {
                    let l = doc.add_layer("top").expect("layer");
                    doc.set_active_layer(l);
                    (l, 0)
                };
                let key = (LayerId::new(layer), FrameIndex::new(frame));
                assert!(doc.cels.get(key.0, key.1).is_none(), "{name}: no cel yet");
                paint(&mut doc).expect(name);
                let cel = doc.cels.get(key.0, key.1).expect("cel created");
                assert_eq!(cel.position, (0, 0), "{name}");
                let CelData::Image(buf) = &cel.data else {
                    panic!("{name}: expected image cel");
                };
                assert_eq!((buf.width, buf.height), (5, 3), "{name}: canvas-sized");
                let off = ((2 * 5 + 4) * 4) as usize;
                let want: [u8; 4] = if name.starts_with("eraser") {
                    [0, 0, 0, 0]
                } else {
                    [0, 255, 0, 255]
                };
                assert_eq!(&buf.data[off..off + 4], &want, "{name}: paint landed");
            }
        }
    }

    #[test]
    fn group_or_tilemap_active_paints_into_the_lowest_image_layer() {
        let mut doc = Document::new(4, 4).expect("dims");
        // Bottom-up: image 7 (lowest), image 0, group 5, tilemap.
        doc.sprite
            .layers
            .insert(0, Layer::image(LayerId::new(7), "low"));
        doc.sprite.layers.push(Layer::group(LayerId::new(5), "grp"));
        let ts = doc.add_tileset("ts", 2, 2).expect("tileset");
        let tilemap = doc.add_tilemap_layer("tiles", ts).expect("tilemap");
        for (active, x) in [(5, 1), (tilemap, 2)] {
            doc.set_active_layer(active);
            assert_eq!(doc.paint_target_layer_id(), 7);
            drag(&mut doc, "pencil", 0xff0000ff, &[(x, 1)]).expect("paint");
            assert_eq!(
                cel_px(&doc, 7, x as u32, 1),
                [255, 0, 0, 255],
                "lowest image layer"
            );
            assert_eq!(
                cel_px(&doc, 0, x as u32, 1),
                [0, 0, 0, 0],
                "layer 0 untouched"
            );
        }
        // An active image layer takes the paint itself.
        doc.set_active_layer(0);
        drag(&mut doc, "pencil", 0x00ff00ff, &[(3, 3)]).expect("paint");
        assert_eq!(cel_px(&doc, 0, 3, 3), [0, 255, 0, 255]);
        assert_eq!(cel_px(&doc, 7, 3, 3), [0, 0, 0, 0]);
    }

    #[test]
    fn lines_and_shapes_off_canvas_paint_the_on_canvas_part_without_error() {
        let c = 0x336699ffu32;
        let painted = |doc: &Document, x: i32, y: i32| doc.pick_color(0, x, y).expect("pick") == c;

        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_line(-5, 3, 12, 3, c).expect("line");
        assert!(
            (0..8).all(|x| painted(&doc, x, 3)),
            "line across the canvas"
        );

        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_rectangle(-4, 2, 5, 12, c, true)
            .expect("filled rectangle");
        for y in 0..8 {
            for x in 0..8 {
                let inside = x <= 5 && y >= 2;
                assert_eq!(
                    painted(&doc, x, y),
                    inside,
                    "filled rectangle at ({x}, {y})"
                );
            }
        }

        let mut doc = Document::new(8, 8).expect("dims");
        doc.apply_rectangle(-4, 2, 5, 12, c, false)
            .expect("rectangle");
        assert!(painted(&doc, 0, 2) && painted(&doc, 5, 2) && painted(&doc, 5, 7));
        assert!(!painted(&doc, 1, 3), "interior");

        for fill in [false, true] {
            let mut doc = Document::new(8, 8).expect("dims");
            doc.apply_ellipse(-4, 1, 5, 6, c, fill).expect("ellipse");
            assert_eq!(painted(&doc, 1, 3), fill, "ellipse interior");
            assert!(
                painted(&doc, 5, 3) || painted(&doc, 5, 4),
                "right rim lands"
            );
        }

        for kind in ["rectangle", "rounded_rectangle", "ellipse", "polygon"] {
            let mut doc = Document::new(8, 8).expect("dims");
            doc.apply_shape(kind, -4, -4, 11, 11, "fill_outline", 2, c, c, 5.0)
                .expect(kind);
            assert!(painted(&doc, 3, 3), "{kind} centre");
        }
    }
}

#[cfg(test)]
mod live_count_tests {
    use super::*;

    #[test]
    fn open_document_count_follows_new_open_and_drop() {
        let before = open_document_count();
        let a = Document::new(2, 2).expect("new");
        let bytes = a.save_aseprite().expect("save");
        let b = Document::open_aseprite(&bytes).expect("open");
        assert_eq!(open_document_count(), before + 2);
        drop(a);
        assert_eq!(open_document_count(), before + 1);
        drop(b);
        assert_eq!(open_document_count(), before);
    }
}
