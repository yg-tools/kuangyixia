"""滚动长截图拼接核心（平台无关，纯 numpy，可直接移植成 Rust / TS）。

设计见 ../DESIGN.md §4。输入是同一 ROI 的连续帧（等宽等高 RGB），输出一张长图。

关键性质：
  * 位移靠图像**测量**，不靠累加滚轮量 —— 惯性滚动 / DPI / 懒加载都不影响结果。
  * 三条锚带取中位数，纯色白边等无垂直纹理锚带自动弃权。
  * 底部存在固定底栏（sticky footer）时自动上移探测窗口并在拼接时剥离重复底栏。
  * 只把「新出现的 delta 行」追加进画布 —— 无重复、无缺口，可逐像素复原原页面。
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Sequence

import numpy as np


@dataclass
class StitchConfig:
    band: int = 64                 # 锚带高度（像素）
    margin: int = 16               # 锚带距帧底的距离，避开底部固定 UI
    coarse_step: int = 1           # 垂直搜索步长
    refine: int = 0                # 精搜邻域 ±（step=1 时无需）
    col_step: int = 2              # 列降采样，提速
    min_delta: int = 2             # ≤ 此值视为没动
    bottom_frames: int = 2         # 连续几帧没动判定到底
    max_height: int = 16_000       # 长图上限
    max_frames: int = 200          # 帧数上限
    max_residual: float = 20.0     # 残差异常阈值（0..255）
    anomaly_factor: float = 3.0    # 位移突变倍数阈值（辅助判据）
    anchor_fractions: tuple[float, float, float] = (0.06, 0.36, 0.66)


@dataclass
class StitchReport:
    deltas: list[int] = field(default_factory=list)
    residuals: list[float] = field(default_factory=list)
    skipped: list[int] = field(default_factory=list)
    stop_reason: str = "exhausted"   # bottom | max_height | max_frames | exhausted
    height: int = 0

    def summary(self) -> str:
        return (
            f"帧数={len(self.deltas)}  位移合计={sum(self.deltas)}px  "
            f"输出高度={self.height}px  停止原因={self.stop_reason}  "
            f"异常帧={self.skipped or '无'}"
        )


def to_gray(frame: np.ndarray) -> np.ndarray:
    """RGB / RGBA / 灰度 → uint8 灰度。加权系数与 Rust 版一致。"""
    f = np.asarray(frame)
    if f.ndim == 2:
        return f.astype(np.uint8, copy=False)
    if f.ndim == 3 and f.shape[2] >= 3:
        rgb = f[..., :3].astype(np.float32)
        g = 0.299 * rgb[..., 0] + 0.587 * rgb[..., 1] + 0.114 * rgb[..., 2]
        return np.clip(g, 0, 255).astype(np.uint8)
    raise ValueError(f"不支持的帧形状：{f.shape}")


def _anchor_windows(w: int, cfg: StitchConfig) -> list[tuple[int, int]]:
    bw = min(w, max(8, w // 4))
    out = []
    for frac in cfg.anchor_fractions:
        x0 = min(int(w * frac), w - bw)
        out.append((x0, bw))
    return out


def _sad(anchor: np.ndarray, curr_g: np.ndarray, y: int,
         x0: int, bw: int, band: int, col_step: int) -> float:
    b = curr_g[y:y + band, x0:x0 + bw:col_step].astype(np.int32)
    return float(np.abs(anchor - b).mean())


def _match_anchors_info(pg: np.ndarray, cg: np.ndarray, ar: int,
                        cfg: StitchConfig) -> tuple[int, float, list[tuple[int, float]], int]:
    h, w = pg.shape
    limit = ar
    step = max(1, cfg.col_step)
    per_band: list[tuple[int, float]] = []
    informative: list[tuple[int, float]] = []

    for x0, bw in _anchor_windows(w, cfg):
        anchor = pg[ar:ar + cfg.band, x0:x0 + bw:step].astype(np.int32)
        v_tex = float(np.abs(anchor[1:] - anchor[:-1]).mean()) if anchor.shape[0] > 1 else 0.0

        best_y, best = 0, float("inf")
        for y in range(limit, -1, -max(1, cfg.coarse_step)):
            s = _sad(anchor, cg, y, x0, bw, cfg.band, step)
            if s < best:
                best, best_y = s, y
                if best == 0.0:
                    break

        if cfg.refine > 0:
            lo = max(0, best_y - cfg.refine)
            hi = min(limit, best_y + cfg.refine)
            for y in range(hi, lo - 1, -1):
                s = _sad(anchor, cg, y, x0, bw, cfg.band, step)
                if s < best:
                    best, best_y = s, y

        item = (limit - best_y, best)
        per_band.append(item)
        if v_tex >= 0.8:
            informative.append(item)

    pool = informative if informative else per_band
    if len(pool) == 2:
        (d0, r0), (d1, r1) = sorted(pool, key=lambda x: x[0])
        if d0 <= cfg.min_delta and d1 > cfg.min_delta and r1 <= min(5.0, cfg.max_residual):
            chosen = d1
        else:
            chosen = d1 if r1 < r0 else d0
    else:
        ds = sorted(d for d, _ in pool)
        chosen = ds[len(ds) // 2]

    matched = sorted(r for d, r in pool if d == chosen)
    residual = float(matched[len(matched) // 2]) if matched else float(min(r for _, r in pool))
    return chosen, residual, per_band, len(informative)


def _match_anchors_at(pg: np.ndarray, cg: np.ndarray, ar: int,
                      cfg: StitchConfig) -> tuple[int, float, list[tuple[int, float]]]:
    chosen, residual, per_band, _ = _match_anchors_info(pg, cg, ar, cfg)
    return chosen, residual, per_band


def _mid_region_diff(pg: np.ndarray, cg: np.ndarray) -> float:
    h, _ = pg.shape
    y0, y1 = h // 6, (h * 2) // 3
    if y1 <= y0:
        return 0.0
    return float(np.abs(
        pg[y0:y1:4, ::4].astype(np.int32) - cg[y0:y1:4, ::4].astype(np.int32)
    ).mean())


def _scan_stationary_bottom(pg: np.ndarray, cg: np.ndarray) -> int:
    h, _ = pg.shape
    content_bottom = h
    for y in range(h - 1, h // 2, -1):
        row_diff = float(np.abs(
            pg[y, ::2].astype(np.int32) - cg[y, ::2].astype(np.int32)
        ).mean())
        if row_diff <= 2.0:
            content_bottom = y
        else:
            break
    return content_bottom


def _band_has_structure(pg: np.ndarray, content_bottom: int) -> bool:
    top = max(0, content_bottom - 1)
    sub = pg[top:, ::2]
    if sub.size == 0:
        return False
    return int(sub.max()) - int(sub.min()) >= 12


def _estimate_motion(pg: np.ndarray, cg: np.ndarray,
                     cfg: StitchConfig, prev_footer_h: int = 0) -> tuple[int, float, list[tuple[int, float]], int]:
    h, w = pg.shape
    if w == 0 or cfg.band <= 0 or cfg.margin < 0 or cfg.col_step <= 0:
        raise ValueError("帧宽或拼接参数无效")
    if h <= cfg.margin + cfg.band:
        raise ValueError(f"ROI 太矮（{h}px），需要 > margin+band={cfg.margin + cfg.band}")

    ar = h - cfg.margin - cfg.band
    delta, residual, per_band, _ = _match_anchors_info(pg, cg, ar, cfg)
    if h < cfg.band * 2 + 48:
        return delta, residual, per_band, 0

    if delta > cfg.min_delta:
        content_bottom = _scan_stationary_bottom(pg, cg)
        cand_fh = h - content_bottom
        margin_above = min(cfg.margin, 8)
        if (
            cfg.margin < cand_fh <= cfg.margin + cfg.band
            and content_bottom > cfg.band + margin_above + 16
            and _band_has_structure(pg, content_bottom)
            and _mid_region_diff(pg, cg) > 2.5
        ):
            ar_above = content_bottom - margin_above - cfg.band
            d2, r2, pb2, info2 = _match_anchors_info(pg, cg, ar_above, cfg)
            if (
                info2 > 0
                and r2 <= cfg.max_residual
                and d2 > cfg.min_delta
                and (residual > cfg.max_residual or r2 + 0.5 < residual)
            ):
                return d2, r2, pb2, cand_fh
        if residual > cfg.max_residual and prev_footer_h > cfg.margin:
            margin_above_p = min(cfg.margin, 8)
            cb_prev = h - prev_footer_h
            if cb_prev > cfg.band + margin_above_p + 16:
                ar_prev = cb_prev - margin_above_p - cfg.band
                dp, rp, pbp, infop = _match_anchors_info(pg, cg, ar_prev, cfg)
                if infop > 0 and rp <= cfg.max_residual and dp > cfg.min_delta:
                    return dp, rp, pbp, 0
        return delta, residual, per_band, 0

    # 底部看似未动时，抽样检查中段内容是否仍在滚动（识别固定底栏）
    if _mid_region_diff(pg, cg) > 2.5:
        content_bottom = _scan_stationary_bottom(pg, cg)
        footer_h = h - content_bottom
        margin_above = min(cfg.margin, 8)
        if cfg.margin < footer_h <= (h * 2) // 5 and content_bottom > cfg.band + margin_above + 16:
            ar_above = content_bottom - margin_above - cfg.band
            d2, r2, pb2, _ = _match_anchors_info(pg, cg, ar_above, cfg)
            if r2 <= cfg.max_residual and d2 > cfg.min_delta:
                return d2, r2, pb2, footer_h
            if r2 > cfg.max_residual and _band_has_structure(pg, content_bottom):
                return d2, r2, pb2, 0
        if prev_footer_h > cfg.margin:
            margin_above_p = min(cfg.margin, 8)
            cb_prev = h - prev_footer_h
            if cb_prev > cfg.band + margin_above_p + 16:
                ar_prev = cb_prev - margin_above_p - cfg.band
                dp, rp, pbp, infop = _match_anchors_info(pg, cg, ar_prev, cfg)
                if infop > 0 and rp <= cfg.max_residual and dp > cfg.min_delta:
                    return dp, rp, pbp, 0

    return delta, residual, per_band, 0


def estimate_delta(prev: np.ndarray, curr: np.ndarray,
                   cfg: StitchConfig | None = None) -> tuple[int, float, list[tuple[int, float]]]:
    """测出 curr 相对 prev 向下滚动的真实像素位移。"""
    cfg = cfg or StitchConfig()
    pg, cg = to_gray(prev), to_gray(curr)
    if pg.shape != cg.shape:
        raise ValueError(f"帧尺寸不一致：{pg.shape} vs {cg.shape}")
    h, w = pg.shape
    if w == 0 or cfg.band <= 0 or cfg.margin < 0 or cfg.col_step <= 0:
        raise ValueError("帧宽或拼接参数无效")
    if h <= cfg.margin + cfg.band:
        raise ValueError(f"ROI 太矮（{h}px），需要 > margin+band={cfg.margin + cfg.band}")

    delta, residual, per_band, _ = _estimate_motion(pg, cg, cfg)
    return delta, residual, per_band


def stitch_frames(frames: Sequence[np.ndarray],
                  cfg: StitchConfig | None = None) -> tuple[np.ndarray, StitchReport]:
    """把连续帧拼成一张长图。"""
    cfg = cfg or StitchConfig()
    frames = [np.asarray(f) for f in frames]
    if not frames:
        raise ValueError("没有帧可拼")
    if cfg.max_height <= 0 or cfg.max_frames <= 0 or cfg.bottom_frames <= 0:
        raise ValueError("拼接上限必须为正数")
    h, w = frames[0].shape[:2]
    for i, f in enumerate(frames):
        if f.shape[:2] != (h, w):
            raise ValueError(f"第 {i} 帧尺寸不一致：{f.shape[:2]} != {(h, w)}")

    grays = [to_gray(f) for f in frames]
    canvas = frames[0][:cfg.max_height].copy()
    report = StitchReport(height=min(h, cfg.max_height))
    if report.height >= cfg.max_height:
        report.stop_reason = "max_height"
    elif cfg.max_frames == 1:
        report.stop_reason = "max_frames"

    ref_idx = 0
    bottom = 0
    active_footer_h = 0

    for i in range(1, len(frames)):
        if report.height >= cfg.max_height:
            report.stop_reason = "max_height"
            break
        if i >= cfg.max_frames:
            report.stop_reason = "max_frames"
            break

        delta, residual, _, footer_h = _estimate_motion(grays[ref_idx], grays[i], cfg, active_footer_h)

        if residual > cfg.max_residual:
            report.skipped.append(i)
            bottom = 0
            continue

        if delta <= cfg.min_delta:
            bottom += 1
            if bottom >= cfg.bottom_frames:
                report.stop_reason = "bottom"
                break
            continue

        take = min(delta, cfg.max_height - report.height)
        if footer_h > 0 and report.height >= footer_h:
            content_bottom = h - footer_h
            prefix = canvas[:report.height - footer_h]
            new_body = frames[i][content_bottom - delta:content_bottom - delta + take]
            real_footer = frames[i][content_bottom:h]
            canvas = np.concatenate([prefix, new_body, real_footer], axis=0)
            active_footer_h = footer_h
        elif active_footer_h > 0 and report.height >= active_footer_h and delta + active_footer_h <= h:
            prefix = canvas[:report.height - active_footer_h]
            start_row = h - active_footer_h - delta
            added = frames[i][start_row:start_row + active_footer_h + take]
            canvas = np.concatenate([prefix, added], axis=0)
            active_footer_h = 0
        else:
            added = frames[i][h - delta:h - delta + take]
            canvas = np.concatenate([canvas, added], axis=0)
            active_footer_h = 0

        report.height += take
        report.deltas.append(take)
        report.residuals.append(round(residual, 3))
        ref_idx = i
        bottom = 0

    if report.height >= cfg.max_height:
        report.stop_reason = "max_height"
    elif report.stop_reason == "exhausted" and len(frames) >= cfg.max_frames:
        report.stop_reason = "max_frames"
    return canvas, report
