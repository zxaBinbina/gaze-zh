<!-- SPDX-FileCopyrightText: 2026 Gundu Labs -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 硬件加速

标准版 Gaze 支持 Intel OpenVINO（NPU、GPU 或 CPU）与 AMD Ryzen AI/Vitis AI（NPU）。默认使用 CPU，无需额外配置。使用加速器时请先安装匹配的驱动和厂商运行库，无需重新编译 Gaze 或更换客户端。

## 配置 Intel 加速 {#intel-setup}

安装发行版提供的 NPU 固件、内核驱动 `intel_vpu` 和用户态 Level Zero 驱动。Fedora 可运行以下命令。


```bash
sudo dnf install intel-npu-driver oneapi-level-zero intel-npu-firmware
```

其他发行版请参阅 [Intel Linux NPU 驱动说明](https://github.com/intel/linux-npu-driver)。将支持 OpenVINO 的 ONNX Runtime（1.21 或更新版本）安装到 root 拥有的目录，例如 `/opt/onnxruntime-openvino`，然后[注册](#register-a-runtime)为 `openvino`。

## 配置 AMD 加速 {#amd-setup}

[AMD Linux 指南](https://ryzenai.docs.amd.com/en/latest/linux.html)中的 Ryzen AI 1.9 面向 Strix Point 及更新处理器，驱动包针对 Ubuntu 24.04，未列出其他 Linux 发行版。按指南将 XRT/NPU 驱动和 Ryzen AI SDK 安装在 root 拥有的系统目录，例如 `/opt/ryzen-ai`。将运行库[注册](#register-a-runtime)为 `vitis`，库路径应包含 `/opt/xilinx/xrt/lib`。

Ryzen AI 能[将 FP32 模型编译为 BF16](https://ryzenai.docs.amd.com/en/latest/model_quantization.html)。Gaze 使用已有的 ONNX 模型，将符号输入维度固定为实际图像大小。模型编译、算子支持与数值精度仍需在对应的 NPU 和 SDK 版本上验证。

### Phoenix 和 Hawk Point（XDNA 1） {#phoenix-and-hawk-point-xdna-1}

即使 `amdxdna` 和 XRT 工作正常，Gaze 也不支持 Ryzen 7 7840HS、8840HS 等 Phoenix 和 Hawk Point 处理器中的第一代 XDNA NPU。[AMD 在这些 NPU 上只支持 INT8 模型](https://ryzenai.docs.amd.com/en/latest/relnotes.html)，而 Gaze 依赖 BF16 编译，AMD 的 Linux 版本也未覆盖这些设备。改用 INT8 模型还需重新验证识别与活体检测精度。

`auto` 会跳过这些设备；没有其他受支持的 NPU 时改用 CPU。`gaze doctor` 也会提示设备不受支持。

## 注册运行库 {#register-a-runtime}

`gazed` 从 `/usr/lib/gaze/runtimes/<provider>` 加载厂商运行库，`<provider>` 为 `openvino` 或 `vitis`。目录内应有两个条目：

- `libonnxruntime.so` 指向厂商 ONNX Runtime 动态库的符号链接。
- `library-path` 记录 SDK 其他共享库的绝对目录，用冒号分隔。

以 AMD 为例：


```bash
sudo mkdir -p /usr/lib/gaze/runtimes/vitis
sudo ln -sf /opt/ryzen-ai/onnxruntime/lib/libonnxruntime.so \
    /usr/lib/gaze/runtimes/vitis/libonnxruntime.so
echo /opt/ryzen-ai/onnxruntime/lib:/opt/xilinx/xrt/lib \
    | sudo tee /usr/lib/gaze/runtimes/vitis/library-path
```

注册后，在 `/etc/gaze/config.toml` 中启用加速：

```toml
[inference]
execution_provider = "auto"
device = "npu"
```

重启后台并确认各模型使用预期后端。通过 `gaze config` 或设置窗口切换后端时，如果需要不同的运行库，后台会自行重启。

```bash
sudo systemctl restart gazed
gaze doctor --benchmark
```

## 配置与恢复 {#configuration-and-recovery}

可明确选择 `openvino/npu` 或 `vitis/npu`。要使用 Intel GPU，请注册 `openvino` 并选择 `openvino/gpu`。自动模式只选择 NPU。图形设置和 `gaze config` 都能选择后端。每个进程只能加载一个 ONNX Runtime，更换厂商时需要重启后台。

自动模式根据 `/sys/class/accel` 和实际绑定的驱动选择设备。`gaze doctor` 会列出检测到的设备及缺少的注册项。运行库缺失或不兼容、驱动不可用、模型编译失败或启动推理检查失败时，后台会回退到 CPU。可用 `gaze doctor --benchmark` 和以下日志命令查看原因：

```bash
journalctl -u gazed -b
```

即使成功启用加速，部分计算仍可能在 CPU 上运行。耗时与后端名称无法反映各算子的实际执行位置或功耗。测试时请在相同模型与设置下与 `cpu/cpu` 对比。

编译缓存位于 `/var/cache/gaze/inference`，按模型内容、运行库标识和版本、内核版本区分。升级驱动或 SDK 后，清理对应厂商的缓存目录 `/var/cache/gaze/inference/<provider>`。首次编译耗时较长。每家厂商仅保留最近使用的三组运行库和内核组合。

运行库及依赖应归 root 所有且禁止其他用户写入，放在服务可见的系统目录中，避开 `/home` 和 `/root`。`gazed` 加载前会验证 ONNX Runtime API，并在线程启动前仅带所选厂商的 `library-path` 重新执行。

恢复 CPU 推理时，在 `gaze config` 中选择 `cpu/cpu` 并重启 `gazed`。NixOS 应使用 Nix 管理驱动和运行库，通过服务环境设置 `ORT_DYLIB_PATH` 与 `LD_LIBRARY_PATH`，推理配置相同。`/usr/lib/gaze/runtimes` 适用于传统发行包。

## 硬件验证 {#hardware-validation}

对每家厂商分别验证两种模型质量、RGB 和红外识别、MiniFASNet 活体检测以及启用时的眼睛状态模型。记录预热、冷启动和缓存启动表现，以及各模型的平均延迟和第 95 百分位延迟。用有代表性的真实与伪造样本同 CPU 结果比较，包括启用加速前录入的档案。未经验证请保持原有阈值。

测试驱动缺失、SDK 依赖缺失、不支持的算子、驱动或 SDK 升级及切回 CPU 等情况。在保留服务沙箱的前提下验证密码回退与恢复。CI 无需实体 NPU 即可测试配置、设备发现、原生 API 检查和推理回退，实际精度和性能仍需在对应硬件上验证。
