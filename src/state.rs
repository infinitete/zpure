use std::{
    fs::{self, File},
    io::{BufReader, BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::ai::Engine;

pub const MB: u64 = 1_000_000;
pub const GB: u64 = 1000 * MB;

pub fn bytes(n: u64) -> String {
    match n {
        0..1000 => format!("{n} B"),
        1000..MB => format!("{:.0} KB", n as f64 / 1000.),
        MB..GB => format!("{:.1} MB", n as f64 / MB as f64),
        GB..1_000_000_000_000 => format!("{:.1} GB", n as f64 / GB as f64),
        _ => format!("{:.2} TB", n as f64 / 1e12),
    }
}

pub fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

pub fn date(timestamp: i64) -> String {
    jiff::Timestamp::new(timestamp, 0)
        .map(|stamp| {
            jiff::ZonedDateTime::new(stamp, jiff::tz::TimeZone::system())
                .strftime("%m/%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

#[derive(Clone, Default, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Event {
    pub at: i64,
    pub kind: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanSettings {
    pub large_mb: u64,
    pub protect: Vec<PathBuf>,
    pub extra: Vec<PathBuf>,
}

impl Default for ScanSettings {
    fn default() -> Self {
        Self {
            large_mb: 500,
            protect: vec![],
            extra: vec![],
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub guard: bool,
    pub close_to_tray: bool,
    pub threshold_gb: u64,
    pub interval_min: u64,
    pub cooldown_h: u64,
    #[serde(flatten)]
    pub scan: ScanSettings,
    pub appearance: Appearance,
    pub engine: Engine,
    pub last_alert: Option<i64>,
    pub last_check: Option<i64>,
    pub moved: u64,
    pub events: Vec<Event>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            guard: true,
            close_to_tray: true,
            threshold_gb: 15,
            interval_min: 30,
            cooldown_h: 6,
            scan: ScanSettings::default(),
            appearance: Appearance::System,
            engine: Engine::Local,
            last_alert: None,
            last_check: None,
            moved: 0,
            events: vec![],
        }
    }
}

impl State {
    pub fn load(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            other => other?,
        };
        let state: Self = serde_json::from_reader(BufReader::new(file))?;
        ensure!(
            (1..=100_000).contains(&state.threshold_gb)
                && (1..=1440).contains(&state.interval_min)
                && (1..=168).contains(&state.cooldown_h)
                && (1..=100_000).contains(&state.scan.large_mb)
                && state.scan.protect.iter().all(|p| p.is_absolute()),
            "配置中存在无效的阈值或保护路径"
        );
        Ok(state)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("无法确定配置目录")?;
        fs::create_dir_all(dir)?;
        let tmp = tempfile::NamedTempFile::new_in(dir)?;
        {
            let mut writer = BufWriter::new(&tmp);
            serde_json::to_writer_pretty(&mut writer, self)?;
            writer.flush()?;
        }
        tmp.persist(path)?;
        Ok(())
    }

    pub fn record(&mut self, kind: &str, message: String) {
        self.events.insert(
            0,
            Event {
                at: now(),
                kind: kind.into(),
                message,
            },
        );
        self.events.truncate(100);
    }

    pub fn interval_seconds(&self) -> i64 {
        self.interval_min as i64 * 60
    }

    pub fn is_low_space(&self, free: u64) -> bool {
        free <= self.threshold_gb * GB
    }

    pub fn alert_body(&self, free: u64) -> String {
        format!(
            "主磁盘仅剩 {}，已触及 {} GB 提醒线。打开 Zpurge 可检查磁盘占用。",
            bytes(free),
            self.threshold_gb
        )
    }

    pub fn record_check(&mut self, free: u64) {
        let note = if self.is_low_space(free) {
            "已触及提醒线"
        } else {
            "空间充足"
        };
        self.last_check = Some(now());
        self.record("空间检查", format!("剩余 {} · {note}", bytes(free)));
    }

    pub fn should_alert(&self, free: u64, at: i64) -> bool {
        self.guard
            && self.is_low_space(free)
            && self.last_alert.is_none_or(|last| {
                !(0..self.cooldown_h as i64 * 3600).contains(&at.saturating_sub(last))
            })
    }

    pub fn record_alert(&mut self, result: Result<()>) -> Result<()> {
        if let Err(e) = result {
            self.record("提醒失败", "系统通知未发送，下次检查将重试".into());
            return Err(e.context("无法发送系统通知"));
        }
        self.last_alert = Some(now());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_requires_low_space_and_respects_cooldown_and_pause() {
        let mut s = State::default();
        assert!(!s.should_alert(15 * GB + 1, 0));
        assert!(s.should_alert(15 * GB, 0));
        assert!(s.should_alert(14 * GB, 0));
        s.last_alert = Some(0);
        assert!(s.should_alert(14 * GB, -1));
        assert!(!s.should_alert(14 * GB, 3600));
        assert!(s.should_alert(14 * GB, 21600));
        s.guard = false;
        assert!(!s.should_alert(14 * GB, 22000));
    }

    #[test]
    fn settings_roundtrip_and_corrupt_files_are_not_silently_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut state = State::load(&path).unwrap();
        state.scan.protect.push(dir.path().into());
        state.record("检查", "正常".into());
        state.save(&path).unwrap();
        assert_eq!(State::load(&path).unwrap().scan.protect, state.scan.protect);
        fs::write(&path, r#"{"interval_min":0}"#).unwrap();
        assert!(State::load(&path).is_err());
    }

    #[test]
    fn removed_claude_engine_loads_as_local_rules() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        fs::write(&path, r#"{"engine":"Claude"}"#).unwrap();
        let state = State::load(&path).unwrap();
        assert_eq!(state.engine, Engine::Local);
    }

    #[test]
    fn scan_settings_keep_existing_flat_config_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let original = serde_json::json!({"large_mb": 321, "protect":[dir.path()]});
        fs::write(&path, original.to_string()).unwrap();
        let state = State::load(&path).unwrap();
        assert_eq!(state.scan.large_mb, 321);
        assert_eq!(state.scan.protect, [dir.path()]);
        assert!(state.scan.extra.is_empty());
        state.save(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved["protect"], original["protect"]);
        assert_eq!(saved["large_mb"], 321);
        assert!(saved.get("scan").is_none());
    }
}
