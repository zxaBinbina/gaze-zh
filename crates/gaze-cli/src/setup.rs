// SPDX-FileCopyrightText: 2026 Gundu Labs
// SPDX-License-Identifier: GPL-3.0-or-later

use console::Term;
use dialoguer::{Confirm, Input, Select, theme::Theme};
use gaze_core::{config::Config, dbus::GazeProxy};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

/// Read a frame without enrolling or changing settings. Release the camera before continuing.
pub async fn check_cameras(config: &Config) -> anyhow::Result<()> {
    let cameras = config.cameras.clone();
    anyhow::ensure!(
        !cameras.rgb.is_empty() || !cameras.ir.is_empty(),
        "尚未选择摄像头。请在设置中选择彩色或红外摄像头"
    );
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let mut worker = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        use gaze_vision::camera::Camera;
        if !cameras.rgb.is_empty() {
            let mut camera = Camera::open_rgb(&cameras.rgb)?;
            anyhow::ensure!(
                camera.next_interruptible(&worker_stop).is_some(),
                "未收到彩色摄像头画面"
            );
        }
        if !cameras.ir.is_empty() && !worker_stop.load(Ordering::Relaxed) {
            let mut camera = Camera::open_ir(&cameras.ir, cameras.ir_frame_size())?;
            anyhow::ensure!(
                camera.next_interruptible(&worker_stop).is_some(),
                "未收到红外摄像头画面"
            );
        }
        Ok(())
    });
    let result = tokio::time::timeout(Duration::from_secs(10), &mut worker).await;
    stop.store(true, Ordering::Relaxed);
    match result {
        Ok(result) => result??,
        Err(_) => anyhow::bail!("摄像头检查超时。请关闭其他使用摄像头的应用并检查隐私挡板"),
    }
    Ok(())
}

pub async fn run(proxy: &GazeProxy<'_>) -> anyhow::Result<()> {
    let theme = crate::i18n::ChineseTheme::default();
    let user = crate::get_current_user();
    println!("Gaze 首次设置\n1. 检查摄像头  →  2. 录入  →  3. 测试  →  4. 检查桌面集成");
    let mut delay_offered = false;
    loop {
        let (mut config, support) =
            gaze_core::dbus::load_config_with_keyring_from_daemon(proxy).await?;
        let offer = !delay_offered && start_delay_helps(&config, &current_desktop());
        delay_offered |= offer;
        if offer
            && Confirm::with_theme(&theme)
                .with_prompt("锁屏后等待 3 秒，留出离开摄像头的时间")
                .default(true)
                .interact()?
        {
            proxy.authorize_settings().await?;
            config.auth.start_delay_ms = 3000;
            config.auth.start_delay_scope = "screen_lock".into();
            gaze_core::dbus::apply_config_with_keyring_to_daemon(proxy, &config).await?;
            println!("✓ 锁屏延迟已保存；sudo 和登录提示仍立即开始认证。");
        }
        println!(
            "彩色摄像头：{} | 红外：{}",
            config.cameras.rgb,
            if config.cameras.ir.is_empty() {
                "无"
            } else {
                &config.cameras.ir
            }
        );
        let result = crate::run_busy(
            "正在检查摄像头",
            "正在检查所选摄像头是否能输出画面…".into(),
            crate::tui::Tone::Info,
            false,
            check_cameras(&config),
        )
        .await?;
        if let Err(error) = &result {
            eprintln!("摄像头检查：{error}。红外访问可能需要后台服务；录入时会再次检查。");
        }
        match Select::with_theme(&theme)
            .with_prompt("摄像头设置")
            .items(["继续录入", "在设置中选择摄像头", "退出设置"])
            .default(if result.is_ok() { 0 } else { 1 })
            .interact_opt()?
        {
            Some(0) => break,
            Some(1) => {
                proxy.authorize_settings().await?;
                crate::configure::run_config_wizard(&Term::stdout(), proxy, config, support).await?
            }
            _ => return Ok(()),
        }
    }
    let faces = match proxy.list_faces(&user).await {
        Ok(faces) => faces,
        Err(err) if gaze_core::dbus::dbus_is_file_not_found(&err) => Vec::new(),
        Err(err) => anyhow::bail!(
            "无法列出已录入的人脸：{}",
            gaze_core::dbus::dbus_error_message(&err)
        ),
    };
    let has_faces = faces.iter().any(|(_, templates, _, _)| *templates > 0);
    if !has_faces
        || Confirm::with_theme(&theme)
            .with_prompt("录入另一份人脸档案")
            .default(false)
            .interact()?
    {
        let suggested = if faces.is_empty() {
            "default".to_string()
        } else {
            (2..)
                .map(|n| format!("face-{n}"))
                .find(|name| !faces.iter().any(|face| &face.0 == name))
                .unwrap()
        };
        let name: String = Input::with_theme(&theme)
            .with_prompt("档案名称")
            .default(suggested)
            .validate_with(|name: &String| {
                if name.trim().is_empty() || faces.iter().any(|face| face.0 == name.trim()) {
                    Err("请使用尚未使用且非空的档案名称")
                } else {
                    Ok(())
                }
            })
            .interact_text()?;
        crate::handle_enroll(proxy, &user, name.trim(), 0, false, false).await?;
    }
    let recognized = test_recognition(proxy, &theme, &user).await?;
    println!("正在检查桌面集成…");
    let healthy = crate::doctor::run(&user, false, crate::doctor::Output::Human).await?;
    println!("{}", conclusion(recognized, healthy)?);
    Ok(())
}

fn current_desktop() -> String {
    format!(
        "{} {}",
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        std::env::var("DESKTOP_SESSION").unwrap_or_default()
    )
    .to_ascii_lowercase()
}

fn start_delay_helps(config: &Config, desktop: &str) -> bool {
    config.auth.start_delay_ms == 0
        && ["kde", "plasma", "hyprland"]
            .iter()
            .any(|name| desktop.contains(name))
}

async fn test_recognition(
    proxy: &GazeProxy<'_>,
    theme: &dyn Theme,
    user: &str,
) -> anyhow::Result<bool> {
    loop {
        match crate::handle_test(proxy, user, false, false, false).await {
            Ok(crate::TestOutcome::Recognized) => return Ok(true),
            Ok(crate::TestOutcome::Failed) => {}
            Ok(crate::TestOutcome::Cancelled) => crate::print_error("已取消人脸测试"),
            Err(error) => crate::print_error(&format!("{error:#}")),
        }
        let choice = Select::with_theme(theme)
            .with_prompt("人脸测试未通过")
            .items(["重试", "继续检查桌面集成"])
            .default(0)
            .interact_opt()?;
        if choice != Some(0) {
            return Ok(false);
        }
    }
}

fn conclusion(recognized: bool, healthy: bool) -> anyhow::Result<&'static str> {
    match (recognized, healthy) {
        (true, true) => {
            Ok("识别正常。锁屏前请阅读上方桌面集成说明；登录和密钥环解锁是独立的可选设置。")
        }
        (true, false) => {
            anyhow::bail!("识别正常，但设置仍需处理。请解决上方检查发现的问题，再运行 gaze setup")
        }
        (false, true) => anyhow::bail!(
            "桌面集成已就绪，但人脸测试未通过。请运行 gaze test --verbose 查看详情，或运行 gaze refine-face PROFILE 补充采集样本"
        ),
        (false, false) => anyhow::bail!(
            "人脸测试未通过，设置仍需处理。请解决上方检查发现的问题，再运行 gaze setup"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_succeeds_only_when_the_face_test_and_every_check_pass() {
        assert!(conclusion(true, true).is_ok());
        for (recognized, healthy) in [(true, false), (false, true), (false, false)] {
            let error = conclusion(recognized, healthy).unwrap_err().to_string();
            assert_eq!(error.contains("识别正常"), recognized, "{error}");
        }
    }

    #[test]
    fn the_start_delay_is_offered_only_where_the_locker_scans_at_once() {
        let mut config = Config::default();
        assert!(start_delay_helps(&config, "kde plasma"));
        assert!(start_delay_helps(&config, "hyprland "));
        assert!(!start_delay_helps(&config, "gnome gnome"));
        config.auth.start_delay_ms = 3000;
        assert!(!start_delay_helps(&config, "kde plasma"));
    }

    #[tokio::test]
    async fn camera_check_rejects_an_empty_configuration() {
        let mut config = Config::default();
        config.cameras.rgb = "".into();
        config.cameras.ir.clear();
        let error = check_cameras(&config).await.unwrap_err();
        assert!(error.to_string().contains("尚未选择摄像头"));
    }
}
