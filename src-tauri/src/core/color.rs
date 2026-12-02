//! 取色器：RGB → HEX / RGB 字符串 / 相对亮度（决定放大镜文字用黑还是白）。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }

    pub fn rgb_string(self) -> String {
        format!("rgb({}, {}, {})", self.0, self.1, self.2)
    }

    /// WCAG 相对亮度 0..1。
    pub fn luminance(self) -> f64 {
        fn lin(c: u8) -> f64 {
            let s = c as f64 / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        }
        0.2126 * lin(self.0) + 0.7152 * lin(self.1) + 0.0722 * lin(self.2)
    }

    /// 配一个看得清的前景色：亮底用黑字，暗底用白字。
    pub fn contrasting_text(self) -> &'static str {
        if self.luminance() > 0.45 { "#10141c" } else { "#ffffff" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_rgb() {
        assert_eq!(Rgb(255, 128, 0).hex(), "#FF8000");
        assert_eq!(Rgb(0, 0, 0).rgb_string(), "rgb(0, 0, 0)");
        assert_eq!(Rgb(255, 255, 255).hex(), "#FFFFFF");
    }

    #[test]
    fn contrasting_text_flips_in_the_middle() {
        assert_eq!(Rgb(255, 255, 255).contrasting_text(), "#10141c");
        assert_eq!(Rgb(0, 0, 0).contrasting_text(), "#ffffff");
    }

    #[test]
    fn luminance_order() {
        assert!(Rgb(255, 255, 255).luminance() > Rgb(128, 128, 128).luminance());
        assert!(Rgb(128, 128, 128).luminance() > Rgb(0, 0, 0).luminance());
    }
}
