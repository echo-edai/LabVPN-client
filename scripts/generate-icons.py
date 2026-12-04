#!/usr/bin/env python3
"""生成 LabVPN 应用图标（PNG / ICO / ICNS / 托盘模板图）。

依赖：Pillow（`load_workspace_dependencies` 提供的 Python 已内置）。
用法：python3 scripts/generate-icons.py
输出：
  apps/desktop/src-tauri/icons/{32x32,128x128,128x128@2x,icon}.png
  apps/desktop/src-tauri/icons/icon.ico
  apps/desktop/src-tauri/icons/icon.icns
  apps/desktop/src-tauri/icons/tray.png
  resources/icons/icon-1024.png（源文件）
"""

from __future__ import annotations

import math
import shutil
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "apps" / "desktop" / "src-tauri" / "icons"
SOURCE = ROOT / "resources" / "icons"
ICONS.mkdir(parents=True, exist_ok=True)
SOURCE.mkdir(parents=True, exist_ok=True)

SIZE = 1024
SCALE = 4  # 超采样倍数


def lerp(a: tuple[int, int, int], b: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(3))


def squircle_mask(size: int, radius_ratio: float = 0.225) -> Image.Image:
    """近似的 macOS 圆角矩形遮罩（超采样后缩小，边缘平滑）。"""
    big = size * SCALE
    radius = int(big * radius_ratio)
    mask = Image.new("L", (big, big), 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle([0, 0, big - 1, big - 1], radius=radius, fill=255)
    return mask.resize((size, size), Image.LANCZOS)


def _draw_thick_round_polyline(
    draw: ImageDraw.ImageDraw,
    pts: list[tuple[float, float]],
    width: float,
    color: tuple[int, int, int, int],
) -> None:
    """Draw a smooth round-capped, round-joined polyline on a supersampled canvas."""
    w = max(2, int(round(width)))
    r = width / 2.0
    for i in range(len(pts) - 1):
        draw.line([pts[i], pts[i + 1]], fill=color, width=w)
    for x, y in pts:
        draw.ellipse([x - r, y - r, x + r, y + r], fill=color)


def _rounded_L_points(
    x_left: float,
    y_top: float,
    y_bottom: float,
    x_right: float,
    corner_r: float,
    steps: int = 24,
) -> list[tuple[float, float]]:
    """Sample a 90-degree bottom-left architectural L path with a smooth arc corner."""
    pts: list[tuple[float, float]] = [(x_left, y_top), (x_left, y_bottom - corner_r)]
    cx = x_left + corner_r
    cy = y_bottom - corner_r
    for i in range(steps + 1):
        # Angle sweeps from pi (left) counter-clockwise down to pi/2 (bottom)
        ang = math.pi - (math.pi / 2.0) * (i / steps)
        pts.append((cx + corner_r * math.cos(ang), cy + corner_r * math.sin(ang)))
    pts.append((x_right, y_bottom))
    return pts


def _rounded_top_right_points(
    x_left: float,
    y_top: float,
    x_right: float,
    y_bottom: float,
    corner_r: float,
    steps: int = 24,
) -> list[tuple[float, float]]:
    """Sample a 90-degree top-right architectural bracket with a smooth arc corner."""
    pts: list[tuple[float, float]] = [(x_left, y_top), (x_right - corner_r, y_top)]
    cx = x_right - corner_r
    cy = y_top + corner_r
    for i in range(steps + 1):
        # Angle sweeps from -pi/2 (top) clockwise to 0 (right)
        ang = -math.pi / 2.0 + (math.pi / 2.0) * (i / steps)
        pts.append((cx + corner_r * math.cos(ang), cy + corner_r * math.sin(ang)))
    pts.append((x_right, y_bottom))
    return pts


def draw_icon(size: int = SIZE) -> Image.Image:
    """绘制应用图标：极简碳岩方圆底 + 互锁双通道孔径 + 暖赤陶矢量桥。"""
    big = size * SCALE
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))

    # ---- 背景：深暖碳灰对角渐变 ----
    gradient = Image.new("RGB", (big, big))
    try:
        import numpy as np

        yy, xx = np.mgrid[0:big, 0:big]
        t = np.clip((xx / big) * 0.50 + (yy / big) * 0.50, 0.0, 1.0)
        stops = [(38, 36, 34), (25, 24, 22), (16, 15, 15)]
        pos = [0.0, 0.55, 1.0]
        arr = np.zeros((big, big, 3), dtype=np.float32)
        for channel in range(3):
            arr[:, :, channel] = np.interp(t, pos, [stop[channel] for stop in stops])
        gradient = Image.fromarray(arr.astype("uint8"), mode="RGB")
    except Exception:  # pragma: no cover
        gdraw = ImageDraw.Draw(gradient)
        top_left = (38, 36, 34)
        bottom_right = (16, 15, 15)
        for y in range(0, big, 2):
            for x in range(0, big, 16):
                blend = min(1.0, (x / big) * 0.50 + (y / big) * 0.50)
                gdraw.rectangle([x, y, x + 16, y + 2], fill=lerp(top_left, bottom_right, blend))
    img.paste(gradient, (0, 0))

    # ---- 右上角微弱暖琥珀氛围光 ----
    glow = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    gdraw = ImageDraw.Draw(glow)
    gdraw.ellipse(
        [int(big * 0.30), -int(big * 0.28), int(big * 1.25), int(big * 0.68)],
        fill=(217, 119, 87, 56),
    )
    glow = glow.filter(ImageFilter.GaussianBlur(big // 10))
    img.alpha_composite(glow)

    # ---- 左下角极微弱冷调平衡光 ----
    cool = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    cdraw = ImageDraw.Draw(cool)
    cdraw.ellipse(
        [-int(big * 0.25), int(big * 0.40), int(big * 0.58), int(big * 1.20)],
        fill=(148, 163, 184, 22),
    )
    cool = cool.filter(ImageFilter.GaussianBlur(big // 11))
    img.alpha_composite(cool)

    # ---- 顶部微弱玻璃高光 ----
    sheen = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    sdraw = ImageDraw.Draw(sheen)
    sdraw.ellipse(
        [-big * 0.25, -big * 0.66, big * 1.25, big * 0.22],
        fill=(255, 255, 255, 18),
    )
    sheen = sheen.filter(ImageFilter.GaussianBlur(big // 26))
    img.alpha_composite(sheen)

    # ---- 精致内边框 ----
    rim = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    rdraw = ImageDraw.Draw(rim)
    rim_pad = int(big * 0.012)
    rdraw.rounded_rectangle(
        [rim_pad, rim_pad, big - rim_pad - 1, big - rim_pad - 1],
        radius=int(big * 0.215),
        outline=(255, 255, 255, 28),
        width=max(2, int(big * 0.008)),
    )
    img.alpha_composite(rim)

    # ---- 主体几何标：64x64 同构映射（互锁双通道孔径）----
    u = big / 64.0
    layer = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    draw = ImageDraw.Draw(layer)

    # 1. 左下本地通道 L-bracket（象牙白 #F6F3EC）
    l_pts = _rounded_L_points(
        x_left=17.5 * u,
        y_top=23.5 * u,
        y_bottom=46.5 * u,
        x_right=40.5 * u,
        corner_r=7.0 * u,
    )
    _draw_thick_round_polyline(draw, l_pts, width=5.6 * u, color=(246, 243, 236, 255))

    # 2. 右上隧道通道倒 L 框（暖赤陶 #E27E5D + 微光）
    tr_pts = _rounded_top_right_points(
        x_left=23.5 * u,
        y_top=17.5 * u,
        x_right=46.5 * u,
        y_bottom=40.5 * u,
        corner_r=7.0 * u,
    )
    vec_glow = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    vgdraw = ImageDraw.Draw(vec_glow)
    _draw_thick_round_polyline(vgdraw, tr_pts, width=7.2 * u, color=(217, 119, 87, 84))
    vec_glow = vec_glow.filter(ImageFilter.GaussianBlur(big // 48))
    img.alpha_composite(vec_glow)
    _draw_thick_round_polyline(draw, tr_pts, width=5.6 * u, color=(226, 126, 93, 255))

    # 3. 中心斜向分流核桥（象牙白）
    _draw_thick_round_polyline(
        draw,
        [(27.5 * u, 36.5 * u), (36.5 * u, 27.5 * u)],
        width=5.2 * u,
        color=(246, 243, 236, 255),
    )

    img.alpha_composite(layer)

    # 圆角遮罩
    mask = squircle_mask(big, radius_ratio=0.225)
    img.putalpha(mask)
    return img.resize((size, size), Image.LANCZOS)


def draw_tray(size: int = 32) -> Image.Image:
    """macOS 托盘模板图：纯黑 + 透明（系统会自动反色）。"""
    big = size * 8
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    u = big / 64.0
    l_pts = _rounded_L_points(
        x_left=13.5 * u,
        y_top=22.0 * u,
        y_bottom=50.5 * u,
        x_right=42.0 * u,
        corner_r=8.0 * u,
    )
    tr_pts = _rounded_top_right_points(
        x_left=22.0 * u,
        y_top=13.5 * u,
        x_right=50.5 * u,
        y_bottom=42.0 * u,
        corner_r=8.0 * u,
    )
    _draw_thick_round_polyline(draw, l_pts, width=6.4 * u, color=(0, 0, 0, 255))
    _draw_thick_round_polyline(draw, tr_pts, width=6.4 * u, color=(0, 0, 0, 255))
    _draw_thick_round_polyline(
        draw,
        [(26.5 * u, 37.5 * u), (37.5 * u, 26.5 * u)],
        width=6.0 * u,
        color=(0, 0, 0, 255),
    )
    return img.resize((size, size), Image.LANCZOS)


def main() -> None:
    base = draw_icon(SIZE)
    base.save(SOURCE / "icon-1024.png")

    base.resize((512, 512), Image.LANCZOS).save(ICONS / "icon.png")
    base.resize((32, 32), Image.LANCZOS).save(ICONS / "32x32.png")
    base.resize((128, 128), Image.LANCZOS).save(ICONS / "128x128.png")
    base.resize((256, 256), Image.LANCZOS).save(ICONS / "128x128@2x.png")
    base.resize((512, 512), Image.LANCZOS).save(ICONS / "512x512.png")
    base.resize((1024, 1024), Image.LANCZOS).save(ICONS / "icon-1024.png")

    # ICO（Windows）
    ico_sizes = [(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    base.save(ICONS / "icon.ico", sizes=ico_sizes)

    # ICNS（macOS）：用 iconutil 组装 iconset
    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "LabVPN.iconset"
        iconset.mkdir()
        mapping = {
            "icon_16x16.png": 16,
            "icon_16x16@2x.png": 32,
            "icon_32x32.png": 32,
            "icon_32x32@2x.png": 64,
            "icon_128x128.png": 128,
            "icon_128x128@2x.png": 256,
            "icon_256x256.png": 256,
            "icon_256x256@2x.png": 512,
            "icon_512x512.png": 512,
            "icon_512x512@2x.png": 1024,
        }
        for name, px in mapping.items():
            base.resize((px, px), Image.LANCZOS).save(iconset / name)
        if shutil.which("iconutil"):
            subprocess.run(
                ["iconutil", "-c", "icns", str(iconset), "-o", str(ICONS / "icon.icns")],
                check=True,
            )
        else:
            print("⚠️ 未找到 iconutil，跳过 ICNS 生成（macOS 打包时需要）")

    # 托盘图（黑/白模板）
    draw_tray(32).save(ICONS / "tray.png")
    draw_tray(32).save(ICONS / "tray@2x.png")
    print(f"✅ 图标已生成：{ICONS}")
    for file in sorted(ICONS.glob("*")):
        print(f"   {file.name}: {file.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
