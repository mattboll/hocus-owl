//! The owl the tray shows (window-reading.md, section 11), drawn here at
//! each size rather than scaled: the mockup's owl (`ic.owl`, a 24-unit
//! stroke drawing) and its dot, top right, cut out of the owl with a
//! clear ring as the mockup's ring of the bar's colour, which a pixmap
//! cannot know. Each pixel's coverage is its distance to the strokes:
//! smooth edges, no drawing library in the background process.

/// The dot (daily-use.md, section 7): none, new mail, an account to sign
/// in again, new important mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dot {
    None,
    Blue,
    Amber,
    Red,
}

impl Dot {
    pub const ALL: [Dot; 4] = [Dot::None, Dot::Blue, Dot::Amber, Dot::Red];

    fn colour(self) -> Option<[u8; 3]> {
        match self {
            Dot::None => None,
            // The mockup's `DOTS`: blue, amber (the window's warning) and red.
            Dot::Blue => Some([0x8F, 0xB3, 0xFF]),
            Dot::Amber => Some([0xF5, 0xB4, 0x4A]),
            Dot::Red => Some([0xEF, 0x5B, 0x5B]),
        }
    }
}

/// The sizes given to the tray, which picks the nearest.
pub const SIZES: [u32; 5] = [16, 22, 24, 32, 48];

/// The owl's stroke: the mockup's `--text2` on its dark bar.
const OWL: [u8; 3] = [0xD5, 0xDB, 0xE5];
/// A dark edge around the strokes, so the owl reads on a light panel too.
const HALO: [u8; 3] = [0x0E, 0x11, 0x1C];
const HALO_WIDTH: f32 = 0.9;
const HALO_ALPHA: f32 = 0.7;
/// The mockup's stroke width, in the drawing's 24 units.
const STROKE: f32 = 1.7;
/// Below this many pixels a stroke fades: small sizes draw it wider.
const THINNEST: f32 = 1.35;
/// The dot's radius, the clear ring around it, and its centre, in units.
const DOT_RADIUS: f32 = 4.4;
const RING: f32 = 1.5;
const DOT_AT: (f32, f32) = (24.0 - DOT_RADIUS, DOT_RADIUS);

/// An image the tray reads: `width`, `height`, and ARGB32 pixels in
/// network byte order, as StatusNotifierItem's `IconPixmap` holds them.
pub type Pixmap = (i32, i32, Vec<u8>);

/// The owl and its dot at every size of [`SIZES`].
pub fn pixmaps(dot: Dot) -> Vec<Pixmap> {
    SIZES
        .iter()
        .map(|&size| {
            let side = size as i32;
            (side, side, argb(&draw(size, dot)))
        })
        .collect()
}

/// The owl and its dot, `size` pixels square: straight (not
/// premultiplied) RGBA, row by row.
pub fn draw(size: u32, dot: Dot) -> Vec<[u8; 4]> {
    let scale = size as f32 / 24.0;
    let half = (STROKE * scale).max(THINNEST) / 2.0;
    let mut pixels = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            // The pixel's centre, in units.
            let p = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let from_owl = owl_distance(p) * scale;
            let from_dot = distance(p, DOT_AT) * scale;
            let (disc, cut) = match dot.colour() {
                Some(_) => (
                    coverage(from_dot, DOT_RADIUS * scale),
                    1.0 - coverage(from_dot, (DOT_RADIUS + RING) * scale),
                ),
                None => (0.0, 1.0),
            };
            // Bottom up: the halo, the owl, the dot; each over the one
            // below, premultiplied.
            let layers = [
                (
                    HALO,
                    coverage(from_owl, half + HALO_WIDTH) * HALO_ALPHA * cut,
                ),
                (OWL, coverage(from_owl, half) * cut),
                (dot.colour().unwrap_or(OWL), disc),
            ];
            let mut sum = [0.0f32; 3];
            let mut alpha = 0.0f32;
            for (colour, a) in layers {
                for (s, c) in sum.iter_mut().zip(colour) {
                    *s = f32::from(c) * a + *s * (1.0 - a);
                }
                alpha = a + alpha * (1.0 - a);
            }
            let channel = |s: f32| {
                if alpha > 0.0 {
                    (s / alpha).round().clamp(0.0, 255.0) as u8
                } else {
                    0
                }
            };
            pixels.push(rgba(sum.map(channel), alpha));
        }
    }
    pixels
}

/// A notification's icon, in pixels (daily-use.md, section 1.3).
pub const BADGE: u32 = 48;
/// The mockup's `.bub .ic`: a 32-unit tile, its corners of 9, the owl 20
/// across in the mockup's `--onAcc`.
const BADGE_RADIUS: f32 = 9.0 / 32.0;
const BADGE_OWL: f32 = 20.0 / 32.0;
const ON_COLOUR: [u8; 3] = [0x0B, 0x10, 0x20];

/// The owl on an account's colour, [`BADGE`] pixels square: the mockup's
/// notification icon. Straight RGBA, row by row.
pub fn badge(colour: [u8; 3]) -> Vec<[u8; 4]> {
    on_tile(
        BADGE,
        Tile {
            colour,
            rim: None,
            owl: ON_COLOUR,
        },
    )
}

/// The launcher's icon (daily-use.md, section 2.3): the window header's
/// owl, its light strokes on a dark rounded tile, so it reads on light
/// and dark launchers. The tile is the mockup's dark `--page2`, its rim
/// `--text2` of the light theme, the owl the dark theme's `--text2`.
#[cfg(test)]
pub const LAUNCHER_TILE: [u8; 3] = [0x0E, 0x12, 0x1C];
#[cfg(test)]
pub const LAUNCHER_RIM: [u8; 3] = [0x2A, 0x31, 0x42];
/// The rim's width, a part of the side.
pub const LAUNCHER_RIM_WIDTH: f32 = 2.0 / 128.0;

/// The launcher's icon, `side` pixels square: straight RGBA, row by row.
#[cfg(test)]
pub fn launcher(side: u32) -> Vec<[u8; 4]> {
    on_tile(
        side,
        Tile {
            colour: LAUNCHER_TILE,
            rim: Some(LAUNCHER_RIM),
            owl: OWL,
        },
    )
}

/// The launcher's icon as an SVG, the same drawing as [`launcher`].
#[cfg(test)]
pub fn launcher_svg() -> String {
    let hex = |[r, g, b]: [u8; 3]| format!("#{r:02X}{g:02X}{b:02X}");
    let side = 128.0;
    let rim = side * LAUNCHER_RIM_WIDTH;
    let owl = side * BADGE_OWL;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"128\" height=\"128\" \
         viewBox=\"0 0 128 128\">\n\
         <rect x=\"{half}\" y=\"{half}\" width=\"{inner}\" height=\"{inner}\" rx=\"{radius}\" \
         fill=\"{tile}\" stroke=\"{rim_colour}\" stroke-width=\"{rim}\"/>\n\
         <g transform=\"translate({offset} {offset}) scale({scale})\" fill=\"none\" \
         stroke=\"{owl_colour}\" stroke-width=\"{STROKE}\" stroke-linecap=\"round\" \
         stroke-linejoin=\"round\">\n\
         <path d=\"M5 4l3 3h8l3-3v9a7 7 0 0 1-14 0z\"/><circle cx=\"9\" cy=\"11\" r=\"2.2\"/>\
         <circle cx=\"15\" cy=\"11\" r=\"2.2\"/><path d=\"M11 14.5l1 1.2 1-1.2\"/>\n\
         </g>\n</svg>\n",
        half = rim / 2.0,
        inner = side - rim,
        radius = side * BADGE_RADIUS - rim / 2.0,
        tile = hex(LAUNCHER_TILE),
        rim_colour = hex(LAUNCHER_RIM),
        offset = (side - owl) / 2.0,
        scale = owl / 24.0,
        owl_colour = hex(OWL),
    )
}

/// What a tile under the owl is drawn with.
struct Tile {
    colour: [u8; 3],
    /// A rim around it, [`LAUNCHER_RIM_WIDTH`] of its side.
    rim: Option<[u8; 3]>,
    owl: [u8; 3],
}

/// The owl on a rounded tile, `side` pixels square, as the mockup's
/// `.bub .ic`: corners of 9 in 32, the owl 20 across.
fn on_tile(side_px: u32, tile: Tile) -> Vec<[u8; 4]> {
    let side = side_px as f32;
    let radius = side * BADGE_RADIUS;
    // The owl's 24 units, centred.
    let owl = side * BADGE_OWL;
    let scale = owl / 24.0;
    let offset = (side - owl) / 2.0;
    let half = (STROKE * scale).max(THINNEST) / 2.0;
    let rim_width = (side * LAUNCHER_RIM_WIDTH).max(1.0);
    let mix = |c: [u8; 3], under: [u8; 3], a: f32| {
        [0, 1, 2].map(|i| {
            (f32::from(c[i]) * a + f32::from(under[i]) * (1.0 - a))
                .round()
                .clamp(0.0, 255.0) as u8
        })
    };
    let mut pixels = Vec::with_capacity((side_px * side_px) as usize);
    for y in 0..side_px {
        for x in 0..side_px {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Outside the rounded corners' circles, nothing.
            let corner = |c: f32| c.clamp(radius, side - radius);
            let out = distance((px, py), (corner(px), corner(py))) - radius;
            let inside = (0.5 - out).clamp(0.0, 1.0);
            let ground = match tile.rim {
                Some(rim) => mix(rim, tile.colour, (out + rim_width + 0.5).clamp(0.0, 1.0)),
                None => tile.colour,
            };
            let unit = ((px - offset) / scale, (py - offset) / scale);
            let stroke = coverage(owl_distance(unit) * scale, half);
            pixels.push(rgba(mix(tile.owl, ground, stroke), inside));
        }
    }
    pixels
}

/// How much of a pixel `d` pixels from a shape's middle line lies within
/// `half` of it: a one-pixel ramp across the edge.
fn coverage(d: f32, half: f32) -> f32 {
    (half + 0.5 - d).clamp(0.0, 1.0)
}

fn rgba(colour: [u8; 3], alpha: f32) -> [u8; 4] {
    let a = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
    if a == 0 {
        return [0; 4];
    }
    [colour[0], colour[1], colour[2], a]
}

fn argb(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels
        .iter()
        .flat_map(|[r, g, b, a]| [*a, *r, *g, *b])
        .collect()
}

/// The distance, in units, from `p` to the owl's strokes: the mockup's
/// `M5 4l3 3h8l3-3v9a7 7 0 0 1-14 0z`, two eyes of radius 2.2, and the
/// beak `M11 14.5l1 1.2 1-1.2`.
fn owl_distance(p: (f32, f32)) -> f32 {
    const LINES: [((f32, f32), (f32, f32)); 7] = [
        ((5.0, 4.0), (8.0, 7.0)),
        ((8.0, 7.0), (16.0, 7.0)),
        ((16.0, 7.0), (19.0, 4.0)),
        ((19.0, 4.0), (19.0, 13.0)),
        ((5.0, 13.0), (5.0, 4.0)),
        ((11.0, 14.5), (12.0, 15.7)),
        ((12.0, 15.7), (13.0, 14.5)),
    ];
    let lines = LINES
        .iter()
        .map(|(a, b)| segment(p, *a, *b))
        .fold(f32::INFINITY, f32::min);
    let eyes = [(9.0, 11.0), (15.0, 11.0)]
        .iter()
        .map(|c| (distance(p, *c) - 2.2).abs())
        .fold(f32::INFINITY, f32::min);
    // The body's lower half circle, centre (12, 13), radius 7.
    let body = if p.1 >= 13.0 {
        (distance(p, (12.0, 13.0)) - 7.0).abs()
    } else {
        distance(p, (5.0, 13.0)).min(distance(p, (19.0, 13.0)))
    };
    lines.min(eyes).min(body)
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    distance(p, (a.0 + t * dx, a.1 + t * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[[u8; 4]], size: u32, x: u32, y: u32) -> [u8; 4] {
        pixels[(y * size + x) as usize]
    }

    #[test]
    fn the_dot_is_its_colour_and_the_owl_is_cut_around_it() {
        for size in SIZES {
            let plain = draw(size, Dot::None);
            let centre = |v: f32| (v * size as f32 / 24.0) as u32;
            let (dx, dy) = (centre(DOT_AT.0), centre(DOT_AT.1));
            for (dot, colour) in [
                (Dot::Blue, [0x8F, 0xB3, 0xFF]),
                (Dot::Amber, [0xF5, 0xB4, 0x4A]),
                (Dot::Red, [0xEF, 0x5B, 0x5B]),
            ] {
                let pixels = draw(size, dot);
                let [r, g, b, a] = at(&pixels, size, dx, dy);
                assert_eq!(([r, g, b], a), (colour, 255), "{dot:?} at {size} px");
                // Far from the dot, the owl is untouched.
                let low = size * 3 / 4;
                for x in 0..size / 2 {
                    assert_eq!(at(&pixels, size, x, low), at(&plain, size, x, low));
                }
            }
            // No dot: the ear's tip is drawn where the dot would be.
            let ear = (centre(19.0), centre(4.0));
            assert!(at(&plain, size, ear.0, ear.1)[3] > 0, "{size} px");
        }
    }

    #[test]
    fn the_badge_is_the_owl_on_the_account_s_colour() {
        let colour = [0x8F, 0xB3, 0xFF];
        let pixels = badge(colour);
        assert_eq!(pixels.len(), (BADGE * BADGE) as usize);
        assert_eq!(at(&pixels, BADGE, 0, 0)[3], 0, "a rounded corner");
        assert_eq!(
            at(&pixels, BADGE, 24, 2),
            [0x8F, 0xB3, 0xFF, 255],
            "the tile"
        );
        // The right eye's ring, at (11.2, 11) of the owl's 24 units.
        let [r, g, b, a] = at(&pixels, BADGE, 23, 22);
        assert!(
            r < 0x30 && g < 0x30 && b < 0x40 && a == 255,
            "{:?}",
            [r, g, b, a]
        );
    }

    #[test]
    fn the_launcher_s_owl_is_light_on_its_dark_tile() {
        let side = 128;
        let pixels = launcher(side);
        assert_eq!(at(&pixels, side, 0, 0)[3], 0, "a rounded corner");
        assert_eq!(
            at(&pixels, side, 64, 16),
            [LAUNCHER_TILE[0], LAUNCHER_TILE[1], LAUNCHER_TILE[2], 255],
            "the tile, above the owl"
        );
        assert_eq!(at(&pixels, side, 64, 0)[..3], LAUNCHER_RIM, "the rim");
        // The left ear's line, at (6.5, 5.5) of the owl's 24 units.
        let unit = 128.0 * BADGE_OWL / 24.0;
        let offset = (128.0 - 128.0 * BADGE_OWL) / 2.0;
        let (x, y) = ((offset + 6.5 * unit) as u32, (offset + 5.5 * unit) as u32);
        assert_eq!(at(&pixels, side, x, y), [OWL[0], OWL[1], OWL[2], 255]);
        assert!(launcher_svg().contains("M5 4l3 3h8l3-3v9a7 7 0 0 1-14 0z"));
    }

    /// The launcher's icon written where the package takes it,
    /// `packaging/icons/hicolor/`: the SVG and each size's PNG, drawn the
    /// same way. Run on purpose, after changing the drawing; the files
    /// are committed.
    #[test]
    #[ignore = "writes the package's icons; run on purpose"]
    fn launcher_icons() {
        let hicolor =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/icons/hicolor");
        let scalable = hicolor.join("scalable/apps");
        std::fs::create_dir_all(&scalable).unwrap();
        std::fs::write(scalable.join("hocus-owl.svg"), launcher_svg()).unwrap();
        for side in [16_u32, 24, 32, 48, 64, 128, 256] {
            let dir = hicolor.join(format!("{side}x{side}/apps"));
            std::fs::create_dir_all(&dir).unwrap();
            let file = std::fs::File::create(dir.join("hocus-owl.png")).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), side, side);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::High);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&launcher(side).concat()).unwrap();
        }
    }

    #[test]
    fn every_size_is_square_argb() {
        for dot in Dot::ALL {
            for (size, (w, h, bytes)) in SIZES.iter().zip(pixmaps(dot)) {
                assert_eq!((w, h), (*size as i32, *size as i32));
                assert_eq!(bytes.len(), (size * size * 4) as usize);
            }
        }
    }

    /// The pixmaps as PNG files for the maintainer, in `$OWL_SHOTS/tray`:
    /// each state at 48, 24 and 16 px, and a sheet of all three on a dark
    /// and a light bar, four times larger.
    #[test]
    #[ignore = "writes images; run on purpose with OWL_SHOTS"]
    fn shots() {
        let dir = std::path::PathBuf::from(std::env::var_os("OWL_SHOTS").expect("OWL_SHOTS"))
            .join("tray");
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, width: u32, height: u32, rgba: &[u8]| {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        };
        // The mockup's dark bar, and a light panel.
        let bars: [[u8; 3]; 2] = [[0x0E, 0x11, 0x1C], [0xE8, 0xEB, 0xF0]];
        const ZOOM: u32 = 4;
        const CELL: u32 = 56;
        for dot in Dot::ALL {
            let state = format!("{dot:?}").to_lowercase();
            for size in [48, 24, 16] {
                let pixels: Vec<u8> = draw(size, dot).concat();
                write(&format!("owl-{state}-{size}.png"), size, size, &pixels);
            }
            let (width, height) = (3 * CELL * ZOOM, 2 * CELL * ZOOM);
            let mut sheet = vec![0u8; (width * height * 4) as usize];
            for (row, bar) in bars.iter().enumerate() {
                for (column, size) in [16u32, 24, 48].into_iter().enumerate() {
                    let pixels = draw(size, dot);
                    let offset = (CELL - size) / 2;
                    for y in 0..CELL {
                        for x in 0..CELL {
                            let [r, g, b, a] = if (offset..offset + size).contains(&x)
                                && (offset..offset + size).contains(&y)
                            {
                                at(&pixels, size, x - offset, y - offset)
                            } else {
                                [0; 4]
                            };
                            let a = f32::from(a) / 255.0;
                            let over = |c: u8, under: u8| {
                                (f32::from(c) * a + f32::from(under) * (1.0 - a)).round() as u8
                            };
                            let colour = [over(r, bar[0]), over(g, bar[1]), over(b, bar[2]), 255];
                            for zy in 0..ZOOM {
                                for zx in 0..ZOOM {
                                    let sx = (column as u32 * CELL + x) * ZOOM + zx;
                                    let sy = (row as u32 * CELL + y) * ZOOM + zy;
                                    let i = ((sy * width + sx) * 4) as usize;
                                    sheet[i..i + 4].copy_from_slice(&colour);
                                }
                            }
                        }
                    }
                }
            }
            write(&format!("sheet-{state}.png"), width, height, &sheet);
        }
        // The launcher's icon, on a dark and a light launcher.
        for (name, ground) in [("dark", [0x24, 0x24, 0x24]), ("light", [0xFA, 0xFA, 0xFA])] {
            let side = 64;
            let mut pixels = Vec::new();
            for [r, g, b, a] in launcher(side) {
                let a = f32::from(a) / 255.0;
                let over = |c: u8, under: u8| {
                    (f32::from(c) * a + f32::from(under) * (1.0 - a)).round() as u8
                };
                pixels.extend([
                    over(r, ground[0]),
                    over(g, ground[1]),
                    over(b, ground[2]),
                    255,
                ]);
            }
            write(&format!("launcher-on-{name}.png"), side, side, &pixels);
        }
        // A notification's icon, on two accounts' colours.
        for (name, colour) in [("blue", [0x8F, 0xB3, 0xFF]), ("green", [0x6C, 0xC2, 0x87])] {
            let pixels: Vec<u8> = badge(colour).concat();
            write(&format!("badge-{name}.png"), BADGE, BADGE, &pixels);
        }
    }
}
