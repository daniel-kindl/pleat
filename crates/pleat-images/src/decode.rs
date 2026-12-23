//! Turns the bytes of a PNG or SVG file into pixels. Only the decoder process
//! does this.

use std::io::Cursor;
use std::sync::{Arc, OnceLock};

use image::codecs::png::PngDecoder;
use image::{DynamicImage, ImageDecoder, Limits, RgbaImage, imageops};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::fontdb::{Database, Family, Query};
use resvg::usvg::{FontResolver, ImageHrefResolver, Options, Tree};

/// The most pixels of a side, and of the whole picture. A picture of 3840 by
/// 2160 pixels is within them.
const MOST_SIDE: u32 = 8192;
const MOST_PIXELS: u32 = 8 * 1024 * 1024;

const TOO_LARGE: &str = "too large";

/// The first bytes of each PNG file.
const PNG: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

/// Where a picture is drawn. A wider one is made smaller, with its
/// proportions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    /// The width in logical pixels.
    pub width: f32,
    /// How many pixels of the display a logical one has.
    pub scale: f32,
}

/// The pixels, from the top left, each as blue, green, red and alpha, and the
/// size in logical pixels in which to draw them.
#[derive(Debug, PartialEq)]
pub struct Decoded {
    pub columns: u32,
    pub rows: u32,
    pub width: f32,
    pub height: f32,
    pub pixels: Vec<u8>,
}

/// Decodes a PNG or SVG file. What it is, its first bytes tell.
pub fn decode(bytes: &[u8], space: Space) -> Result<Decoded, String> {
    let is_usable = |number: f32| number.is_finite() && number > 0.;
    if !is_usable(space.width) || !is_usable(space.scale) {
        return Err("no place to draw it".to_owned());
    }
    if bytes.starts_with(&PNG) {
        png(bytes, space)
    } else {
        svg(bytes, space)
    }
}

/// The size to draw in, and the columns and rows of pixels for it. Neither is
/// less than a pixel of the display, so a flat picture is a line.
fn fit(width: f32, height: f32, space: Space) -> (f32, f32, u32, u32) {
    let part = (space.width / width).min(1.);
    let least = 1. / space.scale;
    let (width, height) = ((width * part).max(least), (height * part).max(least));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast from f32 keeps to the range of u32, and the caller refuses a large one"
    )]
    let count = |length: f32| ((length * space.scale).round() as u32).max(1);
    (width, height, count(width), count(height))
}

const fn is_too_large(columns: u32, rows: u32) -> bool {
    columns > MOST_SIDE || rows > MOST_SIDE || columns * rows > MOST_PIXELS
}

fn png(bytes: &[u8], space: Space) -> Result<Decoded, String> {
    let broken = |error: &image::ImageError| format!("not a valid PNG file: {error}");
    let mut limits = Limits::default();
    // Up to 8 bytes a pixel.
    limits.max_alloc = Some(u64::from(MOST_PIXELS) * 8 + 1024 * 1024);
    // Not `ImageReader`, which brings in the decoder of each format that GPUI
    // has on. This one has read only the header yet.
    let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits);
    let decoder = decoder.map_err(|error| broken(&error))?;
    let (columns, rows) = decoder.dimensions();
    if is_too_large(columns, rows) {
        return Err(TOO_LARGE.to_owned());
    }
    let picture = DynamicImage::from_decoder(decoder)
        .map_err(|error| broken(&error))?
        .into_rgba8();
    #[expect(clippy::cast_precision_loss, reason = "at most MOST_SIDE")]
    let (width, height, fit_columns, fit_rows) = fit(columns as f32, rows as f32, space);
    // Not larger than it is: the window does that.
    let mut picture = if fit_columns < columns {
        smaller(&picture, fit_columns, fit_rows.min(rows))
    } else {
        picture
    };
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Decoded {
        columns: picture.width(),
        rows: picture.height(),
        width,
        height,
        pixels: picture.into_raw(),
    })
}

/// A transparent pixel has a color too, which must not show when it is mixed
/// with the ones beside it.
fn smaller(picture: &RgbaImage, columns: u32, rows: u32) -> RgbaImage {
    let mut picture = picture.clone();
    for pixel in picture.pixels_mut() {
        let [.., alpha] = pixel.0;
        for color in &mut pixel.0[..3] {
            *color = part(u16::from(*color) * u16::from(alpha) + 127, 255);
        }
    }
    let mut small = imageops::thumbnail(&picture, columns, rows);
    for pixel in small.pixels_mut() {
        let [.., alpha] = pixel.0;
        for color in &mut pixel.0[..3] {
            *color = part(u16::from(*color) * 255, u16::from(alpha).max(1));
        }
    }
    small
}

fn part(number: u16, of: u16) -> u8 {
    u8::try_from(number / of).unwrap_or(u8::MAX)
}

fn svg(bytes: &[u8], space: Space) -> Result<Decoded, String> {
    // Not `from_data`, which also unpacks a compressed one, however large.
    let text = std::str::from_utf8(bytes).map_err(|_| "neither a PNG nor an SVG file")?;
    let tree = Tree::from_str(text, &options())
        .map_err(|error| format!("neither a PNG nor a valid SVG file: {error}"))?;
    let size = tree.size();
    let (width, height, columns, rows) = fit(size.width(), size.height(), space);
    if is_too_large(columns, rows) {
        return Err(TOO_LARGE.to_owned());
    }
    let mut pixmap = Pixmap::new(columns, rows).ok_or(TOO_LARGE)?;
    #[expect(clippy::cast_precision_loss, reason = "at most MOST_SIDE")]
    let transform =
        Transform::from_scale(columns as f32 / size.width(), rows as f32 / size.height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let pixels = pixmap.pixels().iter().flat_map(|pixel| {
        let color = pixel.demultiply();
        [color.blue(), color.green(), color.red(), color.alpha()]
    });
    Ok(Decoded {
        columns,
        rows,
        width,
        height,
        pixels: pixels.collect(),
    })
}

/// An SVG refers to no file and has no other picture inside it: the default
/// is to open every file that it names.
fn options() -> Options<'static> {
    let fonts = Arc::new(OnceLock::new());
    let select = FontResolver::default_font_selector();
    Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        font_resolver: FontResolver {
            // Only an SVG with text pays for the list of fonts.
            select_font: Box::new(move |font, database| {
                if database.is_empty() {
                    *database = Arc::clone(fonts.get_or_init(|| Arc::new(system_fonts())));
                }
                let any = |database: &Database| database.faces().next().map(|face| face.id);
                select(font, database).or_else(|| any(database))
            }),
            select_fallback: FontResolver::default_fallback_selector(),
        },
        ..Options::default()
    }
}

/// The fonts of the system, with one that exists for each generic family.
fn system_fonts() -> Database {
    let mut database = Database::new();
    database.load_system_fonts();
    let known = |database: &Database, names: &[&'static str]| {
        let mut names = names.iter().copied();
        names.find(|name| {
            let families = &[Family::Name(name)];
            let query = Query {
                families,
                ..Query::default()
            };
            database.query(&query).is_some()
        })
    };
    let sans = [
        "Arial",
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
        "Cantarell",
    ];
    let serif = [
        "Times New Roman",
        "Noto Serif",
        "DejaVu Serif",
        "Liberation Serif",
    ];
    let mono = [
        "Courier New",
        "Noto Sans Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
    ];
    if let Some(name) = known(&database, &sans) {
        database.set_sans_serif_family(name);
    }
    if let Some(name) = known(&database, &serif) {
        database.set_serif_family(name);
    }
    if let Some(name) = known(&database, &mono) {
        database.set_monospace_family(name);
    }
    database
}

#[cfg(test)]
mod tests {
    use super::{Decoded, MOST_PIXELS, MOST_SIDE, Space, decode};

    const PLACE: Space = Space {
        width: 100.,
        scale: 1.,
    };

    /// A PNG file with these pixels of red, green, blue and alpha.
    fn png(columns: u32, rows: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
        let picture = image::RgbaImage::from_raw(columns, rows, pixels.concat());
        let picture = picture.unwrap_or_else(|| panic!("not {columns} by {rows}"));
        let mut bytes = std::io::Cursor::new(Vec::new());
        let written = picture.write_to(&mut bytes, image::ImageFormat::Png);
        written.unwrap_or_else(|error| panic!("{error}"));
        bytes.into_inner()
    }

    fn svg(size: &str, content: &str) -> Vec<u8> {
        let name = "xmlns=\"http://www.w3.org/2000/svg\"";
        let link = "xmlns:xlink=\"http://www.w3.org/1999/xlink\"";
        format!("<svg {name} {link} {size}>{content}</svg>").into_bytes()
    }

    fn decoded(bytes: &[u8], space: Space) -> Decoded {
        decode(bytes, space).unwrap_or_else(|error| panic!("{error}"))
    }

    fn refused(bytes: &[u8]) -> String {
        decode(bytes, PLACE)
            .err()
            .unwrap_or_else(|| panic!("it was drawn"))
    }

    #[test]
    fn a_png_has_its_pixels() {
        let pixels = [
            [255, 0, 0, 255],
            [0, 255, 0, 128],
            [0, 0, 255, 255],
            [9, 8, 7, 0],
        ];
        let picture = decoded(&png(2, 2, &pixels), PLACE);
        assert_eq!((picture.columns, picture.rows), (2, 2));
        assert_eq!((picture.width, picture.height), (2., 2.));
        let drawn = [
            [0, 0, 255, 255],
            [0, 255, 0, 128],
            [255, 0, 0, 255],
            [7, 8, 9, 0],
        ];
        assert_eq!(picture.pixels, drawn.concat());
    }

    #[test]
    fn a_wide_picture_is_made_smaller() {
        let red = [255, 0, 0, 255];
        // Transparent, but green: nothing of the color shows.
        let clear = [0, 255, 0, 0];
        let pixels: Vec<_> = (0..200 * 20)
            .map(|at| if at % 2 == 0 { red } else { clear })
            .collect();
        let picture = decoded(&png(200, 20, &pixels), PLACE);
        assert_eq!((picture.columns, picture.rows), (100, 10));
        assert_eq!((picture.width, picture.height), (100., 10.));
        let [blue, green, red, alpha] = [0, 1, 2, 3].map(|at| picture.pixels[at]);
        assert_eq!((blue, green, red), (0, 0, 255));
        assert!((127..=128).contains(&alpha), "{alpha}");
        // On a display with two pixels for one, it has room for each of them.
        let sharp = Space { scale: 2., ..PLACE };
        let picture = decoded(&png(200, 20, &pixels), sharp);
        assert_eq!((picture.columns, picture.width), (200, 100.));
        // A high one too, whose pixels are fewer than the display has there.
        let high = png(1, 5000, &vec![[1, 2, 3, 255]; 5000]);
        let picture = decoded(&high, sharp);
        assert_eq!((picture.rows, picture.height), (5000, 5000.));
        // A small one stays as it is, also there.
        let picture = decoded(&png(1, 1, &[[1, 2, 3, 255]]), sharp);
        assert_eq!((picture.columns, picture.width), (1, 1.));
    }

    #[test]
    fn an_svg_is_drawn_in_the_pixels_of_the_display() {
        let square = "<rect width='10' height='20' fill='#ff8000'/>";
        let file = svg("width='20' height='20'", square);
        let picture = decoded(
            &file,
            Space {
                scale: 1.5,
                ..PLACE
            },
        );
        assert_eq!((picture.columns, picture.rows), (30, 30));
        assert_eq!((picture.width, picture.height), (20., 20.));
        assert_eq!(picture.pixels[..4], [0, 128, 255, 255]);
        assert_eq!(picture.pixels[29 * 4..30 * 4], [0; 4]);
        // A flat one is a line of one pixel.
        let flat = decoded(&svg("width='10' height='1e-40'", square), PLACE);
        assert_eq!((flat.width, flat.height, flat.rows), (10., 1., 1));
        let wide = svg("width='400' height='40'", square);
        let picture = decoded(&wide, PLACE);
        assert_eq!((picture.columns, picture.rows), (100, 10));
        assert_eq!((picture.width, picture.height), (100., 10.));
    }

    #[test]
    fn a_picture_has_a_limited_size() {
        let mut large = png(1, 1, &[[0; 4]]);
        // The size in its header, 60,000 by 60,000, with the checksum of that.
        large[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        large[29..33].copy_from_slice(&[0x80, 0xd2, 0x75, 0x42]);
        assert_eq!(refused(&large), "too large");
        assert_eq!(refused(&svg("width='1' height='9999'", "")), "too large");
        assert_eq!(
            refused(&svg("width='1e-30' height='1e30'", "")),
            "too large"
        );
        let most = MOST_PIXELS / MOST_SIDE;
        let space = Space {
            width: 9999.,
            scale: 1.,
        };
        for (columns, fits) in [(most, true), (most + 1, false)] {
            let size = format!("width='{columns}' height='{MOST_SIDE}'");
            assert_eq!(decode(&svg(&size, ""), space).is_ok(), fits, "{columns}");
        }
        for scale in [0., -1., f32::NAN, f32::INFINITY] {
            let space = Space { scale, ..PLACE };
            assert!(decode(&svg("width='1' height='1'", ""), space).is_err());
        }
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        let whole = png(2, 2, &[[1; 4]; 4]);
        for end in [8, 20, 40, whole.len() - 14] {
            assert!(
                refused(&whole[..end]).starts_with("not a valid PNG file: "),
                "{end}"
            );
        }
        assert_eq!(
            refused(b"\xff\xd8\xff\xe0JFIF"),
            "neither a PNG nor an SVG file"
        );
        // A compressed SVG, which may be of any size.
        assert_eq!(refused(b"\x1f\x8b\x08\0"), "neither a PNG nor an SVG file");
        for text in ["", "text", "<html/>", "<svg"] {
            let reason = refused(text.as_bytes());
            assert!(
                reason.starts_with("neither a PNG nor a valid SVG file: "),
                "{reason}"
            );
        }
    }

    /// Each way to name a file draws nothing, though the file exists.
    #[test]
    fn an_svg_shows_no_other_file() {
        let red = png(1, 1, &[[255, 0, 0, 255]]);
        let square = "<rect id='a' width='9' height='9'/>";
        let files = [("png", red), ("svg", svg("width='9' height='9'", square))];
        let files = files.map(|(kind, bytes)| {
            let name = format!("pleat-images-other-{}.{kind}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, bytes).unwrap_or_else(|error| panic!("{error}"));
            path
        });
        let [png, svg_file] = files
            .each_ref()
            .map(|path| path.display().to_string().replace('\\', "/"));
        let data = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><rect width='9' height='9'/></svg>";
        for link in [
            format!("file://{svg_file}"),
            png,
            svg_file,
            data.replace('\'', "%27").replace('<', "&lt;"),
        ] {
            for content in [
                format!("<image width='9' height='9' href='{link}'/>"),
                format!("<image width='9' height='9' xlink:href='{link}'/>"),
                format!(
                    "<filter id='f'><feImage href='{link}'/></filter><rect width='9' height='9' filter='url(#f)'/>"
                ),
                format!("<use href='{link}#a'/>"),
                format!(
                    "<!DOCTYPE a [<!ENTITY e SYSTEM '{link}'>]><style>@import '{link}';</style>"
                ),
            ] {
                if let Ok(picture) = decode(&svg("width='9' height='9'", &content), PLACE) {
                    assert!(picture.pixels.iter().all(|&byte| byte == 0), "{content}");
                }
            }
        }
        for path in files {
            std::fs::remove_file(path).ok();
        }
    }

    /// Whether the system has a font decides whether something is drawn.
    #[test]
    fn an_svg_has_text() {
        let has_font = !super::system_fonts().is_empty();
        for family in ["sans-serif", "monospace", "No such font"] {
            let text = format!("<text y='18' font-size='20' font-family='{family}'>ab</text>");
            let picture = decoded(&svg("width='40' height='20'", &text), PLACE);
            assert_eq!(
                picture.pixels.iter().any(|&byte| byte != 0),
                has_font,
                "{family}"
            );
        }
    }
}
