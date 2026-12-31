# 隐私说明

- 音频解密与转码在本机完成，不上传音频文件或本地路径。
- 需要 QQ 音乐元数据补全时，只向 `c.y.qq.com` / `u.y.qq.com` 发送歌名检索词或歌曲/资源标识；封面从 `y.gtimg.cn` 下载。
- 新版 `musicex`（无内嵌 ekey 的 MFLAC/MGG）会把文件尾部携带的 `media_mid` 和资源文件名发送到 `u.y.qq.com` 的 `GetEVkey` 兼容端点，同时携带当前 QQ 音乐登录会话以取得该资源的 ekey。登录会话只在内存中使用，不写入配置、历史、日志或 CSV。
- 登录凭据读取顺序：`QQMUSIC_AUTHST` 环境变量（如显式设置）→ QQ 音乐 PC 客户端 `SetCookie.dat` / `_SetCookie.dat` 中明确存在的 `"authst"` 字段 → 当前用户 QQMusic.exe / qmbrowser.exe 可读内存中的 `"authst"` JSON 字段。内存扫描只查找该字段，最多 768 MiB / 8 秒，不保留其他内存内容。
- NCM 解密所需密钥和标签元数据仅在内存中解包；KGG 的 `KGMusicV3.db` 解密后直接载入 SQLite 内存库查询，不写出明文数据库。
- FFmpeg 仅作为本地转码进程调用，不联网。Rust 版不内嵌 FFmpeg，也不是完全单文件分发；详见 README。
