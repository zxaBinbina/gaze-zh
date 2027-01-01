<!-- SPDX-FileCopyrightText: 2026 Gundu Labs -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Omarchy

`gaze-zh-omarchy` 为 Omarchy 的 Quickshell 锁屏提供独立的人脸、密码和指纹 PAM 会话。扫描期间可以输入密码，人脸识别失败时屏幕保持锁定。

Gaze 支持 Omarchy **4.6.0 至 4.6.3**。启用前会校验 shell 文件。更早使用 hyprlock 的版本请参阅 [Hyprland 指南](/guide/hyprland)。

插件无法在 Omarchy 4.5.x 和 4.0.x 上加载。如果旧版已启用 Gaze 锁屏，请先升级 Omarchy，再更新 `gaze-zh-omarchy`；也可先运行 `gaze-omarchy disable` 恢复原版锁屏。

## 安装与启用 {#install-and-enable}

在[安装器](/guide/installation)中选择 Omarchy 组件，或手动安装匹配的 `gaze-zh` 和 `gaze-zh-omarchy`。在已解锁的桌面以普通用户运行以下命令，无需 sudo。已有档案和摄像头、安全设置会继续使用，无需重复录入。

```bash
gaze config
gaze add-face default
gaze test
gaze-omarchy enable
gaze-omarchy doctor
```

在日常使用距离按提示转动头部。启用时，程序检查桌面已解锁、密码 PAM 服务已配置，并将 `/usr/share/gaze/omarchy` 链接到当前用户的插件目录。程序重新扫描插件，找到 `com.gundulabs.gaze.lock` 后启用它并重启 shell。如果已使用其他自定义锁屏插件，请先禁用。目标位置已有的无关目录会保留。

## 锁屏行为 {#lock-behavior}

- 锁屏生效三秒后自动扫描一次，给你留出离开的时间。若在此期间挂起（例如合盖），改为恢复后半秒扫描。
- 唤醒由锁屏程序关闭的显示器时会再尝试一次。亮屏期间移动鼠标不会连续触发扫描。
- 密码框为空时按回车重试，按 Esc 取消等待或正在进行的扫描。输入密码会取消排队的自动扫描。
- 识别期间可以输入密码。后台会处理启动延迟与备用摄像头。超过 60 秒仍未结束时，插件会停止本次尝试。
- 尝试期间屏幕保持点亮，人脸和密码错误分开显示。
- 开启 `auth.require_confirmation_lock_screen` 后，人脸匹配还需按回车确认。插件仅响应 Gaze 的确认提示，不向人脸会话传送密码。收到 PAM 成功响应后才会解锁。

若已录入的人脸仍在画面内，延迟结束后可能立即解锁。需要主动确认时请在 `gaze config` 中启用上述选项。界面等待时间与后台启动延迟叠加。

## 认证边界 {#authentication-boundary}

插件使用组件提供的 `/etc/pam.d/gaze-omarchy-face`。只有 `pam_gaze.so` 成功时才能通过。未录入、后台错误和 `PAM_IGNORE` 均由 `pam_deny.so` 拒绝。账户被 `pam_faillock` 锁定时也会禁止人脸认证，但[人脸失败不计入密码失败次数](/guide/pam#face-only-gdm-lockout)。该服务不包含密码认证栈。就绪检查只通过系统总线调用 `HasEnrolledFaces`，不会开启摄像头或验证人脸。

识别、活体检测、模板存储、远程会话检查和合盖策略由系统后台负责。sudo 和 polkit 使用 [PAM 集成](/guide/pam)。RGB 和红外摄像头遵循 Gaze 设置。红外摄像头本身不提供深度信息，实际识别和防伪能力取决于设备、录入质量与策略，无法保证达到 Windows Hello 或 Face ID 的水平。

## 更新与诊断 {#updates-and-diagnosis}

```bash
gaze doctor
gaze-omarchy doctor
```

以上检查只读。Omarchy 诊断会核对宿主文件指纹、专用 PAM 规则及所有权、录入状态、插件启用状态和正在运行的锁屏插件标识及版本。Omarchy 会隐藏认证服务，因此不能依赖公开服务表中的 `active` 标记。

升级前先在已解锁桌面运行 `gaze-omarchy disable`，升级后运行 `gaze-omarchy enable`。如果 Omarchy 升级更改了 shell 文件，兼容性检查会报告差异并停止扫描。请用密码解锁，更新组件后重新启用。

## 禁用与卸载 {#disable-and-uninstall}

在已解锁桌面运行：

```bash
gaze-omarchy disable
```

程序会恢复 `omarchy.lock`、重启 shell，检查密码 PAM 已就绪且 Gaze 已退出锁屏，再移除软件包管理的符号链接。其他 Gaze 客户端仍可使用已录入的数据。

所有桌面用户都应先禁用插件，再卸载共享的 `gaze-zh-omarchy` 软件包。卸载保护检查默认的 `/home/*/.config` 和 `/root/.config`，自定义 `XDG_CONFIG_HOME` 的用户须自行禁用。`gaze uninstall` 会先恢复当前用户的锁屏，恢复失败时停止卸载。
