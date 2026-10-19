//! Where the game picture goes on the output: platform-independent maths for the scaling modes.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scale {
    /// Whole picture, black bars where the aspect ratios differ.
    #[default]
    Fit,
    /// Cover the whole output, cutting what sticks out.
    Fill,
    /// Cover the whole output, distorting the picture.
    Stretch,
    /// Whole-number multiples only, sharp pixels (falls back to Fit when the picture is bigger).
    Integer,
}

impl Scale {
    pub const ALL: [Scale; 4] = [Scale::Fit, Scale::Fill, Scale::Stretch, Scale::Integer];

    pub fn label(self) -> &'static str {
        match self {
            Scale::Fit => "Talpinti (juodi kraštai)",
            Scale::Fill => "Užpildyti (apkarpyti)",
            Scale::Stretch => "Ištempti",
            Scale::Integer => "Sveikas mastelis (aštrūs pikseliai)",
        }
    }
}

/// Where to draw the picture, in output pixels; may reach past the output's edges (Fill).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Sample with point filtering (integer scaling) instead of bilinear.
    pub point: bool,
}

/// Places a `cw`×`ch` picture on an `ow`×`oh` output.
pub fn place(scale: Scale, cw: u32, ch: u32, ow: u32, oh: u32) -> Placement {
    let (cwf, chf) = (cw.max(1) as f32, ch.max(1) as f32);
    let (owf, ohf) = (ow as f32, oh as f32);
    let centred = |w: f32, h: f32, point: bool| Placement {
        x: ((owf - w) / 2.0).floor(),
        y: ((ohf - h) / 2.0).floor(),
        w,
        h,
        point,
    };
    let fit = || {
        let s = (owf / cwf).min(ohf / chf);
        centred((cwf * s).round(), (chf * s).round(), false)
    };
    match scale {
        Scale::Fit => fit(),
        Scale::Fill => {
            let s = (owf / cwf).max(ohf / chf);
            centred((cwf * s).round(), (chf * s).round(), false)
        }
        Scale::Stretch => Placement {
            x: 0.0,
            y: 0.0,
            w: owf,
            h: ohf,
            point: false,
        },
        Scale::Integer => {
            let s = (ow / cw.max(1)).min(oh / ch.max(1));
            if s == 0 {
                fit()
            } else {
                centred((cw * s) as f32, (ch * s) as f32, true)
            }
        }
    }
}

/// Crop in pixels from each edge of the captured picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crop {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

/// The source rectangle `(x, y, w, h)` inside a `w`×`h` area starting at `(x, y)`, after `crop`;
/// never empty (a crop bigger than the picture leaves 1 pixel).
pub fn crop_rect(area: (u32, u32, u32, u32), crop: Crop) -> (u32, u32, u32, u32) {
    let (x, y, w, h) = area;
    let left = crop.left.min(w.saturating_sub(1));
    let top = crop.top.min(h.saturating_sub(1));
    let w = w.saturating_sub(left).saturating_sub(crop.right).max(1);
    let h = h.saturating_sub(top).saturating_sub(crop.bottom).max(1);
    (x + left, y + top, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_letterboxes_4_3_on_16_9() {
        let p = place(Scale::Fit, 1600, 1200, 1920, 1080);
        assert_eq!(
            p,
            Placement {
                x: 240.0,
                y: 0.0,
                w: 1440.0,
                h: 1080.0,
                point: false
            }
        );
    }

    #[test]
    fn fill_overflows_and_centres() {
        let p = place(Scale::Fill, 1600, 1200, 1920, 1080);
        assert_eq!((p.w, p.h), (1920.0, 1440.0));
        assert_eq!((p.x, p.y), (0.0, -180.0));
    }

    #[test]
    fn stretch_covers_output() {
        let p = place(Scale::Stretch, 800, 600, 1920, 1080);
        assert_eq!(
            p,
            Placement {
                x: 0.0,
                y: 0.0,
                w: 1920.0,
                h: 1080.0,
                point: false
            }
        );
    }

    #[test]
    fn integer_uses_whole_multiples() {
        let p = place(Scale::Integer, 640, 360, 1920, 1080);
        assert_eq!(
            p,
            Placement {
                x: 0.0,
                y: 0.0,
                w: 1920.0,
                h: 1080.0,
                point: true
            }
        );
        let p = place(Scale::Integer, 800, 600, 1920, 1080);
        assert_eq!(
            p,
            Placement {
                x: 560.0,
                y: 240.0,
                w: 800.0,
                h: 600.0,
                point: true
            }
        );
    }

    #[test]
    fn integer_falls_back_to_fit_when_bigger() {
        let p = place(Scale::Integer, 2560, 1440, 1920, 1080);
        assert_eq!(p, place(Scale::Fit, 2560, 1440, 1920, 1080));
    }

    #[test]
    fn crop_offsets_and_shrinks() {
        let c = Crop {
            left: 10,
            top: 20,
            right: 30,
            bottom: 40,
        };
        assert_eq!(crop_rect((8, 31, 1920, 1080), c), (18, 51, 1880, 1020));
    }

    #[test]
    fn crop_never_empties() {
        let c = Crop {
            left: 5000,
            top: 0,
            right: 5000,
            bottom: 0,
        };
        let (_, _, w, h) = crop_rect((0, 0, 100, 50), c);
        assert_eq!((w, h), (1, 50));
    }
}
