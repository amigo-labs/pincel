//! Private layers stay out of everything an agent gets
//! (docs/specs/agent-private-layers.md AC-05 … AC-11, AC-13, AC-14).

use pincel_core::{ColorMode, FrameIndex, LayerId};
use pincel_image_core::codec::{from_ora_bytes, to_png_bytes};
use pincel_image_core::{Color, ImageBuffer};
use serde_json::{Value, json};

use super::S;
use crate::args::Args;
use crate::list_tools;
use crate::private::{Rule, rule};

/// The color only the private layer has: finding it anywhere is a leak.
const SECRET: &str = "#FF00FFFF";
const BLUE: &str = "#0000FFFF";

/// An 8×8 document: layer 0 all blue, layer 1 ("Anna's face") magenta on
/// top at (2, 2) 4×4, private and active. Built by the tools, marked as
/// the user marks it.
fn secret_doc(image: bool) -> (S, String) {
    let mut s = S::new();
    let id = if image {
        s.new_image(8, 8)
    } else {
        s.new_doc(8, 8)
    };
    fill_square(&mut s, image, json!(0), 0, 7, BLUE);
    s.ok("layer.add", json!({ "name": "Anna's face" }));
    fill_square(&mut s, image, json!(1), 2, 5, SECRET);
    mark(&mut s, &id, 1, true);
    (s, id)
}

/// Fill the square from (a, a) to (b, b) on `layer`, with the mode's tool.
fn fill_square(s: &mut S, image: bool, layer: Value, a: i32, b: i32, color: &str) {
    let (tool, args) = square(image, a, b, color);
    let mut args = args;
    args["layer"] = layer;
    s.ok(tool, args);
}

fn square(image: bool, a: i32, b: i32, color: &str) -> (&'static str, Value) {
    if image {
        (
            "draw.shape",
            json!({ "shape": "rect", "x0": a, "y0": a, "x1": b + 1, "y1": b + 1, "fill": color, "anti_alias": false }),
        )
    } else {
        (
            "draw.rect",
            json!({ "x0": a, "y0": a, "x1": b, "y1": b, "color": color, "filled": true }),
        )
    }
}

/// `tool` as it is, or for "draw" the mode's rectangle tool with `args`.
fn drawn<'a>(image: bool, tool: &'a str, args: &Value) -> (&'a str, Value) {
    if tool != "draw" {
        return (tool, args.clone());
    }
    let (tool, mut out) = square(image, 0, 4, "#00FF00FF");
    if let Some(layer) = args.get("layer") {
        out["layer"] = layer.clone();
    }
    (tool, out)
}

/// What the user's switch does to the layer at stack position `index`.
fn mark(s: &mut S, id: &str, index: usize, private: bool) {
    match s.ws.entry_mut(id).expect("document") {
        crate::workspace::Entry::Image(d) => {
            use pincel_image_core::command::{Command, SetLayerPrivate};
            SetLayerPrivate::new(index, private)
                .apply(&mut d.bus.document)
                .expect("mark");
        }
        crate::workspace::Entry::Pixel(d) => d.sprite.layers[index].private = private,
    }
}

/// Everything about the document, to prove a call changed nothing.
fn snapshot(s: &S, id: &str) -> String {
    match s.ws.get_image(id) {
        Some(d) => format!("{:?}", d.document()),
        None => format!("{:?}", s.state(id)),
    }
}

fn read_all(s: &mut S) -> Value {
    s.ok(
        "doc.read_pixels",
        json!({ "region": { "x": 0, "y": 0, "width": 8, "height": 8 } }),
    )
}

fn is_magenta(c: Color) -> bool {
    c.r > 200 && c.g < 60 && c.b > 200
}

fn assert_no_secret(png: &[u8], what: &str) {
    let img = pincel_image_core::codec::decode(png).expect("decodes");
    for y in 0..img.height() {
        for x in 0..img.width() {
            let c = img.get_pixel(x, y).expect("pixel");
            assert!(c.a == 0 || !is_magenta(c), "{what} shows {c:?} at {x},{y}");
        }
    }
}

#[test]
fn composites_and_exports_leave_the_private_layer_out() {
    for image in [true, false] {
        for visible in [true, false] {
            let (mut s, id) = secret_doc(image);
            if !visible {
                mark(&mut s, &id, 1, false);
                s.ok("layer.set", json!({ "layer": 1, "visible": false }));
                mark(&mut s, &id, 1, true);
            }
            let before = snapshot(&s, &id);
            let pixels = read_all(&mut s);
            assert!(!pixels.to_string().contains(SECRET), "{pixels}");
            assert!(pixels.to_string().contains(BLUE));
            assert_eq!(pixels["private_layers_omitted"], 1);
            let out = s.call("doc.preview", json!({})).expect("preview");
            assert_no_secret(&out.image_png.expect("png"), "preview");
            assert_eq!(out.json["private_layers_omitted"], 1);

            let mut exports = vec!["export.png", "export.svg", "export.selection"];
            exports.extend(if image {
                ["export.jpeg", "export.bmp", "export.tiff", "export.webp"].as_slice()
            } else {
                ["export.sheet", "export.apng", "export.gif"].as_slice()
            });
            for tool in exports {
                let mut args = json!({ "path": format!("{tool}.out") });
                if tool == "export.sheet" {
                    args["columns"] = json!(1);
                }
                if tool == "export.selection" {
                    args["merged"] = json!(true);
                }
                let out = s.ok(tool, args);
                assert_eq!(out["private_layers_omitted"], 1, "{tool}");
                let bytes = &s.host.files[&format!("{tool}.out")];
                if tool == "export.svg" {
                    let svg = String::from_utf8_lossy(bytes).to_lowercase();
                    assert!(!svg.contains("ff00ff") && !svg.contains("#f0f"), "{svg}");
                } else {
                    assert_no_secret(bytes, tool);
                }
            }
            assert_eq!(snapshot(&s, &id), before, "reading changes nothing");
        }
    }
}

#[test]
fn a_document_without_private_layers_reports_nothing() {
    let mut s = S::new();
    s.new_image(8, 8);
    assert!(read_all(&mut s).get("private_layers_omitted").is_none());
    assert_eq!(s.ok("layer.list", json!({}))["layers"][0]["private"], false);
}

#[test]
fn calls_on_the_private_layer_fail_and_change_nothing() {
    let named = [
        (
            "doc.read_pixels",
            json!({ "region": { "x": 0, "y": 0, "width": 8, "height": 8 } }),
        ),
        ("export.selection", json!({ "path": "x.png" })),
        ("layer.set", json!({ "visible": false })),
        ("layer.set", json!({ "name": "x" })),
        ("layer.remove", json!({})),
        ("layer.duplicate", json!({})),
        ("layer.merge_down", json!({})),
        ("layer.move", json!({ "target": 0, "place": "below" })),
        ("layer.flip", json!({ "direction": "horizontal" })),
        ("layer.rotate", json!({ "angle": 180 })),
        ("select.wand", json!({ "x": 0, "y": 0 })),
        ("draw", json!({})),
        ("draw.clear", json!({})),
        ("adjust.apply", json!({ "id": "invert" })),
    ];
    for image in [true, false] {
        for (tool, args) in &named {
            let (tool, args) = drawn(image, tool, args);
            let (tool, args) = (&tool, &args);
            let (mut s, id) = secret_doc(image);
            let before = snapshot(&s, &id);
            let mut with_layer = args.clone();
            with_layer["layer"] = json!(1);
            let e = s.err(tool, with_layer);
            assert!(e.contains("layer 1 is private"), "{tool}: {e}");
            assert!(!e.contains("Anna"), "{tool}: {e}");
            assert_eq!(snapshot(&s, &id), before, "{tool}");
            // Without `layer`: the private one is active.
            let needs_layer =
                tool.starts_with("layer.") && !tool.ends_with("flip") && !tool.ends_with("rotate");
            if !needs_layer && *tool != "doc.read_pixels" {
                let e = s.err(tool, args.clone());
                assert!(e.contains("layer 1 is private"), "{tool} default: {e}");
                assert_eq!(snapshot(&s, &id), before, "{tool} default");
            }
            assert!(!s.host.files.contains_key("x.png"));
        }
    }
}

#[test]
fn sampling_all_layers_ignores_the_private_layer() {
    for image in [true, false] {
        let (mut s, _) = secret_doc(image);
        // The blue layer is uniform, so without the face the wand selects
        // the whole canvas, also from a seed on the face.
        let out = s.ok(
            "select.wand",
            json!({ "x": 3, "y": 3, "sample": "all_layers" }),
        );
        assert_eq!(out["count"], 64, "{out}");
    }
    let (mut s, id) = secret_doc(true);
    s.ok("layer.add", json!({ "target": 0, "place": "above" }));
    let copy = s.ok(
        "draw.clone",
        json!({ "points": [[0, 0]], "source": [3, 3], "size": 2, "sample": "all_layers" }),
    );
    let layer = copy["layer"].clone();
    let rows = s.ok(
        "doc.read_pixels",
        json!({ "layer": layer, "region": { "x": 0, "y": 0, "width": 8, "height": 8 } }),
    );
    assert!(rows.to_string().contains(BLUE), "{rows}");
    assert!(!rows.to_string().contains(SECRET), "{rows}");
    // The step's undo leaves the private layer visible.
    let doc = s.image(&id).document().clone();
    assert!(doc.layers().iter().all(|l| l.visible));
}

#[test]
fn filling_by_all_layers_ignores_the_private_layer() {
    let (mut s, _) = secret_doc(true);
    let layer = s.ok("layer.add", json!({}))["layer"].clone();
    let fill = json!({ "x": 0, "y": 0, "color": "#00FF00FF", "sample": "all_layers" });
    s.ok("draw.fill", fill);
    let region = json!({ "x": 2, "y": 2, "width": 4, "height": 4 });
    let under = s.ok(
        "doc.read_pixels",
        json!({ "layer": layer, "region": region }),
    );
    // The face does not stop the fill, so its outline does not show in it.
    assert!(!under.to_string().contains("#00000000"), "{under}");
}

#[test]
fn layer_lists_hide_the_name_of_a_private_layer_and_of_a_private_groups_children() {
    for image in [true, false] {
        let (mut s, id) = secret_doc(image);
        let list = s.ok("layer.list", json!({}));
        assert!(!list.to_string().contains("Anna"));
        assert_eq!(list["layers"][1]["name"], "Private layer");
        assert_eq!(list["layers"][1]["private"], true);
        assert_eq!(list["layers"][0]["private"], false);
        // Moved into a group that is private instead.
        mark(&mut s, &id, 1, false);
        let group = s.ok("layer.add", json!({ "kind": "group" }))["layer"].clone();
        s.ok("layer.set", json!({ "layer": 1, "parent": group }));
        let at = s.ok("layer.list", json!({}))["layers"]
            .as_array()
            .expect("layers")
            .iter()
            .position(|l| l["id"] == group)
            .expect("group");
        mark(&mut s, &id, at, true);
        let list = s.ok("layer.list", json!({}));
        assert!(!list.to_string().contains("Anna"), "{list}");
        assert!(!read_all(&mut s).to_string().contains(SECRET));
        let e = s.err("layer.set", json!({ "layer": 1, "name": "x" }));
        assert!(e.contains("layer 1 is private"), "{e}");
        let e = s.err("layer.add", json!({ "parent": group }));
        assert!(e.contains("is private"), "{e}");
        let e = s.err("layer.add", json!({ "target": 1, "place": "above" }));
        assert!(e.contains("is private"), "{e}");
    }
}

#[test]
fn structure_edits_around_a_private_layer() {
    for image in [true, false] {
        // A group holding the private layer cannot be removed or merged.
        let (mut s, id) = secret_doc(image);
        mark(&mut s, &id, 1, false);
        let group = s.ok("layer.add", json!({ "kind": "group" }))["layer"].clone();
        s.ok("layer.set", json!({ "layer": 1, "parent": group }));
        let at = s.ok("layer.list", json!({}))["layers"]
            .as_array()
            .expect("layers")
            .iter()
            .position(|l| l["id"] == 1)
            .expect("face");
        mark(&mut s, &id, at, true);
        let before = snapshot(&s, &id);
        let mut tools = vec!["layer.remove", "layer.duplicate"];
        if image {
            tools.extend(["layer.merge_group", "layer.translate"]);
        }
        for tool in tools {
            let mut args = json!({ "layer": group });
            if tool == "layer.translate" {
                args["dx"] = json!(1);
                args["dy"] = json!(0);
            }
            let e = s.err(tool, args);
            assert!(e.contains("layer 1 is private"), "{tool}: {e}");
        }
        assert_eq!(snapshot(&s, &id), before);

        // Merging another layer down onto the private one.
        let (mut s, id) = secret_doc(image);
        let top = s.ok("layer.add", json!({ "target": 1, "place": "above" }))["layer"].clone();
        let before = snapshot(&s, &id);
        let e = s.err("layer.merge_down", json!({ "layer": top }));
        assert!(e.contains("layer 1 is private"), "{e}");
        assert_eq!(snapshot(&s, &id), before);
    }
}

#[test]
fn whole_document_tools_that_could_reveal_it_are_refused() {
    for image in [true, false] {
        let (mut s, id) = secret_doc(image);
        let before = snapshot(&s, &id);
        let mut tools = vec!["layer.flatten", "doc.undo", "doc.redo"];
        if image {
            tools.extend(["layer.merge_visible", "image.auto_crop"]);
        }
        for tool in tools {
            let e = s.err(tool, json!({}));
            assert!(e.contains("private layer"), "{tool}: {e}");
        }
        if image {
            let e = s.err("doc.save", json!({ "path": "a.png", "flatten": true }));
            assert!(e.contains("private layer"), "{e}");
            assert!(s.host.files.is_empty());
            s.ok("doc.save", json!({ "path": "a.ora" }));
            let back = from_ora_bytes(&s.host.files["a.ora"]).expect("ora");
            assert!(back.layers()[1].private);
        } else {
            s.ok("doc.save", json!({ "path": "a.aseprite" }));
        }
        assert_eq!(snapshot(&s, &id), before);
    }
}

#[test]
fn canvas_edits_and_edits_elsewhere_keep_the_private_layer_intact() {
    let edits = [
        ("canvas.resize", json!({ "width": 10, "height": 9 })),
        ("image.scale", json!({ "width": 4, "height": 4 })),
        ("image.flip", json!({ "direction": "horizontal" })),
        ("image.rotate", json!({ "angle": 90 })),
        ("layer.add", json!({})),
        (
            "layer.import",
            json!({ "path": "in.png", "expand": true, "x": 6 }),
        ),
        ("draw", json!({ "layer": 0 })),
        ("adjust.apply", json!({ "layer": 0, "id": "invert" })),
        ("layer.set", json!({ "layer": 0, "opacity": 100 })),
    ];
    for image in [true, false] {
        for (tool, args) in &edits {
            let (tool, args) = drawn(image, tool, args);
            let (mut s, id) = secret_doc(image);
            let png = to_png_bytes(&ImageBuffer::new_transparent(4, 4), 1).expect("png");
            s.host.files.insert("in.png".into(), png);
            s.ok(
                "select.rect",
                json!({ "x": 1, "y": 1, "width": 3, "height": 3 }),
            );
            let before = snapshot(&s, &id);
            s.ok(tool, args);
            let list = s.ok("layer.list", json!({}));
            let face = list["layers"]
                .as_array()
                .expect("layers")
                .iter()
                .find(|l| l["id"] == 1)
                .expect("face")
                .clone();
            assert_eq!(
                (&face["private"], &face["visible"]),
                (&json!(true), &json!(true))
            );
            // The user's undo brings back every pixel and flag.
            match s.ws.entry_mut(&id).expect("doc") {
                crate::workspace::Entry::Image(d) => {
                    assert!(d.bus.undo().expect("undo"));
                }
                crate::workspace::Entry::Pixel(d) => {
                    assert!(d.bus.undo(&mut d.sprite, &mut d.cels));
                }
            }
            assert_eq!(snapshot(&s, &id), before, "{tool} (image: {image})");
        }
    }
}

#[test]
fn tiles_of_a_private_tilemap_layer_stay_private() {
    let mut s = S::new();
    let id = s.new_doc(8, 8);
    let args = json!({ "name": "faces", "tile_width": 4, "tile_height": 4 });
    let ts = s.ok("tileset.add", args)["tileset"].clone();
    s.ok("tile.add", json!({ "tileset": ts }));
    let layer = s.ok("layer.add", json!({ "kind": "tilemap", "tileset": ts }))["layer"].clone();
    mark(&mut s, &id, 1, true);
    let before = snapshot(&s, &id);
    for (tool, args) in [
        ("tile.read_pixels", json!({ "tile": 1 })),
        (
            "tile.set_pixels",
            json!({ "tile": 1, "pixels": [{ "x": 0, "y": 0, "color": BLUE }] }),
        ),
        // A layer of the agent's own would show the tiles.
        ("layer.add", json!({ "kind": "tilemap" })),
    ] {
        let mut args = args;
        args["tileset"] = ts.clone();
        let e = s.err(tool, args);
        assert!(e.contains("private"), "{tool}: {e}");
    }
    // A canvas transform refuses tilemap layers without naming this one.
    let name = s.doc(&id).sprite.layers[1].name.clone();
    let e = s.err("image.rotate", json!({ "angle": 90 }));
    assert!(e.contains("tilemap layer") && !e.contains(&name), "{e}");
    for tool in ["tilemap.get", "tilemap.place"] {
        let e = s.err(tool, json!({ "layer": layer, "cells": [] }));
        assert!(
            e.contains("private") || tool == "tilemap.get",
            "{tool}: {e}"
        );
    }
    let e = s.err("tilemap.get", json!({ "layer": layer }));
    assert!(e.contains("is private"), "{e}");
    assert_eq!(snapshot(&s, &id), before);
}

#[test]
fn removing_a_frame_with_private_content_is_refused() {
    let (mut s, id) = secret_doc(false);
    s.ok("frame.add", json!({}));
    // Only frame 0 holds a private cel; an empty frame may go.
    match s.ws.entry_mut(&id).expect("doc") {
        crate::workspace::Entry::Pixel(d) => {
            d.cels.remove(LayerId::new(1), FrameIndex::new(1));
        }
        crate::workspace::Entry::Image(_) => unreachable!("a Pixel document"),
    }
    let before = snapshot(&s, &id);
    let e = s.err("frame.remove", json!({ "frame": 0 }));
    assert!(e.contains("layer 1 is private"), "{e}");
    assert_eq!(snapshot(&s, &id), before);
    s.ok("frame.remove", json!({ "frame": 1 }));
    // The private cel is still there.
    assert!(
        s.cel_rgba(&id, 1, 0)
            .chunks(4)
            .any(|p| p == [255, 0, 255, 255])
    );
}

#[test]
fn recoloring_an_indexed_document_with_a_private_layer_is_refused() {
    let (mut s, id) = secret_doc(false);
    let entry = json!({ "index": 1, "color": "#123456" });
    // Pixels of an rgba document do not depend on the palette.
    s.ok("palette.set_entry", entry.clone());
    match s.ws.entry_mut(&id).expect("doc") {
        crate::workspace::Entry::Pixel(d) => {
            d.sprite.color_mode = ColorMode::Indexed {
                transparent_index: 0,
            };
        }
        crate::workspace::Entry::Image(_) => unreachable!("a Pixel document"),
    }
    let before = snapshot(&s, &id);
    let e = s.err("palette.set_entry", entry);
    assert!(e.contains("private layer"), "{e}");
    assert_eq!(snapshot(&s, &id), before);
}

#[test]
fn every_tool_has_a_rule_for_private_layers() {
    let args = Args::new(serde_json::Map::new());
    for tool in list_tools() {
        let rule = rule(tool.name, &args);
        assert!(rule.is_some(), "{} needs a rule in private.rs", tool.name);
        // A tool that takes a layer by default must not be waved through
        // when the active layer is private.
        if tool.name.starts_with("draw.") || tool.name.starts_with("export.") {
            assert_ne!(rule, Some(Rule::Free), "{}", tool.name);
        }
    }
    assert_eq!(rule("doc.unheard_of", &args), None);
}
