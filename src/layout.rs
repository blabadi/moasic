use std::collections::HashMap;

use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};

pub type PaneId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitAxis {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PaneNode {
    Leaf(PaneId),
    Split {
        axis: SplitAxis,
        ratio: u16,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

impl PaneNode {
    pub fn leaf_ids(&self) -> Vec<PaneId> {
        let mut leafs = Vec::new();
        self.collect_leaf_ids(&mut leafs);
        leafs
    }

    pub fn first_leaf_id(&self) -> PaneId {
        match self {
            PaneNode::Leaf(id) => *id,
            PaneNode::Split { first, .. } => first.first_leaf_id(),
        }
    }

    pub fn split_leaf(&mut self, target: PaneId, axis: SplitAxis, new_pane: PaneId) -> bool {
        match self {
            PaneNode::Leaf(id) if *id == target => {
                let existing = *id;
                *self = PaneNode::Split {
                    axis,
                    ratio: 50,
                    first: Box::new(PaneNode::Leaf(existing)),
                    second: Box::new(PaneNode::Leaf(new_pane)),
                };
                true
            }
            PaneNode::Leaf(_) => false,
            PaneNode::Split { first, second, .. } => {
                first.split_leaf(target, axis, new_pane)
                    || second.split_leaf(target, axis, new_pane)
            }
        }
    }

    pub fn remove_leaf(&mut self, target: PaneId) -> bool {
        match self {
            PaneNode::Leaf(_) => false,
            PaneNode::Split { first, second, .. } => {
                if first.is_leaf(target) {
                    *self = (**second).clone();
                    return true;
                }
                if second.is_leaf(target) {
                    *self = (**first).clone();
                    return true;
                }
                first.remove_leaf(target) || second.remove_leaf(target)
            }
        }
    }

    pub fn rects(&self, area: Rect) -> HashMap<PaneId, Rect> {
        let mut out = HashMap::new();
        self.collect_rects(area, &mut out);
        out
    }

    fn is_leaf(&self, target: PaneId) -> bool {
        matches!(self, PaneNode::Leaf(id) if *id == target)
    }

    fn collect_leaf_ids(&self, out: &mut Vec<PaneId>) {
        match self {
            PaneNode::Leaf(id) => out.push(*id),
            PaneNode::Split { first, second, .. } => {
                first.collect_leaf_ids(out);
                second.collect_leaf_ids(out);
            }
        }
    }

    fn collect_rects(&self, area: Rect, out: &mut HashMap<PaneId, Rect>) {
        match self {
            PaneNode::Leaf(id) => {
                out.insert(*id, area);
            }
            PaneNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (first_rect, second_rect) = split_rect(area, *axis, *ratio);
                first.collect_rects(first_rect, out);
                second.collect_rects(second_rect, out);
            }
        }
    }
}

fn split_rect(area: Rect, axis: SplitAxis, ratio: u16) -> (Rect, Rect) {
    let ratio = ratio.clamp(10, 90);
    if area.width == 0 || area.height == 0 {
        return (
            area,
            Rect {
                x: area.x,
                y: area.y,
                width: 0,
                height: 0,
            },
        );
    }

    match axis {
        SplitAxis::Vertical => {
            if area.width <= 1 {
                return (
                    area,
                    Rect {
                        x: area.x.saturating_add(area.width),
                        y: area.y,
                        width: 0,
                        height: area.height,
                    },
                );
            }
            let mut first_w = ((area.width as u32 * ratio as u32) / 100).max(1) as u16;
            first_w = first_w.min(area.width - 1);
            let second_w = area.width - first_w;
            let first = Rect {
                x: area.x,
                y: area.y,
                width: first_w,
                height: area.height,
            };
            let second = Rect {
                x: area.x.saturating_add(first_w),
                y: area.y,
                width: second_w,
                height: area.height,
            };
            (first, second)
        }
        SplitAxis::Horizontal => {
            if area.height <= 1 {
                return (
                    area,
                    Rect {
                        x: area.x,
                        y: area.y.saturating_add(area.height),
                        width: area.width,
                        height: 0,
                    },
                );
            }
            let mut first_h = ((area.height as u32 * ratio as u32) / 100).max(1) as u16;
            first_h = first_h.min(area.height - 1);
            let second_h = area.height - first_h;
            let first = Rect {
                x: area.x,
                y: area.y,
                width: area.width,
                height: first_h,
            };
            let second = Rect {
                x: area.x,
                y: area.y.saturating_add(first_h),
                width: area.width,
                height: second_h,
            };
            (first, second)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PaneNode, SplitAxis};
    use ratatui::layout::Rect;

    #[test]
    fn split_and_remove_leafs_work() {
        let mut root = PaneNode::Leaf(1);
        assert!(root.split_leaf(1, SplitAxis::Vertical, 2));
        assert!(root.split_leaf(2, SplitAxis::Horizontal, 3));
        assert_eq!(root.leaf_ids(), vec![1, 2, 3]);

        assert!(root.remove_leaf(2));
        assert_eq!(root.leaf_ids(), vec![1, 3]);
    }

    #[test]
    fn rects_cover_leafs() {
        let mut root = PaneNode::Leaf(10);
        root.split_leaf(10, SplitAxis::Vertical, 11);
        let rects = root.rects(Rect {
            x: 0,
            y: 0,
            width: 120,
            height: 40,
        });
        assert_eq!(rects.len(), 2);
        assert!(rects.contains_key(&10));
        assert!(rects.contains_key(&11));
    }

    #[test]
    fn split_and_remove_return_false_for_missing_leafs() {
        let mut root = PaneNode::Leaf(1);
        assert!(!root.split_leaf(2, SplitAxis::Vertical, 3));
        assert!(!root.remove_leaf(2));
    }

    #[test]
    fn first_leaf_id_walks_left_branch() {
        let root = PaneNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 50,
            first: Box::new(PaneNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 50,
                first: Box::new(PaneNode::Leaf(7)),
                second: Box::new(PaneNode::Leaf(8)),
            }),
            second: Box::new(PaneNode::Leaf(9)),
        };
        assert_eq!(root.first_leaf_id(), 7);
    }

    #[test]
    fn rects_clamp_ratio_and_preserve_total_vertical_width() {
        let root = PaneNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 1,
            first: Box::new(PaneNode::Leaf(1)),
            second: Box::new(PaneNode::Leaf(2)),
        };
        let rects = root.rects(Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 3,
        });
        let first = rects.get(&1).expect("first pane should exist");
        let second = rects.get(&2).expect("second pane should exist");
        assert_eq!(first.width + second.width, 10);
        assert!(first.width >= 1);
        assert!(second.width >= 1);
    }

    #[test]
    fn rects_handle_tiny_areas() {
        let root = PaneNode::Split {
            axis: SplitAxis::Horizontal,
            ratio: 50,
            first: Box::new(PaneNode::Leaf(1)),
            second: Box::new(PaneNode::Leaf(2)),
        };
        let rects = root.rects(Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        });
        let first = rects.get(&1).expect("first pane should exist");
        let second = rects.get(&2).expect("second pane should exist");
        assert_eq!(first.height, 1);
        assert_eq!(second.height, 0);
    }
}
