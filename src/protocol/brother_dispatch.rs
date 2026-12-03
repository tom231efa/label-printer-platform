//! Protocol sub-family dispatch for Brother P-touch (`brother_raster`) job planning and encoding.
use super::{
    codec_cube, codec_d410, codec_d450, codec_e3e5, codec_e550, codec_h500, codec_p710bt,
    codec_p910bt, codec_pt9800,
    encoding::{self, EncodedJob, PlannedJob},
    options::PrintOptions,
};
use crate::models::BrotherFamily;
use anyhow::{Result, bail};

/// Dispatches job planning to the sub-family encoder for `options.series.family`.
/// `pt-G-core` routes directly to the untouched baseline encoder (`brother_encoding.rs`).
pub fn plan_job(
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<PlannedJob> {
    match options.series.family {
        BrotherFamily::PtGCore => encoding::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtG9800 => codec_pt9800::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtGE550 => codec_e550::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtGP910bt => codec_p910bt::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtGP710bt => codec_p710bt::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtGE3e5 => codec_e3e5::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtGD410 => codec_d410::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtGD450 => codec_d450::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtGH500 => codec_h500::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::PtBtCube => codec_cube::plan_job(pages, order, tape_width_mm, options),
        BrotherFamily::QlG
        | BrotherFamily::Ql2Bson
        | BrotherFamily::TdG2000
        | BrotherFamily::TdG4000
        | BrotherFamily::TdGModern
        | BrotherFamily::RjG
        | BrotherFamily::FbplSeries43
        | BrotherFamily::VcZink => bail!("该协议族暂未接入编码器"),
    }
}

pub(crate) fn plan_job_inner(
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    options: &PrintOptions,
    initialize: bool,
) -> Result<PlannedJob> {
    match options.series.family {
        BrotherFamily::PtGCore => {
            encoding::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtG9800 => {
            codec_pt9800::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtGE550 => {
            codec_e550::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtGP910bt => {
            codec_p910bt::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtGP710bt => {
            codec_p710bt::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtGE3e5 => {
            codec_e3e5::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtGD410 => {
            codec_d410::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtGD450 => {
            codec_d450::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtGH500 => {
            codec_h500::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::PtBtCube => {
            codec_cube::plan_job_inner(pages, order, tape_width_mm, options, initialize)
        }
        BrotherFamily::QlG
        | BrotherFamily::Ql2Bson
        | BrotherFamily::TdG2000
        | BrotherFamily::TdG4000
        | BrotherFamily::TdGModern
        | BrotherFamily::RjG
        | BrotherFamily::FbplSeries43
        | BrotherFamily::VcZink => bail!("该协议族暂未接入编码器"),
    }
}

/// Dispatches job encoding to the sub-family encoder for `options.series.family`.
/// `pt-G-core` routes directly to the untouched baseline encoder (`brother_encoding.rs`).
pub fn encode_job(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<EncodedJob> {
    encode_job_with_options(payloads, tape_width_mm, options, true, false)
}

/// Dispatches job encoding with explicit `initialize` and `capture_previews` flags so callers
/// (such as per-page record previews and template-mode printing) share the exact same pass.
pub(crate) fn encode_job_with_options(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    initialize: bool,
    capture_previews: bool,
) -> Result<EncodedJob> {
    match options.series.family {
        BrotherFamily::PtGCore => encoding::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            capture_previews,
        ),
        BrotherFamily::PtG9800 => codec_pt9800::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_pt9800::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtGE550 => codec_e550::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_e550::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtGP910bt => codec_p910bt::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_p910bt::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtGP710bt => codec_p710bt::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_p710bt::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtGE3e5 => codec_e3e5::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_e3e5::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtGD410 => codec_d410::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_d410::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtGD450 => codec_d450::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_d450::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtGH500 => codec_h500::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_h500::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::PtBtCube => codec_cube::encode_job_inner(
            payloads,
            tape_width_mm,
            options,
            initialize,
            codec_cube::WireConfig::default(),
            capture_previews,
        ),
        BrotherFamily::QlG
        | BrotherFamily::Ql2Bson
        | BrotherFamily::TdG2000
        | BrotherFamily::TdG4000
        | BrotherFamily::TdGModern
        | BrotherFamily::RjG
        | BrotherFamily::FbplSeries43
        | BrotherFamily::VcZink => bail!("该协议族暂未接入编码器"),
    }
}

/// Encodes a job without `ESC @` initialization for temporary P-touch Template mode switching.
pub(super) fn encode_template_job(
    pages: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<EncodedJob> {
    match options.series.family {
        BrotherFamily::PtGCore
        | BrotherFamily::PtG9800
        | BrotherFamily::PtGE550
        | BrotherFamily::PtGE3e5 => {
            encode_job_with_options(pages, tape_width_mm, options, false, false)
        }
        _ => bail!("该协议族暂不支持模板模式切换打印"),
    }
}
