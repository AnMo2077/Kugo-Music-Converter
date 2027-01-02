//! 设置持久化：把界面上的可配置项写入注册表
//! `HKEY_CURRENT_USER\Software\AnMokkk_Studio\MusicCoventer`，启动时再读回。

use serde::{Deserialize, Serialize};

use crate::convert::OutputFormat;
use crate::{AccentChoice, BackdropStyle, FontChoice, ThemePreference};

/// 配置所在的注册表项（相对 HKEY_CURRENT_USER）。
pub const REG_PATH: &str = "Software\\AnMokkk_Studio\\MusicCoventer";
/// 全部设置项以一段 JSON 存放在该值名下（REG_SZ）。
const SETTINGS_VALUE: &str = "Settings";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePreference,
    pub accent: AccentChoice,
    pub backdrop: BackdropStyle,
    pub font: FontChoice,
    pub include_subfolders: bool,
    pub complete_metadata: bool,
    pub write_cover: bool,
    pub dry_run: bool,
    pub output_format: OutputFormat,
    pub mp3_quality: i32,
    /// 输出目录；`None` 表示与源文件同目录。
    pub output_dir: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::Dark,
            accent: AccentChoice::System,
            backdrop: BackdropStyle::Solid,
            font: FontChoice::System,
            include_subfolders: true,
            complete_metadata: true,
            write_cover: true,
            dry_run: false,
            output_format: OutputFormat::Copy,
            mp3_quality: 2,
            output_dir: None,
        }
    }
}

impl Settings {
    /// 读取已保存的配置；首次运行或数据损坏时返回 `None`。
    pub fn load() -> Option<Self> {
        let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey(REG_PATH)
            .ok()?;
        let raw: String = key.get_value(SETTINGS_VALUE).ok()?;
        serde_json::from_str(&raw).ok()
    }

    /// 写入注册表；项不存在时自动创建。
    pub fn save(&self) -> Result<(), String> {
        let raw = serde_json::to_string(self).map_err(|err| format!("配置序列化失败: {err}"))?;
        let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .create_subkey(REG_PATH)
            .map_err(|err| format!("无法创建 HKCU\\{REG_PATH}: {err}"))?;
        key.set_value(SETTINGS_VALUE, &raw)
            .map_err(|err| format!("无法写入注册表值 {SETTINGS_VALUE}: {err}"))
    }
}
