# 框一下

框一下是一个 Windows 截图工具。截下屏幕的一块，在原处画箭头、加字或打码，按回车就能粘贴到聊天或文档。遇到长页面可以滚动截取，想对照两张图时可以把它们一起贴在桌面上。

## 安装与使用

从 GitHub 仓库的 [Releases（发行版）](https://github.com/yg-tools/kuangyixia/releases) 下载 `KYX_0.2.4_x64-setup.exe`，安装后启动「KYX」。程序常驻系统托盘。此版本面向 Windows x64，使用 Microsoft Edge WebView2 运行时。

| 想做的事 | 操作 |
| --- | --- |
| 截一块屏幕 | 按 F1，拖框选择范围。可以调边角、画箭头、加文字或打马赛克。按 Enter 复制，到目标应用按 Ctrl+V 粘贴。 |
| 截一个长页面 | 按 F2，框住滚动内容，向下滚动。检查预览里的接缝，完成后点「复制」或「保存」。 |
| 把参考图贴在桌面上 | 先复制一张图片，再按 F3。贴图可拖动、用滚轮缩放，双击关闭。重复操作可保留多张。 |
| 取消截图 | 按 Esc。 |

如果快捷键已被占用，可以从系统托盘打开设置调整。长截图遇到接缝异常时，试着避开固定页头，缩小每次滚动的距离，让相邻两屏保留重叠内容。

## 从源码构建

准备 Windows x64、Visual Studio C++ 桌面开发工具、Windows SDK、Rust MSVC 工具链、Node.js 和 pnpm 12。首个公开候选版使用 Rust 1.99.1、Node.js 26.12.1 和 pnpm 12.14.0 构建。

在项目根目录打开 PowerShell，运行：

```powershell
pnpm install --frozen-lockfile
.\node_modules\.bin\tauri.cmd build --bundles nsis -- --locked
```

安装包输出到 `src-tauri/target/release/bundle/nsis/`。日常开发可运行 `pnpm tauri:dev`。

## 验证

```powershell
pnpm test:frontend
pnpm build
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
python -m pip install -r algo/requirements.txt
python -m unittest discover -s algo -p test_regressions.py
python algo/stitch_demo.py
```

Rust 的实机剪贴板与 OCR 探测默认跳过。Python 拼接演示使用生成的测试图。

## 隐私与安全说明

- **完全本地运行**：文字识别调用 Windows 系统自带的 `Windows.Media.Ocr`，不上传图片或文字到外部服务器。
- **剪贴板临时文件**：复制图片时会在 `%LOCALAPPDATA%\KYX\clip` 下写入临时 PNG 供目标应用粘贴，程序退出时会自动清理本进程产生的临时文件。
- **安装包签名状态**：当前发行版安装包由 GitHub Actions 从公开源码自动构建，未购买商业代码签名证书；首次安装时 Windows SmartScreen 可能会提示未知发布者，属正常现象。

## 许可证

「框一下」公开源码。个人使用、企业内部办公、商业内容制作都免费。可以修改软件，也可以免费分享原版或改版。分发时请附上许可全文并保留版权声明。

收费提供软件或把它作为收费产品或服务的一部分提供，需要另行书面授权。[框一下软件许可](LICENSE) · [第三方许可声明](THIRD-PARTY-NOTICES.txt)
