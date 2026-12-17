//! Toolkit-independent RGBA color. The editor core never depends on GPUI or any GUI toolkit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color32([u8; 4]);

impl Color32 {
    pub const WHITE: Self = Self([255, 255, 255, 255]);
    pub const TRANSPARENT: Self = Self([0, 0, 0, 0]);

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }

    pub const fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }

    pub const fn r(self) -> u8 { self.0[0] }
    pub const fn g(self) -> u8 { self.0[1] }
    pub const fn b(self) -> u8 { self.0[2] }
    pub const fn a(self) -> u8 { self.0[3] }

    pub const fn rgba(self) -> [u8; 4] { self.0 }

    pub const fn rgb_hex(self) -> u32 {
        ((self.r() as u32) << 16) | ((self.g() as u32) << 8) | self.b() as u32
    }
}
