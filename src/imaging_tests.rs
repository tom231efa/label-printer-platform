use super::*;
use image::{GenericImageView, ImageBuffer, Rgb, RgbImage, Rgba, RgbaImage};

const ALGORITHMS: [&str; 5] = ["threshold", "otsu", "sauvola", "floyd_steinberg", "bayer"];

fn encoded(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, format).unwrap();
    output.into_inner()
}

fn png(gray: GrayImage) -> Vec<u8> {
    encoded(DynamicImage::ImageLuma8(gray), ImageFormat::Png)
}
fn pixels(result: &MonochromeResult) -> Vec<u8> {
    let decoded = image::load_from_memory(&result.png).unwrap();
    assert_eq!(
        decoded.color(),
        image::ColorType::L8,
        "output must be grayscale with no alpha"
    );
    assert_eq!(decoded.dimensions(), (result.width, result.height));
    let pixels = decoded.into_luma8().into_raw();
    assert!(pixels.iter().all(|p| *p == 0 || *p == 255));
    pixels
}

#[test]
fn transparent_pixels_and_half_coverage_are_composited_before_thresholding() {
    let image = RgbaImage::from_fn(5, 1, |x, _| {
        Rgba(match x {
            0 => [0, 0, 0, 0],
            1 => [0, 0, 0, 127],
            2 => [0, 0, 0, 128],
            3 => [0, 0, 0, 255],
            _ => [255, 0, 255, 0],
        })
    });
    let result = convert(
        &encoded(DynamicImage::ImageRgba8(image), ImageFormat::Png),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(pixels(&result), [255, 255, 0, 0, 255]);
    assert!((result.black_ratio - 0.4).abs() < f64::EPSILON);
    let invisible = RgbaImage::from_pixel(40, 40, Rgba([0, 0, 0, 0]));
    let result = convert(
        &encoded(DynamicImage::ImageRgba8(invisible), ImageFormat::Png),
        &ImageSettings {
            target_width: Some(9),
            target_height: Some(9),
            sharpen: 2.0,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        pixels(&result).iter().all(|p| *p == 255),
        "transparent black must not make resizing halos"
    );
}

#[test]
fn pure_black_white_and_single_pixel_axes_survive_every_algorithm() {
    for algorithm in ALGORITHMS {
        for (w, h) in [(1, 1), (1, 31), (31, 1), (25, 17)] {
            for value in [0, 255] {
                let source = png(GrayImage::from_pixel(w, h, Luma([value])));
                let result = convert(
                    &source,
                    &ImageSettings {
                        algorithm: algorithm.into(),
                        ..Default::default()
                    },
                )
                .unwrap();
                assert!(
                    pixels(&result).iter().all(|p| *p == value),
                    "{algorithm} changed {value} on {w}×{h}"
                );
            }
        }
    }
}

#[test]
fn otsu_separates_adjacent_levels_and_has_a_defined_flat_fallback() {
    let source = png(GrayImage::from_fn(40, 8, |x, _| {
        Luma([if x < 20 { 99 } else { 100 }])
    }));
    let result = convert(
        &source,
        &ImageSettings {
            algorithm: "otsu".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result.threshold_used, 100);
    assert_eq!(result.black_ratio, 0.5);
    for value in [0, 127, 128, 255] {
        let result = convert(
            &png(GrayImage::from_pixel(8, 8, Luma([value]))),
            &ImageSettings {
                algorithm: "otsu".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.threshold_used, 128);
        assert_eq!(result.black_ratio, if value < 128 { 1.0 } else { 0.0 });
        assert!(result.warnings.iter().any(|w| w.contains("明暗单一")));
    }
}

#[test]
fn dithering_preserves_gradient_density_and_invert_is_an_exact_complement() {
    let gradient = png(GrayImage::from_fn(256, 64, |x, _| Luma([x as u8])));
    for algorithm in ALGORITHMS {
        let settings = ImageSettings {
            algorithm: algorithm.into(),
            ..Default::default()
        };
        let result = convert(&gradient, &settings).unwrap();
        if algorithm != "sauvola" {
            assert!(
                (result.black_ratio - 0.5).abs() < 0.02,
                "{algorithm}: {}",
                result.black_ratio
            );
        }
        let inverted = convert(
            &gradient,
            &ImageSettings {
                invert: true,
                ..settings
            },
        )
        .unwrap();
        for (normal, reverse) in pixels(&result).iter().zip(pixels(&inverted)) {
            assert_eq!(u16::from(*normal) + u16::from(reverse), 255);
        }
        assert!((result.black_ratio + inverted.black_ratio - 1.0).abs() < 0.000001);
    }
}

#[test]
fn sauvola_handles_an_uneven_scan_better_than_one_global_threshold() {
    let (w, h) = (320, 96);
    let ink = |x: u32, y: u32| (15..81).contains(&y) && x % 20 < 5 && y % 24 < 18;
    let source = png(GrayImage::from_fn(w, h, |x, y| {
        let background = 120 + (x * 100 / (w - 1)) as u8;
        Luma([background - if ink(x, y) { 65 } else { 0 }])
    }));
    let accuracy = |values: Vec<u8>| -> f64 {
        values
            .iter()
            .enumerate()
            .filter(|(i, value)| (**value == 0) == ink(*i as u32 % w, *i as u32 / w))
            .count() as f64
            / f64::from(w * h)
    };
    let global = convert(&source, &Default::default()).unwrap();
    let adaptive = convert(
        &source,
        &ImageSettings {
            algorithm: "sauvola".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let global_accuracy = accuracy(pixels(&global));
    let local_accuracy = accuracy(pixels(&adaptive));
    eprintln!("uneven_scan: global={global_accuracy:.6}, sauvola={local_accuracy:.6}");
    assert!(local_accuracy > 0.98);
    assert!(local_accuracy > global_accuracy + 0.06);
}

#[test]
fn brightness_gamma_and_auto_contrast_have_documented_direction() {
    let source = png(GrayImage::from_fn(256, 8, |x, _| Luma([x as u8])));
    let normal = convert(&source, &Default::default()).unwrap().black_ratio;
    for settings in [
        ImageSettings {
            brightness: 0.2,
            ..Default::default()
        },
        ImageSettings {
            gamma: 2.0,
            ..Default::default()
        },
    ] {
        assert!(convert(&source, &settings).unwrap().black_ratio < normal);
    }
    assert!(
        convert(
            &source,
            &ImageSettings {
                brightness: -0.2,
                ..Default::default()
            }
        )
        .unwrap()
        .black_ratio
            > normal
    );
    let low_contrast = png(GrayImage::from_fn(256, 8, |x, _| {
        Luma([150 + (x / 8) as u8])
    }));
    assert_eq!(
        convert(&low_contrast, &Default::default())
            .unwrap()
            .black_ratio,
        0.0
    );
    let balanced = convert(
        &low_contrast,
        &ImageSettings {
            auto_contrast: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!((balanced.black_ratio - 0.5).abs() < 0.05);
    let flat = convert(
        &png(GrayImage::from_pixel(4, 4, Luma([255]))),
        &ImageSettings {
            auto_contrast: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(flat.black_ratio, 0.0);
}

#[test]
fn sharpen_ignores_flat_fields_and_cannot_create_unbounded_halos() {
    let mut flat = GrayImage::from_pixel(9, 9, Luma([147]));
    sharpen(&mut flat, 2.0);
    assert!(flat.as_raw().iter().all(|p| *p == 147));
    let mut edge = GrayImage::from_fn(40, 10, |x, _| Luma([if x < 20 { 80 } else { 180 }]));
    let before = edge.clone();
    sharpen(&mut edge, 2.0);
    assert!(
        edge.as_raw()
            .iter()
            .zip(before.as_raw())
            .all(|(a, b)| (i16::from(*a) - i16::from(*b)).abs() <= 48)
    );
}

#[test]
fn resize_modes_and_extreme_aspect_ratio_are_bounded() {
    let source = png(GrayImage::from_pixel(100, 50, Luma([0])));
    for (fit, ratio) in [("contain", 0.5), ("cover", 1.0), ("stretch", 1.0)] {
        let result = convert(
            &source,
            &ImageSettings {
                fit: fit.into(),
                target_width: Some(40),
                target_height: Some(40),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((result.width, result.height), (40, 40));
        assert_eq!(result.black_ratio, ratio);
    }
    let result = convert(
        &source,
        &ImageSettings {
            target_width: Some(20),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!((result.width, result.height), (20, 10));
    let wide = png(GrayImage::from_pixel(MAX_EDGE, 1, Luma([255])));
    let result = convert(
        &wide,
        &ImageSettings {
            fit: "cover".into(),
            target_width: Some(1),
            target_height: Some(MAX_EDGE),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!((result.width, result.height), (1, MAX_EDGE));
    assert_eq!(result.black_ratio, 0.0);
    let stretched = convert(
        &wide,
        &ImageSettings {
            fit: "stretch".into(),
            target_width: Some(1),
            target_height: Some(MAX_EDGE),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!((stretched.width, stretched.height), (1, MAX_EDGE));
    assert_eq!(stretched.black_ratio, 0.0);
}

#[test]
fn shrinking_fine_checkerboards_uses_antialiasing_before_thresholding() {
    let source = GrayImage::from_fn(100, 100, |x, y| {
        Luma([if (x + y) % 2 == 0 { 0 } else { 255 }])
    });
    let resized = resample::resize(&source, 10, 10).unwrap();
    let average = resized.as_raw().iter().map(|p| f64::from(*p)).sum::<f64>() / 100.0;
    assert!((average - 127.5).abs() < 1.0);
    assert!(
        resized.as_raw().iter().all(|p| (120..=135).contains(p)),
        "nearest-neighbor aliasing must not erase the alternating texture"
    );
}

#[test]
fn all_enabled_source_formats_decode_and_gif_reports_first_frame_only() {
    let image = RgbImage::from_fn(16, 8, |x, _| Rgb([if x < 8 { 0 } else { 255 }; 3]));
    for format in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::Gif,
        ImageFormat::Bmp,
        ImageFormat::Tiff,
        ImageFormat::WebP,
    ] {
        let source = encoded(DynamicImage::ImageRgb8(image.clone()), format);
        let result = convert(&source, &Default::default()).unwrap();
        assert_eq!((result.width, result.height), (16, 8), "{format:?}");
        pixels(&result);
    }
    let mut animation = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut animation);
        for value in [0, 255] {
            encoder
                .encode_frame(image::Frame::new(RgbaImage::from_pixel(
                    8,
                    8,
                    Rgba([value, value, value, 255]),
                )))
                .unwrap();
        }
    }
    let result = convert(&animation, &Default::default()).unwrap();
    assert_eq!(result.black_ratio, 1.0);
    assert!(result.warnings.iter().any(|w| w.contains("GIF 仅使用首帧")));
}

#[test]
fn invalid_settings_corrupt_files_and_resource_exhaustion_are_rejected() {
    let source = png(GrayImage::from_pixel(1, 1, Luma([255])));
    for settings in [
        ImageSettings {
            algorithm: "unknown".into(),
            ..Default::default()
        },
        ImageSettings {
            brightness: f32::NAN,
            ..Default::default()
        },
        ImageSettings {
            contrast: f32::INFINITY,
            ..Default::default()
        },
        ImageSettings {
            gamma: 0.0,
            ..Default::default()
        },
        ImageSettings {
            adaptive_window: 4,
            ..Default::default()
        },
        ImageSettings {
            adaptive_k: -0.1,
            ..Default::default()
        },
        ImageSettings {
            target_width: Some(0),
            ..Default::default()
        },
        ImageSettings {
            target_width: Some(MAX_EDGE + 1),
            ..Default::default()
        },
        ImageSettings {
            target_width: Some(4001),
            target_height: Some(4000),
            ..Default::default()
        },
    ] {
        assert!(convert(&source, &settings).is_err());
    }
    for bad in [&[][..], b"not an image", &source[..source.len() / 2]] {
        assert!(convert(bad, &Default::default()).is_err());
    }
    assert!(
        convert(&vec![0; MAX_SOURCE_BYTES + 1], &Default::default())
            .unwrap_err()
            .to_string()
            .contains("20 MB")
    );
    let oversized = png(GrayImage::from_pixel(4001, 4000, Luma([255])));
    assert!(
        convert(&oversized, &Default::default())
            .unwrap_err()
            .to_string()
            .contains("图片尺寸过大")
    );
    let overwide = png(GrayImage::from_pixel(MAX_EDGE + 1, 1, Luma([255])));
    assert!(convert(&overwide, &Default::default()).is_err());
    assert!(dimensions(0, 1).is_err());
}

#[test]
fn binary_previews_remain_pixel_identical_when_submitted_to_brother() {
    let source = png(GrayImage::from_fn(127, 64, |x, y| {
        Luma([((x * 255 / 126) + (y % 7)).min(255) as u8])
    }));
    for algorithm in ALGORITHMS {
        let converted = convert(
            &source,
            &ImageSettings {
                algorithm: algorithm.into(),
                ..Default::default()
            },
        )
        .unwrap();
        let preview = pixels(&converted);
        let repeated = convert(&converted.png, &Default::default()).unwrap();
        assert_eq!(
            pixels(&repeated),
            preview,
            "default conversion must not dither twice: {algorithm}"
        );
        let raster = crate::protocol::brother::encode_png(&converted.png, 6).unwrap();
        // Read the actual 70-byte-per-column uncompressed payload, using the
        // documented 6mm right margin of 256 dots and MSB-first bit order.
        let offset = raster.len() - 1 - 127 * 73;
        for x in 0..127 {
            for y in 0..64 {
                let line = &raster[offset + x * 73..offset + (x + 1) * 73];
                assert_eq!(&line[..3], &[0x47, 70, 0]);
                let pin = 256 + y;
                let printed = (line[3 + pin / 8] & (0x80 >> (pin % 8))) != 0;
                assert_eq!(
                    printed,
                    preview[y * 127 + x] == 0,
                    "{algorithm}: print mismatch at {x},{y}"
                );
            }
        }
    }
}

#[test]
fn performance_fixture_records_processing_time_without_machine_specific_deadlines() {
    let source = png(ImageBuffer::from_fn(1200, 800, |x, y| {
        Luma([((x * 17 + y * 3) % 256) as u8])
    }));
    for algorithm in ALGORITHMS {
        let result = convert(
            &source,
            &ImageSettings {
                algorithm: algorithm.into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((result.width, result.height), (1200, 800));
        eprintln!(
            "imaging_performance algorithm={algorithm} pixels=960000 elapsed_ms={} png_bytes={} black_ratio={:.6}",
            result.elapsed_ms,
            result.png.len(),
            result.black_ratio
        );
    }
}
