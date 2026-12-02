"""滚动拼接算法的本机验证（合成帧，可复现，无外部依赖之外的 numpy/PIL）。

跑法：python algo/stitch_demo.py
产出：algo/out/*.png + 控制台逐项 PASS/FAIL

五组用例对应 DESIGN.md §3.1 的三个真问题 + 两条基础正确性：
  T1 逐像素还原        —— 拼完的长图 == 原页面（证明无重复、无缺口）
  T2 固定悬浮 UI        —— 一条锚带被污染，中位数仍测准位移
  T3 惯性/平滑滚动      —— delta 剧烈抖动不被误判为异常帧
  T4 到底自动停         —— 末尾连续两帧不动
  T5 动态内容异常帧     —— 高残差 + 位移突变被丢弃且不破坏累计位移
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))
from stitcher import StitchConfig, StitchReport, estimate_delta, stitch_frames, to_gray  # noqa: E402

OUT = Path(__file__).resolve().parent / "out"
OUT.mkdir(parents=True, exist_ok=True)

W, ROI_H, PAGE_H = 640, 400, 2200
rng = np.random.default_rng(20261104)


def make_page() -> np.ndarray:
    """随机纹理 + 每 47 行一条彩色横纹，保证任意 64px 带都近乎唯一。"""
    page = rng.integers(0, 256, (PAGE_H, W, 3), dtype=np.uint8)
    for y in range(0, PAGE_H, 47):
        page[y:y + 3] = rng.integers(0, 256, 3, dtype=np.uint8)
    for x in range(0, W, 97):
        page[:, x:x + 2] = rng.integers(0, 256, 3, dtype=np.uint8)
    return page


def frames_from(page: np.ndarray, offsets: list[int],
                overlay: bool = False) -> list[np.ndarray]:
    """按页面 offset 裁出 ROI；overlay=True 时在视口底部贴一块固定悬浮按钮。"""
    out = []
    for off in offsets:
        f = page[off:off + ROI_H].copy()
        if overlay:
            f[320:384, 440:560] = np.array([12, 200, 240], dtype=np.uint8)
        out.append(f)
    return out


def save(name: str, arr: np.ndarray) -> None:
    Image.fromarray(arr.astype(np.uint8)).save(OUT / name)


def check(label: str, ok: bool, detail: str = "") -> bool:
    print(f"  [{'PASS' if ok else 'FAIL'}] {label}{('  ' + detail) if detail else ''}")
    return ok


def run() -> int:
    page = make_page()
    save("00_orignal_page.png", page)
    results: list[bool] = []

    # ---------- T1 逐像素还原 ----------
    print("\nT1 基础正确性：滚动拼接逐像素还原原页面")
    offsets = [0, 83, 180, 267, 344, 430, 505, 590, 660, 742,
               810, 880, 950, 1020, 1090, 1160, 1230, 1300,
               1370, 1440, 1510, 1580, 1650, 1720, 1780]
    frames = frames_from(page, offsets)
    long_img, rep = stitch_frames(frames, StitchConfig())
    expected_h = offsets[-1] + ROI_H
    target = page[:expected_h]
    identical = long_img.shape == target.shape and bool(np.array_equal(long_img, target))
    results.append(check("长图与原页面逐像素相同", identical,
                         f"shape={long_img.shape} vs {target.shape}；{rep.summary()}"))
    save("01_T1_stitched.png", long_img)
    save("01_T1_expected.png", target)
    results.append(check("停止原因为帧耗尽而非误判到底",
                         rep.stop_reason == "exhausted", rep.stop_reason))
    results.append(check("位移合计 == 页面终点 - 起点",
                         sum(rep.deltas) == offsets[-1],
                         f"{sum(rep.deltas)} vs {offsets[-1]}"))

    # ---------- T2 固定悬浮 UI ----------
    print("\nT2 抗固定 UI：底部悬浮按钮污染第 3 条锚带")
    fs2 = frames_from(page, offsets[:6], overlay=True)
    cfg2 = StitchConfig()
    # 单帧细看三条锚带各自的读数
    d, residual, per_band = estimate_delta(fs2[0], fs2[1], cfg2)
    detail = ", ".join(f"delta={x}/res={r:.1f}" for x, r in per_band)
    results.append(check("中位位移仍等于真实 83", d == 83,
                         f"读到 {d}，各锚带：{detail}"))
    results.append(check("确有锚带被污染（存在非真实读数）",
                         any(x != 83 for x, _ in per_band), detail))
    img2, rep2 = stitch_frames(fs2, cfg2)
    results.append(check("污染场景下位移序列全对",
                         rep2.deltas == [83, 97, 87, 77, 86], str(rep2.deltas)))
    save("02_T2_overlay_stitched.png", img2)

    # ---------- T3 惯性/平滑滚动 ----------
    print("\nT3 惯性滚动：delta 剧烈抖动（含小步长）不被误杀")
    jitter = [0, 12, 152, 168, 180, 330, 342, 500, 512, 670, 682, 850, 862, 1030]
    fs3 = frames_from(page, jitter)
    img3, rep3 = stitch_frames(fs3, cfg2)
    truth3 = [b - a for a, b in zip(jitter, jitter[1:])]
    results.append(check("无异常帧被误杀", rep3.skipped == [], str(rep3.skipped)))
    results.append(check("每帧位移全部测准", rep3.deltas == truth3,
                         f"测={rep3.deltas} 真={truth3}"))
    results.append(check("输出高度正确", img3.shape[0] == jitter[-1] + ROI_H,
                         f"{img3.shape[0]} vs {jitter[-1] + ROI_H}"))
    save("03_T3_jitter_stitched.png", img3)

    # ---------- T4 到底自动停 ----------
    print("\nT4 到底检测：末尾连续两帧画面不变")
    bottom_offsets = [0, 90, 180, 270, 360, 360, 360]
    fs4 = frames_from(page, bottom_offsets)
    img4, rep4 = stitch_frames(fs4, cfg2)
    results.append(check("stop_reason == bottom", rep4.stop_reason == "bottom",
                         rep4.stop_reason))
    results.append(check("最后一帧未被重复追加",
                         img4.shape[0] == 360 + ROI_H, str(img4.shape)))
    save("04_T4_bottom_stitched.png", img4)

    # ---------- T5 动态内容异常帧 ----------
    print("\nT5 异常帧：插入一帧完全不同的画面")
    fs5 = frames_from(page, [0, 83, 180, 267, 344])
    noise = rng.integers(0, 256, (ROI_H, W, 3), dtype=np.uint8)
    fs5.insert(3, noise)                      # 索引 3 = 异常帧
    img5, rep5 = stitch_frames(fs5, cfg2)
    results.append(check("异常帧被识别并跳过", rep5.skipped == [3], str(rep5.skipped)))
    results.append(check("跳过后累计位移仍连续正确",
                         rep5.deltas == [83, 97, 87, 77], str(rep5.deltas)))
    results.append(check("输出高度正确", img5.shape[0] == 344 + ROI_H,
                         str(img5.shape)))
    save("05_T5_anomaly_stitched.png", img5)

    # ---------- 汇总 ----------
    ok, total = sum(results), len(results)
    print(f"\n===== {ok}/{total} 通过 =====")
    print(f"产物目录：{OUT}")
    return 0 if ok == total else 1


if __name__ == "__main__":
    raise SystemExit(run())
