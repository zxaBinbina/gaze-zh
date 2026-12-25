// SPDX-FileCopyrightText: 2026 Gundu Labs
// SPDX-License-Identifier: GPL-3.0-or-later

mod configure;
mod doctor;
mod faces;
mod i18n;
mod keyring;
mod output;
mod polkit;
mod selinux;
mod setup;
mod tui;
mod uninstall;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use clap_complete::CompleteEnv;
use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};
use configure::{config_show_text, run_config_wizard};
use console::{Term, style};
use faces::{
    handle_clear_user, handle_duress, handle_list_faces, handle_remove_face, handle_rename_face,
};
use futures::StreamExt;
use gaze_core::config::Config;
use gaze_core::dbus::{
    CaptureStatus, EnrollPrompt, GazeProxy, VerifyResult, apply_config_to_daemon,
    apply_config_with_keyring_to_daemon, connect_gaze, daemon_unavailable_hint, dbus_error_message,
    dbus_is_access_denied, dbus_is_not_activatable, load_config_with_keyring_from_daemon,
};
use output::PlainOutput;
use std::{future::Future, time::Duration};
use tui::{AuthScreen, BusyScreen, EnrollScreen, Tone, TuiAction, TuiTerminal};
use uninstall::{handle_uninstall, which};

fn is_root() -> bool {
    (unsafe { libc::geteuid() }) == 0
}

fn resolve_current_user(sudo_user: Option<String>, user: Option<String>) -> String {
    [sudo_user, user]
        .into_iter()
        .flatten()
        .find(|value| !value.is_empty())
        .unwrap_or_else(|| "root".into())
}

fn get_current_user() -> String {
    let sudo_user = is_root().then(|| std::env::var("SUDO_USER").ok()).flatten();
    resolve_current_user(sudo_user, std::env::var("USER").ok())
}

fn user_flag(user: &str) -> String {
    if user == get_current_user() {
        String::new()
    } else {
        format!("--user {user} ")
    }
}

fn face_completer(current: &std::ffi::OsStr) -> Vec<CompletionCandidate> {
    let Some(current) = current.to_str() else {
        return Vec::new();
    };
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        return Vec::new();
    };
    rt.block_on(async {
        let Ok(proxy) = connect_gaze().await else {
            return Vec::new();
        };
        let Ok(faces) = proxy.list_faces(&get_current_user()).await else {
            return Vec::new();
        };
        faces
            .into_iter()
            .filter(|(face, ..)| face.starts_with(current))
            .map(|(face, ..)| CompletionCandidate::new(face))
            .collect()
    })
}

fn command_requires_root(command: &Commands) -> Option<&'static str> {
    match command {
        Commands::RemoveFace { .. } => Some("remove-face"),
        Commands::RenameFace { .. } => Some("rename-face"),
        Commands::ClearUser { .. } => Some("clear-user"),
        Commands::Keyring { .. } => Some("keyring"),
        Commands::Setup
        | Commands::AddFace { .. }
        | Commands::RefineFace { .. }
        | Commands::Config { .. }
        | Commands::Test { .. }
        | Commands::ListFaces { .. }
        | Commands::Duress { .. }
        | Commands::Doctor { .. }
        | Commands::Uninstall { .. } => None,
    }
}

// Root skips polkit, and polkit is what refuses a face match for these, so sudo must not front them.
fn command_needs_password_authorization(command: &Commands) -> bool {
    match command {
        Commands::Setup | Commands::AddFace { .. } | Commands::RefineFace { .. } => true,
        Commands::Config { show, action } => match action {
            Some(ConfigAction::Get { .. }) => false,
            Some(ConfigAction::Set { .. }) => true,
            None => !show,
        },
        _ => false,
    }
}

fn command_needs_terminal(command: &Commands) -> Option<&'static str> {
    match command {
        Commands::Setup => Some("setup"),
        Commands::AddFace { .. } => Some("add-face"),
        Commands::RefineFace { .. } => Some("refine-face"),
        _ => None,
    }
}

fn command_target_user(command: &Commands) -> Option<&str> {
    match command {
        Commands::Test { user, .. }
        | Commands::ListFaces { user, .. }
        | Commands::Duress { user, .. }
        | Commands::Doctor { user, .. } => user.as_deref(),
        _ => None,
    }
}

fn command_named_user(command: &Commands) -> Option<&str> {
    match command {
        Commands::Test { user, .. }
        | Commands::AddFace { user, .. }
        | Commands::RefineFace { user, .. }
        | Commands::ListFaces { user, .. }
        | Commands::RemoveFace { user, .. }
        | Commands::RenameFace { user, .. }
        | Commands::Duress { user, .. } => user.as_deref(),
        _ => None,
    }
}

fn command_may_be_challenged(command: &Commands) -> bool {
    command_may_be_challenged_as(command, is_root(), &get_current_user())
}

fn command_may_be_challenged_as(command: &Commands, root: bool, current_user: &str) -> bool {
    !root
        && (matches!(command, Commands::Duress { clear: true, .. })
            || command_needs_password_authorization(command)
            || matches!(command_target_user(command), Some(user) if user != current_user))
}

const ESCALATION_MARKER: &str = "GAZE_ESCALATED";
const ESCALATION_PRESERVED_ENV: [&str; 1] = ["XDG_RUNTIME_DIR"];

fn escalation_error(name: &str, already_escalated: bool, sudo_found: bool) -> Option<String> {
    if already_escalated {
        return Some(format!("gaze {name} 重新启动后仍未获得 root 权限"));
    }
    if !sudo_found {
        return Some(format!("gaze {name} 需要 root 权限，但未找到 sudo"));
    }
    None
}

fn reexec_as_root(name: &str) -> anyhow::Result<()> {
    if let Some(error) = escalation_error(
        name,
        std::env::var_os(ESCALATION_MARKER).is_some(),
        which("sudo"),
    ) {
        anyhow::bail!(error);
    }

    let mut cmd = std::process::Command::new("sudo");
    cmd.arg("--")
        .arg("env")
        .arg(format!("{ESCALATION_MARKER}=1"));
    for key in ESCALATION_PRESERVED_ENV {
        if let Some(value) = std::env::var_os(key) {
            let mut pair = std::ffi::OsString::from(key);
            pair.push("=");
            pair.push(value);
            cmd.arg(pair);
        }
    }
    cmd.arg(std::env::current_exe()?)
        .args(std::env::args_os().skip(1));

    let status = cmd.status()?;
    exit(status.code().unwrap_or(1));
}

fn capture_tone(status: CaptureStatus) -> Tone {
    match status {
        CaptureStatus::Ready | CaptureStatus::Usable => Tone::Good,
        CaptureStatus::Unused | CaptureStatus::NoFace => Tone::Error,
        CaptureStatus::TooDark
        | CaptureStatus::Clipped
        | CaptureStatus::NotCentered
        | CaptureStatus::TooFar
        | CaptureStatus::TooClose => Tone::Warn,
    }
}

fn capture_result_label(status: CaptureStatus) -> &'static str {
    match status {
        CaptureStatus::Unused => "未使用",
        CaptureStatus::NoFace => "未检测到人脸",
        CaptureStatus::TooDark => "光线过暗",
        CaptureStatus::Clipped => "人脸不完整",
        CaptureStatus::NotCentered => "人脸未居中",
        CaptureStatus::TooFar => "距离过远",
        CaptureStatus::TooClose => "距离过近",
        CaptureStatus::Ready | CaptureStatus::Usable => "已检测到人脸",
    }
}

async fn describe_dbus_error(proxy: &GazeProxy<'_>, context: &str, err: &zbus::Error) -> String {
    if dbus_is_not_activatable(err) {
        let (problem, fix) = daemon_unavailable_hint(proxy.inner().connection()).await;
        format!("{context}: {problem}\n  {fix}")
    } else if dbus_is_access_denied(err) {
        format!(
            "{context}: {}\n  请使用 sudo 执行，或在已登录的桌面会话中打开终端运行。",
            dbus_error_message(err)
        )
    } else {
        format!("{context}: {}", dbus_error_message(err))
    }
}

fn user_exists(name: &str) -> bool {
    matches!(nix::unistd::User::from_name(name), Ok(Some(_)))
}

fn print_error(message: &str) {
    let _ = Term::stderr().write_line(&format!("{} {message}", style("✗").red().bold()));
}

fn exit_with_error(message: &str) -> ! {
    print_error(message);
    exit(1);
}

// `process::exit` runs no destructors, so the agent has to be stopped by hand.
fn exit(code: i32) -> ! {
    polkit::stop_agent();
    std::process::exit(code);
}

fn interactive_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdout().is_terminal() && std::io::stdin().is_terminal()
}

// A write already sent to the daemon still happens, so only reads may be abandoned.
async fn run_busy<F, T>(
    title: &str,
    message: String,
    tone: Tone,
    cancellable: bool,
    future: F,
) -> anyhow::Result<T>
where
    F: Future<Output = T>,
{
    if !interactive_terminal() {
        return Ok(future.await);
    }

    let mut terminal = TuiTerminal::new()?;
    let mut tick = 0_u64;
    tokio::pin!(future);

    loop {
        terminal.draw_busy(&BusyScreen {
            title,
            message: &message,
            tone,
            cancellable,
            tick,
        })?;
        if let Some(TuiAction::Cancel | TuiAction::Interrupt) = tui::poll_action()?
            && cancellable
        {
            drop(terminal);
            anyhow::bail!("已取消");
        }

        tokio::select! {
            result = &mut future => {
                drop(terminal);
                return Ok(result);
            }
            _ = tokio::time::sleep(Duration::from_millis(80)) => {
                tick = tick.wrapping_add(1);
            }
        }
    }
}

#[derive(Parser)]
#[command(name = "gaze", version, about = "Gaze 命令行工具")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 检查摄像头、录入人脸、测试识别并检查桌面集成
    Setup,
    /// 测试人脸验证，不授予权限，也不测试 PAM
    #[command(
        visible_alias = "auth",
        long_about = "通过守护进程测试人脸验证，包括摄像头采集与识别。此命令不授予权限，也不测试 PAM 集成。已配置的胁迫检测可能触发持续锁定。"
    )]
    Test {
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
        #[arg(
            short,
            long,
            conflicts_with = "silent",
            help = "显示识别指标与诊断详情"
        )]
        verbose: bool,
        #[arg(short, long, help = "隐藏终端界面和所有输出；通过退出码报告结果")]
        silent: bool,
    },
    /// 按引导从多个角度录入人脸
    AddFace {
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
        #[arg(help = "要录入的人脸名称")]
        face: String,
        #[arg(
            long,
            default_value_t = 0,
            help = "使用指定摄像头组合采集：0 表示 [cameras]，1 表示第一个 [[cameras.fallback]]"
        )]
        camera: u32,
    },
    /// 补充采集，优化已录入人脸的识别效果
    RefineFace {
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
        #[arg(help = "要优化的人脸名称", add = ArgValueCompleter::new(face_completer))]
        face: String,
        #[arg(
            long,
            default_value_t = 0,
            help = "使用指定摄像头组合采集：0 表示 [cameras]，1 表示第一个 [[cameras.fallback]]"
        )]
        camera: u32,
    },
    /// 列出用户已录入的人脸
    ListFaces {
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
        #[arg(long, help = "以 JSON 格式输出人脸列表")]
        json: bool,
    },
    /// 删除已录入的人脸
    RemoveFace {
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
        #[arg(help = "要删除的人脸名称", add = ArgValueCompleter::new(face_completer))]
        face: String,
    },
    /// 重命名已录入的人脸
    RenameFace {
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
        #[arg(help = "当前人脸名称", add = ArgValueCompleter::new(face_completer))]
        from: String,
        #[arg(help = "新人脸名称")]
        to: String,
    },
    /// 删除用户的所有 Gaze 数据
    ClearUser {
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
        #[arg(short = 'y', long, help = "跳过确认提示")]
        yes: bool,
    },
    /// 查看或解除胁迫信号触发的人脸认证锁定
    Duress {
        #[arg(long, help = "解除胁迫锁定，重新启用人脸认证")]
        clear: bool,
        #[arg(short, long, help = "指定用户（默认为当前用户）")]
        user: Option<String>,
    },
    /// 交互配置 Gaze，或读取、修改单项设置
    #[command(args_conflicts_with_subcommands = true)]
    Config {
        #[arg(long, help = "以 TOML 格式输出所有设置后退出")]
        show: bool,
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
    /// 录入或替换 TPM 保护的 GNOME 密钥环或 KWallet 凭据（需 root）
    Keyring {
        /// 使用 KDE KWallet 凭据
        #[arg(long)]
        kwallet: bool,
        /// 删除已保存的凭据
        #[arg(long)]
        forget: bool,
        #[arg(short, long, help = "操作指定用户，而非当前用户")]
        user: Option<String>,
    },
    /// 检查 Gaze 的安装、配置和运行问题
    Doctor {
        #[arg(short, long, help = "同时显示通过、已禁用及存在问题的检查")]
        verbose: bool,
        #[arg(short, long, help = "检查指定用户的人脸录入情况")]
        user: Option<String>,
        #[arg(short, long, help = "测试检测器、识别器和活体模型的推理速度")]
        benchmark: bool,
        #[arg(long, conflicts_with = "report", help = "以 JSON 格式输出结果")]
        json: bool,
        #[arg(long, help = "生成已隐去身份信息的故障报告文件，用于提交问题")]
        report: bool,
    },
    /// 卸载 Gaze 软件包、PAM 集成、配置、模型和用户数据
    Uninstall {
        #[arg(short = 'y', long, help = "跳过确认提示")]
        yes: bool,
        #[arg(long, help = "保留 /var/lib/gaze（已录入的人脸数据）")]
        keep_data: bool,
        #[arg(long, help = "显示计划执行的命令，不实际执行")]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// 读取单项设置，例如 `security.level`
    Get { key: String },
    /// 修改单项设置，例如 `liveness.enabled true`
    Set {
        key: String,
        #[arg(allow_negative_numbers = true)]
        value: String,
    },
}

async fn handle_enroll(
    proxy: &GazeProxy<'_>,
    user: &str,
    face: &str,
    camera_system: u32,
    is_refine: bool,
    next_steps: bool,
) -> anyhow::Result<()> {
    let term = PlainOutput::stdout();

    // The password prompt must finish before the capture screen takes over the terminal.
    if let Err(err) = proxy.authorize_enrollment().await {
        exit_with_error(&describe_dbus_error(proxy, "人脸录入未获授权", &err).await);
    }
    if let Err(err) = proxy.claim(user).await {
        exit_with_error(&describe_dbus_error(proxy, "获取设备失败", &err).await);
    }

    let mut enroll_stream = proxy.receive_enroll_status().await?;
    let mut capture_stream = proxy.receive_face_status().await?;
    let mut terminal = match TuiTerminal::new() {
        Ok(terminal) => terminal,
        Err(err) => {
            let _ = proxy.release().await;
            return Err(err);
        }
    };
    let started = if camera_system == 0 {
        proxy.enroll_start(face).await
    } else {
        proxy.enroll_start_on(face, camera_system).await
    };
    if let Err(err) = started {
        drop(terminal);
        let _ = proxy.release().await;
        exit_with_error(&describe_dbus_error(proxy, "开始录入失败", &err).await);
    }

    let mut current_enroll_msg = "正在等待采集提示".to_string();
    let mut current_capture_msg = "正在等待人脸…".to_string();
    let mut current_capture_tone = Tone::Info;
    let mut current_progress = 0_u32;
    let mut current_max = 0_u32;
    let mut current_time_remaining = None;
    let mut confirm_cancel = false;
    let mut tick = 0_u64;

    let mut is_cancelled = false;
    let mut is_completed = false;
    let mut is_failed = false;
    let mut timed_out = false;
    let deadline = tokio::time::Instant::now() + gaze_core::dbus::ENROLLMENT_CLIENT_DEADLINE;
    let bus = zbus::fdo::DBusProxy::new(proxy.inner().connection())
        .await
        .ok();
    let mut owner_check = tokio::time::interval(Duration::from_secs(1));
    loop {
        terminal.draw_enroll(&EnrollScreen {
            user,
            face,
            is_refine,
            prompt: &current_enroll_msg,
            capture: &current_capture_msg,
            capture_tone: current_capture_tone,
            progress: current_progress,
            max: current_max,
            time_remaining: current_time_remaining,
            confirm_cancel,
            tick,
        })?;

        if tui::apply_cancel_action(&mut confirm_cancel, tui::poll_action()?)
            == tui::ConfirmStep::CancelConfirmed
        {
            is_cancelled = true;
            break;
        }

        tokio::select! {
            signal = enroll_stream.next() => match signal {
                Some(signal) => {
                    if let Ok(args) = signal.args() {
                        let raw_msg = *args.msg();
                        let time_remaining = *args.time_remaining();
                        let is_done = *args.is_done();
                        current_progress = *args.progress();
                        current_max = *args.max();
                        current_enroll_msg = raw_msg.to_string();
                        current_time_remaining = (time_remaining > 0.0).then_some(time_remaining);

                        if matches!(raw_msg, EnrollPrompt::DbFailed | EnrollPrompt::CameraFailed | EnrollPrompt::Cancelled) {
                            is_failed = true;
                            break;
                        }

                        if is_done && raw_msg == EnrollPrompt::Completed {
                            is_completed = true;
                            break;
                        }

                        if is_done {
                            is_failed = true;
                            break;
                        }
                    }
                }
                None => {
                    is_failed = true;
                    break;
                }
            },
            signal = capture_stream.next() => {
                if let Some(signal) = signal
                    && let Ok(args) = signal.args()
                {
                    let status = *args.status();
                    current_capture_msg = status.to_string();
                    current_capture_tone = capture_tone(status);
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                current_enroll_msg = "录入超时".to_string();
                timed_out = true;
                is_failed = true;
                break;
            }
            _ = owner_check.tick() => {
                if let Some(bus) = &bus
                    && !bus
                        .name_has_owner(proxy.inner().destination().clone())
                        .await
                        .unwrap_or(false)
                {
                    current_enroll_msg = "与 Gaze 后台服务的连接已断开".to_string();
                    is_failed = true;
                    break;
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(80)) => {
                tick = tick.wrapping_add(1);
            }
        }
    }

    drop(terminal);

    if is_cancelled || timed_out {
        let _ = proxy.enroll_stop().await;
    }
    let _ = proxy.release().await;
    if is_cancelled {
        Term::stderr().write_line(&format!("\n{} 已取消录入", style("✗").red().bold()))?;
        exit(130);
    }
    if is_completed {
        term.write_line(&format!(
            "  {} 已保存 {}/{} 的采集数据！\n",
            style("✓").green().bold(),
            style(user).green(),
            style(face).green()
        ))?;
        if next_steps {
            term.write_line("下一步：运行 gaze test，再运行 gaze doctor 检查桌面集成。")?;
        }
    } else if is_failed {
        Term::stderr().write_line(&format!(
            "{} 录入失败：{}",
            style("✗").red().bold(),
            current_enroll_msg
        ))?;
        exit(1);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TestOutcome {
    Recognized,
    Failed,
    Cancelled,
}

impl TestOutcome {
    fn exit_code(self) -> i32 {
        match self {
            Self::Recognized => 0,
            Self::Failed => 1,
            Self::Cancelled => 130,
        }
    }
}

async fn handle_test(
    proxy: &GazeProxy<'_>,
    user: &str,
    silent: bool,
    verbose: bool,
    next_steps: bool,
) -> anyhow::Result<TestOutcome> {
    let term = PlainOutput::stdout();

    let has_faces = match proxy.list_faces(user).await {
        Ok(faces) => !faces.is_empty(),
        Err(ref e) if gaze_core::dbus::dbus_is_file_not_found(e) => false,
        Err(e) => {
            anyhow::bail!(describe_dbus_error(proxy, "读取已录入人脸失败", &e).await)
        }
    };
    if !has_faces {
        if !silent {
            term.write_line(&format!(
                "{} {} 尚未录入人脸。运行 {} 即可录入。",
                style("i").cyan().bold(),
                style(user).bold(),
                style(format!("gaze add-face {}default", user_flag(user))).bold()
            ))?;
        }
        return Ok(TestOutcome::Failed);
    }

    let start = std::time::Instant::now();

    if let Err(err) = proxy.claim(user).await {
        anyhow::bail!(describe_dbus_error(proxy, "获取设备失败", &err).await);
    }

    let mut status_stream = proxy.receive_verify_status().await?;
    let mut capture_stream = proxy.receive_face_status().await?;
    let mut diagnostic_stream = proxy.receive_verify_diagnostic().await?;
    let mut terminal = if !silent && interactive_terminal() {
        match TuiTerminal::new() {
            Ok(terminal) => Some(terminal),
            Err(err) => {
                let _ = proxy.release().await;
                return Err(err);
            }
        }
    } else {
        None
    };

    if let Err(e) = proxy.verify_start("any").await {
        drop(terminal);
        let _ = proxy.release().await;
        anyhow::bail!(describe_dbus_error(proxy, "无法开始人脸扫描", &e).await);
    }

    let mut status_msg = format!("正在扫描 {user} 的人脸…");
    let mut status_tone = Tone::Info;
    let mut tick = 0_u64;
    let mut cancelled = false;
    let mut timed_out = false;
    let mut verify_result = None;
    let mut diagnostics = Vec::new();
    let cameras = Config::load().unwrap_or_default().cameras;
    let deadline = tokio::time::Instant::now() + gaze_core::dbus::verify_client_timeout(&cameras);

    loop {
        if let Some(ref mut terminal) = terminal {
            terminal.draw_auth(&AuthScreen {
                user,
                status: &status_msg,
                status_tone,
                elapsed: start.elapsed(),
                tick,
            })?;

            if let Some(TuiAction::Cancel | TuiAction::Interrupt) = tui::poll_action()? {
                cancelled = true;
                break;
            }
        }

        tokio::select! {
            signal = status_stream.next() => {
                let Some(signal) = signal else { break };
                if let Ok(args) = signal.args() {
                    verify_result = Some((*args.result(), args.faces().clone(), *args.rgb_status(), *args.ir_status()));
                    break;
                }
            }
            signal = capture_stream.next() => {
                let Some(signal) = signal else { break };
                if let Ok(args) = signal.args() {
                    let status = *args.status();
                    status_tone = capture_tone(status);
                    status_msg = match status {
                        CaptureStatus::Ready | CaptureStatus::Usable => format!("正在扫描 {user} 的人脸…"),
                        _ => status.to_string(),
                    };
                }
            }
        // Collect diagnostics for the detailed result.
            signal = diagnostic_stream.next() => {
                let Some(signal) = signal else { break };
                if let Ok(args) = signal.args() {
                    diagnostics.push(args.message().to_string());
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                timed_out = true;
                break;
            }
            _ = tokio::time::sleep(Duration::from_millis(80)) => {
                tick = tick.wrapping_add(1);
            }
        }
    }

    drop(terminal);

    // A diagnostic sent just before the verdict may still be in flight. Since the streams are
    // separate, this one can explain the result even if it arrives after the verdict.
    while let Ok(Some(signal)) =
        tokio::time::timeout(Duration::from_millis(20), diagnostic_stream.next()).await
    {
        if let Ok(args) = signal.args() {
            diagnostics.push(args.message().to_string());
        }
    }

    if cancelled {
        let _ = proxy.verify_stop().await;
        let _ = proxy.release().await;
        return Ok(TestOutcome::Cancelled);
    }

    if timed_out {
        let _ = proxy.verify_stop().await;
        let _ = proxy.release().await;
        if !silent {
            Term::stderr().write_line(&format!(
                "{} 等待后台服务结果超时（{}毫秒）",
                style("✗").red().bold(),
                start.elapsed().as_millis()
            ))?;
        }
        return Ok(TestOutcome::Failed);
    }

    if !silent && verbose {
        for message in &diagnostics {
            term.write_line(message)?;
        }
        if !diagnostics.is_empty() {
            term.write_line("")?;
        }
    }

    let mut authenticated = false;
    if let Some((result, faces, rgb_status, ir_status)) = verify_result {
        if !silent && verbose && !faces.is_empty() {
            term.write_line(&format!(
                "\n{} {} {} {} {} {} {}",
                style(i18n::cell("人脸", 20, true)).bold(),
                style(i18n::cell("RGB 相似度", 10, false)).bold(),
                style(i18n::cell("RGB %", 8, false)).bold(),
                style(i18n::cell("RGB 通过", 8, false)).bold(),
                style(i18n::cell("IR 相似度", 10, false)).bold(),
                style(i18n::cell("IR %", 8, false)).bold(),
                style(i18n::cell("IR 通过", 8, false)).bold()
            ))?;
            term.write_line(&style("-".repeat(78)).dim().to_string())?;
            for (name, rgb_sim, rgb_pct, rgb_passed, ir_sim, ir_pct, ir_passed) in &faces {
                let rgb_check = if *rgb_passed {
                    style("✓").green()
                } else if rgb_status == CaptureStatus::Unused {
                    style("无").dim()
                } else {
                    style("✗").red()
                };
                let ir_check = if *ir_passed {
                    style("✓").green()
                } else if ir_status == CaptureStatus::Unused {
                    style("无").dim()
                } else {
                    style("✗").red()
                };
                term.write_line(&format!(
                    "{} {} {} {} {} {} {}",
                    style(i18n::cell(name, 20, true)).cyan(),
                    i18n::cell(
                        &if rgb_status == CaptureStatus::Unused {
                            "无".into()
                        } else {
                            format!("{rgb_sim:.4}")
                        },
                        10,
                        false
                    ),
                    i18n::cell(
                        &if rgb_status == CaptureStatus::Unused {
                            "无".into()
                        } else {
                            format!("{rgb_pct:.1}%")
                        },
                        8,
                        false
                    ),
                    i18n::cell(&rgb_check.to_string(), 8, false),
                    i18n::cell(
                        &if ir_status == CaptureStatus::Unused {
                            "无".into()
                        } else {
                            format!("{ir_sim:.4}")
                        },
                        10,
                        false
                    ),
                    i18n::cell(
                        &if ir_status == CaptureStatus::Unused {
                            "无".into()
                        } else {
                            format!("{ir_pct:.1}%")
                        },
                        8,
                        false
                    ),
                    i18n::cell(&ir_check.to_string(), 8, false)
                ))?;
            }
            term.write_line("")?;
        }
        if !silent && verbose {
            term.write_line(&format!(
                "{} RGB: {} | IR: {}",
                style("状态：").bold(),
                style(capture_result_label(rgb_status)).cyan(),
                style(capture_result_label(ir_status)).cyan()
            ))?;
            term.write_line("")?;
        }

        if result == VerifyResult::VerifyMatch {
            authenticated = true;
            if !silent {
                let matched = faces
                    .iter()
                    .find(|(_, _, _, rgb_p, _, _, ir_p)| *rgb_p || *ir_p)
                    .map(|(n, ..)| n.clone());
                if let Some(face) = matched {
                    term.write_line(&format!(
                        "{} 人脸已识别：{}（{} 毫秒）",
                        style("✓").green().bold(),
                        style(&face).green().bold(),
                        start.elapsed().as_millis()
                    ))?;
                } else {
                    term.write_line(&format!(
                        "{} 人脸验证通过：{}（{}毫秒）",
                        style("✓").green().bold(),
                        style(user).green().bold(),
                        start.elapsed().as_millis()
                    ))?;
                }
            }
        }
    }

    if authenticated && !silent && !verbose && next_steps {
        term.write_line(
            "识别已通过。运行 gaze doctor 检查锁屏和登录集成；使用 --verbose 查看指标。",
        )?;
    }
    if !authenticated && !silent {
        if !verbose {
            if let Some(message) = diagnostics.last() {
                eprintln!("{message}");
            }
            eprintln!(
                "请将人脸移到画面中央并保持光线充足后重试。用 gaze test --verbose 查看详情，或用 gaze doctor 排查设置问题。"
            );
        }
        let err_term = Term::stderr();
        err_term.write_line(&format!(
            "{} 人脸验证失败（{}毫秒）",
            style("✗").red().bold(),
            start.elapsed().as_millis()
        ))?;
    }

    let _ = proxy.release().await;
    Ok(if authenticated {
        TestOutcome::Recognized
    } else {
        TestOutcome::Failed
    })
}

fn main() {
    CompleteEnv::with_factory(|| i18n::command(Cli::command())).complete();

    if std::env::var_os("LIBCAMERA_LOG_LEVELS").is_none() {
        unsafe { std::env::set_var("LIBCAMERA_LOG_LEVELS", "*:FATAL") };
    }

    let result = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(anyhow::Error::from)
        .and_then(|runtime| runtime.block_on(run()));
    if let Err(err) = result {
        exit_with_error(&format!("{err:#}"));
    }
}

async fn run() -> anyhow::Result<()> {
    let matches = i18n::command(Cli::command())
        .try_get_matches()
        .unwrap_or_else(i18n::exit);
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(i18n::exit);

    if let Some(name) = command_needs_terminal(&cli.command)
        && !interactive_terminal()
    {
        exit_with_error(&format!(
            "gaze {name} 需要交互终端，请在终端窗口或带 TTY 的 SSH 会话中运行"
        ));
    }

    if let Some(name) = command_requires_root(&cli.command)
        && !is_root()
    {
        reexec_as_root(name)?;
    }

    let silent_auth = matches!(cli.command, Commands::Test { silent: true, .. });

    if let Some(name) = command_named_user(&cli.command)
        && !user_exists(name)
    {
        if silent_auth {
            exit(1);
        }
        exit_with_error(&format!("用户“{name}”不存在，请检查用户名。"));
    }

    let _polkit_agent =
        (command_may_be_challenged(&cli.command) && !silent_auth).then(polkit::PolkitAgent::spawn);

    match &cli.command {
        Commands::Keyring {
            forget,
            user,
            kwallet,
        } => {
            let backend = if *kwallet {
                gaze_security::keyring::Backend::KWallet
            } else {
                gaze_security::keyring::Backend::Gnome
            };
            let username = user.clone().unwrap_or_else(get_current_user);
            if *forget {
                gaze_security::keyring::forget_for(backend, &username)?;
                PlainOutput::stdout().write_line(&format!(
                    "已删除 {username} 保存的 {} 凭据。",
                    backend.name()
                ))?;
            } else {
                keyring::enroll(&username, &Config::load()?, backend)?;
            }
            return Ok(());
        }
        Commands::Uninstall {
            yes,
            keep_data,
            dry_run,
        } => {
            let result = handle_uninstall(*yes, *keep_data, *dry_run);
            if *dry_run && result.as_ref().is_err_and(output::is_closed_pipe) {
                return Ok(());
            }
            return result;
        }
        Commands::Doctor {
            verbose,
            user,
            benchmark,
            json,
            report,
        } => {
            if let Some(name) = user
                && !user_exists(name)
            {
                exit_with_error(&format!("未知用户“{name}”"));
            }
            let username = user.clone().unwrap_or_else(get_current_user);
            let output = if *json {
                doctor::Output::Json
            } else if *report {
                doctor::Output::Report
            } else if *verbose || *benchmark {
                doctor::Output::Full
            } else {
                doctor::Output::Human
            };
            let healthy = doctor::run(&username, *benchmark, output).await?;
            if !healthy {
                exit(1);
            }
            return Ok(());
        }
        _ => {}
    }

    let proxy = match connect_gaze().await {
        Ok(proxy) => proxy,
        Err(_) if silent_auth => exit(1),
        Err(e) => {
            let daemon_missing =
                dbus_is_not_activatable(&e) || e.to_string().contains("NameHasNoOwner");
            if daemon_missing && let Ok(connection) = zbus::Connection::system().await {
                let (problem, fix) = daemon_unavailable_hint(&connection).await;
                exit_with_error(&format!("无法连接 Gaze 后台服务：{problem}\n  {fix}"));
            }
            return Err(e.into());
        }
    };

    match cli.command {
        Commands::Setup => setup::run(&proxy).await?,
        Commands::Test {
            user,
            verbose,
            silent,
        } => {
            let result = handle_test(
                &proxy,
                &user.unwrap_or_else(get_current_user),
                silent,
                verbose,
                true,
            )
            .await;
            if silent && result.is_err() {
                exit(1);
            }
            let code = result?.exit_code();
            if code != 0 {
                exit(code);
            }
        }
        Commands::AddFace { user, face, camera } => {
            handle_enroll(
                &proxy,
                &user.unwrap_or_else(get_current_user),
                &face,
                camera,
                false,
                true,
            )
            .await?;
        }
        Commands::RefineFace { user, face, camera } => {
            handle_enroll(
                &proxy,
                &user.unwrap_or_else(get_current_user),
                &face,
                camera,
                true,
                true,
            )
            .await?;
        }
        Commands::ListFaces { user, json } => {
            handle_list_faces(&proxy, &user.unwrap_or_else(get_current_user), json).await?;
        }
        Commands::RemoveFace { user, face } => {
            handle_remove_face(&proxy, &user.unwrap_or_else(get_current_user), &face).await?;
        }
        Commands::RenameFace { user, from, to } => {
            handle_rename_face(&proxy, &user.unwrap_or_else(get_current_user), &from, &to).await?;
        }
        Commands::ClearUser { user, yes } => {
            if let Some(name) = &user
                && !user_exists(name)
            {
                exit_with_error(&format!("未知用户“{name}”，未删除任何数据"));
            }
            handle_clear_user(&proxy, &user.unwrap_or_else(get_current_user), yes).await?;
        }
        Commands::Duress { clear, user } => {
            handle_duress(&proxy, &user.unwrap_or_else(get_current_user), clear).await?;
        }
        Commands::Config { show, action } => {
            if let Some(ConfigAction::Get { key } | ConfigAction::Set { key, .. }) = &action
                && !Config::default().knows_setting_root(key)
            {
                exit_with_error(&format!(
                    "未知设置 `{key}`。请运行 `gaze config --show` 查看可用设置。"
                ));
            }
            let (config, keyring_supported) =
                match load_config_with_keyring_from_daemon(&proxy).await {
                    Ok(loaded) => loaded,
                    Err(err) => match err.downcast_ref::<zbus::Error>() {
                        Some(dbus) => exit_with_error(
                            &describe_dbus_error(&proxy, "读取配置失败", dbus).await,
                        ),
                        None => return Err(err),
                    },
                };
            let term = PlainOutput::stdout();
            match action {
                Some(ConfigAction::Get { key }) => term.write_line(&config.get_key(&key)?)?,
                Some(ConfigAction::Set { key, value }) => {
                    let updated = config.with_key(&key, &value)?;
                    let camera_warning = configure::check_camera_setting(&key, &updated)?;
                    let saved = if keyring_supported.gnome || keyring_supported.kwallet {
                        apply_config_with_keyring_to_daemon(&proxy, &updated).await
                    } else {
                        apply_config_to_daemon(&proxy, &updated).await
                    };
                    saved.map_err(|e| anyhow::anyhow!("保存配置失败：{e}"))?;
                    configure::print_apply_notes(&config, &updated)?;
                    if let Some(warning) = camera_warning {
                        eprintln!("{} {warning}", style("!").yellow().bold());
                    }
                    term.write_line(&format!("{key} = {}", updated.get_stored_key(&key)?))?;
                    if updated.preset_overrides(&key) {
                        term.write_line(&format!(
                            "security.level 为 \"{}\"，此级别会自动选择该值；切换为 \"custom\" 后才会使用您设置的值。",
                            updated.security.level
                        ))?;
                    }
                }
                None if show => term.write_str(&config_show_text(&config)?)?,
                None => {
                    // Asking up front keeps a refused password from discarding every answer.
                    if let Err(err) = proxy.authorize_settings().await {
                        exit_with_error(
                            &describe_dbus_error(&proxy, "更改设置未获授权", &err).await,
                        );
                    }
                    run_config_wizard(&Term::stdout(), &proxy, config, keyring_supported).await?
                }
            }
        }

        Commands::Doctor { .. } | Commands::Uninstall { .. } | Commands::Keyring { .. } => {
            unreachable!("应在连接 D-Bus 前处理")
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_test_alias_and_safe_uninstall_flags() {
        for command in ["test", "auth"] {
            let cli = Cli::try_parse_from(["gaze", command]).unwrap();
            assert!(matches!(
                cli.command,
                Commands::Test {
                    user: None,
                    verbose: false,
                    silent: false
                }
            ));
            let cli =
                Cli::try_parse_from(["gaze", command, "--user", "alice", "--verbose"]).unwrap();
            assert!(matches!(
                cli.command,
                Commands::Test {
                    user: Some(ref user),
                    verbose: true,
                    silent: false,
                } if user == "alice"
            ));

            let cli = Cli::try_parse_from(["gaze", command, "-s", "-u", "bob"]).unwrap();
            assert!(matches!(
                cli.command,
                Commands::Test {
                    user: Some(ref user),
                    verbose: false,
                    silent: true,
                } if user == "bob"
            ));

            let cli = Cli::try_parse_from(["gaze", command, "--silent"]).unwrap();
            assert!(matches!(
                cli.command,
                Commands::Test {
                    user: None,
                    verbose: false,
                    silent: true,
                }
            ));

            let cli = Cli::try_parse_from(["gaze", command, "-v"]).unwrap();
            assert!(matches!(
                cli.command,
                Commands::Test {
                    verbose: true,
                    silent: false,
                    ..
                }
            ));
            assert!(Cli::try_parse_from(["gaze", command, "--verbose", "--silent"]).is_err());
        }

        let cli = Cli::try_parse_from(["gaze", "uninstall", "--yes", "--keep-data", "--dry-run"])
            .unwrap();
        assert!(matches!(
            cli.command,
            Commands::Uninstall {
                yes: true,
                keep_data: true,
                dry_run: true
            }
        ));

        let cli = Cli::try_parse_from(["gaze", "doctor", "--user", "alice"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Doctor {
                user: Some(ref user),
                verbose: false,
                benchmark: false,
                json: false,
                report: false,
            } if user == "alice"
        ));

        let cli = Cli::try_parse_from(["gaze", "doctor", "--benchmark"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Doctor {
                benchmark: true,
                ..
            }
        ));
    }

    #[test]
    fn only_a_recognized_face_test_exits_successfully() {
        assert_eq!(TestOutcome::Recognized.exit_code(), 0);
        assert_eq!(TestOutcome::Failed.exit_code(), 1);
        assert_eq!(TestOutcome::Cancelled.exit_code(), 130);
    }

    #[test]
    fn face_removal_requires_root() {
        for (args, expected) in [
            (vec!["gaze", "remove-face", "default"], "remove-face"),
            (vec!["gaze", "rename-face", "old", "new"], "rename-face"),
            (vec!["gaze", "clear-user"], "clear-user"),
        ] {
            let cli = Cli::try_parse_from(&args).unwrap();
            assert_eq!(
                command_requires_root(&cli.command),
                Some(expected),
                "{args:?} must require root"
            );
        }
    }

    #[test]
    fn enrollment_and_config_writes_go_through_polkit_not_sudo() {
        for args in [
            vec!["gaze", "add-face", "default"],
            vec!["gaze", "refine-face", "default"],
            vec!["gaze", "config"],
            vec!["gaze", "config", "set", "liveness.enabled", "true"],
        ] {
            let cli = Cli::try_parse_from(&args).unwrap();
            assert_eq!(
                command_requires_root(&cli.command),
                None,
                "{args:?} must not re-run through sudo"
            );
            assert!(
                command_may_be_challenged_as(&cli.command, false, "alice"),
                "{args:?} needs a tty polkit agent"
            );
            assert!(!command_may_be_challenged_as(&cli.command, true, "alice"));
        }
        for args in [
            vec!["gaze", "config", "--show"],
            vec!["gaze", "config", "get", "security.level"],
        ] {
            let cli = Cli::try_parse_from(&args).unwrap();
            assert!(!command_may_be_challenged_as(&cli.command, false, "alice"));
        }
    }

    #[test]
    fn forgetting_a_keyring_credential_requires_root() {
        let cli = Cli::try_parse_from(["gaze", "keyring", "--forget"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Keyring { forget: true, .. }
        ));
        assert_eq!(command_requires_root(&cli.command), Some("keyring"));
    }

    #[test]
    fn inspection_and_test_commands_stay_unprivileged() {
        for args in [
            vec!["gaze", "test"],
            vec!["gaze", "auth"],
            vec!["gaze", "list-faces"],
            vec!["gaze", "doctor"],
            vec!["gaze", "config", "--show"],
        ] {
            let cli = Cli::try_parse_from(&args).unwrap();
            assert_eq!(
                command_requires_root(&cli.command),
                None,
                "{args:?} must stay unprivileged"
            );
        }
    }

    #[test]
    fn face_commands_name_the_user_checked_before_dbus() {
        for args in [
            vec!["gaze", "test", "--user", "alice"],
            vec!["gaze", "add-face", "work", "--user", "alice"],
            vec!["gaze", "refine-face", "work", "--user", "alice"],
            vec!["gaze", "list-faces", "--user", "alice"],
            vec!["gaze", "remove-face", "work", "--user", "alice"],
            vec!["gaze", "rename-face", "work", "home", "--user", "alice"],
            vec!["gaze", "duress", "--user", "alice"],
        ] {
            let cli = Cli::try_parse_from(&args).unwrap();
            assert_eq!(command_named_user(&cli.command), Some("alice"), "{args:?}");
        }
        let cli = Cli::try_parse_from(["gaze", "list-faces"]).unwrap();
        assert_eq!(command_named_user(&cli.command), None);
    }

    #[test]
    fn only_cross_user_reads_name_a_target_user() {
        let cli = Cli::try_parse_from(["gaze", "list-faces", "--user", "alice"]).unwrap();
        assert_eq!(command_target_user(&cli.command), Some("alice"));

        let cli = Cli::try_parse_from(["gaze", "doctor", "--user", "alice"]).unwrap();
        assert_eq!(command_target_user(&cli.command), Some("alice"));

        let cli = Cli::try_parse_from(["gaze", "auth"]).unwrap();
        assert_eq!(command_target_user(&cli.command), None);

        let cli = Cli::try_parse_from(["gaze", "add-face", "default"]).unwrap();
        assert_eq!(command_target_user(&cli.command), None);
    }

    #[test]
    fn only_the_capture_commands_need_a_terminal() {
        for (args, name) in [
            (vec!["gaze", "setup"], Some("setup")),
            (vec!["gaze", "add-face", "default"], Some("add-face")),
            (vec!["gaze", "refine-face", "default"], Some("refine-face")),
            (vec!["gaze", "test", "--silent"], None),
            (vec!["gaze", "list-faces"], None),
            (vec!["gaze", "config", "get", "security.level"], None),
        ] {
            let cli = Cli::try_parse_from(&args).unwrap();
            assert_eq!(command_needs_terminal(&cli.command), name, "{args:?}");
        }
    }

    #[test]
    fn clearing_a_duress_lockout_always_needs_a_tty_polkit_agent() {
        let clear = Cli::try_parse_from(["gaze", "duress", "--clear"]).unwrap();
        assert!(command_may_be_challenged_as(&clear.command, false, "alice"));
        assert!(!command_may_be_challenged_as(&clear.command, true, "alice"));

        let own = Cli::try_parse_from(["gaze", "duress", "--clear", "--user", "alice"]).unwrap();
        assert!(command_may_be_challenged_as(&own.command, false, "alice"));

        let show = Cli::try_parse_from(["gaze", "duress"]).unwrap();
        assert!(!command_may_be_challenged_as(&show.command, false, "alice"));

        let other = Cli::try_parse_from(["gaze", "duress", "--user", "bob"]).unwrap();
        assert!(command_may_be_challenged_as(&other.command, false, "alice"));
    }

    #[test]
    fn resolve_current_user_prefers_the_account_behind_sudo() {
        assert_eq!(
            resolve_current_user(Some("alice".into()), Some("root".into())),
            "alice"
        );
        assert_eq!(resolve_current_user(None, Some("alice".into())), "alice");
        assert_eq!(
            resolve_current_user(Some(String::new()), Some("alice".into())),
            "alice"
        );
        assert_eq!(resolve_current_user(None, None), "root");
        assert_eq!(
            resolve_current_user(Some(String::new()), Some(String::new())),
            "root"
        );
    }

    #[test]
    fn omarchy_plugin_version_matches_release() {
        let manifest = include_str!("../../../integrations/omarchy/manifest.json");
        let expected = format!("\"version\": \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            manifest.contains(&expected),
            "integrations/omarchy/manifest.json must carry version {}",
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn every_capture_status_maps_to_a_tone() {
        // `Ready` stays green through a brief dark dip; `Usable` is ready for matching.
        assert!(matches!(capture_tone(CaptureStatus::Ready), Tone::Good));
        assert!(matches!(capture_tone(CaptureStatus::Usable), Tone::Good));

        // Use red when the scan has nothing it can work with.
        assert!(matches!(capture_tone(CaptureStatus::Unused), Tone::Error));
        assert!(matches!(capture_tone(CaptureStatus::NoFace), Tone::Error));

        // Amber for something the user can correct by moving or turning a light on.
        for status in [
            CaptureStatus::TooDark,
            CaptureStatus::Clipped,
            CaptureStatus::NotCentered,
            CaptureStatus::TooFar,
            CaptureStatus::TooClose,
        ] {
            assert!(
                matches!(capture_tone(status), Tone::Warn),
                "{status:?} is a recoverable framing problem"
            );
        }
    }

    #[test]
    fn clear_user_and_config_get_set_parse() {
        let cli = Cli::try_parse_from(["gaze", "clear-user", "--yes"]).unwrap();
        assert!(matches!(cli.command, Commands::ClearUser { yes: true, .. }));
        let cli =
            Cli::try_parse_from(["gaze", "config", "set", "liveness.enabled", "true"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Config {
                action: Some(ConfigAction::Set { ref key, ref value }),
                ..
            } if key == "liveness.enabled" && value == "true"
        ));
        assert!(
            Cli::try_parse_from(["gaze", "config", "--show", "get", "security.level"]).is_err()
        );
        assert!(Cli::try_parse_from(["gaze", "doctor", "--json", "--report"]).is_err());
        let negative =
            Cli::try_parse_from(["gaze", "config", "set", "security.rgb_threshold", "-0.1"])
                .unwrap();
        assert!(matches!(
            negative.command,
            Commands::Config {
                action: Some(ConfigAction::Set { ref value, .. }),
                ..
            } if value == "-0.1"
        ));
    }

    #[test]
    fn showing_the_config_needs_no_authorization_while_editing_it_does() {
        assert!(!command_needs_password_authorization(&Commands::Config {
            show: true,
            action: None
        }));
        assert!(command_needs_password_authorization(&Commands::Config {
            show: false,
            action: None
        }));
        assert!(!command_needs_password_authorization(&Commands::Config {
            show: false,
            action: Some(ConfigAction::Get {
                key: "security.level".into()
            })
        }));
        assert!(command_needs_password_authorization(&Commands::Config {
            show: false,
            action: Some(ConfigAction::Set {
                key: "liveness.enabled".into(),
                value: "true".into()
            })
        }));
    }

    #[test]
    fn only_the_commands_that_name_a_user_have_a_target() {
        assert_eq!(
            command_target_user(&Commands::Test {
                user: Some("alice".into()),
                verbose: false,
                silent: false,
            }),
            Some("alice")
        );
        assert_eq!(
            command_target_user(&Commands::ListFaces {
                user: Some("bob".into()),
                json: false
            }),
            Some("bob")
        );
        assert_eq!(
            command_target_user(&Commands::Test {
                user: None,
                verbose: false,
                silent: false,
            }),
            None
        );
        assert_eq!(
            command_target_user(&Commands::Config {
                show: true,
                action: None
            }),
            None,
            "config is never run against another account"
        );
    }

    #[test]
    fn the_escalation_marker_is_passed_through_to_the_re_executed_process() {
        assert_eq!(ESCALATION_MARKER, "GAZE_ESCALATED");
        assert!(
            ESCALATION_PRESERVED_ENV.contains(&"XDG_RUNTIME_DIR"),
            "the session bus address is derived from XDG_RUNTIME_DIR, so sudo must keep it"
        );
    }

    #[test]
    fn re_execution_refuses_to_loop_when_it_is_already_escalated() {
        let looped = escalation_error("add-face", true, true).expect("a second escalation loops");
        assert!(looped.contains("未获得 root 权限"));
        let no_sudo = escalation_error("add-face", false, false).expect("sudo is required");
        assert!(no_sudo.contains("未找到 sudo"));
        assert_eq!(escalation_error("add-face", false, true), None);
    }
}
