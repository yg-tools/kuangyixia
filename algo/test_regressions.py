import unittest
import numpy as np
from stitcher import StitchConfig, estimate_delta, stitch_frames


class StitchRegressions(unittest.TestCase):
    def test_stationary_white_including_narrow_regions(self):
        for w in (1, 7, 32):
            f = np.full((300, w, 3), 255, dtype=np.uint8)
            self.assertEqual(estimate_delta(f, f)[0], 0)
            out, report = stitch_frames([f, f, f])
            self.assertEqual(out.shape[0], 300)
            self.assertEqual(report.stop_reason, 'bottom')

    def test_height_limit_preserves_continuity(self):
        page = np.random.default_rng(8).integers(0, 256, (600, 32, 3), dtype=np.uint8)
        frames = [page[:300], page[60:360]]
        out, report = stitch_frames(frames, StitchConfig(max_height=325))
        np.testing.assert_array_equal(out, page[:325])
        self.assertEqual(report.stop_reason, 'max_height')

    def test_single_frame_limit(self):
        f = np.full((300, 32, 3), 255, dtype=np.uint8)
        out, report = stitch_frames([f, f], StitchConfig(max_frames=1))
        self.assertEqual(out.shape[0], 300)
        self.assertEqual(report.stop_reason, 'max_frames')

    def test_invalid_limits(self):
        with self.assertRaises(ValueError):
            stitch_frames([np.zeros((300, 32, 3), dtype=np.uint8)], StitchConfig(max_height=0))

    def test_sticky_footer_and_narrow_center_column_do_not_false_bottom(self):
        rng = np.random.default_rng(991)
        w = h = 800
        page = rng.integers(0, 256, (2300, w, 3), dtype=np.uint8)

        # 场景 A：底部 80px 全宽固定灰条，正文拼接不提前停且中间无重复灰条
        footer_frames = []
        for off in (0, 350, 700):
            f = page[off:off + h].copy()
            f[-80:] = 240
            footer_frames.append(f)
        out_f, rep_f = stitch_frames(footer_frames)
        self.assertEqual(rep_f.stop_reason, 'exhausted')
        self.assertEqual(rep_f.deltas, [350, 350])
        self.assertEqual(out_f.shape[0], 1500)
        np.testing.assert_array_equal(out_f[:1420], page[:1420])
        np.testing.assert_array_equal(out_f[1420:], footer_frames[-1][-80:])

        # 场景 B：正文仅在中间窄列 x=320..480，左右全白边
        narrow_page = page.copy()
        narrow_page[:, :320] = 255
        narrow_page[:, 480:] = 255
        narrow_frames = [narrow_page[off:off + h].copy() for off in (0, 350, 700)]
        out_n, rep_n = stitch_frames(narrow_frames)
        self.assertEqual(rep_n.stop_reason, 'exhausted')
        self.assertEqual(rep_n.deltas, [350, 350])
        np.testing.assert_array_equal(out_n, narrow_page[:1500])

    def test_sticky_footer_max_height_truncation_and_disappearing_footer(self):
        rng = np.random.default_rng(42)
        w, h = 200, 300
        page = rng.integers(40, 220, (900, w, 3), dtype=np.uint8)
        footer = np.full((60, w, 3), [12, 34, 56], dtype=np.uint8)

        def with_footer(off: int) -> np.ndarray:
            f = page[off:off + h].copy()
            f[-60:] = footer
            return f

        # 1) 触及 max_height (take=50 < delta=120) 时，末尾 60px 必须仍为真实固定底栏
        f0, f1, f2 = with_footer(0), with_footer(120), with_footer(240)
        out_cap, rep_cap = stitch_frames([f0, f1, f2], StitchConfig(max_height=470))
        self.assertEqual(rep_cap.stop_reason, 'max_height')
        self.assertEqual(rep_cap.deltas, [120, 50])
        np.testing.assert_array_equal(out_cap[:410], page[:410])
        np.testing.assert_array_equal(out_cap[410:], footer)

        # 2) 第 3 帧滚到底部固定底栏消失时，旧底栏被剥离并补齐原本被遮挡的 60px 正文
        f2_no_footer = page[240:240 + h].copy()
        out_vanish, rep_vanish = stitch_frames([f0, f1, f2_no_footer])
        self.assertEqual(rep_vanish.deltas, [120, 120])
        np.testing.assert_array_equal(out_vanish, page[:540])

        # 3) ROI 太矮的两帧输入在 stitch_frames 中同样抛 ValueError
        short = rng.integers(0, 255, (60, 100, 3), dtype=np.uint8)
        with self.assertRaises(ValueError):
            stitch_frames([short, short])


if __name__ == '__main__':
    unittest.main()
