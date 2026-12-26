//! Optional CLI analysis. Only fixed labels and numeric metadata cross this boundary.
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Stdio,
    sync::LazyLock,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use smol::{Timer, future, io::AsyncReadExt as _, process::Command};

use crate::scan::{Group, Item, Report};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Engine {
    #[default]
    // Configs saved with the removed Claude Code engine fall back to local rules.
    #[serde(alias = "Claude")]
    Local,
    Codex,
    OpenCode,
    ZCode,
    WorkBuddy,
}

impl Engine {
    pub const ALL: [Self; 5] = [
        Self::Local,
        Self::Codex,
        Self::OpenCode,
        Self::ZCode,
        Self::WorkBuddy,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Local => "本地规则",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::ZCode => "ZCode",
            Self::WorkBuddy => "WorkBuddy",
        }
    }

    pub fn program(self) -> Option<&'static str> {
        match self {
            Self::Local => None,
            Self::Codex => Some("codex"),
            Self::OpenCode => Some("opencode"),
            Self::ZCode => Some("zcode"),
            Self::WorkBuddy => Some("codebuddy"),
        }
    }

    pub fn detect_installed() -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|engine| engine.is_installed())
            .collect()
    }

    fn is_installed(self) -> bool {
        let Some(program) = self.program() else {
            return true;
        };
        which::which(program).is_ok()
            || self == Self::ZCode
                && zcode_desktop_candidates()
                    .into_iter()
                    .any(|exe| exe.is_file() && bundled_zcode_script(&exe).is_some())
    }

    fn launch(self) -> Result<Launch> {
        let program = self.program().context("请选择 AI 引擎")?;
        match self {
            Self::Local => bail!("请选择 AI 引擎"),
            Self::ZCode => resolve_zcode(self, program),
            Self::Codex | Self::OpenCode | Self::WorkBuddy => {
                let exe = which::which(program).context("找不到命令行工具")?;
                Ok(Launch::new(self, exe))
            }
        }
    }
}

struct Launch {
    engine: Engine,
    program: PathBuf,
    prefix: Vec<PathBuf>,
    electron_as_node: bool,
}

impl Launch {
    fn new(engine: Engine, program: PathBuf) -> Self {
        Self {
            engine,
            program,
            prefix: Vec::new(),
            electron_as_node: false,
        }
    }
}

fn resolve_zcode(engine: Engine, program: &str) -> Result<Launch> {
    if let Ok(path) = which::which(program) {
        if let Some(script) = bundled_zcode_script(&path) {
            return Ok(zcode_script_launch(engine, &script, &path));
        }
        return Ok(Launch::new(engine, path));
    }
    for executable in zcode_desktop_candidates() {
        if !executable.is_file() {
            continue;
        }
        if let Some(script) = bundled_zcode_script(&executable) {
            return Ok(zcode_script_launch(engine, &script, &executable));
        }
    }
    bail!("找不到命令行工具")
}

fn bundled_zcode_script(executable: &Path) -> Option<PathBuf> {
    let resolved = executable
        .canonicalize()
        .unwrap_or_else(|_| executable.to_path_buf());
    let parent = resolved.parent()?;
    // Linux/Windows installations keep the CLI next to the desktop executable;
    // macOS app bundles keep it under Contents/Resources.
    let bundled = parent.join("resources/glm/zcode.cjs");
    if bundled.is_file() {
        return Some(bundled);
    }
    let mac_bundle = parent.parent()?.join("Resources/glm/zcode.cjs");
    mac_bundle.is_file().then_some(mac_bundle)
}

fn zcode_script_launch(engine: Engine, script: &Path, desktop: &Path) -> Launch {
    // Prefer system Node; Electron can act as Node via ELECTRON_RUN_AS_NODE.
    zcode_script_launch_with(engine, script, desktop, which::which("node").ok())
}

fn zcode_script_launch_with(
    engine: Engine,
    script: &Path,
    desktop: &Path,
    node: Option<PathBuf>,
) -> Launch {
    let (program, electron_as_node) = match node {
        Some(node) => (node, false),
        None => (desktop.to_path_buf(), true),
    };
    Launch {
        engine,
        program,
        prefix: vec![script.to_path_buf()],
        electron_as_node,
    }
}

fn zcode_desktop_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    return vec![PathBuf::from("/opt/ZCode/zcode")];
    #[cfg(target_os = "macos")]
    {
        let mut candidates = vec![PathBuf::from(
            "/Applications/ZCode.app/Contents/MacOS/ZCode",
        )];
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join("Applications/ZCode.app/Contents/MacOS/ZCode"));
        }
        candidates
    }
    #[cfg(target_os = "windows")]
    {
        let mut candidates = Vec::new();
        if let Some(local) = dirs::data_local_dir() {
            candidates.push(local.join("Programs/ZCode/zcode.exe"));
            candidates.push(local.join("ZCode/zcode.exe"));
        }
        candidates
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    Vec::new()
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

const OPENCODE_DENIED_POLICIES: [&str; 5] = [
    "tool.use",
    "mcp.use",
    "plugin.use",
    "skill.use",
    "websearch.use",
];

// OpenCode loads the user's global config for providers and login state. The
// dedicated primary agent appends deny-all permissions after any user rules,
// while top-level permissions cover built-in/hidden agents. Inline policies
// block MCP servers, plugins, skills and search; the private server uses an
// in-memory database so analysis leaves no session state behind.
static OPENCODE_CONFIG: LazyLock<String> = LazyLock::new(|| {
    let deny_all = serde_json::json!([{"action": "*", "resource": "*", "effect": "deny"}]);
    let policies: Vec<_> = OPENCODE_DENIED_POLICIES
        .iter()
        .map(|action| {
            serde_json::json!({
                "action": *action,
                "resource": "*",
                "effect": "deny"
            })
        })
        .collect();
    serde_json::json!({
        "permissions": deny_all.clone(),
        "policies": policies,
        "agents": {
            "zpurge-analysis": {
                "description": "Analyze fixed metadata without using tools",
                "mode": "primary",
                "permissions": deny_all
            }
        }
    })
    .to_string()
});

// ZCode CLI has no wildcard tool-disable option. Keep this sorted list in sync
// with the built-in and session-control tool registry of the supported CLI.
const ZCODE_DISALLOWED_TOOLS: &str = concat!(
    "Agent,AgentOutput,AgentOutputTool,AmendWorkflow,ApplyPatch,",
    "AskUserQuestion,Bash,BashOutput,BashOutputTool,CreateSession,",
    "CreateWorkflow,CronCreate,CronDelete,CronList,CronPauseSelf,",
    "CronUpdate,DeferredToolCall,Edit,EnterPlanMode,EnterWorktree,",
    "EvalWorkflowSnippet,ExitPlanMode,ExitWorktree,FillWorkflowHole,ForkSession,",
    "GetWorkflowRun,Glob,GoalRead,Grep,InterruptSession,",
    "KillBash,KillShell,LSP,ListModels,ListProjects,",
    "ListSavedWorkflows,ListSessions,ListWorkflowRuns,LocalToolSearch,NotebookEdit,",
    "OffPeakCreate,OffPeakList,OpenSession,Read,ReadSession,",
    "ReadSessionContext,ReadTopicResource,RenameSession,ResolveWorkflowQuestion,RespondToCoordinator,",
    "ResumeWorkflowRun,SaveWorkflow,ScheduleWakeup,SearchPlugins,SendMessage,",
    "SendToSession,SetSessionArchived,SetSessionPinned,SetWorkflowAutoResume,Skill,",
    "SuggestPluginInstall,Task,TaskCreate,TaskGet,TaskList,",
    "TaskOutput,TaskStop,TaskUpdate,TodoRead,TodoWrite,",
    "ToolSearch,WaitForMcpServers,WaitSessions,WebFetch,WebSearch,",
    "Workflow,Write,escalate,js,js_add_node_module_dir,",
    "js_reset,mcp__node_repl__js,mcp__node_repl__js_add_node_module_dir,mcp__node_repl__js_reset,submit_result,",
    "web_search",
);

pub async fn analyze(engine: Engine, request: Request) -> Result<Vec<Suggestion>> {
    let launch = engine.launch()?;
    invoke(&launch, request).await
}

async fn invoke(launch: &Launch, mut request: Request) -> Result<Vec<Suggestion>> {
    let engine = launch.engine;
    let work = tempfile::tempdir()?;
    let mut cmd = Command::new(&launch.program);
    cmd.args(&launch.prefix);
    if launch.electron_as_node {
        cmd.env("ELECTRON_RUN_AS_NODE", "1");
    }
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
        Engine::OpenCode => cmd
            .env("OPENCODE_CONFIG_CONTENT", OPENCODE_CONFIG.as_str())
            .env("OPENCODE_DB", ":memory:")
            .args([
                "run",
                "--standalone",
                "--archived",
                "--agent",
                "zpurge-analysis",
            ]),
        Engine::ZCode => cmd.args([
            "--mode",
            "plan",
            "--workflow-mode",
            "disabled",
            "--toolsearch-mode",
            "off",
            "--agent-always-background",
            "off",
            "--disallowed-tools",
            ZCODE_DISALLOWED_TOOLS,
            "-p",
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
    fn fake_cli(engine: Engine, name: &str, script: &str) -> (tempfile::TempDir, Launch) {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join(name);
        fs::write(&cli, script).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        (dir, Launch::new(engine, cli))
    }

    #[cfg(unix)]
    fn run(launch: &Launch, id: usize) -> Result<Vec<Suggestion>> {
        smol::block_on(invoke(
            launch,
            Request {
                prompt: "metadata".into(),
                ids: HashSet::from([id]),
            },
        ))
    }

    #[cfg(unix)]
    #[test]
    fn cli_uses_read_only_mode_and_rejects_unrequested_items() {
        let (dir, launch) = fake_cli(
            Engine::Codex,
            "fake-cli",
            r#"#!/bin/sh
test "$1" = exec && test "$2" = --sandbox && test "$3" = read-only || exit 1
printf '%s' '[{"id":4,"advice":"check first"}]'
"#,
        );
        assert_eq!(run(&launch, 4).unwrap()[0].advice, "check first");
        assert!(run(&launch, 3).is_err());
        std::fs::write(
            dir.path().join("fake-cli"),
            r#"#!/bin/sh
printf '%70000s%s' '' '[{"id":4,"advice":"ok"}]'
"#,
        )
        .unwrap();
        assert!(run(&launch, 4).is_err());
    }

    #[test]
    fn engines_include_opencode_and_zcode() {
        assert_eq!(
            Engine::ALL,
            [
                Engine::Local,
                Engine::Codex,
                Engine::OpenCode,
                Engine::ZCode,
                Engine::WorkBuddy
            ]
        );
        assert_eq!(Engine::OpenCode.name(), "OpenCode");
        assert_eq!(Engine::OpenCode.program(), Some("opencode"));
        assert_eq!(Engine::ZCode.name(), "ZCode");
        assert_eq!(Engine::ZCode.program(), Some("zcode"));
        assert_eq!(Engine::Local.program(), None);
    }

    #[test]
    fn opencode_config_denies_all_permissions_and_policies() {
        let config: serde_json::Value = serde_json::from_str(OPENCODE_CONFIG.as_str()).unwrap();
        let deny = serde_json::json!([{"action": "*", "resource": "*", "effect": "deny"}]);
        assert_eq!(config["permissions"], deny);
        let policies = config["policies"].as_array().unwrap();
        assert_eq!(policies.len(), OPENCODE_DENIED_POLICIES.len());
        for (rule, action) in policies.iter().zip(OPENCODE_DENIED_POLICIES) {
            assert_eq!(
                rule,
                &serde_json::json!({"action": action, "resource": "*", "effect": "deny"})
            );
        }
        let agent = &config["agents"]["zpurge-analysis"];
        assert_eq!(agent["mode"], "primary");
        assert_eq!(agent["permissions"], deny);
    }

    #[test]
    fn zcode_denylist_is_sorted_and_covers_session_tools() {
        let tools: Vec<_> = ZCODE_DISALLOWED_TOOLS.split(',').collect();
        assert!(
            tools
                .iter()
                .all(|tool| !tool.is_empty() && !tool.chars().any(char::is_whitespace))
        );
        assert!(tools.windows(2).all(|pair| pair[0] < pair[1]));
        for tool in [
            "ListSessions",
            "ReadSession",
            "CreateSession",
            "ForkSession",
            "SendToSession",
            "WaitSessions",
            "InterruptSession",
            "RenameSession",
            "ListProjects",
            "OpenSession",
            "SetSessionArchived",
            "SetSessionPinned",
            "Read",
            "Write",
            "Edit",
            "Bash",
            "Glob",
            "Grep",
            "WebFetch",
            "WebSearch",
            "Agent",
            "Task",
            "Skill",
            "CreateWorkflow",
            "AmendWorkflow",
            "FillWorkflowHole",
            "Workflow",
            "CronCreate",
            "OffPeakList",
            "SearchPlugins",
            "SuggestPluginInstall",
            "ReadTopicResource",
            "ListModels",
            "EvalWorkflowSnippet",
            "escalate",
            "submit_result",
        ] {
            assert!(
                tools.binary_search(&tool).is_ok(),
                "ZCode denylist is missing {tool}"
            );
        }
    }

    #[test]
    fn zcode_desktop_app_resolves_to_its_bundled_cli() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ZCodeApp");
        let app = root.join("zcode");
        let script = root.join("resources/glm/zcode.cjs");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "// fake bundled cli").unwrap();
        std::fs::write(&app, "// fake desktop binary").unwrap();
        assert_eq!(bundled_zcode_script(&app), Some(script.clone()));

        let node = root.join("node");
        let launch = zcode_script_launch_with(Engine::ZCode, &script, &app, Some(node.clone()));
        assert_eq!(launch.program, node);
        assert!(!launch.electron_as_node);
        assert_eq!(launch.prefix.as_slice(), std::slice::from_ref(&script));

        let launch = zcode_script_launch_with(Engine::ZCode, &script, &app, None);
        assert_eq!(launch.program, app);
        assert!(launch.electron_as_node);
        assert_eq!(launch.prefix, [script]);

        let mac_app = dir.path().join("ZCode.app/Contents/MacOS/ZCode");
        let mac_script = dir
            .path()
            .join("ZCode.app/Contents/Resources/glm/zcode.cjs");
        std::fs::create_dir_all(mac_app.parent().unwrap()).unwrap();
        std::fs::create_dir_all(mac_script.parent().unwrap()).unwrap();
        std::fs::write(&mac_app, "// fake mac desktop binary").unwrap();
        std::fs::write(&mac_script, "// fake mac bundled cli").unwrap();
        assert_eq!(bundled_zcode_script(&mac_app), Some(mac_script));
    }

    #[cfg(unix)]
    #[test]
    fn opencode_runs_in_memory_with_all_tools_denied() {
        let (_dir, launch) = fake_cli(
            Engine::OpenCode,
            "fake-opencode",
            r#"#!/bin/sh
test "$1" = run && test "$2" = --standalone && test "$3" = --archived || exit 1
test "$4" = --agent && test "$5" = zpurge-analysis || exit 1
test "$6" = metadata || exit 1
test "$OPENCODE_DB" = ":memory:" || exit 1
case "$OPENCODE_CONFIG_CONTENT" in *mcp.use*) ;; *) exit 1 ;; esac
case "$OPENCODE_CONFIG_CONTENT" in *zpurge-analysis*) ;; *) exit 1 ;; esac
printf '%s' '[{"id":4,"advice":"check first"}]'
"#,
        );
        assert_eq!(run(&launch, 4).unwrap()[0].advice, "check first");
    }

    #[cfg(unix)]
    #[test]
    fn zcode_uses_plan_mode_and_disallows_builtin_tools() {
        let script = format!(
            r#"#!/bin/sh
test "$1" = --mode && test "$2" = plan || exit 1
test "$3" = --workflow-mode && test "$4" = disabled || exit 1
test "$5" = --toolsearch-mode && test "$6" = off || exit 1
test "$7" = --agent-always-background && test "$8" = off || exit 1
test "$9" = --disallowed-tools || exit 1
test "${{10}}" = "{ZCODE_DISALLOWED_TOOLS}" || exit 1
test "${{11}}" = -p && test "${{12}}" = metadata || exit 1
printf '%s' '[{{"id":4,"advice":"check first"}}]'
"#
        );
        let (_dir, launch) = fake_cli(Engine::ZCode, "fake-zcode", &script);
        assert_eq!(run(&launch, 4).unwrap()[0].advice, "check first");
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
