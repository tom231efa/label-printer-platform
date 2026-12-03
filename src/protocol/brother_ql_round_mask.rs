//! Circular outer-boundary and center-hole raster pixel mask for Brother QL / QL2 round labels.
//!
//! Matches official software print-time clipping: pixels outside the inscribed circle of a round
//! die-cut label (and inside the centered non-printable hole of `58dia` CD/DVD labels) are
//! cleared to blank before wire encoding. Non-round labels are not masked.

/// Precomputed elliptical raster mask in pixel coordinates `(x = feed, y = cross)`.
///
/// Accounts for anisotropic 300x600 dpi high-resolution mode (`feed_dpi != head_dpi`) by
/// computing separate semi-axes along feed (`x`) and cross-feed (`y`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoundMask {
    cx: f64,
    cy: f64,
    inv_rx: f64,
    inv_ry: f64,
    hole_inv_rx: Option<f64>,
    hole_inv_ry: Option<f64>,
}

impl RoundMask {
    /// Builds a round mask for a raster of `width` (feed) x `height` (cross) dots.
    /// Returns `None` when `width == 0 || height == 0`.
    pub(crate) fn new(
        width: u32,
        height: u32,
        feed_dpi: u32,
        head_dpi: u32,
        center_hole_diameter_mm: Option<f64>,
    ) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let rx = f64::from(width) * 0.5;
        let ry = f64::from(height) * 0.5;
        let (hole_inv_rx, hole_inv_ry) = match center_hole_diameter_mm.filter(|&d| d > 0.0) {
            Some(diam) => {
                let hrx = diam * f64::from(feed_dpi) / 50.8;
                let hry = diam * f64::from(head_dpi) / 50.8;
                if hrx > 0.0 && hry > 0.0 {
                    (Some(1.0 / hrx), Some(1.0 / hry))
                } else {
                    (None, None)
                }
            }
            None => (None, None),
        };
        Some(Self {
            cx: rx,
            cy: ry,
            inv_rx: 1.0 / rx,
            inv_ry: 1.0 / ry,
            hole_inv_rx,
            hole_inv_ry,
        })
    }

    /// Returns `true` when raster pixel `(x, y)` lies inside the printable ring/circle.
    #[inline]
    pub(crate) fn allows(&self, x: u32, y: u32) -> bool {
        let dx = f64::from(x) + 0.5 - self.cx;
        let dy = f64::from(y) + 0.5 - self.cy;
        let ox = dx * self.inv_rx;
        let oy = dy * self.inv_ry;
        if ox * ox + oy * oy > 1.0 {
            return false;
        }
        if let (Some(hx_inv), Some(hy_inv)) = (self.hole_inv_rx, self.hole_inv_ry) {
            let hx = dx * hx_inv;
            let hy = dy * hy_inv;
            if hx * hx + hy * hy < 1.0 {
                return false;
            }
        }
        true
    }
}
