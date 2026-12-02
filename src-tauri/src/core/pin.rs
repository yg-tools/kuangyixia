//! 贴图纯逻辑（平台无关）：多贴图级联摆位、透明度钳制与上下文菜单标识解析。

pub const PIN_ALPHA_MIN: f64 = 0.15;
pub const PIN_ALPHA_MAX: f64 = 1.0;

pub fn clamp_pin_opacity(value: f64) -> f64 {
    if !value.is_finite() {
        return PIN_ALPHA_MAX;
    }
    value.clamp(PIN_ALPHA_MIN, PIN_ALPHA_MAX)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinMenuAction {
    Ocr,
    Copy,
    Save,
    Opacity(u8),
    Passthrough,
    Close,
    CloseAll,
}

pub fn make_pin_menu_id(label: &str, action: &str) -> String {
    format!("pinm:{label}:{action}")
}

/// 解析形如 `pinm:<label>:<action>`（或 `pinm:<label>:alpha:<pct>`）的原生菜单 ID。
pub fn parse_pin_menu_id(id: &str) -> Option<(&str, PinMenuAction)> {
    let rest = id.strip_prefix("pinm:")?;
    let (label, action) = rest.split_once(':')?;
    if label.is_empty() {
        return None;
    }
    let parsed = match action {
        "ocr" => PinMenuAction::Ocr,
        "copy" => PinMenuAction::Copy,
        "save" => PinMenuAction::Save,
        "passthrough" => PinMenuAction::Passthrough,
        "close" => PinMenuAction::Close,
        "close_all" => PinMenuAction::CloseAll,
        _ => {
            let pct = action.strip_prefix("alpha:")?.parse::<u8>().ok()?;
            if !(15..=100).contains(&pct) {
                return None;
            }
            PinMenuAction::Opacity(pct)
        }
    };
    Some((label, parsed))
}

/// 为新建贴图在工作区内挑选原点：第一张居中；若已有同位置贴图则斜向错开，避免重叠遮挡。
pub fn cascade_pin_origin(
    area_x: i32,
    area_y: i32,
    area_w: i32,
    area_h: i32,
    win_w: i32,
    win_h: i32,
    occupied: &[(i32, i32, i32, i32)],
    step: i32,
) -> (i32, i32) {
    let max_x = (area_x + area_w - win_w).max(area_x);
    let max_y = (area_y + area_h - win_h).max(area_y);
    let base_x = (area_x + ((area_w - win_w) / 2).max(0)).clamp(area_x, max_x);
    let base_y = (area_y + ((area_h - win_h) / 2).max(0)).clamp(area_y, max_y);
    let step = step.max(12);
    let collide = |px: i32, py: i32| {
        let cx = px + win_w / 2;
        let cy = py + win_h / 2;
        occupied.iter().any(|&(ox, oy, ow, oh)| {
            let ocx = ox + ow / 2;
            let ocy = oy + oh / 2;
            ((ox - px).abs() < 12 && (oy - py).abs() < 12)
                || ((ocx - cx).abs() < 24 && (ocy - cy).abs() < 24)
        })
    };
    if !collide(base_x, base_y) {
        return (base_x, base_y);
    }
    let range_x = (max_x - area_x).max(0);
    let range_y = (max_y - area_y).max(0);
    for idx in 1..=8i32 {
        let off = idx * step;
        let px = if range_x == 0 {
            area_x
        } else {
            area_x + ((base_x - area_x + off) % (range_x + 1))
        };
        let py = if range_y == 0 {
            area_y
        } else {
            area_y + ((base_y - area_y + off) % (range_y + 1))
        };
        if !collide(px, py) {
            return (px, py);
        }
    }
    ((base_x + step).clamp(area_x, max_x), (base_y + step).clamp(area_y, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_clamps_bounds_and_nan() {
        assert_eq!(clamp_pin_opacity(f64::NAN), 1.0);
        assert_eq!(clamp_pin_opacity(-0.5), 0.15);
        assert_eq!(clamp_pin_opacity(0.6), 0.6);
        assert_eq!(clamp_pin_opacity(1.8), 1.0);
    }

    #[test]
    fn parses_valid_and_rejects_malformed_menu_ids() {
        assert_eq!(
            parse_pin_menu_id("pinm:pin-2:ocr"),
            Some(("pin-2", PinMenuAction::Ocr))
        );
        assert_eq!(
            parse_pin_menu_id("pinm:pin-1:alpha:60"),
            Some(("pin-1", PinMenuAction::Opacity(60)))
        );
        assert_eq!(
            parse_pin_menu_id("pinm:pin-3:close_all"),
            Some(("pin-3", PinMenuAction::CloseAll))
        );
        assert_eq!(parse_pin_menu_id("pinm::ocr"), None);
        assert_eq!(parse_pin_menu_id("pinm:pin-1:alpha:5"), None);
        assert_eq!(parse_pin_menu_id("other:pin-1:ocr"), None);
    }

    #[test]
    fn cascade_centers_first_pin_and_offsets_second_within_monitor() {
        let first = cascade_pin_origin(-1920, 0, 1920, 1040, 400, 300, &[], 32);
        assert_eq!(first, (-1160, 370));
        let occ = [(first.0, first.1, 400, 300)];
        let second = cascade_pin_origin(-1920, 0, 1920, 1040, 400, 300, &occ, 32);
        assert_eq!(second, (-1128, 402));
        // 不同尺寸但同居中的第二张贴图也必须斜向错开，避免中心重合
        let diff_size = cascade_pin_origin(-1920, 0, 1920, 1040, 610, 190, &occ, 32);
        let c1 = (first.0 + 200, first.1 + 150);
        let c2 = (diff_size.0 + 305, diff_size.1 + 95);
        assert!((c2.0 - c1.0).abs() >= 30 && (c2.1 - c1.1).abs() >= 30);
        // 即使大贴图撑满工作区也不会越界
        let tight = cascade_pin_origin(0, 0, 500, 400, 500, 400, &[(0, 0, 500, 400)], 32);
        assert_eq!(tight, (0, 0));
    }
}
