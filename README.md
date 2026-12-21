# CH270 DIGITAL 数显底座 · Rust 版 0.2.0

**[v0.2.0 历史测试版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.2.0)需要原厂传感器服务。** 使用 PawnIO 或 HWiNFO 独立采集请下载 [v0.3.1](https://github.com/sttccc/CH270-Rust/releases/tag/v0.3.1)。

v0.2.0 修正了温度、功耗、频率和转速的字节序，取消了 CPU 第四栏的自动轮播。实体底座通过了 20 秒定值测试，四栏依次显示 44 °C、36 W、2% 和 1105 RPM。下图为当时的实时读数。

![v0.2.0 连接 CH270 DIGITAL，第四栏固定显示 CPU 风扇转速](docs/CH270.png)

本版适用于 Windows x64 和 CH270 DIGITAL 机箱。程序通过 USB HID 直接更新底座，传感器读数来自已安装的 `JZFS Sensor Bridge Service`。已和 DeepCool 1.2.13 配套的服务 v2 联调。**请保留 DeepCool 安装目录和该服务**。原厂的桌面程序可以退出。

## 开始使用

1. 双击发布目录里的 **ch270.exe**。默认使用 CPU 模式、摄氏度和 CPU 风扇接口，第四栏固定显示风扇转速。
2. 若窗口提示“仅预览”，在 Windows 任务栏右下角找到原厂 DeepCool 托盘图标，右键退出。Rust 版会在下次刷新时自动接管。只关原厂窗口可能仍会留在后台。
3. 改动设置后立即生效并自动保存。关闭 Rust 版窗口会收进托盘，单击托盘图标重新打开，右键可快速切换模式、开关显示或退出。
4. 要恢复原厂控制，点击 Rust 版的“退出程序”，再运行 `C:\DeepCool\DeepCool.exe`。如果先打开原厂，Rust 版检测到它后会停止写屏。

**登录时自动启动**默认关闭。需要长期使用 Rust 版时，先在原厂设置里关闭桌面程序的自启动，再勾选此项。启动后默认驻留托盘。Rust 版只管理自己的启动项，不修改原厂启动项。

## 显示内容

| 模式 | 前三栏 | 第四栏 |
| --- | --- | --- |
| CPU | 温度、功耗、占用率 | 默认显示所选风扇转速，也可手动选择主频 |
| GPU | 温度、功耗、占用率 | GPU 频率。显卡沿用传感器服务当前选择 |
| PSU | 保留原厂电源模式 | 可选转速或功率。当前服务没有返回电源指标，窗口显示横线，底座对应数据置零 |

底座约每秒更新读数，第四栏只在手动选择时改变。CPU 模式下可以在窗口或托盘菜单选择“转速”或“频率”。温度支持 °C 和 °F。本机读到 CPU、System 1、System 2 和 System 4，选中接口只会读取转速。

从 0.1.0 升级时会保留显示开关、模式、温度单位和风扇接口，忽略旧的间隔设置。原来明确选了 N/A 的用户保留固定频率。再次修改设置时会保存新格式。

程序不控制风扇转速、水泵、灯效或 LT360 VISION 水冷屏。若原来使用原厂软件调速，退出原厂前需考虑原厂调速功能也会随之停止。

## 排查问题

- **仅预览**　检查任务管理器中是否仍有 `DeepCool.exe`。刻意使用 `--preview` 启动时，程序始终只读，也不会保存设置。
- **未连接底座**　目标 USB 标识是 `3633:0016`。只支持一台 CH270 DIGITAL。连接恢复后程序自动重试。
- **没有实时读数**　在 Windows 服务中检查 `JZFS Sensor Bridge Service`。可以用 PowerShell 执行 `Get-Service -Name 'JZFS Sensor Bridge Service'`。缺少当前模式的完整 CPU 或 GPU 读数时，程序会暂停显示，避免持续显示过期数值。
- **没有转速**　接口消失时仍保留转速页，窗口显示横线和提示，底座转速栏暂显 0。可以换有读数的接口。若窗口也显示 0 RPM，表示传感器实际返回了零值。
- **设置位置**　`%APPDATA%\CH270-Rust\settings.json`。首次修改设置时创建。原厂配置和 Rust 版配置互相独立。

### 诊断命令

在发布目录打开 PowerShell，执行 `.\ch270-check.exe` 查看设备、传感器和待发送报文。默认不会写屏。GUI 支持 `.\ch270.exe --tray` 和 `.\ch270.exe --preview`。

需要核对屏幕数字时，先退出两个桌面程序，保留传感器服务，再执行 `.\ch270-check.exe --test`。它会写入一组固定的测试值，持续 20 秒。正常显示依次为 **44 °C、36 W、2%、1105 RPM**。结束后会按原配置写入一帧实时数据，请重新打开控制程序以持续刷新。

## 开发和验证

源代码目录使用 Rust 2024、MSVC x64 工具链和 Windows SDK。运行 `.\build.ps1` 执行单元测试并生成 `dist`。依赖已缓存时可执行 `.\build.ps1 -Offline`。程序使用原生 Win32 窗口，发布版静态链接 C 运行库。

- `src/bridge.rs` 通过本机命名管道读取 SensorBridge v2 的 HELLO 和 GET_SENSOR_SNAPSHOT 响应，校验序号、长度及 CRC32。
- `src/display.rs` 限定设备标识并检查 HID 报告。42 字节显示帧按本机报告长度补到 64 字节。0.2.0 修复了多字节字段的字节序。HID 的功耗、频率、转速和浮点温度按大端发送，DCS2 管道头保留小端。可对照 [CH 系列第二代公开映射表](https://github.com/Nortank12/deepcool-digital-linux/blob/main/device-list/tables/ch-series-gen2.md) 和 [CH 系列公开协议实现](https://github.com/Nortank12/deepcool-digital-linux/blob/main/src/devices/ch_series_gen2.rs)。
- `src/model.rs` 管理配置和固定显示项，`src/runner.rs` 负责后台读数、写屏、原厂进程避让和重连，`src/ui` 实现窗口、预览与托盘。
- `cargo test --locked` 运行离线单元测试。连接本机硬件且传感器服务运行时，执行 `cargo test --locked --test hardware -- --ignored --test-threads=1` 追加两项只读集成测试。

## 归档说明

本标签从建仓前保存的 v0.2.0 源码备份恢复，沿用当时的图标构建脚本和静态链接配置。Windows 测试包保留了原始的两个可执行文件及使用说明，补充了[项目 MIT 许可证](LICENSE)和 [Rust 依赖许可](licenses/Rust.txt)。项目由社区独立开发，与 DeepCool 无官方关联。
