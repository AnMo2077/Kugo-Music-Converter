# Kugo Music Converter · Kugo Studio

Rust + GPUI Kit 原生 Windows 桌面工具：把加密音频解密/转码与 QQ 音乐标签、封面补全合并在同一个窗口里。界面采用 WinUI/Fluent 风格，支持左侧队列菜单、外观设置、自定义主题色、下拉选择与文件拖放入队。运行和构建不依赖 Go、Wails、Node.js 或 WebView2；原 v0.6.1 Go/Wails 实现已从 `main` 移除，保留在 `legacy-go` 分支和 Git 历史中作参考。

- 解密：QMC/QTag、旧式 MFLAC/MGG、新版 musicex ekey、KGMA/VPR、KGG、NCM、KWM。
- 转换：Copy / MP3 / FLAC / WAV；MP3 VBR 可选 V0/V2/V5/V7。
- 元数据：QQ 音乐搜索、歌名/歌手/专辑/流派等标签与 500×500 封面写入。
- 普通音频：MP3 / FLAC / OGG / M4A / WAV / AAC / WMA / DFF。

## 构建

需要 Windows x64、Rust 工具链、MinGW-w64（使用 GNU 工具链时）或 MSVC（GitHub Actions 使用），以及 Windows SDK 的 `fxc.exe`（`GPUI_FXC_PATH`）。

```powershell
# 本地构建（使用已缓存的旧版 Kugo FFmpeg）
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1

# 构建并部署到 %LOCALAPPDATA%\Programs\KugoStudio
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -Deploy

# 指定 FFmpeg / 工具链
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -FfmpegPath C:\path\ffmpeg.exe -Toolchain stable-gnu
```

输出两个目录：`dist/`（全量版）含 `KugoMusicConverter.exe`、`ffmpeg.exe`、`FFMPEG-SOURCE.md`、`MD5SUMS.txt`、`SHA256SUMS.txt`、README 与许可文件；`dist-lite/`（裸版）内容相同但不含 `ffmpeg.exe` 及其溯源文件。没有 FFmpeg 时仍可使用 Copy 解密与标签补全，只有 MP3/FLAC/WAV 转码需要它。

GitHub Actions 工作流为 [`.github/workflows/build-windows.yml`](.github/workflows/build-windows.yml)。推送 `v*` 标签会自动测试、构建并发布 Release，**同时提供两个便携包**：`KugoStudio-<tag>-windows-x64-portable-full.zip`（内置静态 FFmpeg，解压即用）和 `KugoStudio-<tag>-windows-x64-portable-lite.zip`（不含 FFmpeg，需自备），各自附带 `MD5SUMS-<variant>.txt` / `SHA256SUMS-<variant>.txt`，不发布安装器。Release 说明中附带两个 ZIP 的哈希与 ZIP 内文件 MD5 列表。

```powershell
git tag v0.7.1
git push origin v0.7.1
```

也可在 **Actions → Build Windows Release → Run workflow** 手动触发；普通 push/PR/手动触发只上传便携包 artifact，不发布 Release。

## 使用

解压便携 ZIP 后运行 `KugoMusicConverter.exe`。拖入音乐文件/文件夹或点击「选择文件夹」「添加文件」加入队列，在左侧「转换与补全」设置页选择输出格式、音质、输出目录与元数据选项，再点击开始。

```powershell
# 仅补全 QQ 音乐标签与封面
.\dist\KugoMusicConverter.exe --apply "歌手 - 歌名.mp3" [--no-cover] [--dry-run]

# 解密/转码
.\dist\KugoMusicConverter.exe --convert "歌手 - 歌名.mflac" --format flac --output "D:\Music Out"

# 解密/转码并补全元数据
.\dist\KugoMusicConverter.exe --convert "歌手 - 歌名.mgg" --format mp3 --quality 2 --metadata --output "D:\Music Out"

# 仅预览，不写入
.\dist\KugoMusicConverter.exe --convert "歌手 - 歌名.mgg" --format copy --metadata --dry-run

# 帮助
.\dist\KugoMusicConverter.exe --help
```

`--convert` 选项：`--format copy|mp3|flac|wav`、`--quality 0|2|5|7`、`--output <目录>`、`--metadata`、`--no-cover`、`--dry-run`。

FFmpeg 查找顺序：`KUGO_FFMPEG` → 程序目录/`vendor` → 旧版 Kugo 运行时缓存 → `PATH`。新版 musicex MFLAC/MGG 需要本机已登录并有资源权限的 QQ 音乐 PC 客户端。

## 结构

```text
Cargo.toml / Cargo.lock
build.ps1                  本地 Release 构建、校验文件、FFmpeg 复制与可选部署
src/
  main.rs                  GPUI 界面、队列、设置页与 CLI
  convert.rs               解密/转码/补全流程与批处理
  decrypt.rs               QMC/KGM/KGG/NCM/KWM 原生解密
  qmckey.rs                musicex 的 QQ 音乐会话 ekey 获取
  meta.rs                  QQ 音乐搜索、封面与标签写入
tests/fixtures/qmc/        QMC 测试向量
.github/workflows/         自动构建与便携版 Release 发布
.gitattributes             测试向量标记为 linguist-vendored
FFMPEG-SOURCE.md / FFMPEG-LICENSE.txt
COPYING / PRIVACY.md / THIRD-PARTY-NOTICES.md
```

## 边界

- 目前没有本地音乐库自动发现、自动更新、安装器/WebView2 变体、任务栏通知、单实例激活、转换历史/CSV 导出、页面内试听、右键菜单和全局快捷键。
- 转码为顺序队列，停止在下一个文件边界生效。
- 新版 musicex 文件需要登录 QQ 音乐 PC 客户端。
- 没有真实 KGG/KWM/NCM 样本时，这些格式使用合成容器/临时 SQLite 做单元测试；KGG 真机解密仍建议用本机 `KGMusicV3.db` 确认。
- 旧版 Go/Wails 实现保留在 `legacy-go` 分支和 Git 历史中，不再位于 `main`，也不参与当前构建。

## 许可

- 原项目及本重写：GPL-3.0-or-later，见 [`COPYING`](COPYING)。
- QMC 算法与测试向量参考 unlock-music/cli（MIT），详见 [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md)。
