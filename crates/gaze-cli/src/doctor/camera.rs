// SPDX-FileCopyrightText: 2026 Gundu Labs
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(super) fn detected_source_remedy(
    cameras: &[(String, String)],
    key: &str,
    automatic: Option<&str>,
) -> String {
    let detected: Vec<&str> = cameras
        .iter()
        .filter(|(_, target)| target != gaze_core::config::DEFAULT_RGB_CAMERA)
        .map(|(_, target)| target.as_str())
        .collect();

    if detected.is_empty() {
        return match automatic {
            Some(automatic) => format!(
                "当前未提供 PipeWire 来源。重新连接摄像头，然后将 {key} 设为检测到的来源，或设为 \"{automatic}\" 以便在运行时解析。"
            ),
            None => {
                format!("当前未提供 PipeWire 来源。重新连接摄像头，然后将 {key} 设为检测到的来源。")
            }
        };
    }

    format!(
        "运行 `gaze config` 交互式选择，或将 {key} 设为检测到的来源之一：{}",
        detected
            .iter()
            .map(|target| format!("\"{target}\""))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

pub(super) fn gstreamer_package_hint_for(os_release: &str) -> &'static str {
    match os_family(os_release) {
        Some(OsFamily::Arch) => {
            "使用 `sudo pacman -S gst-plugins-base gst-plugins-good gst-plugin-pipewire` 安装。"
        }
        Some(OsFamily::Debian) => {
            "使用 `sudo apt install gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-pipewire` 安装。"
        }
        Some(OsFamily::Fedora) => {
            "使用 `sudo dnf install gstreamer1-plugins-base gstreamer1-plugins-good pipewire-gstreamer` 安装。"
        }
        Some(OsFamily::Suse) => {
            "使用 `sudo zypper install gstreamer-plugins-base gstreamer-plugins-good gstreamer-plugin-pipewire` 安装。"
        }
        None => "安装此发行版的 GStreamer base、good 和 PipeWire 插件包。",
    }
}

pub(super) fn gstreamer_package_hint() -> &'static str {
    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    gstreamer_package_hint_for(&os_release)
}

pub(super) fn check_gstreamer_plugins(report: &mut Report) -> bool {
    match gaze_vision::camera::missing_camera_elements() {
        Ok(missing) if missing.is_empty() => {
            report.pass(
                "GStreamer 插件",
                "base、JPEG/V4L2 和 PipeWire 摄像头组件可用",
            );
            true
        }
        Ok(missing) => {
            report.error(
                "GStreamer 插件",
                format!("缺少必需的摄像头组件：{}", missing.join(", ")),
                gstreamer_package_hint(),
            );
            false
        }
        Err(err) => {
            report.error(
                "GStreamer 插件",
                format!("无法初始化插件注册表：{err}"),
                gstreamer_package_hint(),
            );
            false
        }
    }
}

pub(super) fn check_cameras(report: &mut Report, config: Option<&Config>, config_from_file: bool) {
    if !check_gstreamer_plugins(report) {
        return;
    }

    let Some(config) = config else {
        return;
    };

    for (system, (rgb_name, ir_name)) in config.cameras.systems().iter().zip(CAMERA_CHECK_NAMES) {
        check_camera_system(report, system, rgb_name, ir_name, config_from_file);
    }
}

const CAMERA_CHECK_NAMES: [(&str, &str); 1 + gaze_core::config::MAX_CAMERA_FALLBACKS] = [
    ("RGB 摄像头", "红外摄像头"),
    ("回退 1 RGB 摄像头", "回退 1 红外摄像头"),
    ("回退 2 RGB 摄像头", "回退 2 红外摄像头"),
    ("回退 3 RGB 摄像头", "回退 3 红外摄像头"),
];

fn check_camera_system(
    report: &mut Report,
    system: &gaze_core::config::CameraConfig,
    rgb_name: &'static str,
    ir_name: &'static str,
    config_from_file: bool,
) {
    let rgb = system.rgb.first();
    if matches!(system.rgb, gaze_core::config::CameraSources::Ordered(_)) && !rgb.is_empty() {
        report.pass(
            rgb_name,
            format!("运行时将按顺序尝试来源 {}，跳过无法打开的来源", system.rgb),
        );
    } else if !rgb.is_empty() {
        match gaze_vision::camera::enumerate_cameras() {
            Ok(cameras) => {
                let detected = cameras
                    .iter()
                    .filter(|(_, target)| target != gaze_core::config::DEFAULT_RGB_CAMERA)
                    .count();
                if rgb == gaze_core::config::DEFAULT_RGB_CAMERA {
                    if detected > 0 {
                        report.pass(
                            rgb_name,
                            format!("通过 PipeWire 可见 {detected} 个彩色摄像头"),
                        );
                    } else {
                        report.warning(
                            rgb_name,
                            "PipeWire 未提供物理彩色摄像头",
                            "请检查摄像头隐私控制，并在本地桌面会话中运行 `gaze config`。",
                        );
                    }
                } else if rgb.starts_with("pipewiresrc target-object=") {
                    if cameras.iter().any(|(_, target)| target == rgb) {
                        report.pass(rgb_name, "已配置的 PipeWire 来源可见");
                    } else {
                        report.error(
                            rgb_name,
                            format!("已配置的来源不可见：{rgb}"),
                            detected_source_remedy(
                                &cameras,
                                "cameras.rgb",
                                Some(gaze_core::config::DEFAULT_RGB_CAMERA),
                            ),
                        );
                    }
                } else if gaze_vision::camera::parse_usb_spec(rgb).is_some() {
                    check_usb_camera(report, rgb_name, "cameras.rgb", rgb, true);
                } else if let Some(name) = gaze_vision::camera::parse_libcamera_spec(rgb) {
                    check_libcamera_camera(report, rgb_name, "cameras.rgb", name);
                } else if rgb.starts_with("/dev/video") {
                    match fs::metadata(rgb) {
                        Ok(metadata) if metadata.file_type().is_char_device() => {
                            report.pass(rgb_name, format!("{rgb} 是字符设备"));
                        }
                        Ok(_) => report.error(
                            rgb_name,
                            format!("{rgb} 不是字符设备"),
                            "将 cameras.rgb 指向 /dev/video* 节点。",
                        ),
                        Err(err) => report.error(
                            rgb_name,
                            format!("无法访问 {rgb}：{err}"),
                            "检查设备路径和权限。",
                        ),
                    }
                } else {
                    report.warning(
                        rgb_name,
                        "已配置自定义 GStreamer 来源，本次只读检查未打开该来源",
                        "运行 `gaze test`，确认自定义来源能输出画面。",
                    );
                }
            }
            Err(err) => report.error(
                rgb_name,
                format!("GStreamer 摄像头枚举失败：{err}"),
                "请确认已安装 GStreamer PipeWire 插件且 PipeWire 正在运行。",
            ),
        }
    }

    let ir = system.ir.trim();
    if ir.is_empty() {
        return;
    }
    if ir.starts_with("/dev/video") {
        match fs::metadata(ir) {
            Ok(metadata) if metadata.file_type().is_char_device() => {
                check_ir_node(report, ir_name, system, ir, config_from_file);
            }
            Ok(_) => report.error(
                ir_name,
                format!("{ir} 不是设备节点"),
                "请选择红外摄像头的 /dev/video* 节点。",
            ),
            Err(err) => report.error(
                ir_name,
                format!("无法访问 {ir}：{err}"),
                "修正 cameras.ir 或重新连接红外摄像头。",
            ),
        }
    } else if ir.starts_with("pipewiresrc target-object=") {
        match gaze_vision::camera::enumerate_ir_cameras() {
            Ok(cameras) => {
                let misrouted = gaze_vision::camera::resolve_node_for(ir, false).and_then(|node| {
                    gaze_vision::camera::misrouted_ir_node(&node).map(|found| (node, found))
                });
                if let Some((node, found)) = misrouted {
                    report_misrouted_ir(report, ir_name, &node, &found);
                } else if cameras.iter().any(|(_, target)| target == ir) {
                    report.pass(ir_name, "已配置的 PipeWire 来源可见");
                } else {
                    report.error(
                        ir_name,
                        format!("已配置的来源不可见：{ir}"),
                        detected_source_remedy(&cameras, "cameras.ir", None),
                    );
                }
            }
            Err(err) => report.error(
                ir_name,
                format!("GStreamer 红外摄像头枚举失败：{err}"),
                "请确认 PipeWire 正在运行且已连接红外设备。",
            ),
        }
    } else if gaze_vision::camera::parse_usb_spec(ir).is_some() {
        check_usb_camera(report, ir_name, "cameras.ir", ir, false);
    } else if let Some(name) = gaze_vision::camera::parse_libcamera_spec(ir) {
        check_libcamera_camera(report, ir_name, "cameras.ir", name);
    } else {
        report.warning(
            ir_name,
            "已配置自定义 GStreamer 来源，本次只读检查未打开该来源",
            "运行 `gaze test`，确认红外来源能输出画面。",
        );
    }

    if system.emitter_enabled {
        check_i2c_emitter(report, ir);
    }
}

fn report_misrouted_ir(
    report: &mut Report,
    ir_name: &'static str,
    node: &str,
    found: &gaze_vision::camera::MisroutedIrNode,
) {
    let greyscale = &found.greyscale_node;
    report.warning(
        ir_name,
        format!(
            "{node} 提供 {}，但不提供灰度格式；同一摄像头的 {greyscale} 提供灰度格式，因此 cameras.ir 可能指向彩色摄像头",
            found.formats.join(", ")
        ),
        format!(
            "请将 cameras.ir 设为 \"{greyscale}\"（或在 `gaze config` 中选择其 PipeWire 源），重启 gazed 后重新录入，因为通过 {node} 采集的红外模板来自彩色摄像头。"
        ),
    );
}

fn check_ir_node(
    report: &mut Report,
    ir_name: &'static str,
    cameras: &gaze_core::config::CameraConfig,
    node: &str,
    config_from_file: bool,
) {
    if gaze_vision::camera::is_physical_node(node) {
        match gaze_vision::camera::misrouted_ir_node(node) {
            Some(found) => report_misrouted_ir(report, ir_name, node, &found),
            None => report.pass(ir_name, format!("{node} 是字符设备")),
        }
        return;
    }
    if !config_from_file {
        // The daemon's D-Bus config cannot carry the file-only provenance keys, so their
        // absence proves nothing when the config file itself was unreadable.
        report.warning(
            ir_name,
            format!("{node} 是虚拟设备，无法验证其桥接来源"),
            "未检查配置文件（参见上方配置检查），因此无法验证 cameras.ir_source_marker。",
        );
        return;
    }
    if let Err(err) = cameras.validate_ir_bridge_source() {
        report.error(
            ir_name,
            format!("{node} 是虚拟设备，其桥接来源无效：{err:#}"),
            "请修正配置文件中的 cameras.ir_source_marker 和 cameras.ir_source_driver。",
        );
        return;
    }
    let Some(bridge) = cameras.ir_bridge_source() else {
        report.error(
            ir_name,
            format!("{node} 是虚拟摄像头，认证时拒绝打开"),
            "如果此节点由特权用户空间桥接提供，请将 cameras.ir_source_marker 设为 root 所有的标记文件，其中应记录物理 /dev/video* 来源（可用 cameras.ir_source_driver 限定驱动），或将 cameras.ir 指向物理节点。",
        );
        return;
    };
    if let Err(err) = fs::File::open(bridge.marker)
        && err.kind() == std::io::ErrorKind::PermissionDenied
    {
        // A root-owned 0600 marker satisfies the trust rules but cannot be
        // verified by an unprivileged doctor.
        report.warning(
            ir_name,
            format!("当前用户无法读取桥接标记 {}", bridge.marker),
            "请运行 `sudo gaze doctor` 验证桥接来源。",
        );
        return;
    }
    match gaze_vision::camera::check_bridge_marker(node, &bridge) {
        Ok(_) if gaze_vision::camera::node_grants_untrusted_write(node) => report.error(
            ir_name,
            format!("非特权用户可写入 {node}，因此认证时拒绝使用"),
            "录制的视频可能被回放至桥接节点。请限制其权限（移除 uaccess 标签，使用 root:video 0660）。",
        ),
        Ok(source) => report.pass(
            ir_name,
            format!(
                "桥接标记 {} 确认物理来源为 {source}",
                bridge.marker
            ),
        ),
        Err(err) => report.error(
            ir_name,
            format!("{node} 的桥接来源验证失败：{err:#}"),
            "请确认桥接服务正在运行，并已写入配置指定的标记文件。",
        ),
    }
}

fn check_usb_camera(
    report: &mut Report,
    check: &'static str,
    key: &str,
    source: &str,
    want_color: bool,
) {
    let kind = if want_color { "彩色" } else { "红外" };
    if let Some(node) = gaze_vision::camera::resolve_node_for(source, want_color) {
        report.pass(check, format!("{source} 对应{kind}节点 {node}"));
    } else if gaze_vision::camera::camera_disconnected(source, want_color, false) {
        report.error(
            check,
            format!("{source} 未连接"),
            format!("请重新连接摄像头或修正 {key}。"),
        );
    } else if running_as_root() {
        report.error(
            check,
            format!("{source} 已连接，但没有可用的{kind}节点"),
            format!("请用 `v4l2-ctl --list-devices` 检查设备，并修正 {key}。"),
        );
    } else {
        report.warning(
            check,
            format!("{source} 已连接，但无法读取其{kind}节点"),
            "请运行 `sudo gaze doctor` 检查摄像头。",
        );
    }
}

fn check_libcamera_camera(report: &mut Report, check: &'static str, key: &str, name: &str) {
    if gaze_vision::camera::libcamera_camera_names()
        .iter()
        .any(|camera| camera == name)
    {
        report.pass(check, format!("libcamera 已列出 {name}"));
    } else {
        report.error(
            check,
            format!("libcamera 未列出名为 {name:?} 的摄像头"),
            format!(
                "请关闭其他占用摄像头的程序、安装 libcamera GStreamer 插件，或将 {key} 设为 `cam --list` 中的名称。"
            ),
        );
    }
}

pub(super) fn check_i2c_emitter(report: &mut Report, ir: &str) {
    let Some(node) = gaze_vision::camera::resolve_node(ir) else {
        return;
    };
    match gaze_core::ir::i2c::I2cEmitter::diagnose(&node) {
        None => {}
        Some(Ok(emitter)) => report.pass(
            "红外发射器",
            format!("{} 匹配 {} 上的 {node}", emitter.name(), emitter.bus()),
        ),
        Some(Err(reason)) => report.warning(
            "红外发射器",
            format!("{node} 的 I2C 发射器配置不适用：{reason}"),
            "加载 i2c-dev 模块，确认红外桥接正在运行且已绑定传感器驱动。在此之前，认证将继续在无照明状态下进行。",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gstreamer_plugin_remedies_use_distro_package_names() {
        for (os_release, packages) in [
            (
                "ID=omarchy\nID_LIKE=arch\n",
                [
                    "gst-plugins-base",
                    "gst-plugins-good",
                    "gst-plugin-pipewire",
                ],
            ),
            (
                "ID=ubuntu\nID_LIKE=debian\n",
                [
                    "gstreamer1.0-plugins-base",
                    "gstreamer1.0-plugins-good",
                    "gstreamer1.0-pipewire",
                ],
            ),
            (
                "ID=fedora\n",
                [
                    "gstreamer1-plugins-base",
                    "gstreamer1-plugins-good",
                    "pipewire-gstreamer",
                ],
            ),
            (
                "ID=opensuse-tumbleweed\nID_LIKE=suse\n",
                [
                    "gstreamer-plugins-base",
                    "gstreamer-plugins-good",
                    "gstreamer-plugin-pipewire",
                ],
            ),
        ] {
            let hint = gstreamer_package_hint_for(os_release);
            for package in packages {
                assert!(hint.contains(package), "{hint:?} does not name {package}");
            }
        }
    }

    #[test]
    fn camera_remedy_lists_detected_sources() {
        let cameras = vec![
            (
                "主摄像头".to_string(),
                gaze_core::config::DEFAULT_RGB_CAMERA.to_string(),
            ),
            (
                "Integrated Camera".to_string(),
                "pipewiresrc target-object=v4l2_input.pci-0000_00_14_0".to_string(),
            ),
        ];

        let remedy = detected_source_remedy(
            &cameras,
            "cameras.rgb",
            Some(gaze_core::config::DEFAULT_RGB_CAMERA),
        );
        assert!(remedy.contains("cameras.rgb"), "{remedy}");
        assert!(
            remedy.contains("\"pipewiresrc target-object=v4l2_input.pci-0000_00_14_0\""),
            "the detected source must be quoted verbatim for copy-paste: {remedy}"
        );
        assert!(
            !remedy.contains("\"primary\""),
            "the primary pseudo-source is not a selectable node: {remedy}"
        );
    }

    #[test]
    fn camera_remedy_only_offers_primary_where_it_is_valid() {
        let none_detected = vec![(
            "主摄像头".to_string(),
            gaze_core::config::DEFAULT_RGB_CAMERA.to_string(),
        )];

        let rgb = detected_source_remedy(
            &none_detected,
            "cameras.rgb",
            Some(gaze_core::config::DEFAULT_RGB_CAMERA),
        );
        assert!(rgb.contains("cameras.rgb"), "{rgb}");
        assert!(rgb.contains("\"primary\""), "{rgb}");

        let ir = detected_source_remedy(&[], "cameras.ir", None);
        assert!(ir.contains("cameras.ir"), "{ir}");
        assert!(
            !ir.contains("primary"),
            "cameras.ir has no primary fallback: {ir}"
        );
    }
}
