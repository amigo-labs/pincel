//! Private layers (docs/specs/agent-private-layers.md): the one checkpoint
//! between an agent's call and the document. The user marks a layer or
//! group private; from then on no tool shows it, names it, changes it or
//! bakes it into another layer.
//!
//! Every tool has a [`Rule`]; [`crate::call`] applies it before the tool
//! runs. Tools that read or paint pixels run with the private layers
//! hidden, which every composite honors; they cannot reach a private layer
//! directly, because naming one is refused first. Tools that change the
//! layer stack or the whole canvas run on the document as it is — they
//! return no pixels, and their undo steps must hold the real visibility.

use pincel_core::{ColorMode, FrameIndex, LayerId, LayerKind};
use pincel_image_core::command::{Command, SetLayerVisible};
use serde_json::json;

use crate::args::Args;
use crate::image::ImageDoc;
use crate::workspace::{Doc, Entry};
use crate::{AgentError, ToolOutput, Workspace};

/// The name agents get for every private layer (AC-08).
pub(crate) const PRIVATE_NAME: &str = "Private layer";

/// How a tool behaves on a document with private layers. Whatever the
/// rule, a private layer named as `layer`, `parent` or `target`, and a
/// `tileset` a private layer shows, are refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    /// Shows no layer pixels: runs as it is.
    Free,
    /// Reads the composed image: runs without the private layers and
    /// reports how many were left out (AC-05).
    Composite,
    /// Reads or paints one layer, the active one by default: private
    /// layers are hidden from sampling (AC-06, AC-07).
    Target,
    /// Changes the stack around `layer` and its subtree (AC-09).
    Subtree,
    /// Merges `layer` into the one below it (AC-09).
    MergeDown,
    /// Adds a layer, by default beside the active one.
    Insert,
    /// Writes the document to a file: flat formats are refused (AC-10).
    Save,
    /// Deletes a frame: refused when a private layer has content on it.
    RemoveFrame,
    /// Changes a palette color: refused in an indexed document, where it
    /// recolors the pixels of every layer.
    Recolor,
    /// Never runs beside a private layer, for the reason given.
    Refused(&'static str),
}

/// The rule of the tool `name` for a call with `args`; `None` for a tool
/// nobody decided about, which [`guard`] refuses (AC-14).
pub(crate) fn rule(name: &str, args: &Args) -> Option<Rule> {
    Some(match name {
        "doc.new"
        | "doc.open"
        | "doc.list"
        | "doc.info"
        | "doc.close"
        | "layer.list"
        | "layer.set"
        | "layer.move"
        | "frame.list"
        | "frame.add"
        | "frame.set_duration"
        | "tag.list"
        | "tag.add"
        | "tag.set"
        | "tag.remove"
        | "palette.get"
        | "palette.set"
        | "palette.load_preset"
        | "palette.add_entry"
        | "palette.remove_entry"
        | "palette.move_entry"
        | "palette.import"
        | "palette.export"
        | "slice.list"
        | "slice.add"
        | "slice.remove"
        | "slice.set_key"
        | "tileset.list"
        | "tileset.add"
        | "tile.add"
        | "tile.read_pixels"
        | "tile.set_pixels"
        | "grid.set"
        | "font.list"
        | "select.rect"
        | "select.ellipse"
        | "select.polygon"
        | "select.all"
        | "select.clear"
        | "select.invert"
        | "select.expand"
        | "select.contract"
        | "select.feather"
        | "select.get"
        | "select.move"
        | "canvas.resize"
        | "image.scale"
        | "image.crop_to_selection"
        | "image.flip"
        | "image.rotate" => Rule::Free,
        "doc.preview" | "export.png" | "export.sheet" | "export.apng" | "export.gif"
        | "export.svg" | "export.jpeg" | "export.bmp" | "export.tiff" | "export.webp" => {
            Rule::Composite
        }
        "doc.read_pixels" if args.get("layer").is_none() => Rule::Composite,
        "export.selection" if args.bool("merged") == Some(true) => Rule::Composite,
        "select.wand" if args.str("sample") == Some("all_layers") => Rule::Composite,
        "doc.read_pixels"
        | "export.selection"
        | "select.wand"
        | "select.delete"
        | "select.fill"
        | "select.move_content"
        | "draw.pixels"
        | "draw.line"
        | "draw.rect"
        | "draw.ellipse"
        | "draw.fill"
        | "draw.clear"
        | "draw.clone"
        | "draw.stroke"
        | "draw.strokes"
        | "draw.recolor"
        | "draw.smudge"
        | "draw.shape"
        | "draw.text"
        | "draw.gradient"
        | "adjust.apply"
        | "effect.apply"
        | "layer.flip"
        | "layer.rotate"
        | "layer.translate"
        | "tilemap.get"
        | "tilemap.place" => Rule::Target,
        "layer.remove" | "layer.duplicate" | "layer.merge_group" => Rule::Subtree,
        "layer.merge_down" => Rule::MergeDown,
        "layer.add" | "layer.import" => Rule::Insert,
        "doc.save" => Rule::Save,
        "frame.remove" => Rule::RemoveFrame,
        "palette.set_entry" => Rule::Recolor,
        "layer.merge_visible" | "layer.flatten" => {
            Rule::Refused("it would bake the private layer into another one")
        }
        "doc.undo" | "doc.redo" => {
            Rule::Refused("an earlier or later state may show what the user keeps private")
        }
        "image.auto_crop" => Rule::Refused("the crop would depend on the private layer"),
        _ => return None,
    })
}

/// What [`guard`] did to the document, to be undone after the tool ran.
#[derive(Default)]
pub(crate) struct Hidden {
    doc: Option<String>,
    image: Vec<SetLayerVisible>,
    pixel: Vec<LayerId>,
    /// Private layers a composite left out.
    omitted: Option<usize>,
}

/// Apply the tool's rule before it runs: refuse the call, or hide the
/// private layers for its duration. The caller hands the result to
/// [`release`] whatever the tool returned.
pub(crate) fn guard(ws: &mut Workspace, name: &str, args: &Args) -> Result<Hidden, AgentError> {
    let mut hidden = Hidden::default();
    // Without a target document the tool reports its own error.
    let Ok(id) = ws.resolve(args) else {
        return Ok(hidden);
    };
    let Some(entry) = ws.entry_mut(&id) else {
        return Ok(hidden);
    };
    let layers = match entry {
        Entry::Image(d) => Layers::image(d),
        Entry::Pixel(d) => Layers::pixel(d),
    };
    if !layers.any() {
        return Ok(hidden);
    }
    let rule = rule(name, args).unwrap_or(Rule::Refused(
        "this tool has no rule for private layers yet",
    ));
    layers.check(name, rule, args)?;
    match (rule, &*entry) {
        (Rule::Save, _) => check_save(entry, args)?,
        (Rule::RemoveFrame, Entry::Pixel(d)) => check_remove_frame(d, args)?,
        (Rule::Recolor, Entry::Pixel(d)) if d.sprite.color_mode != ColorMode::Rgba => {
            return Err(AgentError::tool(
                "`palette.set_entry` is not available while the indexed document has a private layer: the new color would show in its pixels too",
            ));
        }
        _ => {}
    }
    if matches!(rule, Rule::Composite | Rule::Target) {
        match entry {
            Entry::Image(d) => {
                for (i, l) in layers.0.iter().enumerate().filter(|(_, l)| l.private) {
                    debug_assert_eq!(d.layer_id(i), l.id);
                    let mut hide = SetLayerVisible::new(i, false);
                    // Applied past the undo stack and reverted in `release`.
                    hide.apply(&mut d.bus.document)
                        .map_err(crate::image::core_err)?;
                    hidden.image.push(hide);
                }
            }
            Entry::Pixel(d) => {
                for l in layers.0.iter().filter(|l| l.private) {
                    let id = LayerId::new(l.id);
                    if let Some(layer) = d.sprite.layer_mut(id)
                        && std::mem::replace(&mut layer.visible, false)
                    {
                        hidden.pixel.push(id);
                    }
                }
            }
        }
        if rule == Rule::Composite {
            hidden.omitted = Some(layers.0.iter().filter(|l| l.private && !l.group).count());
        }
        hidden.doc = Some(id);
    }
    Ok(hidden)
}

/// Give the private layers their visibility back and tell the agent what a
/// composite left out.
pub(crate) fn release(
    ws: &mut Workspace,
    hidden: Hidden,
    result: Result<ToolOutput, AgentError>,
) -> Result<ToolOutput, AgentError> {
    let entry = hidden.doc.as_deref().and_then(|id| ws.entry_mut(id));
    match entry {
        Some(Entry::Image(d)) => {
            for mut hide in hidden.image {
                hide.revert(&mut d.bus.document)
                    .expect("no hiding tool adds or removes a layer");
            }
        }
        Some(Entry::Pixel(d)) => {
            for id in hidden.pixel {
                if let Some(layer) = d.sprite.layer_mut(id) {
                    layer.visible = true;
                }
            }
        }
        None => {}
    }
    let mut out = result?;
    if let Some(n) = hidden.omitted
        && out.json.is_object()
    {
        out.json["private_layers_omitted"] = json!(n);
    }
    Ok(out)
}

/// Refuse to delete a frame that holds pixels of a private layer.
fn check_remove_frame(doc: &Doc, args: &Args) -> Result<(), AgentError> {
    // Without a frame the tool reports its own error.
    let Some(frame) = args.u32("frame")?.map(FrameIndex::new) else {
        return Ok(());
    };
    let s = &doc.sprite;
    match s
        .layers
        .iter()
        .find(|l| s.layer_private(l.id) && doc.cels.get(l.id, frame).is_some())
    {
        Some(l) => Err(refused(l.id.0)),
        None => Ok(()),
    }
}

/// Refuse to write a flat file, which would hold the private pixels.
fn check_save(entry: &Entry, args: &Args) -> Result<(), AgentError> {
    let Entry::Image(doc) = entry else {
        return Ok(()); // Pixel documents save as `.aseprite` only
    };
    let path = args
        .str("path")
        .or(doc.path.as_deref())
        .or(doc.source.as_ref().map(|(p, _)| p.as_str()));
    match path {
        Some(p) if !p.to_ascii_lowercase().ends_with(".ora") => Err(AgentError::tool(format!(
            "doc.save cannot write the flat file `{p}`: the document has a private layer, whose pixels the file would contain; save to a `.ora` path, or use export.*, which leaves private layers out"
        ))),
        _ => Ok(()),
    }
}

/// What the rules need to know about one layer.
struct LayerInfo {
    id: u32,
    parent: Option<u32>,
    group: bool,
    private: bool,
    tileset: Option<u32>,
    active: bool,
}

/// Every layer of a document, bottom first.
struct Layers(Vec<LayerInfo>);

impl Layers {
    fn image(doc: &ImageDoc) -> Self {
        let d = doc.document();
        Self(
            (0..d.layer_count())
                .map(|i| LayerInfo {
                    id: doc.layer_id(i),
                    parent: d.parent_index(i).map(|p| doc.layer_id(p)),
                    group: d.layers()[i].is_group(),
                    private: d.effectively_private(i),
                    tileset: None,
                    active: i == d.active_layer_index(),
                })
                .collect(),
        )
    }

    fn pixel(doc: &Doc) -> Self {
        let s = &doc.sprite;
        // Pixel tools paint on this layer when the active one is no image
        // layer; both count as the active one here.
        let paint = s.paint_target_layer(doc.active_layer);
        Self(
            s.layers
                .iter()
                .map(|l| LayerInfo {
                    id: l.id.0,
                    parent: l.parent.map(|p| p.0),
                    group: matches!(l.kind, LayerKind::Group),
                    private: s.layer_private(l.id),
                    tileset: match l.kind {
                        LayerKind::Tilemap { tileset_id } => Some(tileset_id.0),
                        _ => None,
                    },
                    active: Some(l.id) == paint || Some(l.id) == doc.active_layer,
                })
                .collect(),
        )
    }

    fn any(&self) -> bool {
        self.0.iter().any(|l| l.private)
    }

    fn get(&self, id: u32) -> Option<&LayerInfo> {
        self.0.iter().find(|l| l.id == id)
    }

    fn is_private(&self, id: u32) -> bool {
        self.get(id).is_some_and(|l| l.private)
    }

    /// Whether a sibling of layer `id` would be inside a private group.
    fn parent_private(&self, id: u32) -> bool {
        self.get(id)
            .and_then(|l| l.parent)
            .is_some_and(|p| self.is_private(p))
    }

    /// Whether `id` is `ancestor` or inside it.
    fn within(&self, id: u32, ancestor: u32) -> bool {
        let mut next = Some(id);
        // Bounded by the layer count so a malformed parent cycle cannot hang.
        for _ in 0..=self.0.len() {
            match next {
                Some(i) if i == ancestor => return true,
                Some(i) => next = self.get(i).and_then(|l| l.parent),
                None => return false,
            }
        }
        false
    }

    /// The first private layer in the subtree of `id`.
    fn private_inside(&self, id: u32) -> Option<u32> {
        self.0
            .iter()
            .find(|l| l.private && self.within(l.id, id))
            .map(|l| l.id)
    }

    fn check(&self, name: &str, rule: Rule, args: &Args) -> Result<(), AgentError> {
        if let Rule::Refused(why) = rule {
            return Err(AgentError::tool(format!(
                "`{name}` is not available while the document has a private layer: {why}"
            )));
        }
        for key in ["layer", "parent"] {
            if let Some(id) = args.u32(key)?
                && self.is_private(id)
            {
                return Err(refused(id));
            }
        }
        if let Some(id) = args.u32("target")? {
            // Placing a layer above or below a private one shows nothing;
            // placing it inside a private group would make it private.
            let into = args.str("place") == Some("into") && self.is_private(id);
            if into || self.parent_private(id) {
                return Err(refused(id));
            }
        }
        if let Some(tileset) = args.u32("tileset")?
            && let Some(l) = self
                .0
                .iter()
                .find(|l| l.private && l.tileset == Some(tileset))
        {
            return Err(AgentError::tool(format!(
                "tileset {tileset} is used by layer {}, which is private: the user keeps its content from agents",
                l.id
            )));
        }
        let named = args.u32("layer")?;
        match rule {
            Rule::Target => {
                for l in &self.0 {
                    let targeted = named.map_or(l.active, |id| l.id == id);
                    if targeted && let Some(id) = self.private_inside(l.id) {
                        return Err(refused(id));
                    }
                }
            }
            Rule::Subtree | Rule::MergeDown => {
                let Some(id) = named else { return Ok(()) };
                if let Some(p) = self.private_inside(id) {
                    return Err(refused(p));
                }
                let below = self
                    .0
                    .iter()
                    .position(|l| l.id == id)
                    .and_then(|i| i.checked_sub(1))
                    .map(|i| &self.0[i]);
                if rule == Rule::MergeDown
                    && let Some(l) = below.filter(|l| l.private)
                {
                    return Err(refused(l.id));
                }
            }
            Rule::Insert if args.get("parent").is_none() && args.get("target").is_none() => {
                if let Some(l) = self
                    .0
                    .iter()
                    .find(|l| l.active && self.parent_private(l.id))
                {
                    return Err(refused(l.id));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn refused(id: u32) -> AgentError {
    AgentError::tool(format!(
        "layer {id} is private: the user keeps it from agents, and only the user can change that. Work on another layer (pass its id as `layer`; layer.add makes a new one)"
    ))
}
