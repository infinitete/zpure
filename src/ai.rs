//! Optional CLI analysis. Only fixed labels and numeric metadata cross this boundary.
use std::{collections::HashSet, path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use smol::{Timer, future, io::AsyncReadExt as _, process::Command};

use crate::scan::{Group, Item, Report};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Engine {
    #[default]
    Local,
    Codex,
    Claude,
    WorkBuddy,
}

impl Engine {
    pub const ALL: [Self; 4] = [Self::Local, Self::Codex, Self::Claude, Self::WorkBuddy];

    pub fn name(self) -> &'static str {
        match self {
            Self::Local => "本地规则",
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::WorkBuddy => "WorkBuddy",
        }
    }

    pub fn program(self) -> Option<&'static str> {
        match self {
            Self::Local => None,
            Self::Codex => Some("codex"),
            Self::Claude => Some("claude"),
            Self::WorkBuddy => Some("codebuddy"),
        }
    }

    pub fn detect_installed() -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|engine| engine.program().is_none_or(|cmd| which::which(cmd).is_ok()))
            .collect()
    }
}

pub const MAX_ITEMS: usize = 40;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;

pub struct Request {
    pub prompt: String,
    ids: HashSet<usize>,
}

fn category(item: &Item) -> &str {
    // Only known cache rules have fixed titles. Other titles are filenames.
    if item.group == Group::Cache {
        return &item.title;
    }
    let extension = item
        .path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("zip" | "rar" | "tar" | "gz" | "7z") => "个人压缩包",
        Some("mp4" | "mkv" | "mov" | "avi") => "个人视频",
        Some("exe" | "dmg" | "msi" | "deb" | "rpm" | "iso") => "疑似安装包或镜像",
        _ => item.description,
    }
}

pub fn request(report: &Report) -> Option<Request> {
    let mut ids = HashSet::new();
    let mut rows = Vec::new();
    for (id, item) in report
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.selectable())
        .take(MAX_ITEMS)
    {
        ids.insert(id);
        rows.push(serde_json::json!({
            "id": id,
            "category": category(item),
            "bytes": item.bytes(),
            "days_since_modified": item.days()
        }));
    }
    if rows.is_empty() {
        return None;
    }
    let prompt = format!(
        "只分析下列元数据，不调用工具。用中文逐项解释用途、移走的影响和建议，每项不超过45字。个人文件必须提醒用户核对，不能假定有备份。只输出 JSON 数组，格式 [{{\"id\":0,\"advice\":\"建议\"}}]。数据 {}",
        serde_json::Value::Array(rows)
    );
    Some(Request { prompt, ids })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    pub id: usize,
    pub advice: String,
}

fn parse(bytes: &[u8]) -> Result<Vec<Suggestion>> {
    let text = std::str::from_utf8(bytes)?.trim();
    let text = text
        .strip_prefix("```json")
        .unwrap_or(text)
        .trim_end_matches("```")
        .trim();
    let mut notes: Vec<Suggestion> =
        serde_json::from_str(text).context("AI 未返回有效的分析结果")?;
    ensure!(
        !notes.is_empty() && notes.len() <= MAX_ITEMS,
        "分析条数无效"
    );
    for note in &mut notes {
        note.advice = note
            .advice
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        ensure!(!note.advice.trim().is_empty(), "建议为空");
    }
    Ok(notes)
}

pub async fn analyze(engine: Engine, request: Request) -> Result<Vec<Suggestion>> {
    let exe =
        which::which(engine.program().context("请选择 AI 引擎")?).context("找不到命令行工具")?;
    invoke(&exe, engine, request).await
}

async fn invoke(exe: &Path, engine: Engine, mut request: Request) -> Result<Vec<Suggestion>> {
    let work = tempfile::tempdir()?;
    let mut cmd = Command::new(exe);
    match engine {
        Engine::Codex => cmd.args([
            "exec",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "--ephemeral",
            "--ignore-user-config",
            "--web-search",
            "disabled",
            "--no-subagents",
            "--no-read-memories",
        ]),
        Engine::Claude => cmd.args([
            "-p",
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
        ]),
        Engine::WorkBuddy => cmd.args(["-p", "--tools", "", "--"]),
        Engine::Local => bail!("本地规则无需请求分析"),
    };
    cmd.current_dir(work.path())
        .arg(request.prompt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    future::or(
        async {
            let mut child = cmd.spawn()?;
            let mut output = Vec::new();
            child
                .stdout
                .take()
                .context("无法读取分析结果")?
                .take(MAX_OUTPUT_BYTES as u64 + 1)
                .read_to_end(&mut output)
                .await?;
            ensure!(output.len() <= MAX_OUTPUT_BYTES, "分析输出超过 64 KiB");
            ensure!(
                child.status().await?.success(),
                "调用失败，请检查登录状态和 CLI 版本"
            );
            let notes = parse(&output)?;
            ensure!(
                notes.iter().all(|note| request.ids.remove(&note.id)),
                "AI 返回了重复或未知的项目编号"
            );
            Ok(notes)
        },
        async {
            Timer::after(Duration::from_secs(90)).await;
            bail!("分析超时")
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn cli_uses_read_only_mode_and_rejects_unrequested_items() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("fake-cli");
        fs::write(
            &cli,
            r#"#!/bin/sh
test "$1" = exec && test "$2" = --sandbox && test "$3" = read-only || exit 1
printf '%s' '[{"id":4,"advice":"check first"}]'
"#,
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        let run = |id| {
            smol::block_on(invoke(
                &cli,
                Engine::Codex,
                Request {
                    prompt: "metadata".into(),
                    ids: HashSet::from([id]),
                },
            ))
        };
        assert_eq!(run(4).unwrap()[0].advice, "check first");
        assert!(run(3).is_err());
        fs::write(
            &cli,
            r#"#!/bin/sh
printf '%70000s%s' '' '[{"id":4,"advice":"ok"}]'
"#,
        )
        .unwrap();
        assert!(run(4).is_err());
    }

    #[test]
    fn model_cannot_supply_actions_or_paths() {
        assert!(parse(br#"[{"id":0,"advice":"ok","selected":true}]"#).is_err());
        assert!(parse(br#"[{"id":0,"advice":"ok","path":"/tmp/other"}]"#).is_err());
        assert_eq!(
            parse(br#"[{"id":0,"advice":"ok"}]"#).unwrap()[0].advice,
            "ok"
        );
    }
}
