<!-- SPDX-FileCopyrightText: 2026 Gundu Labs -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 安装中文版

从 [Gaze 中文版发行页](https://github.com/zxaBinbina/gaze-zh/releases/latest) 下载与你的系统及 CPU 架构匹配的压缩包。自 `v0.6.2-zh.2` 起，全部组件采用独立包名，避免被系统升级为官方组件。

## 软件包与升级

| 组件 | 中文版包名 | 旧组件包名 |
| --- | --- | --- |
| 主程序、CLI、PAM | `gaze-zh` | `gaze` |
| 图形界面 | `gaze-zh-gui` | `gaze-gui` |
| KDE Plasma | `gaze-zh-kde` | `gaze-kde` |
| GNOME | `gaze-zh-gnome-extension` | `gaze-gnome-extension` |
| Cinnamon | `gaze-zh-cinnamon-extension` | `gaze-cinnamon-extension` |
| Hyprlock | `gaze-zh-hyprlock` | `gaze-hyprlock` |
| Omarchy | `gaze-zh-omarchy` | `gaze-omarchy` |

核心包必装，GUI 和桌面组件按需要选择。新包声明替换及冲突旧包，不提供旧包名。升级时同时选择核心包和已安装的组件。程序仍使用 `gaze`、`gaze-gui`、`gaze-kde-pam` 和 `gaze-omarchy` 命令；人脸模板、配置路径和认证接口兼容，无需清空数据。

RPM 更名事务会保留 KDE 的锁屏禁用、登录启用选择，以及 GNOME 的 GDM 覆盖设置。DEB 升级后运行 `gaze doctor` 检查桌面集成，如需恢复 KDE 登录认证，运行 `sudo gaze-kde-pam enable-login`。

Omarchy 用户先在已解锁桌面运行 `gaze-omarchy disable`，升级后再运行 `gaze-omarchy enable`。旧包的卸载脚本会保护仍在使用的锁屏插件。

## 支持的发行包

| 系统 | 架构 | 格式 |
| --- | --- | --- |
| Ubuntu 24.04 | amd64、arm64 | DEB |
| Linux Mint 22 | amd64，使用 Ubuntu 24.04 包 | DEB |
| Fedora 44、45 | x86_64、aarch64 | RPM |
| openSUSE Tumbleweed | x86_64 | RPM |
| Arch Linux | x86_64 | pkg.tar.zst |

Fedora 与 openSUSE 的 RPM 依赖及 PAM 配置不同，请按系统选择。Ubuntu 24.04 包不保证适用于其他 Debian 或 Ubuntu 版本。没有匹配包时，安装器会停止并显示本指南。OSTree 系统请按系统的分层软件包流程安装，自动安装器暂不支持。

## 通过 APT 或 DNF 安装与更新 {#repositories}

[中文版软件源](https://zxabinbina.github.io/gaze-zh/) 对外公开，无需 GitHub 账号。APT 支持 Ubuntu 24.04（amd64、arm64）和 Linux Mint 22（amd64），DNF 支持 Fedora 44、45（x86_64、aarch64）。请勿在其他系统上强制套用这些源。

首次配置需要 `curl`、`gpg`、`gpgv` 和管理员权限。以下命令下载并运行[配置脚本](https://github.com/zxaBinbina/gaze-zh/blob/main/packaging/repositories/setup.sh)，只添加软件源，不安装软件或修改 PAM。公钥指纹为 `42EB FFF8 6B0D 0E51 E3B8 F1D1 703B 1A76 B7B9 2FD5`。脚本会验证源配置签名，APT 校验索引及包校验和，DNF 校验索引和各 RPM 的签名。

```sh
curl -fsSLO https://zxabinbina.github.io/gaze-zh/setup.sh && sh setup.sh
```

### Ubuntu 24.04 和 Linux Mint 22

```sh
sudo apt update
sudo apt install gaze-zh gaze-zh-gui
```

以后运行 `sudo apt update && sudo apt upgrade` 随系统升级；仅下载核心包用 `apt download gaze-zh`。如需停用源，删除 `/etc/apt/sources.list.d/gaze-zh.sources` 和 `/etc/apt/keyrings/gaze-zh.asc` 后运行 `sudo apt update`。

### Fedora 44 和 45

**使用 GNOME 从 0.7.0-1 或更早版本升级时**，旧包的清理脚本仍可能导致桌面退出。请先保存工作、注销桌面，再按 Ctrl+Alt+F3 切换到文本控制台登录并升级。

```sh
sudo dnf install gaze-zh gaze-zh-gui
```

以后运行 `sudo dnf upgrade --refresh 'gaze-zh*'` 更新已安装的组件；仅下载核心包用 `dnf download gaze-zh`。如需停用源，删除 `/etc/yum.repos.d/gaze-zh.repo` 和 `/etc/pki/rpm-gpg/gaze-zh.asc`。安装 RPM 后用 `authselect current` 查看当前配置。保留密码登录，不要强制替换已有的自定义配置或域账户后端。

只需命令行时省略 `gaze-zh-gui`。桌面集成请在安装命令中追加上表对应包名，例如 KDE 用户追加 `gaze-zh-kde`。已有独立包名的手动安装用户也可以直接添加源并升级。停用源不会卸载已安装的软件。

## 硬件要求

x86_64 的推理运行时需要 AVX2，ARM64 不受此限制。默认的人脸模板加密需要可用的 TPM 2.0；新安装时如果 TPM 无法使用，后台服务会保持停止。可在固件中启用 TPM，或明确在 `/etc/gaze/config.toml` 中设置 `[storage] encrypt_templates = false`，接受未加密的存储。已有设置不会由包名更改重置。

## 自动安装器

```sh
curl -fsSL https://zxabinbina.cc.cd/projects/gaze/install.sh | sh
```

安装器按系统和架构匹配最新中文发行包，并显示组件菜单。检测到的桌面只用于标记推荐选项，最终由你选择。最后一项为“不安装 GUI，仅安装命令行”。在无终端环境下明确指定组件：

```sh
curl -fsSL https://zxabinbina.cc.cd/projects/gaze/install.sh | sh -s -- --profile=kde
curl -fsSL https://zxabinbina.cc.cd/projects/gaze/install.sh | sh -s -- --profile=cli
```

可选方案为 `kde`、`gnome`、`cinnamon`、`hyprlock`、`omarchy`、`gui` 和 `cli`。`--yes` 不会自动选择桌面组件；`--dry-run` 只检查，不安装。`--no-pam` 在安装前写入 PAM 自动配置禁用标记。安装器校验压缩包和组件文件的 SHA256，并兼容旧发行版的组件文件名。

## 手动安装

解压后在包内目录运行：

```sh
sha256sum -c SHA256SUMS
```

按包内中文 `README.md` 的准确文件名安装。以下以 Fedora 的 KDE 方案为例：

```sh
sudo dnf install ./gaze-zh-0.7.0-3.x86_64.rpm ./gaze-zh-gui-0.7.0-3.x86_64.rpm ./gaze-zh-kde-0.7.0-3.x86_64.rpm
```

Ubuntu 用 `sudo apt install ./<文件名>.deb`，openSUSE 用 `sudo zypper install ./<文件名>.rpm`，Arch 用 `sudo pacman -U ./<文件名>.pkg.tar.zst`。每次选择当前需要的组件，不要一次安装全部桌面集成。

## 桌面集成

KDE Plasma 6 安装 `gaze-zh-kde` 后，可在系统设置搜索 Gaze，或运行 `kcmshell6 kcm_gaze`。锁屏和登录分别控制：

```sh
sudo gaze-kde-pam enable
sudo gaze-kde-pam enable-login
```

Ubuntu 24.04 等较旧 KDE 环境使用打开 GTK 应用的设置入口。GNOME 与 Cinnamon 安装相应扩展后，在扩展设置中启用锁屏人脸认证；GDM 初始登录是独立选项。参见 [GNOME](/guide/gnome)、[Cinnamon](/guide/cinnamon) 和 [KDE](/guide/kde) 指南。

Hyprlock 使用 `hyprlock-gaze` 或 `hyprlock-gaze-simultaneous` PAM 服务，参见 [Hyprland 指南](/guide/hyprland)。Omarchy 组件要求已有兼容的 Omarchy 环境，安装后以普通用户运行 `gaze-omarchy enable`，参见 [Omarchy 指南](/guide/omarchy)。

## 继续设置

安装或升级后重新登录或重启，然后以桌面用户运行：

```sh
gaze setup
gaze doctor
gaze test --verbose
```

GUI 通过 `gaze-gui` 启动。录入人脸、修改配置会请求管理员授权。若服务未启动，运行 `systemctl status gazed` 和 `journalctl -u gazed` 查找原因；参见 [故障排查](/guide/troubleshooting)。

## Nix 和源码构建

本仓库的 Nix 软件包也使用 `gaze-zh` 前缀，原有 flake 属性名与 `services.gaze` 配置入口保持兼容。源码构建、PAM 依赖边界和测试流程参见 [开发指南](/guide/development)。

## 0.7.0 的服务管理

本版保留中文独立包名，并同步上游 dinit 支持。软件包按当前初始化系统接入 `gazed`；dinit 服务文件位于 `/usr/lib/dinit.d/gazed`，日志位于 `/var/log/gazed.log`。使用 dinit 时可运行 `sudo dinitctl --system restart gazed` 应用文件配置，使用 systemd 时运行 `sudo systemctl restart gazed`。`gaze doctor` 会根据当前系统给出对应命令。

模板密钥不可用或配置无效时，后台服务保持停止，修正原因后再重启。升级后请运行 `gaze doctor` 检查当前摄像头与桌面认证入口。
