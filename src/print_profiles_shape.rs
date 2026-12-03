//! Label physical outline and zone geometry contract attached to `PrintProfile`.
//!
//! All spatial values are in millimetres (`mm`) in the canonical printable-area coordinate system:
//! - Origin `(0, 0)` is the printable area's `(feed = 0 leading edge, cross = 0 top/left cross edge)`.
//! - `feed`: along the media feed axis (`0` = leading edge printed first -> `printable_length_mm`).
//! - `cross`: across the media width / print-head pin axis (`0` -> `printable_height_mm`).
//!
//! Mapping to canvas coordinates:
//! - Standard raster/tape adapters (`upright_bitmap: false`):
//!   - Landscape: `x_mm = feed_mm`, `y_mm = cross_mm`.
//!   - Portrait (rotated -90 deg CCW when printing):
//!     `x_mm = printable_height_mm - cross_mm`, `y_mm = feed_mm`.
//! - Upright-bitmap adapters (`upright_bitmap: true`):
//!   - `x_mm = cross_mm`, `y_mm = feed_mm`.

use serde::{Deserialize, Serialize};

/// Canonical outline shape of a label or tape medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelShapeKind {
    /// Variable-length continuous roll or tape (including linerless continuous rolls).
    Continuous,
    /// Fixed-size straight-cornered rectangular die-cut, pre-cut, or black-mark label.
    Rectangular,
    /// Fixed-size rounded-corner rectangular die-cut label (paired with `corner_radius_mm`).
    RoundedRectangle,
    /// Circular die-cut label (paired with `center_hole` for CD/DVD labels).
    Round,
    /// Elliptical / oval die-cut label.
    Oval,
    /// Wristband label with extended non-printable leading/trailing straps (`tails`).
    Wristband,
    /// Fold-over price tag / hang tag (paired with `folds`).
    PriceTag,
    /// Twin-wing / dumbbell-shaped folding eyeglass temple label (paired with `folds` and cutouts).
    Glasses,
    /// Self-expiring visitor badge (paired with `keepout_zones` for the expiring overlay zone).
    SelfExpiring,
    /// Pre-cut die-cut flag label with horizontal fold and non-printable wrap tail (`folds`, `tails`).
    Flag,
    /// File folder / index tab label (paired with `folds` and optional `tab`).
    Folder,
    /// Flattened heat-shrink or industrial tube sleeve.
    Tube,
    /// Self-laminating cable label with a transparent over-laminate band (`laminate_zone`).
    SelfLaminating,
    /// Perforated / hanging / black-mark tag (`folds` and hang-hole `keepout_zones`).
    HangTag,
    /// Die-cut label with physical side/edge notches (e.g., tamper-evident labels).
    Notched,
}

impl LabelShapeKind {
    /// Returns the canonical `snake_case` string matching `PrintProfile::media_shape`.
    pub const fn as_media_shape_str(self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::Rectangular => "rectangular",
            Self::RoundedRectangle => "rounded_rectangle",
            Self::Round => "round",
            Self::Oval => "oval",
            Self::Wristband => "wristband",
            Self::PriceTag => "price_tag",
            Self::Glasses => "glasses",
            Self::SelfExpiring => "self_expiring",
            Self::Flag => "flag",
            Self::Folder => "folder",
            Self::Tube => "tube",
            Self::SelfLaminating => "self_laminating",
            Self::HangTag => "hang_tag",
            Self::Notched => "notched",
        }
    }
}

/// Physical axis of a printer and label stock (independent of UI landscape/portrait orientation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeAxis {
    /// Along the media feed direction (`0` = leading edge -> `printable_length_mm` = trailing edge).
    Feed,
    /// Across the media width / print-head pin axis (`0` -> `printable_height_mm`).
    Cross,
}

/// One of the four physical boundary edges of the printable area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeEdge {
    /// Leading feed edge (`feed = 0`).
    FeedStart,
    /// Trailing feed edge (`feed = printable_length_mm`).
    FeedEnd,
    /// Starting cross edge (`cross = 0`, top edge in landscape view).
    CrossStart,
    /// Ending cross edge (`cross = printable_height_mm`, bottom edge in landscape view).
    CrossEnd,
}

/// Axis-aligned rectangular zone in canonical `(feed, cross)` millimetre coordinates.
///
/// Any omitted start coordinate defaults to `0.0`; any omitted end coordinate defaults to the full
/// printable span on that axis (`printable_length_mm` on `feed`, `printable_height_mm` on `cross`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ShapeRect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_start_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_end_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_start_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_end_mm: Option<f64>,
}

/// Circular region in canonical `(feed, cross)` millimetre coordinates.
///
/// Omitting `feed_mm` or `cross_mm` centers the circle at `span / 2` along that axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeCircle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_mm: Option<f64>,
    pub diameter_mm: f64,
}

/// Unprintable circular center hole (e.g., CD/DVD label center cutout).
///
/// Enforced as a hard non-printable mask in both editor validation and raster/PDF output.
/// Center defaults to `(printable_length_mm / 2, printable_height_mm / 2)` when offsets are omitted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CenterHole {
    pub diameter_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_offset_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_offset_mm: Option<f64>,
}

impl CenterHole {
    /// Creates a centered circular hole of `diameter_mm` millimetres.
    pub const fn centered(diameter_mm: f64) -> Self {
        Self {
            diameter_mm,
            feed_offset_mm: None,
            cross_offset_mm: None,
        }
    }
}

/// Non-printable physical extensions extending beyond the printable area along the `feed` axis
/// (e.g., wristband straps/adhesive ends or pre-cut flag wrap tails).
///
/// Standard 1–3 mm die-cut edge margins do not use `tails`; they are already described by
/// `label_length_mm` and `length_offset_mm`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LabelTails {
    /// Extended non-printable length before `feed = 0` (leading edge), in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leading_mm: Option<f64>,
    /// Extended non-printable length after `feed = printable_length_mm` (trailing edge), in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing_mm: Option<f64>,
    /// Cross-axis width of the leading tail in millimetres (centered on cross axis; full width if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leading_width_mm: Option<f64>,
    /// Cross-axis width of the trailing tail in millimetres (centered on cross axis; full width if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing_width_mm: Option<f64>,
}

/// Physical style of a fold or tear line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoldLineStyle {
    /// Crease / fold line.
    Fold,
    /// Perforated tear or fold line.
    Perforation,
}

/// Fold or perforation line dividing the label into panels.
///
/// `position_axis` names the axis **along which the offset is measured** (perpendicular to the line):
/// - `position_axis = "cross"` -> line at constant `cross`, running parallel to `feed`
///   (horizontal in landscape view, splitting top/bottom panels).
/// - `position_axis = "feed"` -> line at constant `feed`, running parallel to `cross`
///   (vertical in landscape view, splitting leading/trailing panels).
///
/// Use `position_mm` for an exact millimetre offset from `0`, or `position_ratio` (`0.0..=1.0`) for
/// a fraction of the printable span (works for both fixed and continuous lengths). When both are set,
/// `position_mm` takes precedence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoldLine {
    pub position_axis: ShapeAxis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<FoldLineStyle>,
    /// True when the panel on the larger-coordinate side should be rotated 180 degrees to read
    /// upright after folding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invert_back_panel: Option<bool>,
}

/// Semantic category of a keep-out or special-function zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepoutZoneKind {
    /// General non-printable region.
    NoPrint,
    /// Physical hole, hang slot, bridge recess, or edge notch inside the bounding box.
    Cutout,
    /// RFID chip and antenna inlay safe zone.
    RfidInlay,
    /// Self-expiring badge color-change / overlay zone.
    ExpiringOverlay,
    /// Wristband clasp or adhesive closure region.
    Clasp,
    /// Black-mark or optical timing zone.
    SensorMark,
}

/// Enforcement rule for a keep-out zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepoutEnforcement {
    /// Hard non-printable region: editor warns and raster/PDF output clears pixels inside it.
    Mask,
    /// Advisory region: editor shades and warns without forcibly erasing pixels on print.
    Warn,
}

/// Non-printable or advisory keep-out region inside the printable bounding box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeepoutZone {
    pub kind: KeepoutZoneKind,
    /// Defaults to `Mask` for `NoPrint` / `Cutout` and `Warn` for other kinds when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enforcement: Option<KeepoutEnforcement>,
    /// Axis-aligned rectangular geometry (mutually exclusive with `circle`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<ShapeRect>,
    /// Circular geometry (mutually exclusive with `rect`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub circle: Option<ShapeCircle>,
    /// Optional corner radius for rounded-slot or rounded-rectangle zones, in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius_mm: Option<f64>,
}

/// Transparent over-laminate strip on self-laminating cable labels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaminateZone {
    /// Transparent strip rectangle in canonical `(feed, cross)` millimetre coordinates.
    pub region: ShapeRect,
    /// `false` (default): lies inside the printable canvas (editor warns against placing content in it).
    /// `true`: extends physically outside the printable boundary (visual clear-film flap only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside_printable: bool,
}

/// Protruding or index-tab geometry for file-folder / archive index labels (`kind = "folder"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderTabSpec {
    /// Boundary edge along which the tab sits.
    pub edge: ShapeEdge,
    /// Span of the tab along `edge` in millimetres (defaults to full edge span when omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span_mm: Option<f64>,
    /// Depth of the tab perpendicular to `edge`, in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_mm: Option<f64>,
    /// Offset from the zero-origin end of `edge` to the start of the tab, in millimetres
    /// (centered along `edge` when omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_mm: Option<f64>,
    /// Outer corner radius of the tab in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius_mm: Option<f64>,
}

/// Printable manual cut-line shapes available on continuous rolls for hand-trimmed stickers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualCutLineShape {
    Rectangle,
    RoundedRectangle,
    Circle,
    Triangle,
    Hexagon,
    Star,
    Line,
}

/// Capability and safety rules for printable manual cut lines on continuous media.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManualCutLinesSpec {
    /// Whether printable manual cut lines are supported on this profile.
    pub supported: bool,
    /// Cut-line shapes offered by the editor.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<ManualCutLineShape>,
    /// Minimum recommended inset from the trimmed physical edge (inside any overprint bleed), in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_edge_inset_mm: Option<f64>,
}

/// Multi-column side-by-side die-cut layout across the print head (`cross` axis).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultiColumnLayout {
    /// Number of labels side by side across the `cross` axis (`>= 2`).
    pub columns: u8,
    /// Horizontal gap between adjacent columns along the `cross` axis, in millimetres.
    pub cross_gap_mm: f64,
}

/// Structured physical outline and zone specification for a `PrintProfile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabelShape {
    pub kind: LabelShapeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center_hole: Option<CenterHole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tails: Option<LabelTails>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folds: Vec<FoldLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keepout_zones: Vec<KeepoutZone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laminate_zone: Option<LaminateZone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<FolderTabSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_cut_lines: Option<ManualCutLinesSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi_column: Option<MultiColumnLayout>,
}

impl LabelShape {
    /// Creates a minimal `LabelShape` with only `kind` populated and all detail fields empty.
    pub const fn new(kind: LabelShapeKind) -> Self {
        Self {
            kind,
            corner_radius_mm: None,
            center_hole: None,
            tails: None,
            folds: Vec::new(),
            keepout_zones: Vec::new(),
            laminate_zone: None,
            tab: None,
            manual_cut_lines: None,
            multi_column: None,
        }
    }

    /// Creates a round die-cut shape without a center hole.
    pub const fn round() -> Self {
        Self::new(LabelShapeKind::Round)
    }

    /// Creates a round die-cut shape with a centered unprintable hole of `diameter_mm`.
    pub const fn round_with_center_hole(diameter_mm: f64) -> Self {
        let mut shape = Self::round();
        shape.center_hole = Some(CenterHole::centered(diameter_mm));
        shape
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_and_center_hole_serialize_minimally() {
        let round = LabelShape::round();
        assert_eq!(
            serde_json::to_value(&round).unwrap(),
            json!({"kind": "round"})
        );

        let cd = LabelShape::round_with_center_hole(22.0);
        assert_eq!(
            serde_json::to_value(&cd).unwrap(),
            json!({
                "kind": "round",
                "center_hole": { "diameter_mm": 22.0 }
            })
        );
        let decoded: LabelShape =
            serde_json::from_value(serde_json::to_value(&cd).unwrap()).unwrap();
        assert_eq!(decoded, cd);
    }

    #[test]
    fn every_shape_kind_matches_media_shape_string_roundtrip() {
        let cases = [
            (LabelShapeKind::Continuous, "continuous"),
            (LabelShapeKind::Rectangular, "rectangular"),
            (LabelShapeKind::RoundedRectangle, "rounded_rectangle"),
            (LabelShapeKind::Round, "round"),
            (LabelShapeKind::Oval, "oval"),
            (LabelShapeKind::Wristband, "wristband"),
            (LabelShapeKind::PriceTag, "price_tag"),
            (LabelShapeKind::Glasses, "glasses"),
            (LabelShapeKind::SelfExpiring, "self_expiring"),
            (LabelShapeKind::Flag, "flag"),
            (LabelShapeKind::Folder, "folder"),
            (LabelShapeKind::Tube, "tube"),
            (LabelShapeKind::SelfLaminating, "self_laminating"),
            (LabelShapeKind::HangTag, "hang_tag"),
            (LabelShapeKind::Notched, "notched"),
        ];
        for (kind, wire) in cases {
            assert_eq!(kind.as_media_shape_str(), wire);
            let v = serde_json::to_value(kind).unwrap();
            assert_eq!(v, json!(wire));
            assert_eq!(serde_json::from_value::<LabelShapeKind>(v).unwrap(), kind);
        }
    }

    #[test]
    fn all_optional_contract_fields_roundtrip_cleanly() {
        let shape = LabelShape {
            kind: LabelShapeKind::Flag,
            corner_radius_mm: Some(1.5),
            center_hole: Some(CenterHole {
                diameter_mm: 5.0,
                feed_offset_mm: Some(-2.0),
                cross_offset_mm: Some(0.5),
            }),
            tails: Some(LabelTails {
                leading_mm: Some(10.0),
                trailing_mm: Some(40.0),
                leading_width_mm: None,
                trailing_width_mm: Some(7.0),
            }),
            folds: vec![
                FoldLine {
                    position_axis: ShapeAxis::Cross,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: Some(FoldLineStyle::Fold),
                    invert_back_panel: Some(true),
                },
                FoldLine {
                    position_axis: ShapeAxis::Feed,
                    position_mm: Some(25.0),
                    position_ratio: None,
                    style: Some(FoldLineStyle::Perforation),
                    invert_back_panel: None,
                },
            ],
            keepout_zones: vec![
                KeepoutZone {
                    kind: KeepoutZoneKind::RfidInlay,
                    enforcement: Some(KeepoutEnforcement::Warn),
                    rect: Some(ShapeRect {
                        feed_start_mm: Some(5.0),
                        feed_end_mm: Some(20.0),
                        cross_start_mm: Some(3.0),
                        cross_end_mm: Some(14.0),
                    }),
                    circle: None,
                    corner_radius_mm: Some(1.0),
                },
                KeepoutZone {
                    kind: KeepoutZoneKind::Cutout,
                    enforcement: Some(KeepoutEnforcement::Mask),
                    rect: None,
                    circle: Some(ShapeCircle {
                        feed_mm: Some(4.0),
                        cross_mm: None,
                        diameter_mm: 3.0,
                    }),
                    corner_radius_mm: None,
                },
            ],
            laminate_zone: Some(LaminateZone {
                region: ShapeRect {
                    feed_start_mm: None,
                    feed_end_mm: None,
                    cross_start_mm: Some(10.0),
                    cross_end_mm: None,
                },
                outside_printable: false,
            }),
            tab: Some(FolderTabSpec {
                edge: ShapeEdge::CrossStart,
                span_mm: Some(30.0),
                depth_mm: Some(6.0),
                offset_mm: Some(5.0),
                corner_radius_mm: Some(1.5),
            }),
            manual_cut_lines: Some(ManualCutLinesSpec {
                supported: true,
                shapes: vec![
                    ManualCutLineShape::Rectangle,
                    ManualCutLineShape::RoundedRectangle,
                    ManualCutLineShape::Circle,
                    ManualCutLineShape::Triangle,
                    ManualCutLineShape::Hexagon,
                    ManualCutLineShape::Star,
                    ManualCutLineShape::Line,
                ],
                min_edge_inset_mm: Some(1.0),
            }),
            multi_column: Some(MultiColumnLayout {
                columns: 2,
                cross_gap_mm: 3.0,
            }),
        };

        let encoded = serde_json::to_value(&shape).unwrap();
        // Default `false` and `None` fields are omitted.
        assert!(encoded["laminate_zone"].get("outside_printable").is_none());
        assert!(encoded["tails"].get("leading_width_mm").is_none());
        assert!(
            encoded["keepout_zones"][1]["circle"]
                .get("cross_mm")
                .is_none()
        );

        let decoded: LabelShape = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, shape);
    }
}
