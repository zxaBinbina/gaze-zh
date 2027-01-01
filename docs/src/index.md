---
layout: home

hero:
  name: "Gaze 中文版"
  text: "Linux 本地人脸认证"
  tagline: 使用摄像头登录、解锁屏幕或确认 sudo 操作。人脸识别和活体检测在本机完成。
  image:
    src: /favicon.svg
    alt: Gaze 图标
  actions:
    - theme: brand
      text: 快速开始
      link: /main/guide/getting-started
    - theme: alt
      text: 安装与更新
      link: /main/guide/installation
    - theme: alt
      text: GitHub
      link: https://github.com/zxaBinbina/gaze-zh

features:
  - title: 首次设置
    details: 安装 Gaze，启动后台，录入人脸并在终端测试认证。
    link: /main/guide/getting-started
    linkText: 开始设置
  - title: 桌面登录
    details: 为 GNOME、KDE Plasma、Hyprland 的 hyprlock 或使用 PAM 的登录管理器配置人脸解锁。
    link: /main/guide/gnome
    linkText: 配置桌面认证
  - title: PAM 集成
    details: 为 sudo 和其他通过 PAM 认证的程序启用人脸认证。
    link: /main/guide/pam
    linkText: 阅读 PAM 指南
  - title: 命令行与图形界面
    details: 在终端或 GTK 应用中管理人脸、测试识别和调整设置。
    link: /main/guide/cli
    linkText: 查看命令行指南
  - title: 本地处理
    details: 人脸模板保存在本机。后台在本地执行识别，通过 DBus 与命令行、图形界面和 PAM 模块通信。
    link: /main/guide/how-it-works
    linkText: 了解工作原理
  - title: 故障排查
    details: 解决摄像头选择、后台启动、DBus 权限、PAM 锁定及模型问题。
    link: /main/guide/troubleshooting
    linkText: 排查问题
---

<!-- SPDX-FileCopyrightText: 2026 Gundu Labs -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
