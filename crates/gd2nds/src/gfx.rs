//! gfx.rs
//! Turns PNG images into DS sprite data: 256-colour indexed pixels in
//! 8x8 tile order, plus one shared 15-bit palette.

use std::fmt;

use image::RgbaImage;

#[derive(Debug)]
pub enum GfxError {
    TooManyColors,
    TooBig {
        width: u32,
        height: u32,
    },
    RegionOutside {
        region: Region,
        width: u32,
        height: u32,
    },
}

impl fmt::Display for GfxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GfxError::TooManyColors => write!(
                f,
                "the scene's sprites use more than 255 colours (after converting to 15-bit colour)"
            ),
            GfxError::TooBig { width, height } => write!(
                f,
                "{width}x{height} is larger than the biggest DS sprite (64x64)"
            ),
            GfxError::RegionOutside {
                region,
                width,
                height,
            } => write!(
                f,
                "region {region:?} does not fit inside the {width}x{height} image"
            ),
        }
    }
}

impl std::error::Error for GfxError {}

/// x, y, width, height in pixels.
pub type Region = (u32, u32, u32, u32);

/// The scene's shared sprite palette. Entry 0 is transparent.
#[derive(Debug)]
pub struct Palette {
    colors: Vec<u16>,
}

impl Default for Palette {
    fn default() -> Self {
        Self::new()
    }
}

impl Palette {
    pub fn new() -> Self {
        Palette { colors: vec![0] }
    }

    /// The palette index for an RGBA pixel, adding the colour if new.
    pub fn index_of(&mut self, [r, g, b, a]: [u8; 4]) -> Result<u8, GfxError> {
        if a < 128 {
            return Ok(0);
        }
        let c = (r as u16 >> 3) | ((g as u16 >> 3) << 5) | ((b as u16 >> 3) << 10);
        if let Some(i) = self.colors[1..].iter().position(|&x| x == c) {
            return Ok(i as u8 + 1);
        }
        if self.colors.len() == 256 {
            return Err(GfxError::TooManyColors);
        }
        self.colors.push(c);
        Ok((self.colors.len() - 1) as u8)
    }

    pub fn colors(&self) -> &[u16] {
        &self.colors
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
}

const SHAPES: [Shape; 12] = [
    Shape {
        width: 8,
        height: 8,
    },
    Shape {
        width: 16,
        height: 16,
    },
    Shape {
        width: 32,
        height: 32,
    },
    Shape {
        width: 64,
        height: 64,
    },
    Shape {
        width: 16,
        height: 8,
    },
    Shape {
        width: 32,
        height: 8,
    },
    Shape {
        width: 32,
        height: 16,
    },
    Shape {
        width: 64,
        height: 32,
    },
    Shape {
        width: 8,
        height: 16,
    },
    Shape {
        width: 8,
        height: 32,
    },
    Shape {
        width: 16,
        height: 32,
    },
    Shape {
        width: 32,
        height: 64,
    },
];

/// The smallest DS sprite shape that holds w x h.
pub fn pick_shape(w: u32, h: u32) -> Result<Shape, GfxError> {
    SHAPES
        .iter()
        .filter(|s| s.width >= w && s.height >= h)
        .min_by_key(|s| s.width * s.height)
        .copied()
        .ok_or(GfxError::TooBig {
            width: w,
            height: h,
        })
}

#[derive(Debug, Clone)]
pub struct Graphic {
    pub shape: Shape,
    /// Size of the real image inside the shape; needed for centring.
    pub width: u32,
    pub height: u32,
    /// shape.width * shape.height bytes, in DS tile order.
    pub pixels: Vec<u8>,
}

/// Cut `region` out of `img`, place it at the top-left of the smallest
/// shape that fits, and return the pixels in DS tile order.
pub fn to_tiles(
    img: &RgbaImage,
    region: Region,
    palette: &mut Palette,
) -> Result<Graphic, GfxError> {
    let (rx, ry, w, h) = region;
    if rx + w > img.width() || ry + h > img.height() || w == 0 || h == 0 {
        return Err(GfxError::RegionOutside {
            region,
            width: img.width(),
            height: img.height(),
        });
    }
    let shape = pick_shape(w, h)?;
    let tiles_per_row = shape.width / 8;
    let mut pixels = vec![0u8; (shape.width * shape.height) as usize];

    for y in 0..h {
        for x in 0..w {
            let index = palette.index_of(img.get_pixel(rx + x, ry + y).0)?;
            let tile = (y / 8) * tiles_per_row + (x / 8);
            let offset = tile * 64 + (y % 8) * 8 + (x % 8);
            pixels[offset as usize] = index;
        }
    }

    Ok(Graphic {
        shape,
        width: w,
        height: h,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn shapes() {
        let s = |width, height| Shape { width, height };
        assert_eq!(pick_shape(32, 32).unwrap(), s(32, 32));
        assert_eq!(pick_shape(20, 20).unwrap(), s(32, 32));
        assert_eq!(pick_shape(30, 10).unwrap(), s(32, 16));
        assert_eq!(pick_shape(8, 30).unwrap(), s(8, 32));
        assert!(pick_shape(65, 8).is_err());
    }

    #[test]
    fn palette_rules() {
        let mut pal = Palette::new();
        assert_eq!(pal.index_of([255, 0, 0, 0]).unwrap(), 0); // transparent
        assert_eq!(pal.index_of([0, 0, 0, 255]).unwrap(), 1); // black is a real colour
        assert_eq!(pal.index_of([255, 0, 0, 255]).unwrap(), 2);
        assert_eq!(pal.index_of([250, 3, 1, 255]).unwrap(), 2); // same 15-bit colour
        assert_eq!(pal.colors(), &[0, 0x0000, 0x001f]);
    }

    #[test]
    fn tile_order() {
        let mut img = RgbaImage::new(16, 16); // all transparent
        img.put_pixel(9, 2, Rgba([255, 255, 255, 255]));
        let mut pal = Palette::new();
        let g = to_tiles(&img, (0, 0, 16, 16), &mut pal).unwrap();
        assert_eq!(g.pixels.len(), 256);
        assert_eq!(g.pixels[81], 1);
        assert_eq!(g.pixels.iter().filter(|&&p| p != 0).count(), 1);
    }

    #[test]
    fn region_is_cut_out() {
        let mut img = RgbaImage::new(64, 16);
        img.put_pixel(16, 0, Rgba([0, 255, 0, 255])); // first pixel of frame 2
        let mut pal = Palette::new();
        let g = to_tiles(&img, (16, 0, 16, 16), &mut pal).unwrap();
        assert_eq!(g.pixels[0], 1);
        assert!(to_tiles(&img, (60, 0, 16, 16), &mut pal).is_err());
    }
}
