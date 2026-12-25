//! `SetLayerPrivate` command — mark a layer private or not
//! (docs/specs/agent-private-layers.md). The mark concerns agents only:
//! nothing repaints, so the command reports [`DirtyRegion::None`].

use crate::document::{CelMap, LayerId, Sprite};

use super::Command;
use super::dirty::DirtyRegion;
use super::error::CommandError;

/// Set the named layer's `private` flag.
#[derive(Debug, Clone)]
pub struct SetLayerPrivate {
    layer: LayerId,
    private: bool,
    /// Prior flag, captured on `apply` for `revert`.
    prev: Option<bool>,
}

impl SetLayerPrivate {
    /// Mark `layer` private, or not.
    pub fn new(layer: LayerId, private: bool) -> Self {
        Self {
            layer,
            private,
            prev: None,
        }
    }
}

impl Command for SetLayerPrivate {
    fn apply(&mut self, doc: &mut Sprite, _cels: &mut CelMap) -> Result<(), CommandError> {
        let layer = doc
            .layer_mut(self.layer)
            .ok_or(CommandError::UnknownLayer(self.layer.0))?;
        self.prev = Some(std::mem::replace(&mut layer.private, self.private));
        Ok(())
    }

    fn revert(&mut self, doc: &mut Sprite, _cels: &mut CelMap) {
        let Some(prev) = self.prev.take() else {
            return;
        };
        if let Some(layer) = doc.layer_mut(self.layer) {
            layer.private = prev;
        }
    }

    fn dirty_region(&self) -> DirtyRegion {
        DirtyRegion::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Layer, Sprite};

    #[test]
    fn apply_marks_a_group_with_its_children_and_revert_clears_it() {
        let (group, child) = (LayerId::new(0), LayerId::new(1));
        let mut inner = Layer::image(child, "child");
        inner.parent = Some(group);
        let mut s = Sprite::builder(8, 8)
            .add_layer(Layer::group(group, "group"))
            .add_layer(inner)
            .build()
            .expect("sprite builds");
        let mut c = CelMap::new();
        let mut cmd = SetLayerPrivate::new(group, true);
        cmd.apply(&mut s, &mut c).expect("apply");
        assert!(s.layer_private(group) && s.layer_private(child));
        assert!(!s.layer(child).expect("child").private);
        cmd.revert(&mut s, &mut c);
        assert!(!s.layer_private(group) && !s.layer_private(child));
        assert!(!s.layer_private(LayerId::new(9)));
        let mut unknown = SetLayerPrivate::new(LayerId::new(9), true);
        assert!(matches!(
            unknown.apply(&mut s, &mut c),
            Err(CommandError::UnknownLayer(9))
        ));
    }
}
