use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use gpui::{Hsla, Rgba, hsla, rgb, rgba};

/// Dark blue-black palette aligned with TerminalT's desktop design tokens.
#[derive(Clone, Debug)]
pub struct TerminalPalette {
    pub background: Hsla,
    pub foreground: Hsla,
    pub cursor: Hsla,
    pub selection: Hsla,
    pub ansi: [Hsla; 16],
}

impl Default for TerminalPalette {
    fn default() -> Self {
        Self {
            background: rgb(0x02060d).into(),
            foreground: rgb(0xe6edf7).into(),
            cursor: rgb(0x5f8cff).into(),
            selection: rgba(0x3478e552).into(),
            ansi: [
                rgb(0x162235).into(), // 0: black
                rgb(0xfb7185).into(), // 1: red
                rgb(0x32d7a8).into(), // 2: green
                rgb(0xfbbf24).into(), // 3: yellow
                rgb(0x5f8cff).into(), // 4: blue
                rgb(0xa78bfa).into(), // 5: magenta
                rgb(0x38bdf8).into(), // 6: cyan
                rgb(0xcbd5e1).into(), // 7: white
                rgb(0x475569).into(), // 8: bright black
                rgb(0xfda4af).into(), // 9: bright red
                rgb(0x5eead4).into(), // 10: bright green
                rgb(0xfde047).into(), // 11: bright yellow
                rgb(0x93c5fd).into(), // 12: bright blue
                rgb(0xc4b5fd).into(), // 13: bright magenta
                rgb(0x7dd3fc).into(), // 14: bright cyan
                rgb(0xf8fafc).into(), // 15: bright white
            ],
        }
    }
}

pub fn resolve_color(color: Color, palette: &TerminalPalette, dim: bool) -> Hsla {
    let base = match color {
        Color::Spec(rgb_color) => rgb_to_hsla(rgb_color),
        Color::Indexed(index) => indexed_color(index, palette),
        Color::Named(named) => match named {
            NamedColor::Black => palette.ansi[0],
            NamedColor::Red => palette.ansi[1],
            NamedColor::Green => palette.ansi[2],
            NamedColor::Yellow => palette.ansi[3],
            NamedColor::Blue => palette.ansi[4],
            NamedColor::Magenta => palette.ansi[5],
            NamedColor::Cyan => palette.ansi[6],
            NamedColor::White => palette.ansi[7],
            NamedColor::BrightBlack => palette.ansi[8],
            NamedColor::BrightRed => palette.ansi[9],
            NamedColor::BrightGreen => palette.ansi[10],
            NamedColor::BrightYellow => palette.ansi[11],
            NamedColor::BrightBlue => palette.ansi[12],
            NamedColor::BrightMagenta => palette.ansi[13],
            NamedColor::BrightCyan => palette.ansi[14],
            NamedColor::BrightWhite => palette.ansi[15],
            NamedColor::DimBlack => scale_lightness(palette.ansi[0], 0.72),
            NamedColor::DimRed => scale_lightness(palette.ansi[1], 0.72),
            NamedColor::DimGreen => scale_lightness(palette.ansi[2], 0.72),
            NamedColor::DimYellow => scale_lightness(palette.ansi[3], 0.72),
            NamedColor::DimBlue => scale_lightness(palette.ansi[4], 0.72),
            NamedColor::DimMagenta => scale_lightness(palette.ansi[5], 0.72),
            NamedColor::DimCyan => scale_lightness(palette.ansi[6], 0.72),
            NamedColor::DimWhite => scale_lightness(palette.ansi[7], 0.72),
            NamedColor::Foreground => palette.foreground,
            NamedColor::BrightForeground => scale_lightness(palette.foreground, 1.08),
            NamedColor::DimForeground => scale_lightness(palette.foreground, 0.72),
            NamedColor::Background => palette.background,
            NamedColor::Cursor => palette.cursor,
        },
    };
    if dim {
        scale_lightness(base, 0.72)
    } else {
        base
    }
}

fn indexed_color(index: u8, palette: &TerminalPalette) -> Hsla {
    match index {
        0..=15 => palette.ansi[usize::from(index)],
        16..=231 => {
            const CUBE: [u8; 6] = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
            let value = index - 16;
            let r = CUBE[usize::from(value / 36)];
            let g = CUBE[usize::from((value / 6) % 6)];
            let b = CUBE[usize::from(value % 6)];
            rgb_to_hsla(Rgb { r, g, b })
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            rgb_to_hsla(Rgb {
                r: level,
                g: level,
                b: level,
            })
        }
    }
}

fn rgb_to_hsla(color: Rgb) -> Hsla {
    Rgba {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: 1.0,
    }
    .into()
}

fn scale_lightness(color: Hsla, factor: f32) -> Hsla {
    hsla(
        color.h,
        color.s,
        (color.l * factor).clamp(0.0, 1.0),
        color.a,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_ansi_256_cube_grayscale_truecolor_and_dim() {
        let palette = TerminalPalette::default();
        assert_eq!(
            resolve_color(Color::Named(NamedColor::Green), &palette, false),
            palette.ansi[2]
        );
        let cube_red = resolve_color(Color::Indexed(196), &palette, false);
        let spec_red = resolve_color(
            Color::Spec(Rgb {
                r: 0xff,
                g: 0x00,
                b: 0x00,
            }),
            &palette,
            false,
        );
        assert!((cube_red.h - spec_red.h).abs() < 0.01);
        assert!((cube_red.l - spec_red.l).abs() < 0.01);

        let gray_low = resolve_color(Color::Indexed(232), &palette, false);
        let gray_high = resolve_color(Color::Indexed(255), &palette, false);
        assert!(gray_high.l > gray_low.l);

        let bright = resolve_color(Color::Named(NamedColor::Foreground), &palette, false);
        let dimmed = resolve_color(Color::Named(NamedColor::Foreground), &palette, true);
        assert!(dimmed.l < bright.l);
    }
}
