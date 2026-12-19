//! The adjustment layers (local masks) packed for the GPU layers kernel in
//! `local.wgsl`, which mirrors [`crate::pipeline::layers::apply_layers_pixel`].
//!
//! Layout, all f32 (counts and offsets are whole numbers, exact below 2^24):
//! a 16-word header (word 0 the layer count, words 4..9 the BT.709 curve's parts),
//! then per enabled layer a 16-word block (shape count, invert, opacity, exposure,
//! contrast, highlights, shadows, whites, blacks, saturation, tint r/g/b) followed by
//! 16 words per shape (kind, mode, invert, six parameters, and for an image its
//! offset, width and height), then the mask images' values (0..255).

use crate::pipeline::layers::{self, AdjustmentLayer, MaskMode, MaskShape};
use crate::pipeline::transfer::Transfer;

pub const HEADER: usize = 16;
pub const BLOCK: usize = 16;

/// Shape kinds; must match the shader.
const LINEAR: f32 = 0.0;
const RADIAL: f32 = 1.0;
const LUMA: f32 = 2.0;
const IMAGE: f32 = 3.0;
const EMPTY: f32 = 4.0;
const COLOUR: f32 = 5.0;

/// Largest buffer this packs, in words (offsets must stay exact in f32).
const MAX_WORDS: usize = 1 << 24;

/// The layers packed for the shader using sRGB transfer; None when there are too many mask pixels.
pub fn pack(list: &[AdjustmentLayer]) -> Option<Vec<f32>> {
    pack_with_transfer(list, Transfer::srgb())
}

/// The layers packed for the shader with the active display `transfer`.
pub fn pack_with_transfer(list: &[AdjustmentLayer], transfer: Transfer) -> Option<Vec<f32>> {
    let mut brush_masks_used = 0usize;
    let mut brush_ops_used = 0usize;
    pack_with(list, transfer, MAX_WORDS, |shape| {
        layers::shape_bitmap_with_budget(shape, &mut brush_masks_used, &mut brush_ops_used)
    })
}

fn pack_with<F>(
    list: &[AdjustmentLayer],
    transfer: Transfer,
    max_words: usize,
    mut load_bitmap: F,
) -> Option<Vec<f32>>
where
    F: FnMut(&MaskShape) -> Option<std::sync::Arc<layers::MaskBitmap>>,
{
    let max_words = max_words.min(MAX_WORDS);
    let active: Vec<&AdjustmentLayer> = list.iter().filter(|l| l.enabled && l.opacity > 1e-4).collect();
    let mut shapes: usize = 0;
    for layer in &active {
        let count = layer.components.len().checked_add(1)?;
        shapes = shapes.checked_add(count)?;
    }
    let blocks = active.len().checked_add(shapes)?;
    let image_base = blocks
        .checked_mul(BLOCK)
        .and_then(|words| words.checked_add(HEADER))?;
    if image_base > max_words {
        return None;
    }

    let mut out = Vec::new();
    out.try_reserve_exact(image_base).ok()?;
    out.resize(image_base, 0.0f32);
    out[0] = active.len() as f32;
    out[4..9].copy_from_slice(&transfer.parts());

    let mut at = HEADER;
    for layer in active {
        let block = [
            (1 + layer.components.len()) as f32,
            layer.invert as u8 as f32,
            layer.opacity,
            layer.exposure,
            layer.contrast,
            layer.highlights,
            layer.shadows,
            layer.whites,
            layer.blacks,
            layer.saturation,
            layer.tint_r,
            layer.tint_g,
            layer.tint_b,
        ];
        out[at..at + block.len()].copy_from_slice(&block);
        at += BLOCK;
        let parts = std::iter::once((MaskMode::Add, false, &layer.shape))
            .chain(layer.components.iter().map(|c| (c.mode, c.invert, &c.shape)));
        for (mode, invert, shape) in parts {
            let mut p = [0.0f32; 6];
            let mut img_meta = [0.0f32; 3];
            let kind = match shape {
                MaskShape::LinearGradient { start_x, start_y, end_x, end_y } => {
                    let coords = [*start_x, *start_y, *end_x, *end_y];
                    let len_sq = (end_x - start_x).powi(2) + (end_y - start_y).powi(2);
                    if coords.iter().all(|v| v.is_finite()) && len_sq.is_finite() {
                        p[..4].copy_from_slice(&coords);
                        LINEAR
                    } else {
                        EMPTY
                    }
                }
                MaskShape::RadialGradient { center_x, center_y, radius_x, radius_y, feather } => {
                    let params = [*center_x, *center_y, *radius_x, *radius_y, *feather];
                    if params.iter().all(|v| v.is_finite()) {
                        p[..5].copy_from_slice(&params);
                        RADIAL
                    } else {
                        EMPTY
                    }
                }
                MaskShape::LumaRange { min_luma, max_luma, falloff } => {
                    let params = [*min_luma, *max_luma, *falloff];
                    if params.iter().all(|v| v.is_finite()) {
                        p[..3].copy_from_slice(&params);
                        LUMA
                    } else {
                        EMPTY
                    }
                }
                MaskShape::ColorRange { r, g, b, range, feather } => {
                    if [*r, *g, *b, *range, *feather].iter().all(|v| v.is_finite()) {
                        let t = layers::oklab_of(*r, *g, *b);
                        if t.iter().all(|v| v.is_finite()) {
                            p[..5].copy_from_slice(&[t[0], t[1], t[2], *range, *feather]);
                            COLOUR
                        } else {
                            EMPTY
                        }
                    } else {
                        EMPTY
                    }
                }
                MaskShape::Bitmap { .. } | MaskShape::Brush { .. } => match load_bitmap(shape) {
                    Some(m) => {
                        if m.width == 0
                            || m.height == 0
                            || m.width.checked_mul(m.height) != Some(m.data.len())
                        {
                            return None;
                        }
                        let offset = out.len();
                        let next_total = offset.checked_add(m.data.len())?;
                        if next_total > max_words {
                            return None;
                        }
                        let needed = m.data.len();
                        if out.capacity() - out.len() < needed {
                            let grow = out.len().max(needed).min(max_words - out.len());
                            out.try_reserve_exact(grow).ok()?;
                        }
                        out.extend(m.data.iter().map(|&v| v as f32));
                        img_meta = [offset as f32, m.width as f32, m.height as f32];
                        IMAGE
                    }
                    None => EMPTY,
                },
            };
            let s = &mut out[at..at + BLOCK];
            s[0] = kind;
            s[1] = match mode {
                MaskMode::Add => 0.0,
                MaskMode::Subtract => 1.0,
                MaskMode::Intersect => 2.0,
            };
            s[2] = invert as u8 as f32;
            s[3..9].copy_from_slice(&p);
            s[9..12].copy_from_slice(&img_meta);
            at += BLOCK;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::pipeline::layers::{BrushStroke, MaskBitmap, MaskComponent};

    #[test]
    fn pack_rejects_single_and_combined_bitmaps_exceeding_max_words_before_extending() {
        // 1. Single bitmap exceeding MAX_WORDS (4097 * 4097 = 16,785,409 > 16,777,216) must return None
        // without allocating a 64+ MiB f32 vector.
        let single_layer = AdjustmentLayer {
            shape: MaskShape::Bitmap { path: "huge.png".into() },
            ..AdjustmentLayer::default()
        };
        let huge = Arc::new(MaskBitmap {
            width: 4097,
            height: 4097,
            data: vec![128u8; 4097 * 4097],
        });
        assert!(pack_with(&[single_layer], Transfer::srgb(), MAX_WORDS, |_| Some(Arc::clone(&huge))).is_none());

        // 2. Short-circuit verification: first bitmap exceeds small cap -> loader is never called for shape 2.
        let two_shape_layer = AdjustmentLayer {
            shape: MaskShape::Bitmap { path: "first.png".into() },
            components: vec![MaskComponent {
                mode: MaskMode::Add,
                invert: false,
                shape: MaskShape::Bitmap { path: "second.png".into() },
            }],
            ..AdjustmentLayer::default()
        };
        let small_cap = HEADER + BLOCK * 3 + 8;
        let mut calls = 0usize;
        let res = pack_with(&[two_shape_layer], Transfer::srgb(), small_cap, |_| {
            calls += 1;
            Some(Arc::new(MaskBitmap {
                width: 3,
                height: 3,
                data: vec![200u8; 9],
            }))
        });
        assert!(res.is_none());
        assert_eq!(calls, 1, "must abort before loading or extending subsequent bitmaps");

        // 3. Multi-layer combined bitmaps at exact boundary vs +1 over boundary.
        let two_layers = vec![
            AdjustmentLayer {
                shape: MaskShape::Bitmap { path: "a".into() },
                ..AdjustmentLayer::default()
            },
            AdjustmentLayer {
                shape: MaskShape::Bitmap { path: "b".into() },
                ..AdjustmentLayer::default()
            },
        ];
        let exact_cap = HEADER + BLOCK * 4 + 10;
        let packed = pack_with(&two_layers, Transfer::srgb(), exact_cap, |shape| match shape {
            MaskShape::Bitmap { path } if path == "a" => Some(Arc::new(MaskBitmap {
                width: 3,
                height: 2,
                data: vec![10, 20, 30, 40, 50, 60],
            })),
            MaskShape::Bitmap { path } if path == "b" => Some(Arc::new(MaskBitmap {
                width: 2,
                height: 2,
                data: vec![70, 80, 90, 100],
            })),
            _ => None,
        })
        .expect("exact max_words boundary must succeed");
        assert_eq!(packed.len(), exact_cap);
        assert!(packed.capacity() <= exact_cap, "capacity {} exceeded max_words {exact_cap}", packed.capacity());

        let over = pack_with(&two_layers, Transfer::srgb(), exact_cap, |shape| match shape {
            MaskShape::Bitmap { path } if path == "a" => Some(Arc::new(MaskBitmap {
                width: 3,
                height: 2,
                data: vec![10; 6],
            })),
            MaskShape::Bitmap { path } if path == "b" => Some(Arc::new(MaskBitmap {
                width: 5,
                height: 1,
                data: vec![20; 5],
            })),
            _ => None,
        });
        assert!(over.is_none(), "6 + 5 > 10 pixels must be rejected");

        // 4. Public pack() end-to-end over real MAX_WORDS using 16 square brush masks (aspect=1.0 =>
        // 1024x1024 = 1,048,576 px each; HEADER + 17 * BLOCK + 16 * 1,048,576 = 16,777,504 > 16,777,216).
        let make_brush = |aspect: f32| MaskShape::Brush {
            strokes: vec![BrushStroke {
                points: vec![[0.5, 0.5]],
                size: 0.001,
                ..BrushStroke::default()
            }],
            aspect,
            cache: Default::default(),
        };
        let huge_brushes = AdjustmentLayer {
            shape: make_brush(1.0),
            components: (0..15)
                .map(|_| MaskComponent {
                    mode: MaskMode::Add,
                    invert: false,
                    shape: make_brush(1.0),
                })
                .collect(),
            ..AdjustmentLayer::default()
        };
        assert!(pack(&[huge_brushes]).is_none());

        // 5. Public pack() on 64 layers x 33 narrow-aspect (aspect=20.0 => 51x1024) brushes caps
        // rasterization at MAX_BRUSH_MASKS_PER_RECIPE (16) and encodes excess brushes as EMPTY.
        let hostile_layers: Vec<AdjustmentLayer> = (0..layers::MAX_LAYERS)
            .map(|_| AdjustmentLayer {
                shape: make_brush(20.0),
                components: (0..layers::MAX_MASK_COMPONENTS)
                    .map(|_| MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: make_brush(20.0),
                    })
                    .collect(),
                ..AdjustmentLayer::default()
            })
            .collect();
        let t0 = std::time::Instant::now();
        let packed_hostile = pack(&hostile_layers).expect("16 narrow brushes fit well inside MAX_WORDS");
        assert!(t0.elapsed().as_secs_f32() < 5.0, "hostile pack took {:?}", t0.elapsed());
        let mut image_shapes = 0usize;
        let mut empty_shapes = 0usize;
        let mut cursor = HEADER;
        for _ in 0..layers::MAX_LAYERS {
            let n_shapes = packed_hostile[cursor] as usize;
            cursor += BLOCK;
            for _ in 0..n_shapes {
                let kind = packed_hostile[cursor];
                if kind == IMAGE {
                    image_shapes += 1;
                } else if kind == EMPTY {
                    empty_shapes += 1;
                }
                cursor += BLOCK;
            }
        }
        assert_eq!(image_shapes, layers::MAX_BRUSH_MASKS_PER_RECIPE);
        assert_eq!(
            empty_shapes,
            layers::MAX_LAYERS * (1 + layers::MAX_MASK_COMPONENTS) - layers::MAX_BRUSH_MASKS_PER_RECIPE
        );
    }

    #[test]
    fn pack_rejects_layer_and_shape_blocks_exceeding_max_words_before_allocating_out() {
        // Exact boundary on image_base without allocating beyond max_words.
        let layer = AdjustmentLayer {
            shape: MaskShape::Bitmap { path: "never_loaded".into() },
            ..AdjustmentLayer::default()
        };
        let image_base = HEADER + BLOCK * 2;
        let mut calls = 0usize;
        let exact = pack_with(std::slice::from_ref(&layer), Transfer::srgb(), image_base, |_| {
            calls += 1;
            None
        })
        .expect("image_base == max_words must succeed when no image pixels follow");
        assert_eq!(exact.len(), image_base);
        assert_eq!(calls, 1);

        // image_base == max_words + 1 must fail before touching loader or allocating out.
        let mut rejected_calls = 0usize;
        let rejected = pack_with(std::slice::from_ref(&layer), Transfer::srgb(), image_base - 1, |_| {
            rejected_calls += 1;
            None
        });
        assert!(rejected.is_none());
        assert_eq!(rejected_calls, 0, "must reject before entering loop or allocating out");

        // Public pack() over real MAX_WORDS with MAX_WORDS / BLOCK components (image_base > MAX_WORDS).
        let huge_components = AdjustmentLayer {
            components: vec![MaskComponent::default(); MAX_WORDS / BLOCK],
            ..AdjustmentLayer::default()
        };
        assert!(pack(&[huge_components]).is_none());

        // Malformed MaskBitmaps must be rejected cleanly.
        let malformed_cases = [
            MaskBitmap { width: 0, height: 4, data: Vec::new() },
            MaskBitmap { width: 4, height: 0, data: Vec::new() },
            MaskBitmap { width: 4, height: 4, data: vec![0u8; 15] },
            MaskBitmap { width: 4, height: 4, data: vec![0u8; 17] },
            MaskBitmap { width: usize::MAX, height: 2, data: Vec::new() },
        ];
        for bad in malformed_cases {
            let bad = Arc::new(bad);
            assert!(
                pack_with(std::slice::from_ref(&layer), Transfer::srgb(), MAX_WORDS, |_| Some(Arc::clone(&bad))).is_none(),
                "malformed MaskBitmap {}x{} (len={}) must be rejected",
                bad.width,
                bad.height,
                bad.data.len()
            );
        }
    }

    #[test]
    fn pack_valid_layers_produces_exact_shader_word_layout() {
        // Empty, disabled, near-zero opacity, and NaN opacity layers produce header-only output.
        let skipped = vec![
            AdjustmentLayer { enabled: false, opacity: 1.0, ..AdjustmentLayer::default() },
            AdjustmentLayer { enabled: true, opacity: 1e-4, ..AdjustmentLayer::default() },
            AdjustmentLayer { enabled: true, opacity: f32::NAN, ..AdjustmentLayer::default() },
        ];
        for list in [Vec::new(), skipped] {
            let out = pack(&list).expect("empty/disabled layers must pack");
            assert_eq!(out.len(), HEADER);
            assert_eq!(out[0], 0.0);
            assert_eq!(&out[4..9], &Transfer::srgb().parts());
        }

        // Multi-layer fixture covering all 6 MaskShape kinds, all 3 MaskModes, invert flags, and missing/loaded bitmaps.
        let list = vec![
            AdjustmentLayer {
                enabled: true,
                invert: true,
                opacity: 0.75,
                exposure: 0.5,
                contrast: 15.0,
                highlights: -20.0,
                shadows: 25.0,
                whites: 10.0,
                blacks: -5.0,
                saturation: 12.0,
                tint_r: 0.1,
                tint_g: -0.2,
                tint_b: 0.3,
                shape: MaskShape::LinearGradient {
                    start_x: 0.1,
                    start_y: 0.2,
                    end_x: 0.8,
                    end_y: 0.9,
                },
                components: vec![
                    MaskComponent {
                        mode: MaskMode::Subtract,
                        invert: true,
                        shape: MaskShape::RadialGradient {
                            center_x: 0.5,
                            center_y: 0.4,
                            radius_x: 0.3,
                            radius_y: 0.2,
                            feather: 0.6,
                        },
                    },
                    MaskComponent {
                        mode: MaskMode::Intersect,
                        invert: false,
                        shape: MaskShape::LumaRange {
                            min_luma: 0.1,
                            max_luma: 0.7,
                            falloff: 0.15,
                        },
                    },
                    MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: MaskShape::ColorRange {
                            r: 0.6,
                            g: 0.4,
                            b: 0.2,
                            range: 0.25,
                            feather: 0.5,
                        },
                    },
                ],
                ..AdjustmentLayer::default()
            },
            AdjustmentLayer {
                enabled: true,
                invert: false,
                opacity: 1.0,
                exposure: -0.25,
                shape: MaskShape::Bitmap { path: "loaded.png".into() },
                components: vec![
                    MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: MaskShape::Bitmap { path: "missing.png".into() },
                    },
                    MaskComponent {
                        mode: MaskMode::Subtract,
                        invert: true,
                        shape: MaskShape::Brush {
                            strokes: vec![BrushStroke { points: vec![[0.5, 0.5]], ..BrushStroke::default() }],
                            aspect: 1.0,
                            cache: Default::default(),
                        },
                    },
                    MaskComponent {
                        mode: MaskMode::Intersect,
                        invert: false,
                        shape: MaskShape::Brush {
                            strokes: Vec::new(),
                            aspect: 1.0,
                            cache: Default::default(),
                        },
                    },
                ],
                ..AdjustmentLayer::default()
            },
        ];

        let bmp_data = vec![0u8, 64, 128, 255];
        let brush_data = vec![10u8, 20, 30, 40, 50, 60];
        let packed = pack_with(&list, Transfer::srgb(), MAX_WORDS, |shape| match shape {
            MaskShape::Bitmap { path } if path == "loaded.png" => Some(Arc::new(MaskBitmap {
                width: 2,
                height: 2,
                data: bmp_data.clone(),
            })),
            MaskShape::Bitmap { .. } => None,
            MaskShape::Brush { strokes, .. } if !strokes.is_empty() => Some(Arc::new(MaskBitmap {
                width: 3,
                height: 2,
                data: brush_data.clone(),
            })),
            MaskShape::Brush { .. } => None,
            _ => None,
        })
        .expect("valid fixture must pack");

        // 2 layers + 8 shapes = 10 blocks -> image_base = 16 + 160 = 176; + 4 + 6 = 186 words.
        let image_base = HEADER + BLOCK * 10;
        assert_eq!(packed.len(), image_base + 10);
        assert_eq!(packed[0], 2.0);
        assert_eq!(&packed[4..9], &Transfer::srgb().parts());

        // Layer 0 block at HEADER (16..32)
        let l0 = &packed[HEADER..HEADER + BLOCK];
        assert_eq!(
            &l0[..13],
            &[4.0, 1.0, 0.75, 0.5, 15.0, -20.0, 25.0, 10.0, -5.0, 12.0, 0.1, -0.2, 0.3]
        );
        assert_eq!(&l0[13..16], &[0.0, 0.0, 0.0]);

        // Shape 0 (LinearGradient, Add=0, invert=0)
        let s0 = &packed[HEADER + BLOCK..HEADER + BLOCK * 2];
        assert_eq!(&s0[0..7], &[LINEAR, 0.0, 0.0, 0.1, 0.2, 0.8, 0.9]);
        // Shape 1 (RadialGradient, Subtract=1, invert=1)
        let s1 = &packed[HEADER + BLOCK * 2..HEADER + BLOCK * 3];
        assert_eq!(&s1[0..8], &[RADIAL, 1.0, 1.0, 0.5, 0.4, 0.3, 0.2, 0.6]);
        // Shape 2 (LumaRange, Intersect=2, invert=0)
        let s2 = &packed[HEADER + BLOCK * 3..HEADER + BLOCK * 4];
        assert_eq!(&s2[0..6], &[LUMA, 2.0, 0.0, 0.1, 0.7, 0.15]);
        // Shape 3 (ColorRange, Add=0, invert=0)
        let s3 = &packed[HEADER + BLOCK * 4..HEADER + BLOCK * 5];
        let oklab = layers::oklab_of(0.6, 0.4, 0.2);
        assert_eq!(&s3[0..8], &[COLOUR, 0.0, 0.0, oklab[0], oklab[1], oklab[2], 0.25, 0.5]);

        // Layer 1 block at HEADER + BLOCK * 5
        let l1 = &packed[HEADER + BLOCK * 5..HEADER + BLOCK * 6];
        assert_eq!(&l1[..4], &[4.0, 0.0, 1.0, -0.25]);

        // Layer 1 Shape 0 (loaded Bitmap -> IMAGE at image_base, 2x2)
        let s4 = &packed[HEADER + BLOCK * 6..HEADER + BLOCK * 7];
        assert_eq!(&s4[0..3], &[IMAGE, 0.0, 0.0]);
        assert_eq!(&s4[9..12], &[image_base as f32, 2.0, 2.0]);
        // Layer 1 Shape 1 (missing Bitmap -> EMPTY)
        let s5 = &packed[HEADER + BLOCK * 7..HEADER + BLOCK * 8];
        assert_eq!(&s5[0..3], &[EMPTY, 0.0, 0.0]);
        assert_eq!(&s5[9..12], &[0.0, 0.0, 0.0]);
        // Layer 1 Shape 2 (loaded Brush -> IMAGE at image_base + 4, 3x2, Subtract=1, invert=1)
        let s6 = &packed[HEADER + BLOCK * 8..HEADER + BLOCK * 9];
        assert_eq!(&s6[0..3], &[IMAGE, 1.0, 1.0]);
        assert_eq!(&s6[9..12], &[(image_base + 4) as f32, 3.0, 2.0]);
        // Layer 1 Shape 3 (empty Brush -> EMPTY, Intersect=2, invert=0)
        let s7 = &packed[HEADER + BLOCK * 9..HEADER + BLOCK * 10];
        assert_eq!(&s7[0..3], &[EMPTY, 2.0, 0.0]);
        assert_eq!(&s7[9..12], &[0.0, 0.0, 0.0]);

        // Image payload words match exact 0.0..=255.0 f32 values.
        assert_eq!(&packed[image_base..image_base + 4], &[0.0, 64.0, 128.0, 255.0]);
        assert_eq!(
            &packed[image_base + 4..image_base + 10],
            &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0]
        );
    }

    #[test]
    fn pack_emits_empty_and_zero_non_finite_words_for_hostile_shapes() {
        let hostile = vec![
            AdjustmentLayer {
                enabled: true,
                opacity: 1.0,
                exposure: 0.75,
                shape: MaskShape::ColorRange {
                    r: 1e20,
                    g: 0.0,
                    b: 0.0,
                    range: 0.2,
                    feather: 0.5,
                },
                components: vec![
                    MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: MaskShape::ColorRange {
                            r: f32::NAN,
                            g: 0.5,
                            b: 0.5,
                            range: 0.2,
                            feather: 0.5,
                        },
                    },
                    MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: MaskShape::LinearGradient {
                            start_x: -1e38,
                            start_y: 0.0,
                            end_x: 1e38,
                            end_y: 0.0,
                        },
                    },
                    MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: MaskShape::LinearGradient {
                            start_x: -1e20,
                            start_y: 0.0,
                            end_x: 1e20,
                            end_y: 0.0,
                        },
                    },
                    MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: MaskShape::RadialGradient {
                            center_x: f32::INFINITY,
                            center_y: 0.5,
                            radius_x: 0.3,
                            radius_y: 0.3,
                            feather: 0.5,
                        },
                    },
                    MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: MaskShape::LumaRange {
                            min_luma: f32::NAN,
                            max_luma: 1.0,
                            falloff: 0.1,
                        },
                    },
                ],
                ..AdjustmentLayer::default()
            },
        ];

        let packed = pack(&hostile).expect("hostile shapes should pack safely as EMPTY");
        assert!(
            packed.iter().all(|w| w.is_finite()),
            "packed SSBO must contain zero non-finite words"
        );
        // Layer 0 has 6 shapes (1 primary + 5 components); all 6 must be encoded as EMPTY with zeroed params.
        assert_eq!(packed[HEADER], 6.0);
        for idx in 0..6usize {
            let block = &packed[HEADER + BLOCK * (1 + idx)..HEADER + BLOCK * (2 + idx)];
            assert_eq!(block[0], EMPTY, "hostile shape #{idx} must encode as EMPTY");
            assert_eq!(&block[3..9], &[0.0; 6], "EMPTY shape #{idx} params must stay zeroed");
        }
    }
}
