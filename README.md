<div align="center">

<img src="public/app-icon.png" alt="框一下 KYX" width="88" />

# 框一下 · Kuangyixia (KYX)

**轻量、顺手、完全本地运行的 Windows 截图工具**  
把「截 → 标 → 贴」极简交互、自研滚动长截图、多贴图与离线文字识别合进一个约 1.6 MB 的原生程序。

**简体中文** | [English](README.en.md)

[![Latest Release](https://img.shields.io/github/v/release/yg-tools/kuangyixia?label=Release&color=2563eb)](https://github.com/yg-tools/kuangyixia/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0078d4)](https://github.com/yg-tools/kuangyixia/releases/latest)
[![Installer](https://img.shields.io/badge/Installer-~1.6%20MB-16a34a)](https://github.com/yg-tools/kuangyixia/releases/latest)
[![Privacy](https://img.shields.io/badge/Network-100%25%20%E6%9C%AC%E5%9C%B0%E7%A6%BB%E7%BA%BF-0f766e)](#-隐私与安全说明)
[![License](https://img.shields.io/badge/License-%E6%BA%90%E7%A0%81%E5%85%AC%E5%BC%80%20%C2%B7%20%E5%85%8D%E8%B4%B9%E4%BD%BF%E7%94%A8-475569)](LICENSE)

[**立即下载 Windows 安装包**](https://github.com/yg-tools/kuangyixia/releases/latest) · [功能一览](#-核心功能) · [快捷键速查](#-默认快捷键) · [从源码构建](#-从源码构建)

</div>

---

## 📸 界面预览

### 区域截图 · 原位标注 · 像素十字放大镜取色（`F1`）

![框选截图、标注与像素放大镜取色](docs/images/capture-annotate.png)

### 自研滚动长截图与实时接缝预览（`F2`）

![滚动长截图与实时预览](docs/images/scroll-capture.png)

### 多张桌面贴图 · 右键菜单 · 本地离线 OCR（`F3`）

![多张桌面贴图与本地离线文字识别](docs/images/pin-and-ocr.png)

---

## ✨ 为什么做「框一下」？

很多截图工具要么体积臃肿、带广告和登录弹窗，要么把「日常框选标注」「滚动长截图」「贴图」「OCR 识字」拆成好几个软件来回切换。

**框一下** 用 Rust + Tauri 打造，目标只有四个字：**轻便、顺手**。
- **极小体积**：Windows 安装包仅约 **1.6 MB**，静默常驻托盘，启动即用。
- **完全离线**：无广告、无账号、不上传任何截图或识别内容，安装包由 GitHub Actions 从公开源码自动构建。
- **一步到位**：框选、标注、取色、滚长图、多贴图、离线 OCR 全在同一个顺手的流程里完成。

---

## 🚀 核心功能

### 1. 区域截图与原位标注（`F1`）
- **智能吸附 + 像素级精调**：支持窗口自动识别、高分屏锐利显示、8 向拖拽与方向键 1px 精调。
- **9 种实用标注工具**：矩形、椭圆、箭头、画笔、多行文字、马赛克、序号标记、荧光高亮、取色器，每种工具独立记忆颜色与粗细。
- **即截即贴**：按 `Enter` 或 `Ctrl+C` 一键复制，可直接粘贴到微信、飞书、文档与聊天窗口。

### 2. 像素十字放大镜与单键取色
- 按 `F1` 呼出截图时自动跟随十字像素放大镜。
- 无需拖拽框选，悬停即可按 `C` 单键复制当前像素色值，按 `Shift` 实时切换 **HEX / RGB** 格式。

### 3. 自研滚动长截图（`F2`）
- **自动 / 手动双模式**：框选可滚动区域松开即自动滚动拼接，也可在操作条一键切换手动滚轮。
- **实时接缝预览与撤回重接**：边滚边看拼接效果，遇到异常可随时撤回重接。
- **长图直接标注 & 识字**：支持在整张长图上直接画标注或离线识别文字；超长图支持分段复制方便分享。

### 4. 多张桌面贴图（`F3`）
- 支持同时把多张参考图钉在屏幕最上层，适合写代码、做设计、对照文档。
- 支持拖拽移动、滚轮缩放、**`Ctrl + 滚轮` 调节透明度**、双击快速关闭。
- **贴图右键增强**：支持直接识别文字（OCR）、复制、保存、**鼠标穿透**（穿透后可从托盘右键恢复）、一键关闭全部贴图。

### 5. 本地离线 OCR 文字识别
- 在普通截图工具条、长截图操作条、贴图右键菜单均可一键识字，结果单独弹窗可编辑、可复制。
- 针对深色背景、小字号与超长图做了图像预处理和分段识别；底层调用 Windows 系统自带 `Windows.Media.Ocr`，**不联网、不上传图片**。

### 6. 贴心细节
- 支持自定义所有全局快捷键与退出键（防冲突提示）。
- 支持自定义图片保存文件夹，默认保存到系统图片目录下的 `KYX`。
- 支持静默托盘常驻与开机自启。

---

## ⌨️ 默认快捷键

所有快捷键均可在系统托盘右键 →「使用说明 / 设置」中自由修改：

| 快捷键 | 功能说明 |
| --- | --- |
| `F1` | 框选截图 / 像素放大镜（悬停可按 `C` 取色，`Shift` 切换 HEX/RGB） |
| `F2` | 滚动长截图（框选后松开自动滚动；再按一次可快速复制） |
| `F3` | 把剪贴板图片贴到桌面（可同时贴多张；`Ctrl+滚轮` 调透明度） |
| `Enter` / `Ctrl+C` | 复制当前截图 / 标注结果到剪贴板 |
| `Esc` | 随时取消当前截图 |
| `Ctrl+Alt+Q` | 退出程序 |

---

## 📦 安装与使用

1. 前往 [**Releases（发行版）**](https://github.com/yg-tools/kuangyixia/releases/latest) 下载最新安装包（如 `KYX_0.2.4_x64-setup.exe`）。
2. 双击安装并启动 **KYX**，程序会常驻在右下角系统托盘。
3. 适用环境：**Windows 10 / 11 (x64)**，依赖系统自带的 Microsoft Edge WebView2 运行时。

### 常见问题（FAQ）

- **首次安装弹出 Windows SmartScreen「已保护你的电脑」提示？**  
  因为当前未购买商业代码签名证书，新发布的未签名程序会触发系统默认提示。安装包由本仓库 GitHub Actions 从公开源码自动编译生成，点「更多信息 → 仍要运行」即可，也可自行从源码构建。
- **快捷键按了没反应？**  
  可能被其他软件（如微信、QQ、IDE）占用。右键右下角托盘图标打开设置，改成自己顺手的按键即可。
- **长截图遇到接缝异常怎么办？**  
  框选时尽量避开页面顶部的固定吸顶栏/底部悬浮栏，或者切换到「手动」模式适当缩小每次滚轮幅度，让相邻两屏保留足够重叠区域。

---

## 🔒 隐私与安全说明

- **完全本地运行**：所有截图、拼接、贴图与 OCR 文字识别均在本机完成，不连接外部服务器，不收集任何统计数据。
- **剪贴板临时文件**：复制图片时会在 `%LOCALAPPDATA%\KYX\clip` 下写入临时 PNG 供微信/文档等目标应用粘贴，程序退出时会自动清理本进程产生的临时文件。
- **透明构建**：Releases 中的 Windows 安装包由 [.github/workflows/build.yml](.github/workflows/build.yml) 在 GitHub 云端公开构建。

---

## 🛠️ 从源码构建

环境要求：Windows x64、Visual Studio C++ 桌面开发工具、Windows SDK、Rust MSVC 工具链（`>= 1.90`）、Node.js 与 pnpm 12。

```powershell
pnpm install --frozen-lockfile
.\node_modules\.bin\tauri.cmd build --bundles nsis -- --locked
```

安装包会输出到 `src-tauri/target/release/bundle/nsis/`。日常开发可运行 `pnpm tauri:dev`。

### 本地验证

```powershell
pnpm test:frontend
pnpm build
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
python -m pip install -r algo/requirements.txt
python -m unittest discover -s algo -p test_regressions.py
python algo/stitch_demo.py
```

Rust 的实机剪贴板与 OCR 探测默认跳过；Python 拼接演示使用合成测试图。

---

## 📄 许可证

「框一下」公开源码：**个人使用、企业内部办公、商业内容制作均免费**，允许修改软件并免费分享原版或改版（分发时请附上许可全文并保留版权声明）。

未经另行书面授权，不得将本软件或其修改版用于收费出售、订阅或作为收费产品/服务的一部分分发。详情见 [框一下软件许可](LICENSE) 与 [第三方许可声明](THIRD-PARTY-NOTICES.txt)。
