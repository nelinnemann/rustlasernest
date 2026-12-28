//! Contained MaxRects rectangle packing for the conservative envelope engine.
//!
//! Rectangles may be rotated by 90 degrees.  The implementation follows the
//! classic MaxRects free-space splitting and the Bin-Best-Fit (BBF) multi-bin
//! assignment used by the reference LaserNest envelope packer: rectangles are
//! sorted offline, then each rectangle is placed into the open bin where its
//! best fitness value is smallest; a new bin is opened only when no open bin
//! can take it.

/// Free-space heuristic used by [`MaxRectsBin`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fitness {
    /// Best Short Side Fit: minimise the shorter leftover side.
    Bssf,
    /// Best Area Fit: minimise unused area of the chosen free rectangle.
    Baf,
    /// Bottom-Left: place as low as possible (top edge lowest).
    Bl,
    /// Best Long Side Fit: minimise the longer leftover side.
    Blsf,
}

/// Offline sort order for the input rectangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    Area,
    Perimeter,
    LongSide,
}

/// A rectangle to pack: `id` is an opaque caller-supplied identifier.
#[derive(Clone, Copy, Debug)]
pub struct RectInput {
    pub width: f64,
    pub height: f64,
    pub id: usize,
}

/// A placed rectangle in bin coordinates.  The lower-left corner is `(x, y)`.
#[derive(Clone, Copy, Debug)]
pub struct PlacedRect {
    pub bin: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub id: usize,
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn right(self) -> f64 {
        self.x + self.w
    }
    fn top(self) -> f64 {
        self.y + self.h
    }
    fn intersects(self, other: Rect) -> bool {
        !(self.y >= other.top()
            || self.top() <= other.y
            || self.x >= other.right()
            || self.right() <= other.x)
    }
    fn contains(self, other: Rect) -> bool {
        other.y >= self.y
            && other.x >= self.x
            && other.top() <= self.top()
            && other.right() <= self.right()
    }
}

/// One MaxRects bin (sheet).
#[derive(Clone, Debug)]
pub struct MaxRectsBin {
    free: Vec<Rect>,
    placed: Vec<Rect>,
    fitness: Fitness,
    rotation: bool,
}

impl MaxRectsBin {
    pub fn new(width: f64, height: f64, fitness: Fitness, rotation: bool) -> Self {
        Self {
            free: vec![Rect {
                x: 0.0,
                y: 0.0,
                w: width,
                h: height,
            }],
            placed: Vec::new(),
            fitness,
            rotation,
        }
    }

    fn fitness_of(&self, m: Rect, w: f64, h: f64) -> f64 {
        match self.fitness {
            Fitness::Bssf => (m.w - w).min(m.h - h),
            Fitness::Baf => m.w * m.h - w * h,
            Fitness::Bl => m.y + h,
            Fitness::Blsf => (m.w - w).max(m.h - h),
        }
    }

    /// Best fitness value for placing a `w` x `h` rectangle, or `None`.
    ///
    /// The tie-break order mirrors the reference packer: unrotated candidates
    /// are evaluated first across all free rectangles (in list order), then
    /// rotated candidates, and the first strictly-best candidate wins.
    fn select(&self, w: f64, h: f64) -> Option<(Rect, f64)> {
        let mut best: Option<(Rect, f64)> = None;
        for &m in &self.free {
            if w <= m.w + 1e-12 && h <= m.h + 1e-12 {
                let fit = self.fitness_of(m, w, h);
                if best.map(|(_, b)| fit < b - 1e-12).unwrap_or(true) {
                    best = Some((
                        Rect {
                            x: m.x,
                            y: m.y,
                            w,
                            h,
                        },
                        fit,
                    ));
                }
            }
        }
        if self.rotation {
            for &m in &self.free {
                if h <= m.w + 1e-12 && w <= m.h + 1e-12 {
                    let fit = self.fitness_of(m, h, w);
                    if best.map(|(_, b)| fit < b - 1e-12).unwrap_or(true) {
                        best = Some((
                            Rect {
                                x: m.x,
                                y: m.y,
                                w: h,
                                h: w,
                            },
                            fit,
                        ));
                    }
                }
            }
        }
        best
    }

    /// Fitness of the best position for a `w` x `h` rectangle.
    pub fn fitness(&self, w: f64, h: f64) -> Option<f64> {
        self.select(w, h).map(|(_, fit)| fit)
    }

    /// Place a `w` x `h` rectangle at the best position, if one exists.
    pub fn add_rect(&mut self, w: f64, h: f64) -> Option<(f64, f64, f64, f64)> {
        let (placed, _) = self.select(w, h)?;
        self.split(placed);
        self.remove_duplicates();
        self.placed.push(placed);
        Some((placed.x, placed.y, placed.w, placed.h))
    }

    fn generate_splits(m: Rect, r: Rect) -> Vec<Rect> {
        let mut out = Vec::with_capacity(4);
        if r.x > m.x {
            out.push(Rect {
                x: m.x,
                y: m.y,
                w: r.x - m.x,
                h: m.h,
            });
        }
        if r.right() < m.right() {
            out.push(Rect {
                x: r.right(),
                y: m.y,
                w: m.right() - r.right(),
                h: m.h,
            });
        }
        if r.top() < m.top() {
            out.push(Rect {
                x: m.x,
                y: r.top(),
                w: m.w,
                h: m.top() - r.top(),
            });
        }
        if r.y > m.y {
            out.push(Rect {
                x: m.x,
                y: m.y,
                w: m.w,
                h: r.y - m.y,
            });
        }
        out
    }

    fn split(&mut self, placed: Rect) {
        let mut next: Vec<Rect> = Vec::with_capacity(self.free.len() + 4);
        for &m in &self.free {
            if m.intersects(placed) {
                next.extend(Self::generate_splits(m, placed));
            } else {
                next.push(m);
            }
        }
        self.free = next;
    }

    fn remove_duplicates(&mut self) {
        let mut remove = vec![false; self.free.len()];
        for i in 0..self.free.len() {
            if remove[i] {
                continue;
            }
            for j in (i + 1)..self.free.len() {
                if remove[j] {
                    continue;
                }
                if self.free[i].contains(self.free[j]) {
                    remove[j] = true;
                } else if self.free[j].contains(self.free[i]) {
                    remove[i] = true;
                    break;
                }
            }
        }
        let keep: Vec<Rect> = self
            .free
            .iter()
            .enumerate()
            .filter(|(i, _)| !remove[*i])
            .map(|(_, r)| *r)
            .collect();
        self.free = keep;
    }
}

fn sort_key(r: &RectInput, order: SortOrder) -> (f64, f64) {
    match order {
        SortOrder::Area => (r.width * r.height, 0.0),
        SortOrder::Perimeter => (r.width + r.height, 0.0),
        SortOrder::LongSide => (r.width.max(r.height), r.width.min(r.height)),
    }
}

/// Pack all rectangles into identical bins of `bin_width` x `bin_height`.
///
/// With `rotation`, each rectangle may be turned by 90 degrees.  Returns
/// `None` if a rectangle cannot fit in an empty bin or the number of bins
/// would exceed `max_bins`.
pub fn pack(
    inputs: &[RectInput],
    bin_width: f64,
    bin_height: f64,
    fitness: Fitness,
    sort: SortOrder,
    rotation: bool,
    max_bins: usize,
) -> Option<Vec<PlacedRect>> {
    let mut order: Vec<usize> = (0..inputs.len()).collect();
    // Stable descending sort by the selected key.
    order.sort_by(|&a, &b| {
        let ka = sort_key(&inputs[a], sort);
        let kb = sort_key(&inputs[b], sort);
        kb.0.partial_cmp(&ka.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| kb.1.partial_cmp(&ka.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut bins: Vec<MaxRectsBin> = Vec::new();
    let mut out: Vec<PlacedRect> = Vec::with_capacity(inputs.len());
    for idx in order {
        let rect = inputs[idx];
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        // Bin-Best-Fit across currently open bins.  Ties keep the first bin.
        let mut chosen: Option<(usize, f64)> = None;
        for (bi, bin) in bins.iter().enumerate() {
            if let Some(fit) = bin.fitness(rect.width, rect.height) {
                if chosen.map(|(_, b)| fit < b - 1e-12).unwrap_or(true) {
                    chosen = Some((bi, fit));
                }
            }
        }
        let placed = if let Some((bi, _)) = chosen {
            let (x, y, w, h) = bins[bi].add_rect(rect.width, rect.height)?;
            PlacedRect {
                bin: bi,
                x,
                y,
                width: w,
                height: h,
                id: rect.id,
            }
        } else {
            if bins.len() >= max_bins {
                return None;
            }
            let mut bin = MaxRectsBin::new(bin_width, bin_height, fitness, rotation);
            let (x, y, w, h) = bin.add_rect(rect.width, rect.height)?;
            bins.push(bin);
            PlacedRect {
                bin: bins.len() - 1,
                x,
                y,
                width: w,
                height: h,
                id: rect.id,
            }
        };
        out.push(placed);
    }
    Some(out)
}

/// Try every supported packer heuristic and sort order and keep the packing
/// with the fewest bins.  Ties keep the earlier combination.
pub fn pack_best(
    inputs: &[RectInput],
    bin_width: f64,
    bin_height: f64,
    rotation: bool,
    max_bins: usize,
) -> Option<Vec<PlacedRect>> {
    const FITNESS: [Fitness; 4] = [Fitness::Bssf, Fitness::Baf, Fitness::Bl, Fitness::Blsf];
    const SORTS: [SortOrder; 3] = [SortOrder::Area, SortOrder::Perimeter, SortOrder::LongSide];
    let mut best: Option<(usize, Vec<PlacedRect>)> = None;
    for fitness in FITNESS {
        for sort in SORTS {
            if let Some(placed) = pack(
                inputs, bin_width, bin_height, fitness, sort, rotation, max_bins,
            ) {
                let bins = placed.iter().map(|p| p.bin + 1).max().unwrap_or(0);
                if best.as_ref().map(|(b, _)| bins < *b).unwrap_or(true) {
                    best = Some((bins, placed));
                }
            }
        }
    }
    best.map(|(_, placed)| placed)
}

/// Number of bins used by a packing result.
pub fn bin_count(placed: &[PlacedRect]) -> usize {
    placed.iter().map(|p| p.bin + 1).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_single_bin_simple_grid() {
        let inputs: Vec<RectInput> = (0..4)
            .map(|i| RectInput {
                width: 100.0,
                height: 100.0,
                id: i,
            })
            .collect();
        let placed = pack(
            &inputs,
            200.0,
            200.0,
            Fitness::Bssf,
            SortOrder::Area,
            true,
            10,
        )
        .unwrap();
        assert_eq!(bin_count(&placed), 1);
        assert_eq!(placed.len(), 4);
        for p in &placed {
            assert!(p.x >= -1e-9 && p.y >= -1e-9);
            assert!(p.x + p.width <= 200.0 + 1e-9);
            assert!(p.y + p.height <= 200.0 + 1e-9);
        }
    }

    #[test]
    fn opens_additional_bins() {
        let inputs: Vec<RectInput> = (0..5)
            .map(|i| RectInput {
                width: 100.0,
                height: 100.0,
                id: i,
            })
            .collect();
        let placed = pack(
            &inputs,
            200.0,
            200.0,
            Fitness::Bssf,
            SortOrder::Area,
            true,
            10,
        )
        .unwrap();
        assert_eq!(bin_count(&placed), 2);
    }

    #[test]
    fn rotates_to_fit_a_shelf() {
        let inputs = vec![RectInput {
            width: 120.0,
            height: 40.0,
            id: 0,
        }];
        let placed = pack(
            &inputs,
            50.0,
            130.0,
            Fitness::Bssf,
            SortOrder::Area,
            true,
            1,
        )
        .unwrap();
        assert_eq!(bin_count(&placed), 1);
        assert!((placed[0].width - 40.0).abs() < 1e-9);
        assert!((placed[0].height - 120.0).abs() < 1e-9);
    }

    #[test]
    fn refuses_oversized_rectangle() {
        let inputs = vec![RectInput {
            width: 200.0,
            height: 10.0,
            id: 0,
        }];
        assert!(pack(
            &inputs,
            100.0,
            100.0,
            Fitness::Bssf,
            SortOrder::Area,
            false,
            5
        )
        .is_none());
    }

    #[test]
    fn packed_rectangles_never_overlap() {
        let inputs: Vec<RectInput> = (0..40)
            .map(|i| RectInput {
                width: 37.0 + (i % 5) as f64 * 13.0,
                height: 19.0 + (i % 7) as f64 * 7.0,
                id: i,
            })
            .collect();
        let placed = pack_best(&inputs, 300.0, 500.0, true, 40).unwrap();
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                if placed[i].bin != placed[j].bin {
                    continue;
                }
                let a = Rect {
                    x: placed[i].x,
                    y: placed[i].y,
                    w: placed[i].width,
                    h: placed[i].height,
                };
                let b = Rect {
                    x: placed[j].x,
                    y: placed[j].y,
                    w: placed[j].width,
                    h: placed[j].height,
                };
                assert!(!a.intersects(b), "rectangles {i} and {j} overlap");
            }
        }
    }
}
