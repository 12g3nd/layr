use super::{Layer, TileKey};
use crate::{BlendMode, Crop, Effects, LayerId, LayerState, Transform};
use std::{collections::VecDeque, mem::size_of, rc::Rc};

// Charge shared pixel buffers conservatively even when also owned by the active document.
// The cap covers a full-document before/after raster transaction at the 16 MP document limit.
const UNDO_BUDGET: usize = 192 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Property {
    Lock(bool),
    Visibility(bool),
    Opacity(u8),
    Blend(BlendMode),
    Transform(Transform),
    Effects(Effects),
}

impl Property {
    pub(super) fn read(self, state: &LayerState) -> Self {
        match self {
            Self::Lock(_) => Self::Lock(state.locked),
            Self::Visibility(_) => Self::Visibility(state.visible),
            Self::Opacity(_) => Self::Opacity(state.opacity),
            Self::Blend(_) => Self::Blend(state.blend),
            Self::Transform(_) => Self::Transform(state.transform),
            Self::Effects(_) => Self::Effects(state.effects),
        }
    }

    pub(super) fn write(self, state: &mut LayerState) {
        match self {
            Self::Lock(value) => state.locked = value,
            Self::Visibility(value) => state.visible = value,
            Self::Opacity(value) => state.opacity = value,
            Self::Blend(value) => state.blend = value,
            Self::Transform(value) => state.transform = value,
            Self::Effects(value) => state.effects = value,
        }
    }
}

pub(super) struct TileDelta {
    pub(super) key: TileKey,
    pub(super) before: Option<Rc<[u8]>>,
    pub(super) after: Option<Rc<[u8]>>,
}

pub(super) enum Change {
    Mask {
        index: usize,
        before: super::CoverageMask,
        after: super::CoverageMask,
    },
    Liquify {
        index: usize,
        before: super::Field,
        after: super::Field,
    },
    Crop {
        before: Crop,
        after: Crop,
    },
    Replace {
        index: usize,
        before: Box<Layer>,
        after: Box<Layer>,
    },
    Insert {
        index: usize,
        layer: Box<Layer>,
        previous: LayerId,
    },
    Move {
        from: usize,
        to: usize,
    },
    Property {
        id: LayerId,
        before: Property,
        after: Property,
    },
    Pixels {
        id: LayerId,
        tiles: Vec<TileDelta>,
    },
}
impl Change {
    pub(super) fn bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Mask { before, after, .. } => before.history_bytes(after),
                Self::Liquify { before, after, .. } => before.bytes.len() + after.bytes.len(),
                Self::Insert { layer, .. } => layer.bytes(),
                Self::Replace { before, after, .. } => before.bytes() + after.bytes(),
                Self::Pixels { tiles, .. } => {
                    tiles.capacity() * size_of::<TileDelta>()
                        + tiles
                            .iter()
                            .flat_map(|t| t.before.iter().chain(&t.after))
                            .map(|p| p.len())
                            .sum::<usize>()
                }
                _ => 0,
            }
    }
}

pub(super) struct Journal {
    pub(super) undo: VecDeque<Change>,
    pub(super) redo: Vec<Change>,
    pub(super) limit: usize,
    bytes: usize,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            bytes: 0,
            limit: UNDO_BUDGET,
        }
    }
}

impl Journal {
    pub(super) fn push(&mut self, change: Change) {
        self.bytes -= self.redo.drain(..).map(|step| step.bytes()).sum::<usize>();
        self.bytes += change.bytes();
        self.undo.push_back(change);
        while self.bytes > self.limit {
            if let Some(old) = self.undo.pop_front() {
                self.bytes -= old.bytes();
            } else {
                break;
            }
        }
    }
}
