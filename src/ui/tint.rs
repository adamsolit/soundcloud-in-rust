//! Colours the app's frame from the artwork that is playing.
//!
//! Only the hue and a capped chroma come from the image. Lightness is fixed here, so text on the
//! frame stays readable whatever the cover looks like.

use gdk4::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};

pub type Rgb = [f64; 3];

/// Lightness and maximum chroma (OKLCH) of the two colours derived from an artwork.
const SHELL: (f64, f64) = (0.24, 0.034);
const INK: (f64, f64) = (0.86, 0.105);

/// Used when nothing is playing or the artwork has no colour of its own.
const NEUTRAL: Tint = Tint {
    shell: [0.106, 0.106, 0.106],
    ink: [0.957, 0.957, 0.957],
};

const HUE_BINS: usize = 24;
/// Pixels below this chroma are grey to the eye and don't vote.
const MIN_CHROMA: f64 = 0.035;
/// Share of the image the winning hue must cover, so one small logo can't colour the whole app.
const MIN_COVERAGE: f64 = 0.03;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tint {
    /// Background of the sidebar and player.
    pub shell: Rgb,
    /// Played waveform, play button, playing row.
    pub ink: Rgb,
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(c: f64) -> f64 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// sRGB (0..1) to OKLab `(L, a, b)`.
fn to_oklab([r, g, b]: Rgb) -> Rgb {
    let (r, g, b) = (to_linear(r), to_linear(g), to_linear(b));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_994_5 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

fn from_oklch(lightness: f64, chroma: f64, hue: f64) -> Rgb {
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
    .map(|c| to_srgb(c.clamp(0.0, 1.0)))
}

/// Picks the dominant colour family of an image, or `None` if it is essentially grey.
///
/// Averaging all pixels would give mud, so pixels vote for a hue, weighted by how colourful they
/// are, and only the winning family is averaged.
fn from_pixels(pixels: impl Iterator<Item = Rgb>) -> Option<Tint> {
    // Per bin: summed a, summed b, summed weight, pixel count
    let mut bins = [[0.0f64; 4]; HUE_BINS];
    let mut total = 0.0;
    for rgb in pixels {
        total += 1.0;
        let [lightness, a, b] = to_oklab(rgb);
        let chroma = a.hypot(b);
        if chroma < MIN_CHROMA || lightness < 0.15 {
            continue;
        }
        let turn = b.atan2(a) / std::f64::consts::TAU + 0.5;
        let bin = &mut bins[(turn * HUE_BINS as f64) as usize % HUE_BINS];
        bin[0] += a * chroma;
        bin[1] += b * chroma;
        bin[2] += chroma;
        bin[3] += 1.0;
    }
    // A colour can straddle two bins, so score each together with its neighbours
    let family = |i: usize| {
        let mut sum = [0.0; 4];
        for bin in [i + HUE_BINS - 1, i, i + 1].map(|j| bins[j % HUE_BINS]) {
            for (acc, value) in sum.iter_mut().zip(bin) {
                *acc += value;
            }
        }
        sum
    };
    let [a, b, weight, count] = (0..HUE_BINS)
        .map(family)
        .max_by(|x, y| x[2].total_cmp(&y[2]))?;
    if weight <= 0.0 || count < total * MIN_COVERAGE {
        return None;
    }
    let (a, b) = (a / weight, b / weight);
    let (chroma, hue) = (a.hypot(b), b.atan2(a));
    Some(Tint {
        shell: from_oklch(SHELL.0, (chroma * 0.6).min(SHELL.1), hue),
        ink: from_oklch(INK.0, chroma.min(INK.1), hue),
    })
}

pub fn from_texture(texture: &gdk4::Texture) -> Option<Tint> {
    let (width, height) = (texture.width() as usize, texture.height() as usize);
    let mut data = vec![0u8; width * height * 4];
    texture.download(&mut data, width * 4);
    // A few thousand samples are plenty, whatever the image size
    let step = (width * height / 4096).max(1);
    from_pixels(data.as_chunks::<4>().0.iter().step_by(step).map(|px| {
        // GDK's default format is a native-endian 0xAARRGGBB word
        let word = u32::from_ne_bytes(*px);
        [word >> 16, word >> 8, word].map(|c| f64::from(c & 0xFF) / 255.0)
    }))
}

thread_local! {
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static CURRENT_INK: Cell<Rgb> = const { Cell::new(NEUTRAL.ink) };
}

/// Colour of the played waveform.
pub fn ink() -> Rgb {
    CURRENT_INK.get()
}

/// Recolours the frame. `None` returns to neutral.
pub fn apply(tint: Option<Tint>) {
    let tint = tint.unwrap_or(NEUTRAL);
    CURRENT_INK.set(tint.ink);
    let css = |[r, g, b]: Rgb| {
        let byte = |c: f64| (c * 255.0).round() as u8;
        format!("rgb({}, {}, {})", byte(r), byte(g), byte(b))
    };
    PROVIDER.with_borrow_mut(|slot| {
        let provider = slot.get_or_insert_with(|| {
            let provider = gtk::CssProvider::new();
            if let Some(display) = gdk4::Display::default() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_USER + 21, // Just above the theme
                );
            }
            provider
        });
        provider.load_from_string(&format!(
            "@define-color shell {};\n@define-color tint {};\n",
            css(tint.shell),
            css(tint.ink)
        ));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(rgb: Rgb) -> f64 {
        let [r, g, b] = rgb.map(to_linear);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn image(parts: &[(Rgb, usize)]) -> Option<Tint> {
        from_pixels(parts.iter().flat_map(|(c, n)| std::iter::repeat_n(*c, *n)))
    }

    #[test]
    fn every_hue_keeps_text_readable() {
        let secondary_text = [0.671; 3]; // @text_2
        let on_ink = [0.067; 3];
        for degrees in (0..360).step_by(5) {
            for chroma in [0.05, 0.15, 0.3] {
                let vivid = from_oklch(0.6, chroma, f64::from(degrees).to_radians());
                let tint = image(&[(vivid, 100)]).unwrap();
                assert!(contrast(secondary_text, tint.shell) >= 4.5, "{degrees}");
                assert!(contrast(tint.ink, tint.shell) >= 7.0, "{degrees}");
                assert!(contrast(on_ink, tint.ink) >= 7.0, "{degrees}");
            }
        }
    }

    #[test]
    fn grey_covers_stay_neutral() {
        assert_eq!(image(&[([0.5; 3], 100)]), None);
        assert_eq!(image(&[([0.0; 3], 100)]), None);
        assert_eq!(from_pixels(std::iter::empty()), None);
    }

    #[test]
    fn a_tiny_logo_does_not_colour_the_app() {
        assert_eq!(image(&[([0.1; 3], 99), ([1.0, 0.3, 0.0], 1)]), None);
    }

    #[test]
    fn the_dominant_colour_wins_instead_of_an_average() {
        let tint = image(&[([0.1, 0.2, 0.9], 60), ([0.9, 0.2, 0.1], 25)]).unwrap();
        let [r, _, b] = tint.shell;
        assert!(b > r, "blue should win, got {:?}", tint.shell);
    }
}
