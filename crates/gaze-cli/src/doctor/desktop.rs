// SPDX-FileCopyrightText: 2026 Gundu Labs
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(super) fn desktop_name() -> String {
    let from_env = [
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        std::env::var("XDG_SESSION_DESKTOP").unwrap_or_default(),
        std::env::var("DESKTOP_SESSION").unwrap_or_default(),
    ]
    .join(":")
    .to_ascii_lowercase();
    if from_env.chars().any(|c| c != ':') {
        return from_env;
    }
    // `sudo` strips those, so fall back to what is running: otherwise
    // `sudo gaze doctor` silently drops every desktop check.
    desktop_from_processes(owning_uid())
}

pub(super) fn running_as_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

/// The user whose session is being checked: the invoking user under `sudo`.
pub(super) fn owning_uid() -> u32 {
    std::env::var("SUDO_UID")
        .ok()
        .and_then(|uid| uid.parse().ok())
        .unwrap_or_else(|| unsafe { libc::getuid() })
}

pub(super) fn under_sudo() -> bool {
    running_as_root() && owning_uid() != 0
}

fn user_config_home() -> Option<PathBuf> {
    if under_sudo() {
        return nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(owning_uid()))
            .ok()
            .flatten()
            .map(|user| user.dir.join(".config"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
}

/// Returns colon-delimited desktop names for `contains` checks.
pub(super) fn desktop_from_processes(uid: u32) -> String {
    use std::os::unix::fs::MetadataExt;

    let Ok(entries) = fs::read_dir("/proc") else {
        return String::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.metadata().is_ok_and(|meta| meta.uid() == uid) {
            continue;
        }
        let Ok(comm) = fs::read_to_string(path.join("comm")) else {
            continue;
        };
        let name = match comm.trim() {
            "plasmashell" | "kwin_wayland" | "kwin_x11" => "kde",
            "gnome-shell" => "gnome",
            "Hyprland" | "hyprland" => "hyprland",
            _ => continue,
        };
        if !found.contains(&name) {
            found.push(name);
        }
    }
    found.join(":")
}

/// Names the exact preferences page and group, making it easier for users to find.
pub(super) fn gnome_prefs_path(group: &str, switch: &str) -> String {
    format!(
        "运行 `gnome-extensions prefs {GNOME_EXTENSION_ID}`（或打开扩展应用中的 Gaze），进入「行为 → {group} → {switch}」"
    )
}

/// GNOME Shell scans extension directories when a session starts. If asked to enable
/// an unseen UUID, it drops that UUID the next time it rewrites `enabled-extensions`.
pub(super) fn gnome_extension_enable_steps() -> String {
    format!(
        "1. 重启或重新登录，让 GNOME Shell 扫描扩展。\n2. 运行 `gnome-extensions enable {GNOME_EXTENSION_ID}`。\n3. 运行 `gsettings set {GNOME_EXTENSION_SCHEMA} enable-face-authentication true`。\n若第 2 步提示扩展不存在，说明 Shell 尚未重新扫描，请重启后重试。\n详情：{GNOME_DOCS_URL}"
    )
}

pub(super) fn check_desktop_integration(report: &mut Report) {
    let desktop = desktop_name();
    if desktop.contains("gnome") {
        if under_sudo() {
            report.off(
                "GNOME 扩展",
                "未在 sudo 下检查，以免读取 root 的 GNOME 设置",
                "不使用 sudo 运行 `gaze doctor`，检查当前用户的 GNOME 扩展及锁屏设置。",
            );
        } else {
            match command_output("gnome-extensions", &["list", "--enabled"]) {
                Ok((true, output)) if output.lines().any(|line| line.trim() == GNOME_EXTENSION_ID) => {
                    report.pass("GNOME 扩展", "已为当前用户启用");
                }
                Ok((true, _)) if extension_installed() => report.warning(
                    "GNOME 扩展",
                    "已安装，但未为当前用户启用",
                    gnome_extension_enable_steps(),
                ),
                Ok((true, _)) => report.warning(
                    "GNOME 扩展",
                    "当前用户尚未安装",
                    format!(
                        "安装 Gaze GNOME 扩展包（`gaze-zh-gnome-extension`），重启后运行 `gnome-extensions enable {GNOME_EXTENSION_ID}`。参见 {GNOME_DOCS_URL}"
                    ),
                ),
                Ok((false, message)) => report.warning(
                    "GNOME 扩展",
                    format!("无法查询扩展：{message}"),
                    "确认 GNOME Shell 正在运行，并重新安装 Gaze GNOME 扩展包。",
                ),
                Err(err) => report.warning(
                    "GNOME 扩展",
                    format!("无法查询扩展：{err}"),
                    "安装 Gaze GNOME 扩展包以启用锁屏人脸认证。",
                ),
            }

            match extension_setting("enable-face-authentication") {
                Ok((true, value)) if value == "true" => {
                    report.pass(
                        "GNOME 锁屏人脸认证",
                        "已为当前用户启用",
                    );
                }
                Ok((true, _)) => report.off(
                    "GNOME 锁屏人脸认证",
                    "当前用户已关闭，锁屏仅接受密码",
                    format!(
                        "启用方式：{}。\n也可在终端运行：`dconf write /org/gnome/shell/extensions/gaze/enable-face-authentication true`。\n（`gsettings set {GNOME_EXTENSION_SCHEMA} ...` 作用相同，但在 NixOS 等将架构文件放在扩展目录的系统中可能找不到它。）",
                        gnome_prefs_path("人脸认证", "启用锁屏人脸认证")
                    ),
                ),
                Ok((false, message)) => report.warning(
                    "GNOME 锁屏人脸认证",
                    format!("无法读取扩展设置：{message}"),
                    "重新安装 Gaze GNOME 扩展包。",
                ),
                Err(err) => report.warning(
                    "GNOME 锁屏人脸认证",
                    format!("无法读取扩展设置：{err}"),
                    "重新安装 Gaze GNOME 扩展包。",
                ),
            }
        }

        let override_exists = Path::new(GDM_FACE_OVERRIDE_PATH).exists();
        let dconf_face_auth = gdm_face_auth_from_dconf();
        report_gdm_face_login(
            report,
            dconf_face_auth,
            override_exists,
            gdm_greeter_readiness,
        );

        if dconf_face_auth == Some(true) || override_exists {
            check_gdm_selinux(report);
        }
    }

    let omarchy = desktop.contains("hyprland")
        && Path::new("/usr/share/omarchy/shell/plugins/lock/manifest.json").exists();
    if omarchy {
        match command_output("gaze-omarchy", &["doctor"]) {
            Ok((true, output)) => report.pass("Omarchy 锁屏", output),
            Ok((false, output)) => report.warning(
                "Omarchy 锁屏",
                output,
                "在已解锁的桌面运行 `gaze-omarchy enable`。参见 https://gaze.gundulabs.com/guide/omarchy",
            ),
            Err(_) => report.warning(
                "Omarchy 锁屏",
                "尚未安装 Gaze Omarchy 集成",
                "安装 `gaze-zh-omarchy`，再以普通用户运行 `gaze-omarchy enable`。",
            ),
        }
    }
    if desktop.contains("hyprland") && !omarchy {
        let config_path = user_config_home().map(|home| home.join("hypr/hyprlock.conf"));
        let configured = config_path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .is_some_and(|contents| hyprlock_selects_gaze(&contents));
        if configured {
            report.pass("hyprlock", "已配置使用 Gaze PAM 服务");
        } else {
            report.warning(
                "hyprlock",
                "当前用户的 hyprlock.conf 未选择 Gaze PAM 服务",
                "在 hyprlock 的 `auth { pam { ... } }` 块中设置 `module = hyprlock-gaze`。",
            );
        }
    }

    if desktop.contains("kde") || desktop.contains("plasma") {
        check_kde_lock_screen(
            report,
            read_pam_service(KDE_FINGERPRINT_PAM_FILE).as_deref(),
            read_pam_service(KDE_SMARTCARD_PAM_FILE).as_deref(),
            read_pam_service(KDE_FACE_PAM_FILE).as_deref(),
            kscreenlocker_face_method(),
            kscreenlocker_starts_smartcard_slot(),
        );
        check_kde_login_greeter(
            report,
            read_pam_service(PLASMALOGIN_FACE_PAM_FILE).as_deref(),
        );
    }
}

/// The greeter checks run however face login was turned on: a hand-edited keyfile or a NixOS
/// option is as easily defeated by GDM's own db as Gaze's override is.
pub(super) fn report_gdm_face_login(
    report: &mut Report,
    dconf_face_auth: Option<bool>,
    override_exists: bool,
    readiness: impl FnOnce(bool) -> GdmGreeterReadiness,
) {
    const CHECK: &str = "GDM 登录人脸认证";
    if dconf_face_auth == Some(false) && override_exists {
        report.warning(
            CHECK,
            format!(
                "{GDM_FACE_OVERRIDE_PATH} 已启用此功能，但编译后的 GDM dconf 数据库仍显示为禁用"
            ),
            "运行 `sudo dconf update`，然后重启 GDM 或系统。",
        );
        return;
    }
    if dconf_face_auth != Some(true) && !override_exists {
        report.off(
            CHECK,
            "已关闭，登录界面仅接受密码（锁屏使用独立开关）",
            format!(
                "启用方式：{}，然后重启。此操作需要管理员授权，并写入 {GDM_FACE_OVERRIDE_PATH}。\n\
                 手动启用：在 {GDM_FACE_OVERRIDE_PATH} 的 `[org/gnome/shell/extensions/gaze]` 下设置 `enable-face-authentication=true`，运行 `sudo dconf update` 后重启。\n\
                 详情：{GNOME_DOCS_URL}#optional-enable-face-at-gdm-login",
                gnome_prefs_path("GDM 登录界面", "启用 GDM 登录人脸认证")
            ),
        );
        return;
    }

    let enabled_by = if override_exists {
        format!("已通过 {GDM_FACE_OVERRIDE_PATH} 全局启用")
    } else {
        "已由系统配置在 GDM dconf 中启用（NixOS 对应 `services.gaze.gnome.gdmFaceLogin`）"
            .to_string()
    };
    let clear_greeter_db = |path: &Path| {
        format!(
            "{} 中的此设置优先于 /etc/dconf/db/gdm.d 下的所有文件，需在此处清除：\n\
             sudo rm -f {}\n\
             然后重启，GDM 会使用默认值重新生成此文件。",
            path.display(),
            path.display()
        )
    };
    match readiness(override_exists) {
        GdmGreeterReadiness::Ready if override_exists => report.pass(
            CHECK,
            format!(
                "{enabled_by}；运行 `gnome-extensions prefs {GNOME_EXTENSION_ID}`，在“行为 → GDM 登录界面”中切换"
            ),
        ),
        GdmGreeterReadiness::Ready => report.pass(CHECK, enabled_by),
        GdmGreeterReadiness::ProfileMissingSystemDb(profile) => report.error(
            CHECK,
            format!(
                "{GDM_FACE_OVERRIDE_PATH} 已存在，但登录界面的 dconf 配置 {profile} 未包含 `system-db:{GDM_DCONF_PROFILE}`，GDM 因此不会读取它"
            ),
            format!(
                "重新安装 Gaze GNOME 扩展包，或在 {profile} 的 `user-db:user` 后添加 `system-db:{GDM_DCONF_PROFILE}`（文件不存在时先从 {VENDOR_DCONF_PROFILE_DIR} 复制），运行 `sudo dconf update` 后重启。"
            ),
        ),
        GdmGreeterReadiness::CompiledDbMissing => report.error(
            CHECK,
            format!(
                "{GDM_FACE_OVERRIDE_PATH} 已存在，但编译后的数据库 {GDM_COMPILED_DB_PATH} 不存在"
            ),
            "运行 `sudo dconf update` 后重启。",
        ),
        GdmGreeterReadiness::ExtensionNotEnabled(source) => report.error(
            CHECK,
            format!(
                "{enabled_by}，但登录界面未启用 {GNOME_EXTENSION_ID}，因此不会启动 {GDM_FACE_PAM_SERVICE} PAM 服务"
            ),
            match source {
                Some(path) => clear_greeter_db(path.as_path()),
                None => "重新安装 Gaze GNOME 扩展包，运行 `sudo dconf update` 后重启。".to_string(),
            },
        ),
        GdmGreeterReadiness::ExtensionsDisabled(source) => report.error(
            CHECK,
            format!(
                "{enabled_by}，但登录界面的 `org.gnome.shell disable-user-extensions` 为 true，禁用了包括 {GNOME_EXTENSION_ID} 在内的全部 GNOME Shell 扩展"
            ),
            match source {
                Some(path) => clear_greeter_db(path.as_path()),
                None => format!(
                    "在 {GDM_FACE_OVERRIDE_PATH} 的 `[org/gnome/shell]` 下设置 `disable-user-extensions=false`，运行 `sudo dconf update` 后重启。"
                ),
            },
        ),
        GdmGreeterReadiness::NeedsRoot => report.warning(
            CHECK,
            format!(
                "{enabled_by}，但需要 root 权限才能读取 GDM 自身的 dconf 数据库，该数据库可能禁用登录界面的所有扩展"
            ),
            "请运行 `sudo gaze doctor` 检查登录界面的设置。",
        ),
        GdmGreeterReadiness::Unverifiable(why) => report.warning(
            CHECK,
            format!("{enabled_by}，但无法验证登录界面配置：{why}"),
            "安装 `dconf` 命令行工具后重新运行 `gaze doctor`。",
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KdeLockStatus {
    Wired,
    /// Simultaneous mode waits for a response that this slot cannot provide.
    Grosshack,
    NotWired,
    /// KScreenLocker has no biometric slot configured at all.
    NoService,
}

pub(super) fn slot_status(slot: Option<&str>) -> KdeLockStatus {
    let Some(contents) = slot else {
        return KdeLockStatus::NoService;
    };
    let auth_lines = || {
        contents.lines().filter(|line| {
            matches!(
                line.split('#')
                    .next()
                    .unwrap_or_default()
                    .split_whitespace()
                    .next(),
                // `-auth` is what the helper writes: a missing module is then
                // skipped instead of aborting the greeter's stack.
                Some("auth") | Some("-auth")
            )
        })
    };
    if auth_lines().any(|line| {
        line.contains("pam_gaze_grosshack.so")
            || (pam_line_has_reference(line)
                && line.split_whitespace().any(|tok| tok == "simultaneous"))
    }) {
        return KdeLockStatus::Grosshack;
    }
    if auth_lines().any(pam_line_has_reference) {
        return KdeLockStatus::Wired;
    }
    KdeLockStatus::NotWired
}

/// Reports the slot with the most useful status. Either slot is sufficient when it
/// is wired to start Gaze before the user submits anything.
pub(super) fn kde_lock_status(
    kde_fingerprint: Option<&str>,
    kde_smartcard: Option<&str>,
) -> (KdeLockStatus, &'static str) {
    let slots = [
        (KDE_FINGERPRINT_PAM_FILE, slot_status(kde_fingerprint)),
        (KDE_SMARTCARD_PAM_FILE, slot_status(kde_smartcard)),
    ];
    for wanted in [
        KdeLockStatus::Wired,
        KdeLockStatus::Grosshack,
        KdeLockStatus::NotWired,
    ] {
        if let Some((file, status)) = slots.iter().find(|(_, status)| *status == wanted) {
            return (*status, file);
        }
    }
    (KdeLockStatus::NoService, KDE_FINGERPRINT_PAM_FILE)
}

pub(super) fn check_kde_lock_screen(
    report: &mut Report,
    kde_fingerprint: Option<&str>,
    kde_smartcard: Option<&str>,
    kde_face: Option<&str>,
    face_method_on: bool,
    smartcard_up_front: bool,
) {
    const NAME: &str = "KDE 锁屏";
    let face_method = slot_status(kde_face);
    let (status, file) = if smartcard_up_front {
        kde_lock_status(kde_fingerprint, kde_smartcard)
    } else {
        kde_lock_status(kde_fingerprint, None)
    };
    if face_method == KdeLockStatus::Grosshack {
        report.warning(
            NAME,
            "kde-face 以 simultaneous 模式运行 pam_gaze.so，但该入口无法响应提示，Plasma 因此将人脸解锁标记为不可用",
            format!("请在 {KDE_FACE_PAM_FILE} 中使用 KDE 指南的顺序认证规则：`-auth [success=done default=die] pam_gaze.so`。"),
        );
        return;
    }
    if face_method == KdeLockStatus::Wired && smartcard_up_front && status != KdeLockStatus::Wired {
        report.warning(
            NAME,
            "kde-face 已接入 Gaze，但仅 Plasma 6.8 及更新版本支持人脸解锁入口，因此人脸解锁不会启动",
            "请运行 `sudo gaze-kde-pam enable --force`，改用此 Plasma 版本会启动的认证入口。",
        );
        return;
    }
    if face_method == KdeLockStatus::Wired && !smartcard_up_front {
        if status == KdeLockStatus::Wired {
            report.warning(
                NAME,
                "kde-face 和 kde-fingerprint 均已接入 Gaze，选择人脸解锁时 Plasma 会同时启动二者，其中一个会因摄像头被占用而停止，直到本次锁屏结束",
                format!("请只保留一个入口：运行 `sudo gaze-kde-pam enable-face` 使用人脸解锁入口，或从 {KDE_FACE_PAM_FILE} 移除 Gaze。"),
            );
        } else if !face_method_on {
            report.warning(
                NAME,
                "kde-face 已接入 Gaze，但人脸解锁入口未启用，因此锁屏不会提供此选项",
                "请以当前用户运行 `kwriteconfig6 --file kscreenlockerrc --group Authenticators --key Face true`，无需 sudo。",
            );
        } else {
            report.pass(
                NAME,
                "kde-face 已接入 Gaze，选择人脸解锁方式后会启动人脸认证",
            );
        }
        return;
    }
    if status != KdeLockStatus::Wired
        && !smartcard_up_front
        && slot_status(kde_smartcard) == KdeLockStatus::Wired
    {
        report.warning(
            NAME,
            "kde-smartcard 已接入 Gaze，但 Plasma 6.8 及更高版本仅在选中该解锁方式后才会启动此服务，因此人脸解锁不会自动开始",
            "运行 `sudo gaze-kde-pam enable`，将 Gaze 迁移到 kde-fingerprint。",
        );
        return;
    }
    let slot = file.trim_start_matches("/etc/pam.d/");
    match status {
        KdeLockStatus::Wired => report.pass(
            NAME,
            format!(
                "{slot} 已运行 Gaze，人脸解锁会在密码框旁自动启动"
            ),
        ),
        KdeLockStatus::Grosshack => report.warning(
            NAME,
            format!("{slot} 在同时模式下运行 pam_gaze.so，会等待 KScreenLocker 无法响应的密码提示"),
            format!("请改用顺序模式：将 {file} 中对应行改为 `-auth [success=done default=ignore] pam_gaze.so`，或重新安装 gaze-zh-kde。"),
        ),
        KdeLockStatus::NotWired => report.warning(
            NAME,
            format!("{file} 未运行 Gaze，人脸认证仅在提交密码框后启动"),
            "安装 gaze-zh-kde 包，或运行 `sudo gaze-kde-pam enable`。",
        ),
        KdeLockStatus::NoService => report.warning(
            NAME,
            format!("{file} 不存在，KScreenLocker 没有可启动的生物认证入口"),
            "安装 gaze-zh-kde 包，或运行 `sudo gaze-kde-pam enable` 创建此文件。",
        ),
    }
}

fn kscreenlocker_face_method() -> bool {
    [user_config_home(), Some(PathBuf::from("/etc/xdg"))]
        .into_iter()
        .flatten()
        .filter_map(|dir| fs::read_to_string(dir.join("kscreenlockerrc")).ok())
        .find_map(|contents| kscreenlockerrc_face(&contents))
        .unwrap_or(false)
}

fn kscreenlockerrc_face(contents: &str) -> Option<bool> {
    let mut in_group = false;
    let mut face = None;
    for line in contents.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = matches!(line, "[Authenticators]" | "[Authenticators][$i]");
        } else if in_group
            && let Some((key, value)) = line.split_once('=')
            && matches!(key.trim(), "Face" | "Face[$i]")
        {
            face = Some(matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "true" | "on" | "yes" | "1"
            ));
        }
    }
    face
}

/// Pre-submit scanning requires a separate biometric service.
/// Otherwise, face authentication starts on submission, like a fingerprint reader.
pub(super) fn check_kde_login_greeter(report: &mut Report, plasmalogin_face: Option<&str>) {
    const NAME: &str = "KDE 登录界面";
    match plasmalogin_face {
        None => report.pass(
            NAME,
            "上游未提供提前启动的生物认证服务，人脸认证会在提交登录表单时运行（密码留空按回车）",
        ),
        Some(contents) if slot_status(Some(contents)) == KdeLockStatus::Wired => report.pass(
            NAME,
            "plasmalogin-fingerprint 已运行 Gaze，登录界面显示用户时即开始人脸认证",
        ),
        Some(_) => report.warning(
            NAME,
            format!(
                "{PLASMALOGIN_FACE_PAM_FILE} 已存在但未运行 Gaze，登录界面的人脸认证需等待提交表单"
            ),
            "运行 `sudo gaze-kde-pam enable-login`，在输入前开始扫描。",
        ),
    }
}

/// KDE slots and login forms cannot answer a confirmation prompt.
/// With confirmation required, PAM ignores Gaze and leaves password authentication available.
pub(super) fn check_kde_confirmation(
    report: &mut Report,
    config: Option<&Config>,
    kde_fingerprint: Option<&str>,
    kde_smartcard: Option<&str>,
    kde_face: Option<&str>,
    plasmalogin_face: Option<&str>,
    login_greeters: &[&str],
) {
    const NAME: &str = "KDE 认证确认";
    let Some(config) = config else {
        return;
    };
    if !config.auth.require_confirmation_lock_screen {
        return;
    }
    let mut blocked = Vec::new();
    if slot_status(kde_fingerprint) == KdeLockStatus::Wired {
        blocked.push(KDE_FINGERPRINT_PAM_FILE.trim_start_matches("/etc/pam.d/"));
    }
    if slot_status(kde_smartcard) == KdeLockStatus::Wired {
        blocked.push(KDE_SMARTCARD_PAM_FILE.trim_start_matches("/etc/pam.d/"));
    }
    if slot_status(kde_face) == KdeLockStatus::Wired {
        blocked.push(KDE_FACE_PAM_FILE.trim_start_matches("/etc/pam.d/"));
    }
    if plasmalogin_face.is_some_and(|contents| slot_status(Some(contents)) == KdeLockStatus::Wired)
    {
        blocked.push(PLASMALOGIN_FACE_PAM_FILE.trim_start_matches("/etc/pam.d/"));
    }
    blocked.extend_from_slice(login_greeters);
    if blocked.is_empty() {
        return;
    }
    report.warning(
        NAME,
        format!(
            "require_confirmation_lock_screen 已开启，但 {} 无法显示确认提示，因此 Gaze 返回 PAM_IGNORE，需回退到密码认证",
            blocked.join(", ")
        ),
        "请使用密码，或使用可显示确认的界面（带 TTY 的 sudo、polkit、GNOME）。仅在确实需要免确认的人脸认证时关闭此开关。参见 KDE 指南。",
    );
}

pub(super) fn hyprlock_selects_gaze(contents: &str) -> bool {
    contents.lines().any(|line| {
        let line = line.split('#').next().unwrap_or_default();
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        matches!(key.trim(), "module" | "pam_module") && value.trim().starts_with("hyprlock-gaze")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyprlock_modern_pam_module_key_is_detected() {
        let contents = "auth {\n    pam {\n        module = hyprlock-gaze\n    }\n}\n";
        assert!(hyprlock_selects_gaze(contents));
    }

    #[test]
    fn hyprlock_legacy_pam_module_key_is_detected() {
        let contents = "general {\n    pam_module = hyprlock-gaze-simultaneous\n}\n";
        assert!(hyprlock_selects_gaze(contents));
    }

    #[test]
    fn hyprlock_without_gaze_is_not_detected() {
        let contents = "auth {\n    pam {\n        module = hyprlock\n    }\n}\n";
        assert!(!hyprlock_selects_gaze(contents));
    }

    #[test]
    fn hyprlock_commented_out_module_is_not_detected() {
        let contents = "auth {\n    pam {\n        # module = hyprlock-gaze\n    }\n}\n";
        assert!(!hyprlock_selects_gaze(contents));
    }

    #[test]
    fn slot_status_reads_the_auth_stack() {
        assert_eq!(
            slot_status(Some(
                "#%PAM-1.0\nauth        [success=done default=ignore]                pam_gaze.so"
            )),
            KdeLockStatus::Wired
        );
        assert_eq!(
            slot_status(Some(
                "auth required pam_fprintd.so\nauth sufficient pam_gaze.so"
            )),
            KdeLockStatus::Wired
        );
        assert_eq!(
            slot_status(Some("auth sufficient pam_gaze.so simultaneous")),
            KdeLockStatus::Grosshack
        );
        assert_eq!(
            slot_status(Some("auth sufficient pam_gaze_grosshack.so")),
            KdeLockStatus::Grosshack
        );
        assert_eq!(
            slot_status(Some(
                "auth required pam_fprintd.so\nauth required pam_deny.so"
            )),
            KdeLockStatus::NotWired
        );
        assert_eq!(
            slot_status(Some("# auth sufficient pam_gaze.so")),
            KdeLockStatus::NotWired
        );
        assert_eq!(
            slot_status(Some("session optional pam_gaze.so")),
            KdeLockStatus::NotWired
        );
        assert_eq!(slot_status(None), KdeLockStatus::NoService);

        // What gaze-kde-pam actually writes: `-` so a missing module is skipped.
        assert_eq!(
            slot_status(Some(
                "-auth       [success=done default=ignore]                pam_gaze.so"
            )),
            KdeLockStatus::Wired,
            "the reported state must match the line the helper installs"
        );
    }

    #[test]
    fn either_biometric_slot_counts_as_wired() {
        let reader = Some("auth required pam_fprintd.so");
        let gaze = Some("auth [success=done default=ignore] pam_gaze.so");

        assert_eq!(
            kde_lock_status(gaze, reader),
            (KdeLockStatus::Wired, KDE_FINGERPRINT_PAM_FILE)
        );
        assert_eq!(
            kde_lock_status(reader, gaze),
            (KdeLockStatus::Wired, KDE_SMARTCARD_PAM_FILE),
            "the smartcard slot is a first-class home for Gaze"
        );
        assert_eq!(
            kde_lock_status(reader, None),
            (KdeLockStatus::NotWired, KDE_FINGERPRINT_PAM_FILE)
        );
        assert_eq!(
            kde_lock_status(None, None),
            (KdeLockStatus::NoService, KDE_FINGERPRINT_PAM_FILE)
        );
        assert_eq!(
            kde_lock_status(Some("auth sufficient pam_gaze_grosshack.so"), reader),
            (KdeLockStatus::Grosshack, KDE_FINGERPRINT_PAM_FILE),
            "a deadlocking module must be reported over a merely unwired slot"
        );
    }

    #[test]
    fn kde_lock_screen_check_warns_unless_the_plain_module_is_wired() {
        let level = |fingerprint: Option<&str>, smartcard: Option<&str>| {
            let mut report = Report::default();
            check_kde_lock_screen(&mut report, fingerprint, smartcard, None, false, true);
            report
                .checks
                .iter()
                .find(|check| check.name == "KDE 锁屏")
                .map(|check| check.level)
                .expect("the KDE 锁屏 check always reports")
        };

        assert_eq!(
            level(Some("auth sufficient pam_gaze.so"), None),
            Level::Pass
        );
        assert_eq!(
            level(
                Some("auth required pam_fprintd.so"),
                Some("auth sufficient pam_gaze.so")
            ),
            Level::Pass
        );
        assert_eq!(
            level(Some("auth sufficient pam_gaze.so simultaneous"), None),
            Level::Warning
        );
        assert_eq!(
            level(Some("auth sufficient pam_gaze_grosshack.so"), None),
            Level::Warning
        );
        assert_eq!(
            level(Some("auth required pam_fprintd.so"), None),
            Level::Warning
        );
        assert_eq!(level(None, None), Level::Warning);
    }

    #[test]
    fn plasma_68_never_counts_the_smartcard_slot_as_wired() {
        let check = |fingerprint: Option<&str>, smartcard: Option<&str>| {
            let mut report = Report::default();
            check_kde_lock_screen(&mut report, fingerprint, smartcard, None, false, false);
            report
                .checks
                .into_iter()
                .find(|check| check.name == "KDE 锁屏")
                .map(|check| (check.level, check.message))
                .expect("the KDE 锁屏 check always reports")
        };
        let reader = Some("auth required pam_fprintd.so");
        let gaze = Some("auth [success=done default=ignore] pam_gaze.so");

        let (level, message) = check(reader, gaze);
        assert_eq!(level, Level::Warning);
        assert!(message.contains("kde-smartcard"), "{message}");
        assert!(message.contains("6.8"), "{message}");

        assert_eq!(check(gaze, gaze).0, Level::Pass);
        assert_eq!(check(gaze, None).0, Level::Pass);
        let (level, message) = check(reader, None);
        assert_eq!(level, Level::Warning);
        assert!(message.contains("kde-fingerprint"), "{message}");
    }

    #[test]
    fn the_kde_face_method_is_reported_unless_the_fingerprint_slot_competes() {
        let check = |fingerprint: Option<&str>, face: Option<&str>, smartcard_up_front: bool| {
            let mut report = Report::default();
            check_kde_lock_screen(
                &mut report,
                fingerprint,
                None,
                face,
                true,
                smartcard_up_front,
            );
            assert_eq!(report.checks.len(), 1);
            let check = report.checks.remove(0);
            (check.level, check.message)
        };
        let reader = Some("auth required pam_fprintd.so");
        let gaze = Some("-auth [success=done default=die] pam_gaze.so");

        let (level, message) = check(reader, gaze, false);
        assert_eq!(level, Level::Pass);
        assert!(message.contains("kde-face"), "{message}");

        let mut report = Report::default();
        check_kde_lock_screen(&mut report, reader, None, gaze, false, false);
        assert_eq!(report.checks[0].level, Level::Warning);
        assert!(report.checks[0].message.contains("未启用"));

        let (level, message) = check(gaze, gaze, false);
        assert_eq!(level, Level::Warning);
        assert!(message.contains("均已接入 Gaze"), "{message}");

        let (level, message) = check(reader, gaze, true);
        assert_eq!(level, Level::Warning);
        assert!(message.contains("6.8"), "{message}");
        assert_eq!(check(gaze, gaze, true).0, Level::Pass);

        let (level, message) = check(
            reader,
            Some("auth sufficient pam_gaze.so simultaneous"),
            false,
        );
        assert_eq!(level, Level::Warning);
        assert!(message.contains("simultaneous"), "{message}");
    }

    #[test]
    fn the_face_switch_is_read_from_its_own_group_only() {
        for (contents, expected) in [
            ("[Authenticators]\nFace=true\n", Some(true)),
            (
                "[Daemon]\nTimeout=5\n\n[Authenticators][$i]\nFace = 1",
                Some(true),
            ),
            ("[Authenticators]\nFace=false", Some(false)),
            ("[Authenticators]\nFingerprint=true", None),
            ("[Greeter]\nFace=true", None),
            ("", None),
        ] {
            assert_eq!(kscreenlockerrc_face(contents), expected, "{contents:?}");
        }
    }

    #[test]
    fn the_kde_face_method_is_named_when_confirmation_blocks_it() {
        let mut config = Config::default();
        config.auth.require_confirmation_lock_screen = true;
        let mut report = Report::default();
        check_kde_confirmation(
            &mut report,
            Some(&config),
            None,
            None,
            Some("auth sufficient pam_gaze.so"),
            None,
            &[],
        );
        assert_eq!(report.checks.len(), 1);
        assert!(report.checks[0].message.contains("kde-face"));
    }

    #[test]
    fn kde_confirmation_fallback_is_reported_when_the_toggle_is_on_and_a_slot_is_wired() {
        let check = |confirmation: bool,
                     fingerprint: Option<&str>,
                     smartcard: Option<&str>,
                     face: Option<&str>,
                     greeters: &[&str]| {
            let mut config = Config::default();
            config.auth.require_confirmation_lock_screen = confirmation;
            let mut report = Report::default();
            check_kde_confirmation(
                &mut report,
                Some(&config),
                fingerprint,
                smartcard,
                None,
                face,
                greeters,
            );
            report
                .checks
                .iter()
                .find(|check| check.name == "KDE 认证确认")
                .map(|check| (check.level, check.message.clone()))
        };

        // Off means nothing to say, even when a slot is wired.
        assert!(check(false, Some("auth sufficient pam_gaze.so"), None, None, &[]).is_none());
        assert!(check(false, None, None, None, &["plasmalogin"]).is_none());
        // On with nothing wired means there is no affected service.
        assert!(check(true, None, None, None, &[]).is_none());
        assert!(check(true, Some("auth required pam_fprintd.so"), None, None, &[]).is_none());

        let (level, message) = check(true, Some("auth sufficient pam_gaze.so"), None, None, &[])
            .expect("a wired slot with confirmation on must warn");
        assert_eq!(level, Level::Warning);
        assert!(message.contains("kde-fingerprint"), "{message}");
        assert!(message.contains("PAM_IGNORE"), "{message}");
        assert!(message.contains("回退到密码认证"), "{message}");
        assert!(
            message.contains("require_confirmation_lock_screen"),
            "{message}"
        );

        let (_, message) = check(
            true,
            None,
            Some("auth sufficient pam_gaze.so"),
            Some("auth sufficient pam_gaze.so"),
            &[],
        )
        .expect("both smartcard and greeter slots must warn");
        assert!(message.contains("kde-smartcard"), "{message}");
        assert!(message.contains("plasmalogin-fingerprint"), "{message}");

        let (_, message) = check(true, None, None, None, &["sddm", "plasmalogin"])
            .expect("a login greeter reaching Gaze must warn");
        assert!(message.contains("sddm, plasmalogin"), "{message}");
    }

    #[test]
    fn login_greeter_check_only_complains_about_an_unused_slot() {
        let level = |contents: Option<&str>| {
            let mut report = Report::default();
            check_kde_login_greeter(&mut report, contents);
            report
                .checks
                .iter()
                .find(|check| check.name == "KDE 登录界面")
                .map(|check| check.level)
                .expect("the KDE login greeter check always reports")
        };

        // Nothing to wire is the normal state today, not a problem to fix.
        assert_eq!(level(None), Level::Pass);
        assert_eq!(level(Some("auth sufficient pam_gaze.so")), Level::Pass);
        assert_eq!(level(Some("auth required pam_fprintd.so")), Level::Warning);
    }

    fn gdm_face_login(
        dconf_face_auth: Option<bool>,
        override_exists: bool,
        readiness: GdmGreeterReadiness,
    ) -> (Level, String, String) {
        let mut report = Report::default();
        report_gdm_face_login(&mut report, dconf_face_auth, override_exists, |_| readiness);
        let check = report
            .checks
            .into_iter()
            .find(|check| check.name == "GDM 登录人脸认证")
            .expect("the GDM login check always reports");
        (check.level, check.message, check.fix.unwrap_or_default())
    }

    #[test]
    fn face_login_enabled_outside_gaze_still_runs_the_greeter_checks() {
        // #1024: enabled by hand in 00-gaze-defaults, with GDM's own seat db turning every
        // extension off. Skipping the greeter checks reported this as a pass.
        let seat_db = PathBuf::from("/var/lib/gdm/seat0/config/dconf/user");
        let (level, message, fix) = gdm_face_login(
            Some(true),
            false,
            GdmGreeterReadiness::ExtensionsDisabled(Some(seat_db)),
        );
        assert_eq!(level, Level::Error);
        assert!(message.contains("disable-user-extensions"), "{message}");
        assert!(
            fix.contains("sudo rm -f /var/lib/gdm/seat0/config/dconf/user"),
            "{fix}"
        );

        let (level, message, _) = gdm_face_login(Some(true), false, GdmGreeterReadiness::Ready);
        assert_eq!(level, Level::Pass);
        assert!(message.contains("已由系统配置"), "{message}");
    }

    #[test]
    fn only_the_gaze_override_gets_the_override_checks() {
        let mut asked = None;
        let mut report = Report::default();
        report_gdm_face_login(&mut report, Some(true), false, |gaze_override| {
            asked = Some(gaze_override);
            GdmGreeterReadiness::Ready
        });
        assert_eq!(
            asked,
            Some(false),
            "a profile Gaze did not write must not be held to `system-db:gdm`"
        );

        let mut report = Report::default();
        report_gdm_face_login(&mut report, None, true, |gaze_override| {
            asked = Some(gaze_override);
            GdmGreeterReadiness::Ready
        });
        assert_eq!(asked, Some(true));
    }

    #[test]
    fn an_unreadable_greeter_db_is_never_a_pass() {
        let (level, message, fix) =
            gdm_face_login(Some(true), true, GdmGreeterReadiness::NeedsRoot);
        assert_eq!(level, Level::Warning);
        assert!(message.contains("需要 root 权限"), "{message}");
        assert!(fix.contains("sudo gaze doctor"), "{fix}");
    }

    #[test]
    fn face_login_off_skips_the_greeter_checks() {
        let mut report = Report::default();
        report_gdm_face_login(&mut report, Some(false), false, |_| {
            panic!("the greeter is not checked while face login is off")
        });
        assert_eq!(report.checks[0].level, Level::Off);

        let (level, _, _) = gdm_face_login(Some(false), true, GdmGreeterReadiness::Ready);
        assert_eq!(
            level,
            Level::Warning,
            "a stale compiled db is its own warning"
        );
    }
}
