//! vram.rs
//! Plans where each sprite graphic goes in VRAM, at build time, so a scene
//! that does not fit fails the build with the names of the textures that
//! spill over, instead of failing on the DS.
//!
//! OAM gives each sprite a 10-bit tile index, and the sprite mapping says
//! how many bytes one step of that index is: 32, 64, 128 or 256. So the
//! step decides how much VRAM sprites can reach (1024 steps), and every
//! graphic starts on a step. A bigger step reaches more VRAM but wastes
//! more of it on small graphics, so the planner picks the smallest step
//! that fits the scene.

use std::fmt;

use crate::gfx::Graphic;

/// VRAM bank A is 128 KB. Bank B can be mapped right after it, for 256 KB.
const BANK_SIZE: u32 = 128 * 1024;

/// The steps the DS offers, smallest first.
const STEPS: [u32; 4] = [32, 64, 128, 256];

#[derive(Debug, Clone, PartialEq)]
pub struct VramPlan {
    /// Bytes per tile index step: 32, 64, 128 or 256 (libnds
    /// `SpriteMapping_1D_<step>`).
    pub step: u32,
    /// Byte offset of each graphic from the start of sprite VRAM.
    pub offsets: Vec<u32>,
    /// Bytes used, counting the gaps that steps leave.
    pub used: u32,
}

impl VramPlan {
    /// How much VRAM this step can reach.
    pub fn capacity(&self) -> u32 {
        capacity(self.step)
    }

    /// Banks to map for main-engine sprites: 1 (A) or 2 (A and B).
    pub fn banks(&self) -> u32 {
        self.capacity().div_ceil(BANK_SIZE)
    }

    /// log2 of the step, as stored in the scene file.
    pub fn step_shift(&self) -> u8 {
        self.step.trailing_zeros() as u8
    }
}

#[derive(Debug)]
pub struct VramError {
    pub needed: u32,
    pub available: u32,
    /// Sources of the graphics that land past the end of VRAM.
    pub overflow: Vec<String>,
}

impl fmt::Display for VramError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the scene's sprite graphics need {} KB of VRAM, but the DS has {} KB for \
             main-screen sprites (banks A and B). These do not fit: {}",
            self.needed.div_ceil(1024),
            self.available / 1024,
            self.overflow.join(", ")
        )
    }
}

impl std::error::Error for VramError {}

fn capacity(step: u32) -> u32 {
    step * 1024
}

/// Lay the graphics out one after another, each on a step boundary.
fn layout(graphics: &[Graphic], step: u32) -> (Vec<u32>, u32) {
    let mut offsets = Vec::with_capacity(graphics.len());
    let mut next = 0;
    for g in graphics {
        offsets.push(next);
        next += (g.pixels.len() as u32).next_multiple_of(step);
    }
    (offsets, next)
}

/// Pick the smallest step that fits. `sources` names each graphic for the
/// error message.
pub fn plan(graphics: &[Graphic], sources: &[String]) -> Result<VramPlan, VramError> {
    for step in STEPS {
        let (offsets, used) = layout(graphics, step);
        if used <= capacity(step) {
            return Ok(VramPlan {
                step,
                offsets,
                used,
            });
        }
    }

    let step = STEPS[STEPS.len() - 1];
    let (offsets, used) = layout(graphics, step);
    let overflow = graphics
        .iter()
        .zip(&offsets)
        .zip(sources)
        .filter(|((g, &offset), _)| offset + g.pixels.len() as u32 > capacity(step))
        .map(|(_, source)| source.clone())
        .collect();
    Err(VramError {
        needed: used,
        available: capacity(step),
        overflow,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Shape;

    /// A graphic filling a shape of this size, all transparent.
    fn graphic(width: u32, height: u32) -> Graphic {
        Graphic {
            shape: Shape { width, height },
            width,
            height,
            pixels: vec![0; (width * height) as usize],
        }
    }

    fn names(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("g{i}")).collect()
    }

    #[test]
    fn small_scenes_use_the_finest_step() {
        let graphics = vec![graphic(8, 8), graphic(16, 16), graphic(8, 8)];
        let plan = plan(&graphics, &names(3)).unwrap();
        assert_eq!(plan.step, 32);
        assert_eq!(plan.offsets, [0, 64, 320]);
        assert_eq!(plan.banks(), 1);
    }

    #[test]
    fn bigger_scenes_use_bigger_steps() {
        // 9 x 4 KB = 36 KB: past the 32 KB that a 32-byte step reaches.
        let graphics = vec![graphic(64, 64); 9];
        let plan = plan(&graphics, &names(9)).unwrap();
        assert_eq!(plan.step, 64);
        assert_eq!(plan.offsets[8], 8 * 4096);
    }

    #[test]
    fn past_128_kb_maps_bank_b_too() {
        let graphics = vec![graphic(64, 64); 40];
        let plan = plan(&graphics, &names(40)).unwrap();
        assert_eq!((plan.step, plan.banks()), (256, 2));
        assert_eq!(plan.step_shift(), 8);
    }

    #[test]
    fn names_the_graphics_that_do_not_fit() {
        // 66 x 4 KB = 264 KB; the last two land past 256 KB.
        let graphics = vec![graphic(64, 64); 66];
        let err = plan(&graphics, &names(66)).unwrap_err();
        assert_eq!(err.overflow, ["g64", "g65"]);
        assert!(err.to_string().contains("264 KB"), "{err}");
    }
}
