# Kugo Music Converter · Kugo Studio

**Rust + GPUI Kit 原生桌面版**：把原 Kugo Music Converter 的加密音频解密/转码能力，与 QQMeta Studio 的 QQ 音乐标签/封面补全合并进同一个 GPUI Kit 窗口。没有 Go、Wails、Node.js、WebView2 或浏览器前端参与构建和运行。

> 原 v0.6.1 的 Go/Wails/WebView2 实现完整保留在 [`legacy-go/`](legacy-go/)，仅作算法参考和历史版本使用；仓库根目录的活动工程是 Rust。

## 功能

### 一个统一队列完成解密、转码、补全

- 选择加密音频、普通音频、文件夹（递归扫描）、直接输入路径，或把文件/文件夹从资源管理器拖入窗口加入队列（支持一次拖入多个项目）；
- 每个文件依次经过：**原生解密 → 可选 FFmpeg 转码 → 可选 QQ 音乐标签与封面补全**；
- 输出格式：`Copy`（解密/保留原音频格式）、`MP3`、`FLAC`、`WAV`；
- MP3 使用 LAME VBR，可选择 `V0 最高 / V2 标准 / V5 较小 / V7 最小`；
- 可选统一输出目录；留空时输出到每个源文件所在目录；
- 「仅预览」只做解密/匹配/输出规划，不写入、不转码；
- 目标格式与源文件相同且在同一目录时不会重复编码（只写元数据）；
- 输出文件以临时文件写入后替换，转码失败不会留下半截目标文件；FFmpeg OGG CRC 类错误自动用容错参数重试一次。

### 原生解密（纯 Rust）

| 输入 | 说明 |
|---|---|
| `.qmc0` `.qmc2` `.qmc3` `.qmc4` `.qmc6` `.qmc8` `.qmcflac` `.qmcogg` `.tkm` | 传统 QMC；静态密钥、QTag、尾部内嵌密钥（MAP / RC4） |
| `.mflac` `.mgg`（旧式） | 内嵌 ekey，可离线解密 |
| `.mflac` `.mgg`（新版 `musicex`） | 从本机已登录的 QQ 音乐 PC 客户端取会话 ekey，向 `u.y.qq.com` 的 `GetEVkey` 兼容端点请求该资源密钥；需要客户端保持登录并有资源权限 |
| `.kgm` `.kgma` `.vpr` | 酷狗 crypto v3 原生解密 |
| `.kgg` / `.kgm` v5 | 使用 `kgg.key` 或 `KGMusicV3.db` 中的 ekey；加密数据库在内存中解密并通过 SQLite 内存库查询 `ShareFileItems`，不落盘 |
| `.ncm` | 网易云 NCM 原生解密（AES-128-ECB 提取密钥 + 音频 XOR） |
| `.kwm` | 酷我 KWM 原生解密 |

普通音频输入：`.mp3` `.flac` `.ogg` `.m4a` `.wav` `.aac` `.wma` `.dff`。

### QQ 音乐标签与封面（合并自 QQMeta Studio）

- 文件名解析兼容 `歌手 - 歌名`、`歌名-歌手`、`_L/_M/_H/_SQ/_HQ` 后缀、`sasakure_UK _ 初音未来`、括号翻译名 `蜘蛛糸モノポリー (蜘蛛丝Monopoly)` / `SAKURA (樱花)` 等（`(Live)` 等版本注释保留，不会被误删）；
- 搜索顺序：`smartbox_new` → `search_for_qq_cp` → `client_search_cp`；
- 自动读取 Windows 系统代理或环境变量代理，代理失败自动直连；
- 写入歌名、歌手、专辑、专辑艺术家、音轨号、碟号、年份、流派；
- 下载 500×500 封面并内嵌，封面失败时回退为仅写文本标签；
- 使用 `lofty` 纯 Rust 写标签，不重新编码音频。

### 原生 GPUI Kit 界面

- **GPUI WinUI/Fluent 风格**：中性表面、8px 卡片圆角、浅色/深色外观；设置项集中在左侧「设置」分组中，不再占用标题栏拖拽区；
- **主题与颜色**：外观页参照 WinUI 设置页，提供浅色/深色/跟随系统三张主题预览卡片；「跟随系统」会监听 Windows 外观变化；主题色提供「跟随 Windows」以及青碧、翡翠绿、琥珀金、暖橙、朱红、樱粉、紫罗兰、鸢尾紫、靛蓝、石墨灰共 11 个强调色，切换后按钮、输入框、开关、菜单指示器、进度条等同步换色；
- **背景与字体**：外观页提供背景质感（纯色不透明 / 带渐变底纹的半透明亚克力表面）、界面字体（默认系统字体 / Segoe UI / Microsoft YaHei UI）和「重置此页」按钮；
- 队列统计不再占用顶部：文件总数、已完成、待处理、已跳过、失败五张紧凑指标卡移到队列页右侧栏底部，按 3 + 2 两行排列，只保留标签、彩色圆点、数字和单位；
- **左侧菜单栏**：分「队列」与「设置」两组。队列组为全部 / 待处理 / 已完成 / 未匹配 / 失败，点击直接筛选队列；设置组包含「转换与补全」「外观」，点击后在主区域打开对应设置页；选中项使用 250 ms Fluent move 曲线滑动的强调色胶囊与左侧标记，布局参考 WinUI NavigationView；「全部」四宫格与「转换与补全」三滑块图标直接用 GPUI 原生图元绘制，不依赖可能空白的外部 SVG；
- **Argus 风格动效**：切换菜单时队列以 220 ms ease-enter 曲线淡入并轻微上移；进度条宽度以 220 ms 过渡；菜单指示器与页面入场动画使用 GPUI `with_max_fps(180)` 限帧，窗口在非活动、节能和 thermal 状态下的最小帧间隔也设为 5.56 ms；
- **WinUI 下拉菜单**：输出格式、MP3 VBR 音质、主题模式、背景质感、字体使用自行实现的 GPUI WinUI ComboBox/Flyout：32px 高触发器、4px 圆角、细描边；弹出层 8px 圆角，背景/边框/悬停行/选中行全部使用不透明实色（深色 `#2b2b2b` / `#3f3f3f`，浅色 `#ffffff` / `#e8e8e8`），不会透出底层内容；选中行使用左侧 3px 强调色条 + 半粗文字；支持点击外部关闭、选中后关闭、任务运行时禁用；
- 中间队列：复选框、文件名、匹配结果、状态标签、筛选、全选/全不选；
- 队列页右侧为运行状态与详情栏：开始/停止、进度条、选中曲目详情、提示，以及底部紧凑的队列统计；
- 「转换与补全」设置页：输出格式、MP3 音质、输出目录、添加路径、递归扫描、QQ 音乐元数据开关、封面开关、仅预览、开始/停止与进度；
- 「外观」设置页：主题预览卡片、主题模式下拉、强调色面板、背景质感与字体设置，以及右上角「重置此页」；
- 选中曲目详情：专辑、曲目/年份、流派、SongMID、完整状态消息；
- 底部状态栏：版本、技术栈、运行状态、支持格式；左栏底部不再显示 `180 Hz Motion` 字样。

> 180 fps 是动画时钟与 GPUI 重绘的目标上限；实际呈现帧率仍由显示器刷新率和 Windows DWM/GPU 垂直同步决定，不会通过关闭 VSync 强行撕裂画面。

## 构建

### 环境

- Windows 10/11 x64；
- Rust `1.101.0`（本机构建使用 `stable-x86_64-pc-windows-gnu` + MinGW-w64 GCC 16.2.0）；
- GPUI D3D11 渲染器需要 `fxc.exe`（Windows SDK 的 Direct3D 着色器编译器），用 `GPUI_FXC_PATH` 指定；
- MinGW 的 `dlltool` 对中文路径支持不佳，因此 `CARGO_TARGET_DIR` 要指向 ASCII 路径（构建脚本默认 `%LOCALAPPDATA%\KugoRustTarget`）。

一键构建（自动寻找本机已缓存的旧版 Kugo FFmpeg 并复制到输出目录）：

```powershell
./build.ps1
# 如果系统执行策略禁止直接运行脚本：
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
```

构建并部署到 `%LOCALAPPDATA%\Programs\KugoStudio`：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -Deploy
```

手动指定 FFmpeg 或工具链：

```powershell
./build.ps1 -FfmpegPath C:\path\to\ffmpeg.exe -Toolchain stable-gnu
```

输出：

```text
dist/KugoMusicConverter.exe
dist/ffmpeg.exe            # 若找到 FFmpeg
dist/README.md
dist/THIRD-PARTY-NOTICES.md
dist/COPYING
dist/PRIVACY.md
dist/VERSION
dist/FFMPEG-SOURCE.md
dist/FFMPEG-LICENSE.txt
```

### GitHub Actions 自动构建

工作流位于 [`.github/workflows/build-windows.yml`](.github/workflows/build-windows.yml)：

- 触发：推送到 `main`、向 `main` 提 Pull Request、推送 `v*` 标签，或手动 `workflow_dispatch`；
- 运行器：`windows-latest`（Rust MSVC 工具链 `x86_64-pc-windows-msvc`）；
- 步骤：Checkout → 安装 Rust stable + rustfmt/clippy → 缓存 Cargo → Chocolatey 安装 FFmpeg → 定位 Windows SDK 的 `x64/fxc.exe` 并设置 `GPUI_FXC_PATH` → `cargo test --release` → `build.ps1 -Toolchain stable` → 校验 `dist` → 打包便携 ZIP → 上传 `KugoStudio-windows-x64-portable` artifact；
- `build.ps1` 会为 `dist/` 内所有实际资产生成 `MD5SUMS.txt` 和 `SHA256SUMS.txt`（标准 `<hash>  <文件名>` 格式）；
- 便携包命名为 `KugoStudio-<tag>-windows-x64-portable.zip`（非标签构建使用 `VERSION` 生成版本名），ZIP 内包含 EXE、FFmpeg、内部校验文件、README、许可与第三方声明；
- artifact 只包含便携 ZIP 及其 `MD5SUMS.txt`、`SHA256SUMS.txt`（不包含安装器），保留 14 天；
- **推送 `v*` 标签发版**：自动构建后通过 `softprops/action-gh-release` 创建/更新 GitHub Release；**Release 只发布便携版资产**：
  - `KugoStudio-<tag>-windows-x64-portable.zip`
  - `MD5SUMS.txt`（便携 ZIP 的 MD5）
  - `SHA256SUMS.txt`（便携 ZIP 的 SHA-256）
  
  不发布安装器、setup 或松散 EXE。Release 说明中直接写入便携 ZIP 的 MD5 与 SHA-256、PowerShell 校验命令，以及 ZIP 内各文件的 MD5 列表；启用 `fail_on_unmatched_files` 与 `overwrite_files`，缺资产即失败、重跑会覆盖旧资产。

发版示例：

```powershell
git tag v0.7.0
git push origin v0.7.0
```

推送标签后等待 **Actions → Build Windows Release** 成功，Release 页面即可下载便携 ZIP 与校验文件；解压后运行 `KugoMusicConverter.exe`（同目录已带 `ffmpeg.exe`）。也可在 **Actions → Build Windows Release → Run workflow** 手动触发（手动触发或 PR 只上传 artifact，不发布 Release），无需在本地安装 MSVC。

也可以直接调用 Cargo（确保环境变量已按上面设置）：

```powershell
cargo +stable-gnu test --bin KugoMusicConverter
cargo +stable-gnu build --release
```

> **FFmpeg 说明**：Rust 版不再把 FFmpeg 压缩嵌入 EXE，而是调用独立的 `ffmpeg.exe`。查找顺序：`KUGO_FFMPEG` → 程序目录/`vendor` → 旧版 Kugo 运行时缓存 → `PATH`。`build.ps1` 会把找到的 FFmpeg 放到 `dist/` 和部署目录，因此使用脚本构建的分发目录开箱即用。Copy 解密和标签补全不需要 FFmpeg。

## 命令行

```powershell
# 启动 GUI
.\dist\KugoMusicConverter.exe

# 只给一个已转换好的音频补全 QQ 音乐标签/封面（兼容原 QQMeta Studio 参数）
.\dist\KugoMusicConverter.exe --apply "歌手 - 歌名.mp3" [--no-cover] [--dry-run]

# 解密/转码单个或多个文件
.\dist\KugoMusicConverter.exe --convert "歌手 - 歌名.mflac" --format flac --output "D:\Music Out"

# 解密/转码并补全 QQ 音乐标签与封面
.\dist\KugoMusicConverter.exe --convert "歌手 - 歌名.mgg" --format mp3 --quality 2 --metadata --output "D:\Music Out"

# 只预览，不写入任何文件
.\dist\KugoMusicConverter.exe --convert "歌手 - 歌名.mgg" --format copy --metadata --dry-run

# 帮助
.\dist\KugoMusicConverter.exe --help
```

`--convert` 支持：`--format copy|mp3|flac|wav`、`--quality 0|2|5|7`、`--output <目录>`、`--metadata`、`--no-cover`、`--dry-run`。

## 验证

`cargo test` 的 25 项单元测试全部通过，其中解密测试包括：

- QMC 静态 / MAP / RC4 三套上游逐字节测试向量（4 个完整容器文件 + 静态向量）；
- TEA ekey 派生结果与上游 256/512 字节密钥完全一致；
- 合成 NCM、KGM v3、KWM 容器解密后字节一致；
- 内存 SQLite `ShareFileItems` 密钥表读取；
- FFmpeg 参数（MP3 VBR / WAV PCM / 容错重试参数）和输出格式循环。
- 左侧菜单筛选映射、滑动指示器坐标、180fps 时钟目标，以及 11 种主题色在深/浅色模式下的调色板换色。

本机真实文件验证：

- 普通 MP3 → WAV / FLAC 转码成功，WAV 解码无错误；
- FLAC 转码后补全 QQ 音乐标签（歌名、歌手、专辑、流派、专辑艺术家）并内嵌 500×500 封面；
- 真实新版 `musicex` `.mgg`（孙燕姿 - 绿光）通过本机 QQ 音乐会话 ekey 解密为 OGG，并转成 MP3，标签和 500×500 封面均写入成功，解码无错误；
- QMC 完整容器文件通过 CLI 解密后与上游目标文件 SHA-256 一致；
- 新 GPUI 窗口标题 `Kugo 音乐转换工坊`，启动后进程响应正常。

本机没有真实 KGG 文件、KWM 文件和 NCM 文件可供测试：KGG v5 / KWM / NCM 的解密链路均已实现，其中 KGM v3、NCM、KWM 使用合成容器做字节级单元测试，KGG 数据库读取通过临时 SQLite 密钥表测试；真实 KGG 文件仍建议用你本机的 `KGMusicV3.db` 做一次实际转换确认。

## 目录结构

```text
Cargo.toml / Cargo.lock
build.ps1                  Rust Release 构建、FFmpeg 复制、可选部署
src/
  main.rs                  GPUI Kit 界面、队列、设置与 CLI 入口
  convert.rs               统一转换流程、FFmpeg 转码、输出路径与批处理
  decrypt.rs               QMC/KGM/KGG/NCM/KWM 原生解密
  qmckey.rs                新版 musicex 的 QQ 音乐会话 ekey 获取
  meta.rs                  QQ 音乐搜索/详情/封面/标签写入（合并自 QQMeta Studio）
tests/fixtures/qmc/        unlock-music QMC 测试向量
legacy-go/                 原 v0.6.1 Go/Wails/WebView2 实现（只读参考，不再构建）
.gitattributes             将 legacy-go/ 与测试向量标记为 linguist-vendored
COPYING                    GPL-3.0 许可
PRIVACY.md                 隐私说明
THIRD-PARTY-NOTICES.md     第三方组件与算法来源
```

GitHub 语言统计由仓库根目录的 `.gitattributes` 控制：`legacy-go/**` 和 `tests/fixtures/**` 已标记为 `linguist-vendored`，因此 GitHub 的语言栏只统计当前活动的 Rust + GPUI 工程，不把保留的旧 Go/Wails/JS 参考代码算作项目语言。

## 与旧版的功能边界

这次重写把核心转换链路和 QQ 音乐元数据工作室合并为 Rust + GPUI Kit，并保留了完整的旧版代码用于参考。以下旧版外围功能**尚未迁移**到 Rust 版：

- 本地音乐库自动发现、程序内更新检查/自动更新、安装器与内置 WebView2 变体；
- 任务栏进度/闪烁/系统通知、单实例激活、关闭中确认；
- 最近转换历史、CSV 导出、失败汇总/单项重试、失败诊断日志导出；
- 页面内音频试听、双击打开/定位输出、右键菜单、键盘快捷键；
- 多线程并发转码（当前为顺序队列；停止在下一个文件边界生效）。

这些功能不是被新工程隐藏，而是旧版 `legacy-go/` 仍保留的原功能。如果后续需要，可在现有 Rust 模块上继续迁移。

## 许可

- 原项目及本重写：GPL-3.0-or-later，见 [`COPYING`](COPYING)；
- QMC 算法与测试向量参考 unlock-music/cli（MIT），详见 [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md)。
