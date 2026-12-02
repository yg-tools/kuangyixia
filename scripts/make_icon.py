"""从 src-tauri/icons/icon-source-20261108.png 生成窗口与托盘图标。"""
from pathlib import Path
import numpy as np
from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
ICONS = ROOT / "src-tauri" / "icons"
SOURCE = ICONS / "icon-source-20261108.png"
TRAY_SIZES = [16, 20, 24, 28, 32]
SMALL_CROP = (52, 52, 972, 972)


def clean_source(source: Image.Image) -> Image.Image:
    arr = np.array(source.convert("RGBA"), dtype=np.uint8)
    h, w = arr.shape[:2]
    r, g, b, a = arr[:, :, 0], arr[:, :, 1], arr[:, :, 2], arr[:, :, 3]
    # 清除抠底留下的 alpha < 24 品红薄雾噪点，以及画布最外沿 8px 边带的残留抠底杂点
    yy, xx = np.ogrid[:h, :w]
    outer_rim = (xx < 8) | (xx >= w - 8) | (yy < 8) | (yy >= h - 8)
    faint = (a < 24) | (outer_rim & (a < 64))
    arr[faint] = [0, 0, 0, 0]
    # 用 int16 比较避免 NumPy 2.x uint8 加法在 b >= 231 时模 256 环绕漏检亮紫边缘
    r16, g16, b16 = r.astype(np.int16), g.astype(np.int16), b.astype(np.int16)
    fringe = (a >= 24) & (a < 245) & (b16 > g16) & (r16 < b16 + 25) & (g16 < 140)
    arr[fringe, 0] = 23
    arr[fringe, 1] = 29
    arr[fringe, 2] = 43
    return Image.fromarray(arr, mode="RGBA")


def render_frame(cleaned: Image.Image, size: int) -> Image.Image:
    base = cleaned.crop(SMALL_CROP) if size <= 40 else cleaned
    resized = base.resize((size, size), Image.Resampling.LANCZOS)
    if size <= 40:
        r, g, b, a = resized.split()
        rgb = Image.merge("RGB", (r, g, b)).filter(
            ImageFilter.UnsharpMask(radius=0.65, percent=90, threshold=2)
        )
        r2, g2, b2 = rgb.split()
        a_np = np.array(a)
        r_np, g_np, b_np = np.array(r2), np.array(g2), np.array(b2)
        zero = a_np == 0
        r_np[zero] = 0
        g_np[zero] = 0
        b_np[zero] = 0
        resized = Image.fromarray(np.dstack([r_np, g_np, b_np, a_np]), mode="RGBA")
    return resized


def main() -> None:
    with Image.open(SOURCE) as source:
        if source.width != source.height:
            raise ValueError("应用图标源图必须为正方形")
        cleaned = clean_source(source)
        icon_full = render_frame(cleaned, 1024)
        icon_full.save(ICONS / "icon.png", "PNG", optimize=True)
        print(f"Written: {ICONS / 'icon.png'} (1024x1024)")

        for size in TRAY_SIZES:
            frame = render_frame(cleaned, size)
            tray_target = ICONS / f"tray-{size}.png"
            frame.save(tray_target, "PNG", optimize=True)
            print(f"Written: {tray_target} ({size}x{size})")
            if size == 32:
                fallback = ICONS / "tray-icon.png"
                frame.save(fallback, "PNG", optimize=True)
                print(f"Written: {fallback} (32x32)")

        public = ROOT / "public" / "app-icon.png"
        render_frame(cleaned, 256).save(public, "PNG", optimize=True)
        print(f"Written: {public} (256x256)")


if __name__ == "__main__":
    main()
