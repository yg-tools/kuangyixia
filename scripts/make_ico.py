"""从同一图标源图打包 Windows ICO，所有尺寸保持同一视觉标识。

只执行格式转换与尺寸适配；不再在小尺寸重新画旧版准星图标。
小尺寸档位（<=40px，含 175% DPI 对应的 28px）复用 make_icon 的去紫边、收紧留白与微锐化处理。
跑法：python scripts/make_ico.py
"""
from pathlib import Path
from PIL import Image
from make_icon import SOURCE, clean_source, render_frame

ICONS = Path(__file__).resolve().parents[1] / "src-tauri" / "icons"
SIZES = [16, 20, 24, 28, 32, 40, 48, 64, 128, 256]


def main() -> None:
    with Image.open(SOURCE) as source:
        cleaned = clean_source(source)
        frames = [render_frame(cleaned, size) for size in SIZES]
        target = ICONS / "icon.ico"
        frames[-1].save(target, format="ICO", sizes=[(s, s) for s in SIZES], append_images=frames[:-1])
        print(f"Written: {target}; sizes={SIZES}")


if __name__ == "__main__":
    main()
