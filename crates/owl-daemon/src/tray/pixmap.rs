//! The owl (smoothness.md, section 7): the maintainer's drawing, in full
//! colour on its own navy tile, so it reads on any bar with no second ink.
//! Its pixels are PNGs committed beside this file (`owl/`), rendered from
//! the SVGs in `mockups/icons/` by this module's test `owl_icons`, run on
//! purpose: below 48 px each size its own drawing, from 48 the big one,
//! each with its dot. The background process decodes them and draws
//! nothing but the notification's tile.

use std::io::Cursor;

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

    /// Where it stands in [`Dot::ALL`] and in [`TRAY`]'s rows.
    fn index(self) -> usize {
        match self {
            Dot::None => 0,
            Dot::Blue => 1,
            Dot::Amber => 2,
            Dot::Red => 3,
        }
    }
}

/// The sizes given to the tray, which picks the nearest.
pub const SIZES: [u32; 5] = [16, 22, 24, 32, 48];

/// One size's PNGs, in [`Dot::ALL`]'s order: the SVGs' names, `owl-N`
/// and `owl-N-new`, `-reconnect`, `-important`.
macro_rules! owl {
    ($n:literal) => {
        [
            include_bytes!(concat!("owl/owl-", $n, ".png")).as_slice(),
            include_bytes!(concat!("owl/owl-", $n, "-new.png")).as_slice(),
            include_bytes!(concat!("owl/owl-", $n, "-reconnect.png")).as_slice(),
            include_bytes!(concat!("owl/owl-", $n, "-important.png")).as_slice(),
        ]
    };
}

/// The tray's PNGs, one row a size of [`SIZES`].
const TRAY: [[&[u8]; 4]; 5] = [owl!("16"), owl!("22"), owl!("24"), owl!("32"), owl!("48")];

/// An image the tray reads: `width`, `height`, and ARGB32 pixels in
/// network byte order, as StatusNotifierItem's `IconPixmap` holds them.
pub type Pixmap = (i32, i32, Vec<u8>);

/// The owl and its dot at every size of [`SIZES`]. A PNG that does not
/// decode is logged and left out: the tray picks among the others.
pub fn pixmaps(dot: Dot) -> Vec<Pixmap> {
    SIZES
        .iter()
        .zip(TRAY)
        .filter_map(|(&size, pngs)| match decode(pngs.get(dot.index())?, size) {
            Ok(pixels) => Some((size as i32, size as i32, argb(&pixels))),
            Err(error) => {
                tracing::error!(size, ?dot, %error, "the owl's pixmap does not decode");
                None
            }
        })
        .collect()
}

/// A notification's icon, in pixels (daily-use.md, section 1.3).
pub const BADGE: u32 = 48;
/// The mockup's `.bub .ic`: a 32-unit tile, its corners of 9.
const BADGE_RADIUS: f32 = 9.0 / 32.0;
/// The owl the tile holds, 26 units of its 32 and centred (the mockup's
/// bubble): `owl-32.svg`, the drawing nearest its 39 px.
const BADGE_OWL: &[u8] = include_bytes!("owl/badge.png");

/// The owl on an account's colour, [`BADGE`] pixels square: the mockup's
/// notification icon. Straight RGBA, row by row. Without its owl (a PNG
/// that does not decode, logged), the tile alone.
pub fn badge(colour: [u8; 3]) -> Vec<[u8; 4]> {
    let owl = decode(BADGE_OWL, BADGE).unwrap_or_else(|error| {
        tracing::error!(%error, "the notification's owl does not decode");
        vec![[0; 4]; (BADGE * BADGE) as usize]
    });
    let side = BADGE as f32;
    let radius = side * BADGE_RADIUS;
    let mut pixels = Vec::with_capacity(owl.len());
    for (i, top) in owl.into_iter().enumerate() {
        let (x, y) = (
            (i as u32 % BADGE) as f32 + 0.5,
            (i as u32 / BADGE) as f32 + 0.5,
        );
        // Outside the rounded corners' circles, nothing.
        let corner = |c: f32| c.clamp(radius, side - radius);
        let out = (x - corner(x)).hypot(y - corner(y)) - radius;
        let tile = rgba(colour, (0.5 - out).clamp(0.0, 1.0));
        pixels.push(over(top, tile));
    }
    pixels
}

/// A PNG of ours, `side` pixels square, 8-bit RGBA: straight RGBA, row by
/// row.
fn decode(png: &[u8], side: u32) -> Result<Vec<[u8; 4]>, String> {
    let mut reader = png::Decoder::new(Cursor::new(png))
        .read_info()
        .map_err(|e| e.to_string())?;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or("too large")?];
    let info = reader.next_frame(&mut buffer).map_err(|e| e.to_string())?;
    if (info.width, info.height) != (side, side)
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(format!(
            "{}x{} {:?} {:?}, not {side}x{side} RGBA",
            info.width, info.height, info.color_type, info.bit_depth
        ));
    }
    buffer.truncate(info.buffer_size());
    Ok(buffer.as_chunks::<4>().0.to_vec())
}

/// `top` over `under`, both straight RGBA.
fn over(top: [u8; 4], under: [u8; 4]) -> [u8; 4] {
    let (a, b) = (f32::from(top[3]) / 255.0, f32::from(under[3]) / 255.0);
    let alpha = a + b * (1.0 - a);
    if alpha <= 0.0 {
        return [0; 4];
    }
    let channel = |t: u8, u: u8| {
        ((f32::from(t) * a + f32::from(u) * b * (1.0 - a)) / alpha)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    rgba(
        [
            channel(top[0], under[0]),
            channel(top[1], under[1]),
            channel(top[2], under[2]),
        ],
        alpha,
    )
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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    /// The dots' fill and edge, the mockup's `DOTS`, as the SVGs hold them.
    const DOTS: [(Dot, [u8; 3]); 3] = [
        (Dot::Blue, [0x8F, 0xB3, 0xFF]),
        (Dot::Amber, [0xF5, 0xB4, 0x4A]),
        (Dot::Red, [0xEF, 0x5B, 0x5B]),
    ];
    /// The big owl's navy tile.
    const NAVY: [u8; 3] = [0x0E, 0x1E, 0x47];
    /// The launcher's sizes, in `packaging/icons/hicolor`.
    const HICOLOR: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

    fn at(pixels: &[[u8; 4]], size: u32, x: u32, y: u32) -> [u8; 4] {
        pixels[(y * size + x) as usize]
    }

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The suffix of a dot's SVG and PNG.
    fn suffix(dot: Dot) -> &'static str {
        match dot {
            Dot::None => "",
            Dot::Blue => "-new",
            Dot::Amber => "-reconnect",
            Dot::Red => "-important",
        }
    }

    fn source(name: &str) -> String {
        std::fs::read_to_string(root().join("mockups/icons").join(format!("{name}.svg"))).unwrap()
    }

    /// An SVG's drawing without its outer element, to place in another.
    fn inner(svg: &str) -> &str {
        let start = svg.find("<svg").unwrap();
        let open = start + svg[start..].find('>').unwrap() + 1;
        &svg[open..svg.rfind("</svg>").unwrap()]
    }

    /// The SVG of the tray's owl at `size` with `dot`: below 48 the
    /// size's own file; at 48 the big owl, its dot the 32's scaled by 1.5
    /// (the spec draws dots for the small sizes only).
    fn tray_svg(size: u32, dot: Dot) -> String {
        if size < 48 {
            return source(&format!("owl-{size}{}", suffix(dot)));
        }
        let owl = format!(
            "<g transform=\"scale({})\">{}</g>",
            48.0 / 1254.0,
            inner(&source("owl"))
        );
        // The mockup's `DOTS`: fill and edge.
        let colours = match dot {
            Dot::None => None,
            Dot::Blue => Some(("#8FB3FF", "#2F5FC4")),
            Dot::Amber => Some(("#F5B44A", "#8F5E0A")),
            Dot::Red => Some(("#EF5B5B", "#A3262B")),
        };
        let body = match colours {
            None => owl,
            Some((fill, edge)) => {
                format!(
                    "<defs><mask id=\"dot\"><rect width=\"48\" height=\"48\" fill=\"#fff\"/>\
                     <circle cx=\"40.5\" cy=\"40.5\" r=\"10.5\" fill=\"#000\"/></mask></defs>\
                     <g mask=\"url(#dot)\">{owl}</g><circle cx=\"40.5\" cy=\"40.5\" r=\"6.75\" \
                     fill=\"{fill}\" stroke=\"{edge}\" stroke-width=\"1.5\"/>"
                )
            }
        };
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"48\" height=\"48\" \
             viewBox=\"0 0 48 48\">{body}</svg>"
        )
    }

    /// The notification's owl: `owl-32.svg` at 26/32 of [`BADGE`], centred.
    fn badge_svg() -> String {
        let side = BADGE as f32;
        let owl = side * 26.0 / 32.0;
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{side}\" height=\"{side}\" \
             viewBox=\"0 0 {side} {side}\"><g transform=\"translate({o} {o}) scale({s})\">{}</g></svg>",
            inner(&source("owl-32")),
            o = (side - owl) / 2.0,
            s = owl / 32.0,
        )
    }

    /// A launcher's icon: the size's own drawing below 48, the big one from
    /// 48 (smoothness.md, section 7.2).
    fn launcher_svg(side: u32) -> String {
        if side < 48 {
            source(&format!("owl-{side}"))
        } else {
            source("owl")
        }
    }

    /// `svg` drawn `side` pixels square: straight RGBA, row by row.
    fn render(svg: &str, side: u32) -> Vec<[u8; 4]> {
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
        let mut canvas = resvg::tiny_skia::Pixmap::new(side, side).unwrap();
        let scale = side as f32 / tree.size().width();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut canvas.as_mut(),
        );
        canvas
            .pixels()
            .iter()
            .map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect()
    }

    fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(rgba).unwrap();
    }

    fn owl_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tray/owl")
    }

    fn hicolor_png(side: u32) -> PathBuf {
        root().join(format!(
            "packaging/icons/hicolor/{side}x{side}/apps/hocus-owl.png"
        ))
    }

    /// Every committed image and what it is drawn from.
    fn committed() -> Vec<(PathBuf, u32, String)> {
        let mut all = Vec::new();
        for size in SIZES {
            for dot in Dot::ALL {
                let name = format!("owl-{size}{}.png", suffix(dot));
                all.push((owl_dir().join(name), size, tray_svg(size, dot)));
            }
        }
        all.push((owl_dir().join("badge.png"), BADGE, badge_svg()));
        for side in HICOLOR {
            all.push((hicolor_png(side), side, launcher_svg(side)));
        }
        all
    }

    /// The owl's images written from its SVGs: the tray's and the
    /// notification's (`src/tray/owl/`), and the launcher's
    /// (`packaging/icons/hicolor/`, the scalable one `owl.svg` itself).
    /// Run on purpose, after changing a drawing; the files are committed.
    #[test]
    #[ignore = "writes the owl's images; run on purpose"]
    fn owl_icons() {
        for (path, side, svg) in committed() {
            write_png(&path, side, side, &render(&svg, side).concat());
        }
        let scalable = root().join("packaging/icons/hicolor/scalable/apps/hocus-owl.svg");
        std::fs::write(scalable, source("owl")).unwrap();
    }

    #[test]
    fn the_committed_images_are_the_svgs_drawn() {
        for (path, side, svg) in committed() {
            let bytes = std::fs::read(&path).unwrap();
            let kept = decode(&bytes, side).unwrap();
            let drawn = render(&svg, side);
            // A renderer's rounding may move; a drawing that changed moves
            // far more.
            let close = kept
                .iter()
                .zip(&drawn)
                .all(|(k, d)| k.iter().zip(d).all(|(a, b)| a.abs_diff(*b) <= 2));
            assert!(close, "{} is not its SVG: run owl_icons", path.display());
        }
        let scalable = root().join("packaging/icons/hicolor/scalable/apps/hocus-owl.svg");
        assert_eq!(std::fs::read_to_string(scalable).unwrap(), source("owl"));
    }

    #[test]
    fn every_size_and_dot_is_there_square_argb() {
        for dot in Dot::ALL {
            let pixmaps = pixmaps(dot);
            assert_eq!(pixmaps.len(), SIZES.len(), "{dot:?}");
            for (size, (w, h, bytes)) in SIZES.iter().zip(pixmaps) {
                assert_eq!((w, h), (*size as i32, *size as i32));
                assert_eq!(bytes.len(), (size * size * 4) as usize);
            }
        }
    }

    /// The dot bottom right, in its colour, a clear ring around it, the
    /// owl untouched far from it; no dot, the owl's own corner there.
    #[test]
    fn the_dot_is_bottom_right_cut_out_of_the_owl() {
        // Each size of SIZES, its dot's centre, its outer radius, the ring's.
        let dots = [
            (16, 13.5, 2.5, 3.5),
            (22, 18.5, 3.5, 5.0),
            (24, 20.0, 4.0, 5.5),
            (32, 27.0, 5.0, 7.0),
            (48, 40.5, 7.5, 10.5),
        ];
        for (pngs, (size, centre, dot_r, ring_r)) in TRAY.iter().zip(dots) {
            let plain = decode(pngs[Dot::None.index()], size).unwrap();
            let c = centre as u32;
            let ring = (centre - (dot_r + ring_r) / 2.0) as u32;
            assert!(at(&plain, size, c, c)[3] > 0, "{size} px: the owl's corner");
            for (dot, colour) in DOTS {
                let pixels = decode(pngs[dot.index()], size).unwrap();
                let [r, g, b, a] = at(&pixels, size, c, c);
                assert_eq!(([r, g, b], a), (colour, 255), "{dot:?} at {size} px");
                assert!(
                    at(&pixels, size, ring, c)[3] < 64,
                    "{dot:?} at {size} px: the ring"
                );
                // Clear of the tile's rounded corners, which the dot's mask
                // smooths a little differently.
                for y in size / 4..size / 2 {
                    for x in size / 4..size / 2 {
                        let (with, without) = (at(&pixels, size, x, y), at(&plain, size, x, y));
                        let near = with.iter().zip(without).all(|(a, b)| a.abs_diff(b) <= 2);
                        assert!(near, "{dot:?} at {size} px: ({x}, {y})");
                    }
                }
            }
        }
    }

    #[test]
    fn the_badge_is_the_owl_on_the_account_s_colour() {
        let colour = [0x6C, 0xC2, 0x87];
        let pixels = badge(colour);
        assert_eq!(pixels.len(), (BADGE * BADGE) as usize);
        assert_eq!(at(&pixels, BADGE, 0, 0)[3], 0, "a rounded corner");
        assert_eq!(
            at(&pixels, BADGE, 24, 1),
            [0x6C, 0xC2, 0x87, 255],
            "the tile"
        );
        // The owl's own tile, above its head.
        let [r, g, b, a] = at(&pixels, BADGE, 24, 7);
        assert_eq!(([r, g, b], a), (NAVY, 255));
    }

    /// The owl as PNG files for the maintainer, in `$OWL_SHOTS/tray`: on a
    /// dark, a light and a white bar, a row a dot, a column a size; at
    /// their real size and four times larger. Then the notification's icon
    /// on two accounts' colours and the launcher's on two launchers.
    #[test]
    #[ignore = "writes images; run on purpose with OWL_SHOTS"]
    fn shots() {
        let dir = PathBuf::from(std::env::var_os("OWL_SHOTS").expect("OWL_SHOTS")).join("tray");
        let flat = |pixels: &[[u8; 4]], ground: [u8; 3]| -> Vec<[u8; 4]> {
            pixels
                .iter()
                .map(|&p| over(p, [ground[0], ground[1], ground[2], 255]))
                .collect()
        };
        let bars: [(&str, [u8; 3]); 3] = [
            ("dark", [0x0E, 0x11, 0x1C]),
            ("light", [0xE8, 0xEB, 0xF0]),
            ("white", [0xFF, 0xFF, 0xFF]),
        ];
        for (name, bar) in bars {
            // A cell a size, with room around it: the real size, and 16 to 24 px
            // four times larger.
            for (zoom, cell, sizes) in [(1, 56, &SIZES[..]), (4, 32, &SIZES[..3])] {
                let (columns, rows) = (sizes.len() as u32, Dot::ALL.len() as u32);
                let (width, height) = (columns * cell * zoom, rows * cell * zoom);
                let mut sheet = vec![[bar[0], bar[1], bar[2], 255]; (width * height) as usize];
                for (row, dot) in Dot::ALL.into_iter().enumerate() {
                    for (column, &size) in sizes.iter().enumerate() {
                        let i = SIZES.iter().position(|s| *s == size).unwrap();
                        let pixels = flat(&decode(TRAY[i][dot.index()], size).unwrap(), bar);
                        let offset = (cell - size) / 2;
                        for y in 0..size * zoom {
                            for x in 0..size * zoom {
                                let sx = (column as u32 * cell + offset) * zoom + x;
                                let sy = (row as u32 * cell + offset) * zoom + y;
                                sheet[(sy * width + sx) as usize] =
                                    at(&pixels, size, x / zoom, y / zoom);
                            }
                        }
                    }
                }
                let file = dir.join(format!("tray-{name}-x{zoom}.png"));
                write_png(&file, width, height, &sheet.concat());
            }
        }
        for (name, colour) in [("blue", [0x8F, 0xB3, 0xFF]), ("green", [0x6C, 0xC2, 0x87])] {
            let file = dir.join(format!("badge-{name}.png"));
            write_png(&file, BADGE, BADGE, &badge(colour).concat());
        }
        for (name, ground) in [("dark", [0x24, 0x24, 0x24]), ("light", [0xFA, 0xFA, 0xFA])] {
            for side in [48, 64, 128] {
                let bytes = std::fs::read(hicolor_png(side)).unwrap();
                let pixels = flat(&decode(&bytes, side).unwrap(), ground);
                let file = dir.join(format!("launcher-{side}-on-{name}.png"));
                write_png(&file, side, side, &pixels.concat());
            }
        }
    }
}
