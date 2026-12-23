//! The private mark through `.aseprite`, duplicate, merge and flatten
//! (docs/specs/agent-private-layers.md AC-03, AC-04).

use pincel_core::{
    AnyCommand, Bus, CelMap, DuplicateLayer, FlattenImage, Frame, Layer, LayerId, MergeDown,
    Sprite, UserData, read_aseprite, write_aseprite,
};

fn layer(id: u32, private: bool, note: Option<&str>) -> Layer {
    let mut l = Layer::image(LayerId::new(id), format!("L{id}"));
    l.private = private;
    l.user_data = note.map(|t| UserData {
        text: Some(t.to_owned()),
        ..UserData::default()
    });
    l
}

fn sprite(layers: Vec<Layer>) -> Sprite {
    let mut b = Sprite::builder(2, 2).add_frame(Frame::new(100));
    for l in layers {
        b = b.add_layer(l);
    }
    b.build().expect("sprite")
}

fn marks(s: &Sprite) -> Vec<bool> {
    s.layers.iter().map(|l| l.private).collect()
}

#[test]
fn private_marks_and_notes_round_trip_through_aseprite() {
    let s = sprite(vec![
        layer(0, false, Some("a note")),
        layer(1, true, None),
        layer(2, true, Some("two\nlines")),
        layer(3, true, Some("")),
        // Ends like the marker, but not as a line of its own.
        layer(4, false, Some("not Pincel: private")),
    ]);
    let mut bytes = Vec::new();
    write_aseprite(&s, &CelMap::new(), &mut bytes).expect("write");
    let back = read_aseprite(&bytes).expect("read").sprite;
    assert_eq!(marks(&back), [false, true, true, true, false]);
    let notes = |s: &Sprite| -> Vec<Option<String>> {
        s.layers
            .iter()
            .map(|l| l.user_data.as_ref().and_then(|u| u.text.clone()))
            .collect()
    };
    assert_eq!(notes(&back), notes(&s));
}

#[test]
fn duplicate_merge_and_flatten_keep_the_mark_and_undo_restores_it() {
    let cases: [(AnyCommand, Vec<bool>); 3] = [
        (
            DuplicateLayer::new(LayerId::new(1)).into(),
            vec![false, true, true],
        ),
        (MergeDown::new(LayerId::new(1)).into(), vec![true]),
        (FlattenImage::new().into(), vec![true]),
    ];
    for (cmd, after) in cases {
        let mut s = sprite(vec![layer(0, false, None), layer(1, true, None)]);
        let mut cels = CelMap::new();
        let mut bus = Bus::new();
        bus.execute(cmd, &mut s, &mut cels).expect("apply");
        assert_eq!(marks(&s), after);
        assert!(bus.undo(&mut s, &mut cels));
        assert_eq!(marks(&s), [false, true]);
    }
}
