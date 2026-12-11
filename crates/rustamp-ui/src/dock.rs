use winit::dpi::PhysicalPosition;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl WindowRect {
    pub fn right(self) -> i32 {
        self.x + self.w as i32
    }

    pub fn bottom(self) -> i32 {
        self.y + self.h as i32
    }

    /// True when `a` and `b` share an edge within `tol` and overlap on the other axis.
    pub fn edges_touch(a: &WindowRect, b: &WindowRect, tol: i32) -> bool {
        let x_overlap = a.x < b.right() + tol && b.x < a.right() + tol;
        let y_overlap = a.y < b.bottom() + tol && b.y < a.bottom() + tol;
        let touch_h = ((a.right() - b.x).abs() <= tol || (b.right() - a.x).abs() <= tol) && y_overlap;
        let touch_v = ((a.bottom() - b.y).abs() <= tol || (b.bottom() - a.y).abs() <= tol) && x_overlap;
        touch_h || touch_v
    }

    /// Snap `moving` against `anchors`. Returns a new top-left if within `pixels`.
    pub fn snap_against(
        moving: WindowRect,
        anchors: &[WindowRect],
        pixels: i32,
    ) -> Option<(i32, i32)> {
        let mut best: Option<(i32, i32)> = None;
        let mut best_dist = i32::MAX;

        for anchor in anchors {
            let candidates = [
                // Stack below / above (left-aligned)
                (anchor.x, anchor.bottom()),
                (anchor.x, anchor.y - moving.h as i32),
                // Side by side (top-aligned)
                (anchor.right(), anchor.y),
                (anchor.x - moving.w as i32, anchor.y),
            ];
            for (cx, cy) in candidates {
                let dx = (moving.x - cx).abs();
                let dy = (moving.y - cy).abs();
                if dx <= pixels && dy <= pixels {
                    let dist = dx + dy;
                    if dist < best_dist {
                        best_dist = dist;
                        best = Some((cx, cy));
                    }
                }
            }

            // Slide along an edge while roughly overlapping.
            let below = anchor.bottom();
            if (moving.y - below).abs() <= pixels && ranges_overlap(moving.x, moving.w, anchor.x, anchor.w, pixels)
            {
                let nx = align_or_keep(moving.x, anchor.x, pixels);
                let dist = (moving.y - below).abs() + (moving.x - nx).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = Some((nx, below));
                }
            }
            let above = anchor.y - moving.h as i32;
            if (moving.y - above).abs() <= pixels && ranges_overlap(moving.x, moving.w, anchor.x, anchor.w, pixels)
            {
                let nx = align_or_keep(moving.x, anchor.x, pixels);
                let dist = (moving.y - above).abs() + (moving.x - nx).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = Some((nx, above));
                }
            }
            let right = anchor.right();
            if (moving.x - right).abs() <= pixels && ranges_overlap(moving.y, moving.h, anchor.y, anchor.h, pixels)
            {
                let ny = align_or_keep(moving.y, anchor.y, pixels);
                let dist = (moving.x - right).abs() + (moving.y - ny).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = Some((right, ny));
                }
            }
            let left = anchor.x - moving.w as i32;
            if (moving.x - left).abs() <= pixels && ranges_overlap(moving.y, moving.h, anchor.y, anchor.h, pixels)
            {
                let ny = align_or_keep(moving.y, anchor.y, pixels);
                let dist = (moving.x - left).abs() + (moving.y - ny).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = Some((left, ny));
                }
            }
        }

        best
    }
}

fn ranges_overlap(a0: i32, aw: u32, b0: i32, bw: u32, tol: i32) -> bool {
    a0 < b0 + bw as i32 + tol && b0 < a0 + aw as i32 + tol
}

fn align_or_keep(moving: i32, anchor: i32, pixels: i32) -> i32 {
    if (moving - anchor).abs() <= pixels {
        anchor
    } else {
        moving
    }
}

pub fn dock_position(
    moving: PhysicalPosition<i32>,
    size: (u32, u32),
    anchors: &[WindowRect],
    dock_pixels: i32,
) -> PhysicalPosition<i32> {
    let self_rect = WindowRect {
        x: moving.x,
        y: moving.y,
        w: size.0,
        h: size.1,
    };
    if let Some((x, y)) = WindowRect::snap_against(self_rect, anchors, dock_pixels) {
        PhysicalPosition::new(x, y)
    } else {
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_below_anchor() {
        let anchor = WindowRect {
            x: 100,
            y: 100,
            w: 275,
            h: 116,
        };
        let moving = WindowRect {
            x: 102,
            y: 220,
            w: 275,
            h: 116,
        };
        let snapped = WindowRect::snap_against(moving, &[anchor], 12);
        assert_eq!(snapped, Some((100, 216)));
    }

    #[test]
    fn snap_right_of_anchor() {
        let anchor = WindowRect {
            x: 100,
            y: 200,
            w: 275,
            h: 116,
        };
        let moving = WindowRect {
            x: 380,
            y: 205,
            w: 260,
            h: 200,
        };
        let snapped = WindowRect::snap_against(moving, &[anchor], 10);
        assert_eq!(snapped, Some((375, 200)));
    }

    #[test]
    fn edges_touch_stacked() {
        let a = WindowRect {
            x: 10,
            y: 10,
            w: 100,
            h: 50,
        };
        let b = WindowRect {
            x: 10,
            y: 60,
            w: 100,
            h: 80,
        };
        assert!(WindowRect::edges_touch(&a, &b, 2));
    }
}
