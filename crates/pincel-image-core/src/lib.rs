//! # pincel-image-core
//!
//! Pure logic core for the Fineliner image editor: document model, color and
//! blend modes, geometry, commands/undo, compositing, codecs, and tools.
//!
//! This crate has **no platform dependencies** — no async runtime, no
//! `wasm-bindgen`, no Tauri. It is `std`-only and safe to compile to
//! `wasm32-unknown-unknown`. See `CLAUDE.md` §5.1.

#![forbid(unsafe_code)]

pub mod codec;
pub mod color;
pub mod command;
pub mod document;
pub mod error;
pub mod generate;
pub mod geometry;
pub mod jobs;
mod par;
pub mod render;
pub mod selection;
pub mod tools;
pub mod transform;

pub use color::{BlendMode, Color};
pub use command::{
    AddGroup, AddLayer, Anchor, AutoCrop, BoxShape, CanvasRotation, Command, CommandBus,
    CropToSelection, DuplicateLayer, FlattenImage, FlipCanvas, LIVE_REACH, LayerTransform,
    LiveEdit, LiveGradient, LiveObject, LiveParams, LiveShape, LiveShapeKind, LiveTransform,
    MergeDown, MergeGroup, MergeVisible, MoveLayer, MoveLayerTo, PasteLayer, RemoveLayer,
    RenameLayer, ResizeCanvas, RotateCanvas, RotateLayer90, ScaleImage, SetLayerBlendMode,
    SetLayerLocked, SetLayerOpacity, SetLayerPrivate, SetLayerVisible, SetPixels, SetSelection,
    TransformLayer, TransformLift, TransformSettings, UndoStack, auto_crop_rect,
};
pub use document::{
    CanvasSize, ColorProfile, Document, DocumentMetadata, GenerationInfo, ImageBuffer, Layer,
    LayerKind, LayerPlacement, MAX_CANVAS_DIM, MAX_LAYERS, MIN_CANVAS_DIM,
};
pub use error::DocumentError;
pub use geometry::{Point, Rect, Size};
pub use render::{ComposeSplit, RenderCache, compose, compose_over, compose_region, compose_split};
pub use selection::{SelectionMask, SelectionMode, apply_mode, magic_wand, masked_region};
pub use tools::{
    Blend, Brush, BrushShape, CloneSnapshot, CloneStamp, Curve, CurveLine, DEFAULT_BRUSH_ANGLE,
    DashPattern, Eraser, EraserMode, Eyedropper, Fill, FillOptions, FontFace, Gradient,
    GradientChannel, GradientKind, LineCap, MAX_LINE_POINTS, Move, OverwriteMemory, PenSamples,
    Pencil, PressureDynamics, Recolor, RecolorOrigins, STAR_INNER_RATIO, STAR_POINTS, SampleSize,
    SampleSource, Shape, ShapeMode, ShapeStyle, Shapes, Smudge, SmudgeCarry, Text, TextAlign,
    TextLayout, TextStyle, box_outline, copy_selection, delete_selection, fill_selection,
};
pub use transform::{
    Interpolation, flip_horizontal, flip_vertical, rotate_90_ccw, rotate_90_cw, rotate_180, scale,
};
