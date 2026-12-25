//! Commands and the undo / redo bus. See `docs/specs/pincel.md` §6.

mod add_frame;
mod add_layer;
mod add_slice;
mod add_tile;
mod add_tilemap_layer;
mod add_tileset;
mod batch;
mod bus;
mod clear_region;
mod dirty;
mod draw_dither_gradient;
mod draw_ellipse;
mod draw_line;
mod draw_rectangle;
mod draw_shape;
mod draw_text;
mod duplicate_layer;
mod error;
mod fill_region;
mod flatten_image;
mod history;
mod merge_down;
mod move_layer;
mod move_layer_to;
mod move_selection_content;
mod palette_ops;
mod paste_layer;
mod patch_cel;
mod pencil_stroke;
mod place_tile;
mod put_cel;
mod reframe_canvas;
mod remove_frame;
mod remove_layer;
mod remove_slice;
mod reorder_layer;
mod replace_cel_pixels;
mod rotate_cel;
mod rotsprite;
mod scale_image;
mod set_frame_duration;
mod set_grid;
mod set_layer_blend_mode;
mod set_layer_editable;
mod set_layer_name;
mod set_layer_opacity;
mod set_layer_private;
mod set_layer_visible;
mod set_pixel;
mod set_slice_key;
mod set_tile_pixel;
mod tag_ops;
mod transform_canvas;
mod transform_cel;
mod transform_support;

pub use add_frame::AddFrame;
pub use add_layer::AddLayer;
pub use add_slice::AddSlice;
pub use add_tile::AddTile;
pub use add_tilemap_layer::AddTilemapLayer;
pub use add_tileset::AddTileset;
pub use batch::CommandBatch;
pub use bus::{Bus, DEFAULT_HISTORY_CAP};
pub use clear_region::ClearRegion;
pub use dirty::DirtyRegion;
pub use draw_dither_gradient::{DitherMatrix, DrawDitherGradient, GradientKind};
pub use draw_ellipse::DrawEllipse;
pub use draw_line::DrawLine;
pub use draw_rectangle::DrawRectangle;
pub use draw_shape::{DrawShape, ShapeKind, ShapeMode, ShapeStyle};
pub use draw_text::{DrawText, TextAlign, TextStyle};
pub use duplicate_layer::DuplicateLayer;
pub use error::CommandError;
pub use fill_region::FillRegion;
pub use flatten_image::FlattenImage;
pub use history::HistoryKind;
pub use merge_down::MergeDown;
pub use move_layer::{MoveDirection, MoveLayer};
pub use move_layer_to::{LayerPlacement, MoveLayerTo};
pub use move_selection_content::MoveSelectionContent;
pub use palette_ops::{
    AddPaletteEntry, MovePaletteEntry, RemovePaletteEntry, ReplacePalette, SetPaletteColor,
};
pub(crate) use paste_layer::placement_above;
pub use paste_layer::{PasteLayer, PastedImage};
pub use patch_cel::{AddEmptyCel, PatchCel};
pub use pencil_stroke::{
    BrushShape, Ink, MAX_BRUSH_SIZE, MIN_BRUSH_SIZE, Mirror, PencilStroke, PixelBrush, Wrap,
};
pub use place_tile::PlaceTile;
pub use put_cel::PutCel;
pub use reframe_canvas::{Anchor, ReframeCanvas};
pub use remove_frame::RemoveFrame;
pub use remove_layer::RemoveLayer;
pub use remove_slice::RemoveSlice;
pub use reorder_layer::ReorderLayer;
pub use replace_cel_pixels::ReplaceCelPixels;
pub use rotate_cel::RotateCel;
pub use rotsprite::{ROTSPRITE_MAX_SIDE, RotateMethod};
pub use scale_image::ScaleImage;
pub use set_frame_duration::SetFrameDuration;
pub use set_grid::SetGrid;
pub use set_layer_blend_mode::SetLayerBlendMode;
pub use set_layer_editable::SetLayerEditable;
pub use set_layer_name::SetLayerName;
pub use set_layer_opacity::SetLayerOpacity;
pub use set_layer_private::SetLayerPrivate;
pub use set_layer_visible::SetLayerVisible;
pub use set_pixel::SetPixel;
pub use set_slice_key::SetSliceKey;
pub use set_tile_pixel::SetTilePixel;
pub use tag_ops::{AddTag, RemoveTag, SetTagDirection, SetTagName, SetTagRange};
pub use transform_canvas::TransformCanvas;
pub use transform_cel::TransformCel;
pub use transform_support::{Interpolation, Orientation};

use crate::document::{CelMap, Sprite};

/// A reversible mutation on a [`Sprite`] and its [`CelMap`].
///
/// Implementations are expected to record any state needed to undo their
/// effect during [`Command::apply`], so [`Command::revert`] can restore the
/// document precisely. See `docs/specs/pincel.md` §6.1.
pub trait Command {
    /// Apply the command, mutating the document and cel map in place.
    fn apply(&mut self, doc: &mut Sprite, cels: &mut CelMap) -> Result<(), CommandError>;

    /// Reverse a previously-applied command. Must be a no-op for a command
    /// that has not been applied (or that already failed).
    fn revert(&mut self, doc: &mut Sprite, cels: &mut CelMap);

    /// If this command can absorb `next` (e.g. consecutive pencil strokes
    /// inside one press-drag-release), update `self` to subsume both effects
    /// and return `true`. Default: no merging.
    fn merge(&mut self, _next: &Self) -> bool
    where
        Self: Sized,
    {
        false
    }

    /// Report what the most recent successful [`apply`](Self::apply) or
    /// [`revert`](Self::revert) changed. The bus relays this to consumers
    /// (the wasm event layer in particular) so the UI render adapter can
    /// pass it as `compose()`'s `dirty_hint` and blit only the dirty
    /// sub-rect (spec §4.3).
    ///
    /// Defaults to [`DirtyRegion::Canvas`] — safe-but-coarse for any
    /// command that has not yet been refined. The high-frequency paint
    /// commands override this in subsequent M12.3 slices.
    fn dirty_region(&self) -> DirtyRegion {
        DirtyRegion::Canvas
    }
}

/// Bus-level command variant. Each variant wraps a concrete [`Command`]
/// implementation; the enum dispatches `apply` / `revert` / `merge` in the
/// bus without trait-object overhead.
#[derive(Debug)]
pub enum AnyCommand {
    SetPixel(SetPixel),
    PencilStroke(PencilStroke),
    DrawLine(DrawLine),
    DrawRectangle(DrawRectangle),
    DrawEllipse(DrawEllipse),
    FillRegion(FillRegion),
    DrawDitherGradient(DrawDitherGradient),
    ClearRegion(ClearRegion),
    MoveSelectionContent(MoveSelectionContent),
    MoveLayer(MoveLayer),
    ReorderLayer(ReorderLayer),
    MoveLayerTo(MoveLayerTo),
    SetLayerEditable(SetLayerEditable),
    SetLayerPrivate(SetLayerPrivate),
    SetLayerName(SetLayerName),
    SetLayerVisible(SetLayerVisible),
    AddLayer(AddLayer),
    RemoveLayer(RemoveLayer),
    AddFrame(AddFrame),
    SetFrameDuration(SetFrameDuration),
    SetGrid(SetGrid),
    RemoveFrame(RemoveFrame),
    AddTag(AddTag),
    RemoveTag(RemoveTag),
    SetTagRange(SetTagRange),
    SetTagName(SetTagName),
    SetTagDirection(SetTagDirection),
    SetPaletteColor(SetPaletteColor),
    AddPaletteEntry(AddPaletteEntry),
    RemovePaletteEntry(RemovePaletteEntry),
    MovePaletteEntry(MovePaletteEntry),
    ReplacePalette(ReplacePalette),
    AddTileset(AddTileset),
    AddTile(AddTile),
    AddTilemapLayer(AddTilemapLayer),
    PlaceTile(PlaceTile),
    SetTilePixel(SetTilePixel),
    AddSlice(AddSlice),
    RemoveSlice(RemoveSlice),
    SetSliceKey(SetSliceKey),
    ReplaceCelPixels(ReplaceCelPixels),
    DuplicateLayer(DuplicateLayer),
    SetLayerOpacity(SetLayerOpacity),
    SetLayerBlendMode(SetLayerBlendMode),
    MergeDown(MergeDown),
    FlattenImage(FlattenImage),
    TransformCel(TransformCel),
    RotateCel(RotateCel),
    TransformCanvas(TransformCanvas),
    ReframeCanvas(ReframeCanvas),
    ScaleImage(ScaleImage),
    DrawShape(DrawShape),
    DrawText(DrawText),
    PutCel(PutCel),
    PatchCel(PatchCel),
    AddEmptyCel(AddEmptyCel),
    Batch(CommandBatch),
    PasteLayer(PasteLayer),
}

impl AnyCommand {
    pub(crate) fn apply(
        &mut self,
        doc: &mut Sprite,
        cels: &mut CelMap,
    ) -> Result<(), CommandError> {
        match self {
            Self::SetPixel(c) => c.apply(doc, cels),
            Self::PencilStroke(c) => c.apply(doc, cels),
            Self::DrawLine(c) => c.apply(doc, cels),
            Self::DrawRectangle(c) => c.apply(doc, cels),
            Self::DrawEllipse(c) => c.apply(doc, cels),
            Self::FillRegion(c) => c.apply(doc, cels),
            Self::DrawDitherGradient(c) => c.apply(doc, cels),
            Self::ClearRegion(c) => c.apply(doc, cels),
            Self::MoveSelectionContent(c) => c.apply(doc, cels),
            Self::MoveLayer(c) => c.apply(doc, cels),
            Self::ReorderLayer(c) => c.apply(doc, cels),
            Self::MoveLayerTo(c) => c.apply(doc, cels),
            Self::SetLayerEditable(c) => c.apply(doc, cels),
            Self::SetLayerPrivate(c) => c.apply(doc, cels),
            Self::SetLayerName(c) => c.apply(doc, cels),
            Self::SetLayerVisible(c) => c.apply(doc, cels),
            Self::AddLayer(c) => c.apply(doc, cels),
            Self::RemoveLayer(c) => c.apply(doc, cels),
            Self::AddFrame(c) => c.apply(doc, cels),
            Self::SetFrameDuration(c) => c.apply(doc, cels),
            Self::SetGrid(c) => c.apply(doc, cels),
            Self::RemoveFrame(c) => c.apply(doc, cels),
            Self::AddTag(c) => c.apply(doc, cels),
            Self::RemoveTag(c) => c.apply(doc, cels),
            Self::SetTagRange(c) => c.apply(doc, cels),
            Self::SetTagName(c) => c.apply(doc, cels),
            Self::SetTagDirection(c) => c.apply(doc, cels),
            Self::SetPaletteColor(c) => c.apply(doc, cels),
            Self::AddPaletteEntry(c) => c.apply(doc, cels),
            Self::RemovePaletteEntry(c) => c.apply(doc, cels),
            Self::MovePaletteEntry(c) => c.apply(doc, cels),
            Self::ReplacePalette(c) => c.apply(doc, cels),
            Self::AddTileset(c) => c.apply(doc, cels),
            Self::AddTile(c) => c.apply(doc, cels),
            Self::AddTilemapLayer(c) => c.apply(doc, cels),
            Self::PlaceTile(c) => c.apply(doc, cels),
            Self::SetTilePixel(c) => c.apply(doc, cels),
            Self::AddSlice(c) => c.apply(doc, cels),
            Self::RemoveSlice(c) => c.apply(doc, cels),
            Self::SetSliceKey(c) => c.apply(doc, cels),
            Self::ReplaceCelPixels(c) => c.apply(doc, cels),
            Self::DrawText(c) => c.apply(doc, cels),
            Self::DrawShape(c) => c.apply(doc, cels),
            Self::ScaleImage(c) => c.apply(doc, cels),
            Self::ReframeCanvas(c) => c.apply(doc, cels),
            Self::TransformCanvas(c) => c.apply(doc, cels),
            Self::TransformCel(c) => c.apply(doc, cels),
            Self::RotateCel(c) => c.apply(doc, cels),
            Self::SetLayerOpacity(c) => c.apply(doc, cels),
            Self::SetLayerBlendMode(c) => c.apply(doc, cels),
            Self::MergeDown(c) => c.apply(doc, cels),
            Self::FlattenImage(c) => c.apply(doc, cels),
            Self::DuplicateLayer(c) => c.apply(doc, cels),
            Self::PutCel(c) => c.apply(doc, cels),
            Self::PatchCel(c) => c.apply(doc, cels),
            Self::AddEmptyCel(c) => c.apply(doc, cels),
            Self::Batch(c) => c.apply(doc, cels),
            Self::PasteLayer(c) => c.apply(doc, cels),
        }
    }

    pub(crate) fn revert(&mut self, doc: &mut Sprite, cels: &mut CelMap) {
        match self {
            Self::SetPixel(c) => c.revert(doc, cels),
            Self::PencilStroke(c) => c.revert(doc, cels),
            Self::DrawLine(c) => c.revert(doc, cels),
            Self::DrawRectangle(c) => c.revert(doc, cels),
            Self::DrawEllipse(c) => c.revert(doc, cels),
            Self::FillRegion(c) => c.revert(doc, cels),
            Self::DrawDitherGradient(c) => c.revert(doc, cels),
            Self::ClearRegion(c) => c.revert(doc, cels),
            Self::MoveSelectionContent(c) => c.revert(doc, cels),
            Self::MoveLayer(c) => c.revert(doc, cels),
            Self::ReorderLayer(c) => c.revert(doc, cels),
            Self::MoveLayerTo(c) => c.revert(doc, cels),
            Self::SetLayerEditable(c) => c.revert(doc, cels),
            Self::SetLayerPrivate(c) => c.revert(doc, cels),
            Self::SetLayerName(c) => c.revert(doc, cels),
            Self::SetLayerVisible(c) => c.revert(doc, cels),
            Self::AddLayer(c) => c.revert(doc, cels),
            Self::RemoveLayer(c) => c.revert(doc, cels),
            Self::AddFrame(c) => c.revert(doc, cels),
            Self::SetFrameDuration(c) => c.revert(doc, cels),
            Self::SetGrid(c) => c.revert(doc, cels),
            Self::RemoveFrame(c) => c.revert(doc, cels),
            Self::AddTag(c) => c.revert(doc, cels),
            Self::RemoveTag(c) => c.revert(doc, cels),
            Self::SetTagRange(c) => c.revert(doc, cels),
            Self::SetTagName(c) => c.revert(doc, cels),
            Self::SetTagDirection(c) => c.revert(doc, cels),
            Self::SetPaletteColor(c) => c.revert(doc, cels),
            Self::AddPaletteEntry(c) => c.revert(doc, cels),
            Self::RemovePaletteEntry(c) => c.revert(doc, cels),
            Self::MovePaletteEntry(c) => c.revert(doc, cels),
            Self::ReplacePalette(c) => c.revert(doc, cels),
            Self::AddTileset(c) => c.revert(doc, cels),
            Self::AddTile(c) => c.revert(doc, cels),
            Self::AddTilemapLayer(c) => c.revert(doc, cels),
            Self::PlaceTile(c) => c.revert(doc, cels),
            Self::SetTilePixel(c) => c.revert(doc, cels),
            Self::AddSlice(c) => c.revert(doc, cels),
            Self::RemoveSlice(c) => c.revert(doc, cels),
            Self::SetSliceKey(c) => c.revert(doc, cels),
            Self::ReplaceCelPixels(c) => c.revert(doc, cels),
            Self::DrawText(c) => c.revert(doc, cels),
            Self::DrawShape(c) => c.revert(doc, cels),
            Self::ScaleImage(c) => c.revert(doc, cels),
            Self::ReframeCanvas(c) => c.revert(doc, cels),
            Self::TransformCanvas(c) => c.revert(doc, cels),
            Self::TransformCel(c) => c.revert(doc, cels),
            Self::RotateCel(c) => c.revert(doc, cels),
            Self::SetLayerOpacity(c) => c.revert(doc, cels),
            Self::SetLayerBlendMode(c) => c.revert(doc, cels),
            Self::MergeDown(c) => c.revert(doc, cels),
            Self::FlattenImage(c) => c.revert(doc, cels),
            Self::DuplicateLayer(c) => c.revert(doc, cels),
            Self::PutCel(c) => c.revert(doc, cels),
            Self::PatchCel(c) => c.revert(doc, cels),
            Self::AddEmptyCel(c) => c.revert(doc, cels),
            Self::Batch(c) => c.revert(doc, cels),
            Self::PasteLayer(c) => c.revert(doc, cels),
        }
    }

    pub(crate) fn merge(&mut self, next: &Self) -> bool {
        match (self, next) {
            (Self::SetPixel(a), Self::SetPixel(b)) => a.merge(b),
            (Self::DrawLine(a), Self::DrawLine(b)) => a.merge(b),
            (Self::DrawRectangle(a), Self::DrawRectangle(b)) => a.merge(b),
            (Self::DrawEllipse(a), Self::DrawEllipse(b)) => a.merge(b),
            (Self::FillRegion(a), Self::FillRegion(b)) => a.merge(b),
            (Self::DrawDitherGradient(a), Self::DrawDitherGradient(b)) => a.merge(b),
            (Self::MoveSelectionContent(a), Self::MoveSelectionContent(b)) => a.merge(b),
            (Self::AddLayer(a), Self::AddLayer(b)) => a.merge(b),
            (Self::AddFrame(a), Self::AddFrame(b)) => a.merge(b),
            (Self::SetFrameDuration(a), Self::SetFrameDuration(b)) => a.merge(b),
            (Self::SetTagRange(a), Self::SetTagRange(b)) => a.merge(b),
            (Self::SetTagName(a), Self::SetTagName(b)) => a.merge(b),
            (Self::SetPaletteColor(a), Self::SetPaletteColor(b)) => a.merge(b),
            (Self::AddTileset(a), Self::AddTileset(b)) => a.merge(b),
            (Self::AddTile(a), Self::AddTile(b)) => a.merge(b),
            (Self::AddTilemapLayer(a), Self::AddTilemapLayer(b)) => a.merge(b),
            (Self::PlaceTile(a), Self::PlaceTile(b)) => a.merge(b),
            (Self::SetTilePixel(a), Self::SetTilePixel(b)) => a.merge(b),
            (Self::AddSlice(a), Self::AddSlice(b)) => a.merge(b),
            (Self::RemoveSlice(a), Self::RemoveSlice(b)) => a.merge(b),
            (Self::SetSliceKey(a), Self::SetSliceKey(b)) => a.merge(b),
            (Self::SetLayerOpacity(a), Self::SetLayerOpacity(b)) => a.merge(b),
            _ => false,
        }
    }

    /// `true` for an applied one-shot paint command (fill, shape, text,
    /// gradient) that wrote no pixel, which [`Bus::execute`] keeps off the
    /// undo stack. Strokes and structural commands are never reported:
    /// a stroke's first segment opens its gesture even when it misses, and
    /// structural commands report [`DirtyRegion::None`] for changes the
    /// composite does not show.
    pub(crate) fn wrote_no_pixel(&self) -> bool {
        matches!(
            self,
            Self::FillRegion(_)
                | Self::DrawShape(_)
                | Self::DrawText(_)
                | Self::DrawDitherGradient(_)
        ) && self.dirty_region().is_none()
    }

    /// The history kind this command reports when the caller names none
    /// ([`Bus::execute`]): the action the command type stands for. Commands
    /// several actions share — whole-cel writes, batches, region clears —
    /// report their most common maker; hosts name the others through
    /// [`Bus::execute_as`] (`docs/specs/history-panel.md` AC-15). Read it
    /// before `apply`: an [`AddLayer`] hands its layer over on apply.
    pub fn kind(&self) -> HistoryKind {
        use HistoryKind as K;
        match self {
            Self::SetPixel(_) => K::Pencil,
            Self::PencilStroke(c) => c.history_kind(),
            Self::DrawLine(_) => K::Line,
            Self::DrawRectangle(_) => K::Rectangle,
            Self::DrawEllipse(_) => K::Ellipse,
            Self::FillRegion(_) => K::Fill,
            Self::DrawDitherGradient(_) => K::Gradient,
            Self::ClearRegion(_) => K::DeleteSelection,
            Self::MoveSelectionContent(_) => K::MoveSelection,
            Self::MoveLayer(_) | Self::ReorderLayer(_) | Self::MoveLayerTo(_) => K::MoveLayer,
            Self::SetLayerEditable(_) => K::LayerLock,
            Self::SetLayerPrivate(_) => K::LayerPrivate,
            Self::SetLayerName(_) => K::RenameLayer,
            Self::SetLayerVisible(_) => K::LayerVisibility,
            Self::AddLayer(c) => c.history_kind(),
            Self::RemoveLayer(_) => K::DeleteLayer,
            Self::AddFrame(_) => K::AddFrame,
            Self::SetFrameDuration(_) => K::FrameDuration,
            Self::SetGrid(_) => K::Grid,
            Self::RemoveFrame(_) => K::DeleteFrame,
            Self::AddTag(_) => K::AddTag,
            Self::RemoveTag(_) => K::DeleteTag,
            Self::SetTagRange(_) => K::TagRange,
            Self::SetTagName(_) => K::RenameTag,
            Self::SetTagDirection(_) => K::TagDirection,
            Self::SetPaletteColor(_) => K::PaletteColor,
            Self::AddPaletteEntry(_) => K::AddPaletteEntry,
            Self::RemovePaletteEntry(_) => K::DeletePaletteEntry,
            Self::MovePaletteEntry(_) => K::MovePaletteEntry,
            Self::ReplacePalette(_) => K::LoadPalette,
            Self::AddTileset(_) => K::AddTileset,
            Self::AddTile(_) => K::AddTile,
            Self::AddTilemapLayer(_) => K::AddTilemapLayer,
            Self::PlaceTile(_) => K::PlaceTile,
            Self::SetTilePixel(_) => K::TilePixel,
            Self::AddSlice(_) => K::AddSlice,
            Self::RemoveSlice(_) => K::DeleteSlice,
            Self::SetSliceKey(_) => K::SliceKey,
            Self::ReplaceCelPixels(_)
            | Self::PutCel(_)
            | Self::PatchCel(_)
            | Self::AddEmptyCel(_) => K::DrawPixels,
            Self::DuplicateLayer(_) => K::DuplicateLayer,
            Self::SetLayerOpacity(_) => K::LayerOpacity,
            Self::SetLayerBlendMode(_) => K::LayerBlendMode,
            Self::MergeDown(_) => K::MergeDown,
            Self::FlattenImage(_) => K::FlattenImage,
            Self::TransformCel(c) => c.history_kind(),
            Self::TransformCanvas(c) => c.history_kind(),
            Self::ReframeCanvas(_) => K::ResizeCanvas,
            Self::ScaleImage(_) => K::ScaleImage,
            Self::RotateCel(_) => K::RotateLayer,
            Self::DrawShape(c) => c.history_kind(),
            Self::DrawText(_) => K::Text,
            Self::Batch(c) => c.first_kind().unwrap_or(K::DrawPixels),
            Self::PasteLayer(_) => K::Paste,
        }
    }

    /// Forward [`Command::dirty_region`] through the enum dispatch so the
    /// bus can surface a per-command dirty rect to its callers.
    pub fn dirty_region(&self) -> DirtyRegion {
        match self {
            Self::SetPixel(c) => c.dirty_region(),
            Self::PencilStroke(c) => c.dirty_region(),
            Self::DrawLine(c) => c.dirty_region(),
            Self::DrawRectangle(c) => c.dirty_region(),
            Self::DrawEllipse(c) => c.dirty_region(),
            Self::FillRegion(c) => c.dirty_region(),
            Self::DrawDitherGradient(c) => c.dirty_region(),
            Self::ClearRegion(c) => c.dirty_region(),
            Self::MoveSelectionContent(c) => c.dirty_region(),
            Self::MoveLayer(c) => c.dirty_region(),
            Self::ReorderLayer(c) => c.dirty_region(),
            Self::MoveLayerTo(c) => c.dirty_region(),
            Self::SetLayerEditable(c) => c.dirty_region(),
            Self::SetLayerPrivate(c) => c.dirty_region(),
            Self::SetLayerName(c) => c.dirty_region(),
            Self::SetLayerVisible(c) => c.dirty_region(),
            Self::AddLayer(c) => c.dirty_region(),
            Self::RemoveLayer(c) => c.dirty_region(),
            Self::AddFrame(c) => c.dirty_region(),
            Self::SetFrameDuration(c) => c.dirty_region(),
            Self::SetGrid(c) => c.dirty_region(),
            Self::RemoveFrame(c) => c.dirty_region(),
            Self::AddTag(c) => c.dirty_region(),
            Self::RemoveTag(c) => c.dirty_region(),
            Self::SetTagRange(c) => c.dirty_region(),
            Self::SetTagName(c) => c.dirty_region(),
            Self::SetTagDirection(c) => c.dirty_region(),
            Self::SetPaletteColor(c) => c.dirty_region(),
            Self::AddPaletteEntry(c) => c.dirty_region(),
            Self::RemovePaletteEntry(c) => c.dirty_region(),
            Self::MovePaletteEntry(c) => c.dirty_region(),
            Self::ReplacePalette(c) => c.dirty_region(),
            Self::AddTileset(c) => c.dirty_region(),
            Self::AddTile(c) => c.dirty_region(),
            Self::AddTilemapLayer(c) => c.dirty_region(),
            Self::PlaceTile(c) => c.dirty_region(),
            Self::SetTilePixel(c) => c.dirty_region(),
            Self::AddSlice(c) => c.dirty_region(),
            Self::RemoveSlice(c) => c.dirty_region(),
            Self::SetSliceKey(c) => c.dirty_region(),
            Self::ReplaceCelPixels(c) => c.dirty_region(),
            Self::DrawText(c) => c.dirty_region(),
            Self::DrawShape(c) => c.dirty_region(),
            Self::ScaleImage(c) => c.dirty_region(),
            Self::ReframeCanvas(c) => c.dirty_region(),
            Self::TransformCanvas(c) => c.dirty_region(),
            Self::TransformCel(c) => c.dirty_region(),
            Self::RotateCel(c) => c.dirty_region(),
            Self::SetLayerOpacity(c) => c.dirty_region(),
            Self::SetLayerBlendMode(c) => c.dirty_region(),
            Self::MergeDown(c) => c.dirty_region(),
            Self::FlattenImage(c) => c.dirty_region(),
            Self::DuplicateLayer(c) => c.dirty_region(),
            Self::PutCel(c) => c.dirty_region(),
            Self::PatchCel(c) => c.dirty_region(),
            Self::AddEmptyCel(c) => c.dirty_region(),
            Self::Batch(c) => c.dirty_region(),
            Self::PasteLayer(c) => c.dirty_region(),
        }
    }
}

impl From<SetGrid> for AnyCommand {
    fn from(c: SetGrid) -> Self {
        Self::SetGrid(c)
    }
}

impl From<PasteLayer> for AnyCommand {
    fn from(c: PasteLayer) -> Self {
        Self::PasteLayer(c)
    }
}

impl From<PatchCel> for AnyCommand {
    fn from(c: PatchCel) -> Self {
        Self::PatchCel(c)
    }
}

impl From<AddEmptyCel> for AnyCommand {
    fn from(c: AddEmptyCel) -> Self {
        Self::AddEmptyCel(c)
    }
}

impl From<PutCel> for AnyCommand {
    fn from(c: PutCel) -> Self {
        Self::PutCel(c)
    }
}

impl From<CommandBatch> for AnyCommand {
    fn from(c: CommandBatch) -> Self {
        Self::Batch(c)
    }
}

impl From<RemoveFrame> for AnyCommand {
    fn from(c: RemoveFrame) -> Self {
        Self::RemoveFrame(c)
    }
}

impl From<AddTag> for AnyCommand {
    fn from(c: AddTag) -> Self {
        Self::AddTag(c)
    }
}

impl From<RemoveTag> for AnyCommand {
    fn from(c: RemoveTag) -> Self {
        Self::RemoveTag(c)
    }
}

impl From<SetTagRange> for AnyCommand {
    fn from(c: SetTagRange) -> Self {
        Self::SetTagRange(c)
    }
}

impl From<SetTagName> for AnyCommand {
    fn from(c: SetTagName) -> Self {
        Self::SetTagName(c)
    }
}

impl From<SetTagDirection> for AnyCommand {
    fn from(c: SetTagDirection) -> Self {
        Self::SetTagDirection(c)
    }
}

impl From<SetPaletteColor> for AnyCommand {
    fn from(c: SetPaletteColor) -> Self {
        Self::SetPaletteColor(c)
    }
}

impl From<AddPaletteEntry> for AnyCommand {
    fn from(c: AddPaletteEntry) -> Self {
        Self::AddPaletteEntry(c)
    }
}

impl From<RemovePaletteEntry> for AnyCommand {
    fn from(c: RemovePaletteEntry) -> Self {
        Self::RemovePaletteEntry(c)
    }
}

impl From<ReplacePalette> for AnyCommand {
    fn from(c: ReplacePalette) -> Self {
        Self::ReplacePalette(c)
    }
}

impl From<MovePaletteEntry> for AnyCommand {
    fn from(c: MovePaletteEntry) -> Self {
        Self::MovePaletteEntry(c)
    }
}

impl From<SetPixel> for AnyCommand {
    fn from(c: SetPixel) -> Self {
        Self::SetPixel(c)
    }
}

impl From<PencilStroke> for AnyCommand {
    fn from(c: PencilStroke) -> Self {
        Self::PencilStroke(c)
    }
}

impl From<DrawLine> for AnyCommand {
    fn from(c: DrawLine) -> Self {
        Self::DrawLine(c)
    }
}

impl From<DrawRectangle> for AnyCommand {
    fn from(c: DrawRectangle) -> Self {
        Self::DrawRectangle(c)
    }
}

impl From<DrawEllipse> for AnyCommand {
    fn from(c: DrawEllipse) -> Self {
        Self::DrawEllipse(c)
    }
}

impl From<DrawDitherGradient> for AnyCommand {
    fn from(c: DrawDitherGradient) -> Self {
        Self::DrawDitherGradient(c)
    }
}

impl From<FillRegion> for AnyCommand {
    fn from(c: FillRegion) -> Self {
        Self::FillRegion(c)
    }
}

impl From<MoveSelectionContent> for AnyCommand {
    fn from(c: MoveSelectionContent) -> Self {
        Self::MoveSelectionContent(c)
    }
}

impl From<MoveLayer> for AnyCommand {
    fn from(c: MoveLayer) -> Self {
        Self::MoveLayer(c)
    }
}

impl From<SetLayerVisible> for AnyCommand {
    fn from(c: SetLayerVisible) -> Self {
        Self::SetLayerVisible(c)
    }
}

impl From<MoveLayerTo> for AnyCommand {
    fn from(c: MoveLayerTo) -> Self {
        Self::MoveLayerTo(c)
    }
}

impl From<ReorderLayer> for AnyCommand {
    fn from(c: ReorderLayer) -> Self {
        Self::ReorderLayer(c)
    }
}

impl From<SetLayerEditable> for AnyCommand {
    fn from(c: SetLayerEditable) -> Self {
        Self::SetLayerEditable(c)
    }
}

impl From<SetLayerPrivate> for AnyCommand {
    fn from(c: SetLayerPrivate) -> Self {
        Self::SetLayerPrivate(c)
    }
}

impl From<SetLayerName> for AnyCommand {
    fn from(c: SetLayerName) -> Self {
        Self::SetLayerName(c)
    }
}

impl From<AddLayer> for AnyCommand {
    fn from(c: AddLayer) -> Self {
        Self::AddLayer(c)
    }
}

impl From<RemoveLayer> for AnyCommand {
    fn from(c: RemoveLayer) -> Self {
        Self::RemoveLayer(c)
    }
}

impl From<ClearRegion> for AnyCommand {
    fn from(c: ClearRegion) -> Self {
        Self::ClearRegion(c)
    }
}

impl From<AddFrame> for AnyCommand {
    fn from(c: AddFrame) -> Self {
        Self::AddFrame(c)
    }
}

impl From<SetFrameDuration> for AnyCommand {
    fn from(c: SetFrameDuration) -> Self {
        Self::SetFrameDuration(c)
    }
}

impl From<AddTileset> for AnyCommand {
    fn from(c: AddTileset) -> Self {
        Self::AddTileset(c)
    }
}

impl From<AddTile> for AnyCommand {
    fn from(c: AddTile) -> Self {
        Self::AddTile(c)
    }
}

impl From<PlaceTile> for AnyCommand {
    fn from(c: PlaceTile) -> Self {
        Self::PlaceTile(c)
    }
}

impl From<AddTilemapLayer> for AnyCommand {
    fn from(c: AddTilemapLayer) -> Self {
        Self::AddTilemapLayer(c)
    }
}

impl From<SetTilePixel> for AnyCommand {
    fn from(c: SetTilePixel) -> Self {
        Self::SetTilePixel(c)
    }
}

impl From<AddSlice> for AnyCommand {
    fn from(c: AddSlice) -> Self {
        Self::AddSlice(c)
    }
}

impl From<RemoveSlice> for AnyCommand {
    fn from(c: RemoveSlice) -> Self {
        Self::RemoveSlice(c)
    }
}

impl From<SetSliceKey> for AnyCommand {
    fn from(c: SetSliceKey) -> Self {
        Self::SetSliceKey(c)
    }
}

impl From<ReplaceCelPixels> for AnyCommand {
    fn from(c: ReplaceCelPixels) -> Self {
        Self::ReplaceCelPixels(c)
    }
}

impl From<DuplicateLayer> for AnyCommand {
    fn from(c: DuplicateLayer) -> Self {
        Self::DuplicateLayer(c)
    }
}

impl From<FlattenImage> for AnyCommand {
    fn from(c: FlattenImage) -> Self {
        Self::FlattenImage(c)
    }
}

impl From<MergeDown> for AnyCommand {
    fn from(c: MergeDown) -> Self {
        Self::MergeDown(c)
    }
}

impl From<SetLayerBlendMode> for AnyCommand {
    fn from(c: SetLayerBlendMode) -> Self {
        Self::SetLayerBlendMode(c)
    }
}

impl From<SetLayerOpacity> for AnyCommand {
    fn from(c: SetLayerOpacity) -> Self {
        Self::SetLayerOpacity(c)
    }
}

impl From<TransformCel> for AnyCommand {
    fn from(c: TransformCel) -> Self {
        Self::TransformCel(c)
    }
}

impl From<RotateCel> for AnyCommand {
    fn from(c: RotateCel) -> Self {
        Self::RotateCel(c)
    }
}

impl From<TransformCanvas> for AnyCommand {
    fn from(c: TransformCanvas) -> Self {
        Self::TransformCanvas(c)
    }
}

impl From<ReframeCanvas> for AnyCommand {
    fn from(c: ReframeCanvas) -> Self {
        Self::ReframeCanvas(c)
    }
}

impl From<ScaleImage> for AnyCommand {
    fn from(c: ScaleImage) -> Self {
        Self::ScaleImage(c)
    }
}

impl From<DrawShape> for AnyCommand {
    fn from(c: DrawShape) -> Self {
        Self::DrawShape(c)
    }
}

impl From<DrawText> for AnyCommand {
    fn from(c: DrawText) -> Self {
        Self::DrawText(c)
    }
}
