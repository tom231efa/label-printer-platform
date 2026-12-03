//! Single-channel Lanczos3, with a bounded intermediate area.
//! Kernel: sinc(x)*sinc(x/3), support 3; downsampling widens the support.
use anyhow::{Result, ensure};
use image::GrayImage;

struct Kernel {
    start: usize,
    weights: Vec<f32>,
}

fn kernels(source: u32, target: u32) -> Vec<Kernel> {
    let ratio = f64::from(source) / f64::from(target);
    let scale = ratio.max(1.0);
    (0..target)
        .map(|pixel| {
            if source == target {
                return Kernel {
                    start: pixel as usize,
                    weights: vec![1.0],
                };
            }
            let center = (f64::from(pixel) + 0.5) * ratio - 0.5;
            let start = (center - 3.0 * scale).ceil().max(0.0) as usize;
            let end = (center + 3.0 * scale).floor().min(f64::from(source - 1)) as usize;
            let mut weights: Vec<f32> = (start..=end)
                .map(|sample| {
                    let x = (sample as f64 - center) / scale;
                    let sinc = |v: f64| {
                        if v.abs() < 1e-10 {
                            1.0
                        } else {
                            let p = std::f64::consts::PI * v;
                            p.sin() / p
                        }
                    };
                    if x.abs() >= 3.0 {
                        0.0
                    } else {
                        (sinc(x) * sinc(x / 3.0)) as f32
                    }
                })
                .collect();
            let sum: f32 = weights.iter().sum();
            for weight in &mut weights {
                *weight /= sum;
            }
            Kernel { start, weights }
        })
        .collect()
}

pub(super) fn resize(source: &GrayImage, width: u32, height: u32) -> Result<GrayImage> {
    super::dimensions(source.width(), source.height())?;
    super::dimensions(width, height)?;
    if source.dimensions() == (width, height) {
        return Ok(source.clone());
    }
    let (sw, sh, tw, th) = (
        source.width() as usize,
        source.height() as usize,
        width as usize,
        height as usize,
    );
    let horizontal_first = tw * sh <= sw * th;
    let intermediate_pixels = if horizontal_first { tw * sh } else { sw * th };
    ensure!(
        intermediate_pixels as u64 <= super::MAX_PIXELS,
        "图片缩放超出内存限制"
    );
    let horizontal = kernels(source.width(), width);
    let vertical = kernels(source.height(), height);
    let mut intermediate = Vec::new();
    intermediate.try_reserve_exact(intermediate_pixels)?;
    intermediate.resize(intermediate_pixels, 0_f32);
    if horizontal_first {
        for y in 0..sh {
            for (x, kernel) in horizontal.iter().enumerate() {
                intermediate[y * tw + x] = kernel
                    .weights
                    .iter()
                    .enumerate()
                    .map(|(i, weight)| {
                        f32::from(source.as_raw()[y * sw + kernel.start + i]) * weight
                    })
                    .sum();
            }
        }
    } else {
        for (y, kernel) in vertical.iter().enumerate() {
            for x in 0..sw {
                intermediate[y * sw + x] = kernel
                    .weights
                    .iter()
                    .enumerate()
                    .map(|(i, weight)| {
                        f32::from(source.as_raw()[(kernel.start + i) * sw + x]) * weight
                    })
                    .sum();
            }
        }
    }
    let mut result = GrayImage::new(width, height);
    for y in 0..th {
        for x in 0..tw {
            let value: f32 = if horizontal_first {
                let kernel = &vertical[y];
                kernel
                    .weights
                    .iter()
                    .enumerate()
                    .map(|(i, weight)| intermediate[(kernel.start + i) * tw + x] * weight)
                    .sum()
            } else {
                let kernel = &horizontal[x];
                kernel
                    .weights
                    .iter()
                    .enumerate()
                    .map(|(i, weight)| intermediate[y * sw + kernel.start + i] * weight)
                    .sum()
            };
            result.as_mut()[y * tw + x] = value.round().clamp(0.0, 255.0) as u8;
        }
    }
    Ok(result)
}
