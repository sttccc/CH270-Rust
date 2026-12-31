# CH270 Rust

**v0.6.1 本地合订版 · Windows 10 / 11 x64**　[English](#english)

**GitHub 正式版 v0.5.12**　[下载 ZIP](https://github.com/sttccc/CH270-Rust/releases/download/v0.5.12/CH270-Rust-v0.5.12-Windows-x64.zip) · [SHA-256 校验文件](https://github.com/sttccc/CH270-Rust/releases/download/v0.5.12/CH270-Rust-v0.5.12-Windows-x64.zip.sha256) · [发布说明](https://github.com/sttccc/CH270-Rust/releases/tag/v0.5.12)

CH270 Rust 是为九州风神 **CH270 DIGITAL** 机箱开发的非官方数显底座控制软件。你可以让实体底座一直显示 CPU 温度和风扇转速，同时在电脑上转动 3D 机箱，点开显卡看功耗，或翻到主板背面查看硬盘温度。

**正式版解压后运行 `ch270.exe`。** 可以使用 PawnIO、HWiNFO 或已有的 DeepCool 传感器服务，NVIDIA 显卡还可单独使用 NVML。升级时请从托盘退出旧版。只想看 3D 界面时，可运行 `.\ch270.exe --preview` 与旧版并行，不写屏、不保存设置、不更新登录任务。

**v0.6.1 数显与风扇调速合订**　启动一次 `ch270.exe` 即可。`F2` 打开底座设置，`F7` 打开风扇调控。要编辑各路曲线，在调控页点 **打开自动调速**。已验证四路接线的用户可以[启用登录后直接接管](#登录后直接接管)。这个本地版本尚未在 GitHub 发布。

![CH270 Rust v0.5.12 开启主界面气流后的整机视图，青绿色标示进风，浅橙色标示排风](docs/images/CH270-home-airflow.png)

### 从 v0.5.9 升级到 v0.5.12

v0.5.12 正式版一并收录 v0.5.10 的导航改进和 v0.5.11 的预览与采集改进。上图已开启 **视图 → 主界面气流**，默认关闭。使用过同版本预览包且启用了 PawnIO 登录启动的用户，请先查看[同版本升级步骤](#登录启动)。

- **在主界面看气流。** 打开后，转动整机、切换俯视或左视、拆解机箱时，薄雾会跟随对应扇口和鳍片出口。前景硬件会挡住后方的薄雾。
- **点风扇看风向。** 在[机箱 → 风扇布局](#风扇布局)中点模型或列表，默认只在选中的机箱风扇附近显示薄雾。切换正反叶或翻转安装后，薄雾和进排风标记同步变向。
- **对照整机。** 在布局页打开「全部风向」，对照机箱风扇、显卡三把风扇的正面进风和 CPU 风冷塔下进上出的方向。退出布局时自动收起，主界面开关保持原设置。
- **就地绑定转速。** 选中风扇后点击「转速接口」即可换绑或解除绑定。多个位置使用同一接口时可查看共用者。

### 预览和采集改进（来自 v0.5.11）

- **预览点 × 就退出。** 同一 Windows 用户在同一会话中再次打开相同路径的只读预览，会唤回原窗口并保留临时调整。关闭预览会释放采集连接并丢弃临时设置。正常控制底座时，点 × 仍收进托盘。
- **定位采集异常。** 在「设置 → 硬件来源」点选异常行，查看原因、重试状态和上次成功采样的本地时间。首次连接未成功时会提示“尚未成功采样”。读数恢复后警告自动收起。
- **减少重复绘制。** 镜头静止且读数和高亮未变时，复用数显图像。风扇更新区域避开底座时跳过数字恢复。

### 交互改进（来自 v0.5.10）

- **在整机上定位风扇。** 打开[机箱 → 风扇布局](#风扇布局)，选中的风扇会在原位柔和闪烁。按 `F4` 查看单扇正反面和转速接口。
- **从详情直接查看来源和测点。** 点击来源标记定位到对应硬件组，按 `F5` 查看测点。在来源或测点页点底栏按钮即可返回所选硬件的详情。
- **减少返回步骤。** 设置的四个标签可直接切换，按一次 `Esc` 即可回到原视角。显卡 PCB 视图中按 `Esc` 返回整卡，点击详情的 × 直接回到机箱。

### 主要功能

- **先看整卡，再看 PCB。** 点显卡外壳或按 `F4`，查看[三路风扇转速和整卡功耗](#显卡整卡与-pcb)。点「拆开查看 PCB」检查核心与显存，按 `Esc` 逐层返回。
- **查看风扇详情。** 悬停预览转速，单击机箱、CPU 或电源风扇查看[转速来源和风扇信息](#单扇详情)。机箱风扇还能查看气流方向、绑定接口和调整安装方式。
- **给硬件起名。** 按 `F6` 打开[硬件名称管理](#硬件名称管理)，为硬盘、风扇和核心硬件设置便于识别的名称。
- **放大查看结构。** 滚轮放大整机时分两步增加模型细节。打开[视图 → 画质](docs/images/CH270-view.png)可切换低功耗、均衡和精细三档。默认使用均衡档。

模型按参考装机绘制，元件位置和尺寸为近似值。实际读数取决于传感器和所选来源。程序可单独运行，压缩包另附操作演示、使用说明、可编辑的 GLB 模型和第三方许可。

[开始使用](#开始使用) · [风扇布局](#风扇布局) · [传感器来源](#传感器来源) · [测点管理](#测点管理) · [登录启动](#登录启动) · [开发历程](#开发历程) · [从源码构建](#从源码构建)

## 操作入口

页首截图展示 v0.5.12 的主界面气流。[查看关闭气流时的整机示例](docs/images/CH270-studio.png)。风扇布局和单扇详情截图取自 v0.5.12 的只读预览。部分菜单、硬件详情截图和演示沿用早期版本，选项位置可能略有不同。

[对照查看 v0.5.6 正式版主界面](docs/images/CH270.png)

| 入口 | 常用操作 | 快捷键 |
| --- | --- | --- |
| [视图](docs/images/CH270-view.png) | 俯视、左视、硬件标注、主界面气流、拆解视图、重置视角、画质 | — |
| 机箱 | 在[动态监测](docs/images/CH270-dynamics.png)切换温度着色、风扇动画和转速绑定，在[风扇布局](docs/images/CH270-fans.png)调整安装位置、风向和接口 | `F3` 打开动态监测 |
| 机箱 → [风扇调控](#四路自动调速) | 实测转速与四路调速、单路预演、温度趋势和主板通道 | `F7` |
| 设置 → [常规](docs/images/CH270-general.png) | 选择全局来源、打开安装选项、检查权限、管理登录启动或退出程序 | `Ctrl+,` |
| 设置 → [硬件来源](docs/images/CH270-sources.png) | 为六类硬件分别选源，查看各组实际来源和异常提示 | — |
| 设置 → [测点管理](docs/images/CH270-points.png) | 查看读数、修改别名、绑定测点 | `F5` |
| 设置 → [硬件名称](#硬件名称管理) | 给部件、风扇和硬盘改名，恢复默认名称（v0.5.7 起） | `F6` |
| [点击数显底座](docs/images/CH270-settings.png) | 预览四项读数，切换数显开关、显示模式、温度单位、第四栏和 CPU 风扇接口 | `F2` |
| 点击硬件或标注 | 显卡先显示整卡风扇面，点「拆开查看 PCB」进入电路板 | `F4` 依次查看 |
| 点击机箱、CPU 或电源风扇 | 查看单扇详情，切换正反面或调整机箱风扇配置 | `←` / `→` 切换，`Esc` 返回 |

「机箱」和「设置」各自记住本次运行最后查看的标签。要直接打开固定页面，可用上表快捷键。切换标签后，点「完成」、面板的 ×、空白处或按一次 `Esc`，即可回到之前的部件和视角。

- **从模型进入详情。** 打开设置、动态监测或底座显示时，可以直接点击左侧机箱里的部件。打开「视图」菜单后，露出的整机和标注仍然可以点选。
- **在详情和设置之间切换。** 点击硬件或风扇详情里的来源标记，打开对应的「硬件来源」。按 `F5` 查看当前硬件的测点。从「硬件来源」「测点管理」或「风扇布局」选好目标后，点底栏的详情按钮或按 `F4` 进入详情。空风扇位没有详情。
- **返回机箱。** 点击详情右上角的 × 直接回到进入前的整机视角。按 `Esc` 则逐级返回，例如从显卡 PCB 回到整卡，再回到机箱。

从 v0.5.4 升级后，数据来源和登录启动都在「设置」里。点击模型底座只调整数显。

## 风扇曲线预演

按 F7 打开 **机箱 → 风扇调控 → 单路预演**。这里保留旧版单路试验的独立配置。目标占空比是按曲线算出的百分比，供比较散热方案使用。编辑、保存和暂存曲线均不向风扇控制器发送指令。

1. **选择温度输入。**「实时」跟随传感器。没有读数也能试「待机」「游戏」「CPU 渲染」，或在「自定义」输入 CPU、GPU 两个整数温度，例如 `65，72`（各 20–100 °C）。模拟数据仅用于曲线计算。
2. **选择模式。** 默认「混合取高」分别算出 CPU 和 GPU 的需求，取较大的百分比。试用默认曲线时，「游戏」由 GPU 主导，目标 78%，「CPU 渲染」由 CPU 主导，目标 87%。缺少任一路温度时，混合目标显示 `--`。也可以选「仅 CPU」「仅 GPU」，或用「固定」直接指定百分比。
3. **编辑曲线。** 混合模式下先选 CPU 或 GPU 曲线。点击空白处加点，拖动调整，右键删点，双击节点或点「精确输入」输入温度和占空比，例如 `65，55`。每条曲线保留 2–12 个节点，温度须递增且在 20–100 °C 内，占空比为 0–100%。固定模式可上下拖动。点「恢复默认」可重置草稿。
4. **对照实测。** 在「实测转速对照」中选一个主板接口查看 RPM。打开「趋势与通道」可看近 5 分钟的真实温度，缺测处留空。若风扇组实际使用 PawnIO 并具备管理员权限，还可查看主板报告的候选控制通道和百分比。名称相似不代表对应同一把风扇，能读取也不保证可写。
5. **保留调整。** 正常运行时点「保存曲线」保存两条曲线、模式和固定值。用 `--preview` 启动时仅能「暂存曲线」，退出后丢弃。模拟场景和对照接口不会写入设置。

曲线和趋势统一使用摄氏度。若在 `F5` 手动绑定过温度测点，测点离线时该路实时预演会留空。可在「测点管理」检查绑定。

## 四路自动调速

### 登录后直接接管

- 适用于已验证接线和曲线的 CPU_FAN、SYS_FAN1、2、4。SYS_FAN3 禁用，PUMP_SYS 仅监测。
- 新安装默认关闭。启用 PawnIO 管理员登录启动后，在已安装的程序里保存四路自动曲线，关闭调速窗口，按 F7 开启“登录自动接管”。可点“按曲线接管”立即使用。请先退出其他调速程序。
- 下次登录 Windows 时，程序会在托盘等待传感器就绪，随后按四路曲线直接调速，省去手动检查和满速试转。
- 托盘提示“4 路调速中”时可用 F7 查看当前指令和实际转速。高温保护仍然有效。
- 从 F7 或托盘点“停止并恢复”，本次不再自动接管。要取消以后登录时的接管，请同时关闭“登录自动接管”。
- 接线变化前先停用。曲线更改后需回到 F7 重新确认。文件缺失、接口异常或温度不可用时不会套用默认曲线。

### 在场验证与单独调速

按 F7，或点 **机箱 → 风扇调控 → 打开自动调速**。托盘也有同名入口。普通权限和只读预览显示 **模拟自动调速**。

- 数显、3D 机箱和调速可同时使用。调控页分开显示调速指令与主板实测 RPM。调速运行时上方显示本次控制使用的温度。模拟运行时隐藏实测转速，模拟数据不进入底座或 3D 机箱。
- 返回主界面后可再次点击 **返回调速窗口**。点击主窗口的 × 将它收进托盘。退出程序前，先在调速窗口点 **停止并恢复**，核对结果后关闭调速窗口。下次登录是否接管取决于 F7 的登录开关。
- 以下独立诊断命令不会启动数显或托盘。日常使用无需运行命令。
- 运行 `.\ch270.exe --fan-auto-demo` 可离线练习，模拟的 CPU 和 GPU 温度会变化。所有编辑仅本次有效。
- 在管理员 PowerShell 运行 `.\ch270.exe --fan-auto` 可打开实机面板。实机仅支持 MS-7E92、NCT6687DR 和 PawnIO。使用 GPU 温度还需要可用的 NVIDIA NVML 读数。
- 同时只能开一个实机调速或试转窗口。旧版接管期间，先点 **停止并恢复**，核对各路恢复成功，再关闭旧面板。不要强制结束。

| 接口 | 操作 |
| --- | --- |
| CPU_FAN | 仅接 CPU 散热风扇，另行核对 CPU 封装温度。 |
| SYS_FAN1、SYS_FAN2、SYS_FAN4 | 直连的独立机箱风扇。可选一把或多把。 |
| SYS_FAN3 | 当前留空，已禁用。 |
| PUMP_SYS | 点击查看转速和实际输出。空闲时可刷新，接管其他风扇时同步更新。仅监测。 |

**每路独立编辑。** 点接口名切换曲线。CPU_FAN 初始选 CPU，三个机箱接口初始选 **两者取高**，可分别改用 CPU 或 GPU。取高会先比较两个温度，再查询这一路的曲线。例如 CPU 45 °C、GPU 50 °C 时，三路分别查各自的 50 °C 输出。选择节点只用于编辑。选 **固定输出** 时使用所选节点的百分比，并遵守本路下限。

1. 拖动节点或输入数值。单击空白加点，右键删除。支持 2 至 12 个点，横轴为 20 至 100 °C。自动模式中，升温时输出应保持或增加。节点间线性插值，范围外取相邻端点。
2. 每路的 **手动下限** 和节点输出可设 1% 至 100%，单位为占空比。目标取计算值和下限中较大者，节点原值保持不变。过低输出可能导致风扇停转，请按每把风扇实际能稳定运转的范围设置。实际转速以 RPM 反馈为准。
3. 空闲时点 **保存曲线**，将四路曲线、来源和下限写入 `%APPDATA%\CH270-Rust\fan-control.json`。新文件不存在时，读取同目录 4.x 的 `manual-curves.json` 作为初值，保留旧文件。旧版降序节点需要先调整才能自动运行。曲线文件不保存勾选及运行状态。登录接管须单独开启。
4. 首次验证或手动选择部分接口时，请在场且低负载时核对接线，排除其他调速程序及服务，勾选本次需要的接口并点 **只读检查**。没有勾选时只刷新读数。逐路确认约 3 秒的 **100% 满速试转**。慢速上报的转速会在释放后的只读阶段核对，不延长试转。模拟的 SYS_FAN1 会演示这一步。每步确认有效 60 秒，更改勾选、所选接口的模式或温度来源须重查。未核实提速或恢复时请停止排查。
5. 手动验证通过后，点 **开始接管** 并核对各路。起步满速，约每秒采样一次。自动模式在升温时及时提速，连续三次要求降速才回落，每轮最多降 5 个百分点。图中橙点跟随计算目标，底部显示实际使用的目标、指令、主板输出和 RPM。修改先进入草稿，点 **应用本路曲线** 后再参与计算，停止后可保存。
6. CPU 达 75 °C 时 CPU_FAN 请求满速。CPU 达 80 °C 或系统达 60 °C 时全部已接管接口请求满速。GPU 达 80 °C 时选用 GPU 或两者取高的接口请求满速。这些是开发版的保护阈值。缺少必要温度时拒绝启动，运行中丢失读数会触发恢复尝试。
7. 点 **停止并恢复**，等待核对每路原模式、指令和转速。请全程保持在场。关闭、锁屏、挂起或反馈异常会触发恢复尝试。先尝试释放全部接口，再逐路观察，每路最多 15 秒。设备阻塞、强退或掉电时无法保证恢复。若未确认恢复，请立即核对散热和主板控制状态。

`--fan-manual` 和 `--fan-manual-demo` 仍可进入同一面板，默认选择固定输出。下方原有单路试验使用独立的 F7 预演配置，混合规则与此处的单曲线取高不同。

## 持续调速

若另一个监控程序短时占用主板总线，持续调速会在本轮读数有效期内等待。超时就尝试恢复，并显示受阻步骤和等待时间。结束时的「末次核实」指调速期间最近一次已确认的输出，恢复读数另列。

**旧版 SYS_FAN1 独立试验（Alpha 3.2）。** 首次使用请先演练。打开窗口、移动尚未接管的滑块、保存曲线和登录都不会调速。滑块不会改写 F7 的曲线。

| 使用场景 | 入口 | 方案来源 |
| --- | --- | --- |
| 离线演练 | `.\ch270.exe --fan-curve-demo` 或普通权限、只读预览下的 `F7` →「趋势与通道」→「模拟接管」 | 默认手动。选择曲线时，命令行加载配置或默认方案，F7 使用当前草稿。所有温度和转速都是模拟数据。 |
| 有人在场的实测 | 管理员窗口的 `F7` →「趋势与通道」→「风扇接管」，也可单独运行 `.\ch270.exe --fan-curve` | 独立命令不启动底座或托盘。曲线模式在 F7 使用已保存的曲线，独立入口缺少曲线时可选一次性内置混合方案。 |

1. **核对设备。** 仅限 MS-7E92、NCT6687DR、PawnIO 和独立接到 `SYS_FAN1` 的一把机箱风扇。排除水泵、CPU 风扇和分线器。先退出 FanControl 等调速程序及其后台服务。仅用 MSI Center 监控或控制灯光时，可先点「只读检查」。只有窗口允许且你能确认 MSI 未调节 SYS_FAN1 时才能继续。检查无法识别所有控制者，程序不会替你停服务。
2. **选调速方式。** 默认「手动调速」，目标预设为 60%。可拖动滑块，或按加减按钮、方向键微调 1 个百分点。手动模式只用主板 CPU Core 和系统温度做高温保护。选「曲线调速」可使用 F7 的方案。GPU 或混合曲线还需要 NVIDIA 显卡 0 的 NVML 温度。F5 测点和预演负载不参与控制。打开窗口时会验证配置，损坏、字段不全、逆向曲线或零固定值需要先在 F7 修正并保存。
3. **检查和试转。** 在低负载下点「只读检查」。核对模式、输出和转速，勾选确认，60 秒内点「全速试转」并再次确认。满速试转约 3 秒，随后释放并观察最多 15 秒。连续两次回稳后还会核对控制器原模式与指令。更换调速方式需要重新检查。出现异常时先看恢复结果，请勿连续试转。
4. **单独启动调速。** 试转通过并恢复后，60 秒内点「开始持续调速」。程序先确认满速指令，再核对输出。窗口显示「手动调速中」或「曲线调速中」后，分栏显示实测 RPM、实测输出和本次指令。指令与输出可能短暂不同。手动模式下可直接拖动滑块，每轮只取最新目标。升速在下一次有效采样时响应，降速每次最多 5 个百分点，曲线模式额外等待连续三次降速需求。每秒约一次，主板反馈延迟时会先复查。下限取 40% 与接管前输出中的较高值。CPU 或参与计算的 GPU 达到 80 °C、系统达到 60 °C 时请求满速。这些阈值仅用于本开发版。
5. **停止并核实。** 可以最小化，需全程在场。点击「停止并恢复」或关闭调速窗口后，等待读回结果。原来是手动就恢复手动，原程序不会自动重启。读数丢失、检测到冲突、通信超时、锁屏和挂起通知也会触发恢复尝试。**驱动阻塞、强制结束助手或断电都可能留下最后的输出。** 恢复无法验证时，请检查转速，必要时重启并核对 BIOS。

## 单路风扇验证

保留的 Alpha 1 独立入口只验证一把接在主板上的机箱风扇。曲线编辑器仍用于预演，程序不会在登录、打开窗口或保存曲线时启动试转。验证窗口使用独立进程，关闭后不驻留，不接管底座，也不改登录任务。

| 入口 | 用途 |
| --- | --- |
| `.\ch270.exe --fan-demo` | 全程使用模拟数据，可在没有驱动和管理员权限时练习流程。只读预览或普通权限下，`F7` →「趋势与通道」→「模拟试转」也是此模式。 |
| `.\ch270.exe --fan-test` | 在管理员 PowerShell 中独立启动，需 PawnIO。也可在正常模式的管理员窗口中按 `F7` →「趋势与通道」→「单路验证」。打开窗口时不调速。 |

**实机试转尚待有人在场验证。** 仅允许 MS-7E92 主板、NCT6687DR 控制器和 `SYS_FAN1`、`SYS_FAN2`、`SYS_FAN4`。先核对物理接线，仅选独立机箱风扇，排除水泵、CPU 风扇、分线器或集线器。不要根据 3D 模型绑定或相近的 RPM 猜测。退出其他调速软件，程序只能识别部分冲突。

1. 在低负载下选一个接口，点击「只读检查」。无法核对主板自动模式、转速、温度或占空比时不会试转。
2. 确认接线和现场条件后，勾选确认项，60 秒内点击「开始试转」，在默认选「否」的对话框中再次确认。更换接口或再次试转都要重新检查。
3. 所选接口将请求 **100% 占空比，目标 3 秒**，噪声可能增大。可点「停止并恢复」。程序随后请求恢复原控制模式和指令，并对比试转前、期间和释放后的反馈。设备调用阻塞可能延长实际时间。
4. 如果无法确认恢复，停止继续试转，检查转速，必要时重启并核对 BIOS 风扇设置。不要在试转时强制结束进程或让电脑睡眠。进程崩溃或断电等情况不保证完成恢复，强制终止可能留下全速状态。

## 硬件名称管理

按 `F6`，或打开 **设置 → 硬件名称**。选择「核心硬件」「风扇」或「硬盘」，点击要改名的那一行，输入最多 30 个字符，点「保存」。也可以在硬件详情里点名称旁的「改名」，或在「机箱 → 风扇布局」选中已安装的风扇后点「改名」。

![硬件名称](docs/images/CH270-names.png)

| 分类 | 名称如何保留 |
| --- | --- |
| 核心硬件 | CPU、显卡、主板、内存、电源和 CPU 散热器可分别命名。切换传感器来源会保留名称。若同一来源报告的 CPU、显卡或主板型号发生变化，程序会提示核对。确认后再保存即可。 |
| 风扇 | CPU 风扇可单独命名。机箱风扇的名称跟随安装位置，更换转速接口或移除后重新添加风扇都会保留。 |
| 硬盘 | 名称跟随可唯一识别的设备。同一设备标识下，调整 M.2 插槽或磁盘顺序仍能保留名称。换源后设备标识可能不同，无法唯一识别的硬盘会停用改名。 |

自定义名称会出现在对应的 3D 标注和详情中。详情保留可读取的原始型号，鼠标悬停可查看被省略的长名称。改名只影响软件显示，实体底座的数字、传感器来源、`F5` 测点别名和绑定保持不变。

**恢复单项**时，清空输入框或点「恢复默认」，再点「保存」。**恢复全部**时，在名称管理页点「恢复全部默认」并确认。正常运行时名称会保存到本机，使用 `--preview` 时只在本次会话生效。

## 软件特色

- **在机箱上找读数。** 拖动旋转、滚轮缩放，在“视图”中点“拆解视图”分开部件。点 CPU 看开盖后的分区温度，点显卡看核心与显存，点主板看供电和芯片组。[查看硬件详情](#硬件详情)
- **看温度和风扇一起变化。** 有读数的区域随温度变色，风扇按实际转速慢放。按 `F3` 可以为每把机箱风扇绑定主板接口。在硬盘页指定 M.2 插槽后，盘温会显示在对应位置。[查看动态监测](#动态监测)
- **直接点底座换屏。** 点击模型底座或按 `F2`，预览实体屏的四项读数，切换 CPU / GPU、温度单位或熄屏。CPU 的第四栏可固定为转速或主频，不轮播。[查看底座显示](docs/images/CH270-settings.png)
- **正式控制时关闭窗口后继续刷新。** 程序收进托盘后释放 3D 场景，继续每秒更新底座。支持登录启动、唤醒后重新采样和设备重连。[查看显示与启动](#显示与启动)

![v0.5.6 的 19 秒操作演示，查看显卡 PCB、硬件来源、测点管理、风扇布局和底座显示](docs/images/CH270-tour.webp)

[查看拆解视图](docs/images/CH270-exploded.png) · [反馈兼容性](https://github.com/sttccc/CH270-Rust/issues/new/choose)

上方动图来自 v0.5.6 的只读预览。打开显卡详情后，可以直接切换到机箱、设置或底座显示，关闭面板后会回到显卡。实际读数取决于当前电脑和数据来源。日常监测和数显同步不调节风扇、水泵或灯效。

> 想先试用 3D 界面，可以在下载目录打开 PowerShell，运行 `.\ch270.exe --preview`。只读预览可与旧版并行，不写底座、不保存设置。如需对比两个构建，请放在不同目录。切换到 `--preview --software` 前先关闭同目录的预览。

## 硬件详情

单击 CPU、显卡、主板、内存、M.2 模组或对应标注，右侧会展开详情。按 `F4` 可直接查看显卡，再按一次切换到下一项。切换标签时镜头会跟随部件，查看主板和硬盘时会移开挡住视线的部件。按 `Esc`、点 × 或单击空白处可返回。查看详情不会切换实体底座的显示页。

### 单扇详情

在整机视图中，将鼠标停在风扇上约 0.3 秒即可看到名称和转速。单击机箱、CPU 或电源风扇进入详情，拖动旋转，滚轮缩放，点下方按钮切换两面。用 **选择风扇** 直达目标，也可以点 **上一把**、**下一把** 或按左右方向键切换。切换时跳过显卡风扇和未安装的位置。点 **返回** 或按 `Esc` 回到进入时的视角。

![单扇的安装位置、气流方向、转速接口和配置入口](docs/images/CH270-fan-detail.png)

- **机箱风扇** 显示安装位置、尺寸、正反叶、安装朝向和进排风。用「绑定接口」选择转速来源，用「风扇配置」打开当前位置的布局设置。共用一个接口的位置显示同一转速。还不确定接线时可先留作未绑定。
- **CPU 风扇** 显示处理器温度、功耗和占用率。单扇视图只展示冷风入口。要看风冷塔上方的热风出口，可开启「主界面气流」或布局页的「全部风向」。风扇接口与数显底座的 CPU 转速栏共用。单纯查看不会切换底座显示模式。
- **电源风扇** 只作转动示意。硬件自带风扇的尺寸来自参考模型。所有绑定只用于读取和显示，不调节实际转速。

### CPU 开盖与主板温度

点机箱里的 **CPU 散热器**、左侧 CPU 标注或主板上的 CPU 温度，镜头会转正并移开散热器与顶盖。拖动旋转，滚轮缩放。右下角的 **合上顶盖** 和 **移除顶盖** 可以切换视图。[查看合盖截图](docs/images/CH270-lid.png)

![CPU 开盖视图，封装、I/O 芯片和两块 CCD 分别标注，右侧显示各核心频率](docs/images/CH270-cpu.png)

- 开盖模型展示一块 I/O 芯片和两块计算芯片（CCD）。每块 CCD 按自己的温度着色，右侧各核心的独立数值是频率，单位为 MHz。模型内的核心区划仅作示意。
- 封装温度单独显示。I/O 芯片优先显示热点温度，其次显示平均温度。缺少独立测点时显示横线，模型保留原色。按 `F3` 可以单独关闭温度着色。
- 点 **主板** 可在正面查看 CPU、供电 MOS、芯片组和内存最高温度。[系统温度显示在主板标题旁](docs/images/CH270-board.png)，未指定探头位置。**CPU · 主板** 表示主板上报的 CPU 温度。缺少该项时会标为 **CPU · 封装**，使用处理器读数。翻到背面会隐藏正面标注。
- 如需查看独立 CCD 和主板温度，可尝试以管理员身份运行，在 **设置 → 硬件来源** 分别为 CPU 和主板选择 **PawnIO**。原厂服务的 CPU 数据不含独立 CCD 温度。标有“采样回放”的截图使用已采集的读数，程序运行时读取当前传感器数据。

### 显卡整卡与 PCB

在整机视图点显卡外壳、显卡风扇、GPU 标注或按 `F4`，也可以在硬件详情里选 GPU 标签。镜头会转到横放的整卡风扇面。上方标注各通道的转速，下方显示整卡功耗。模型沿用机箱中的原编号，横放后从左到右是 3、2、1，转动时连线跟随扇心。编号对应软件转速通道，实际接线由显卡厂商决定。

![整卡风扇面、三路独立转速和功耗，示例中 NVML 上报三路停转](docs/images/CH270-card.png)

整卡正面的三把风扇各自标注转速，扇口的青绿色薄雾表示进风。转到背面或选 **拆开查看 PCB** 后，进风提示隐藏。点击扇体、转速标注或侧栏读数都会留在整卡视图。拖动旋转，滚轮缩放。选 **查看整卡** 或按 `Esc` 会恢复拆开前的整卡视角。再按 `Esc` 返回机箱。

- `0 RPM` 表示该通道报告停转，横线表示没有读数。不同采集来源提供的通道数可能不同。NVIDIA 用户可在 **设置 → 硬件来源** 将 GPU 设为 **NVML**，其他硬件组可以继续使用原来的来源。

![显卡 PCB 和 NVML 提供的温度、功耗与频率标注](docs/images/CH270-pcb.png)

- 核心与四颗显存分别按 GPU 温度和显存结温着色。四颗显存共用驱动上报的一项结温。供电接口旁显示整卡功耗，金手指旁显示 PCIe 总线负载。
- PCB 示意图用于定位读数。更换显卡后，右侧型号和读数随实际采集结果变化，模型外形与元件位置保持不变。

| 页面 | 数据源提供相应读数时可查看的项目 |
| --- | --- |
| CPU | 型号、温度、封装功耗、占用率、频率、所选风扇、两块 CCD 和 I/O 芯片温度，以及前 16 个核心的频率 |
| GPU | 型号、核心温度、热点、显存结温、功耗、核心与显存频率、显存用量、各项负载及三路风扇 |
| 主板 | 系统、CPU、供电 MOS、芯片组和内存的温度，以及最多 12 路风扇转速 |
| 内存 | 物理内存总量、已用、剩余、占用率、频率及温度。容量用 GiB 表示，不计虚拟内存 |
| 硬盘 | 型号、温度、容量、空间占用和读写速率。点箭头或按左右方向键切换硬盘。磁盘顺序不用于推断插槽 |

在 **设置 → 硬件来源** 查看各组实际来源。横线表示该项缺少读数。用普通权限单独看 NVIDIA 显卡时，可将 GPU 设为 **NVML**，按 `F4` 查看显卡详情。不同来源对显存频率的定义可能不同，界面显示来源返回的 MHz 数值。

PawnIO 在查看硬盘详情、硬盘测点或「硬件名称管理 → 硬盘」时按需读取硬盘。已绑定插槽时，主板页也会请求盘温。切换后等下一轮采样即可。HWiNFO 只读取已共享的项目。缺少实时温度时不会用告警阈值代替。

### 主板和硬盘位置

主板按后置 I/O 朝下的安装方向显示。模型正面有三个 M.2 槽位，背面有一个。首次使用时需要按实际安装位置手动绑定硬盘。

1. 在 **硬盘** 页用左右箭头选盘，点对应的 **M2_1** 至 **M2_4**。软件不会根据磁盘列表顺序猜测安装位置。
2. 已绑定的槽位显示盘温，缺少盘温时显示当前列表中的硬盘编号。切换硬盘会自动转到对应面。也可以手动翻面，或在主板或硬盘页点击已绑定的插槽标签选盘。
3. 换位置会释放原插槽。下划线表示已有其他盘，替换前需要确认。选 **未绑定** 可解除当前盘的绑定。正常运行时自动保存，`--preview` 中只在本次会话内生效。

绑定只保存在本机的设置文件里。PawnIO 使用磁盘名称和可用的 Windows 设备实例摘要，HWiNFO 使用可区分的原始设备组名称。更换采集来源、移动硬盘或更改控制器后，请核对绑定。只有匿名汇总数据的 DeepCool 服务或无法唯一识别的同名硬盘会禁用选择。

| [从玻璃侧查看正面](docs/images/CH270-board.png) | [翻到背面](docs/images/CH270-board-rear.png) |
| --- | --- |
| ![主板正面的芯片组、下置 I/O 和三个 M.2 位](docs/images/CH270-board.png) | ![主板背板和 M2_4 插槽](docs/images/CH270-board-rear.png) |
| 芯片组在右上方。竖向 PCIe 插槽右侧从左到右为 M2_1、M2_2、M2_3。 | M2_4 位于背面。灰色槽位尚未手动绑定。 |

## 主界面气流

打开 **视图 → 主界面气流** 即可在整机上看风向。首次使用默认关闭。正常运行时会记住开关状态，`--preview` 下的调整只在当前预览有效。

- **整机视图**　旋转、缩放、切换俯视或左视时，薄雾会跟随扇口。打开拆解视图，CPU 风扇的进风提示和散热塔的排风提示会随各自部件分开。
- **风扇布局**　「全部风向」只影响布局页。它不会改变主界面的设置，关闭主界面气流也不影响布局页的风向提示。
- **部件详情**　显卡正面显示进风，背面和 PCB 隐藏提示。CPU 单扇只显示冷风入口。这些详情不受主界面开关影响。

要保留静态风向，可按 `F3` 打开「动态监测」，再关闭「风扇动画」。要在整机上完全隐藏薄雾，关闭「主界面气流」即可。

## 风扇布局

打开 **机箱 → 风扇布局**。点左侧模型里的机箱风扇，右侧列表会选中对应位置。也可以点右侧列表，让模型转到便于观察该位置的角度。左键拖动旋转，右键拖动平移，滚轮缩放。关闭风扇动画仍可查看定位提示，关闭 Windows 动画效果时所选风扇持续高亮。

默认只在选中的机箱风扇附近显示风向。点另一把风扇的扇叶或轴心即可切换。空位没有薄雾。打开 **全部风向** 可在整机上对照机箱、显卡和 CPU 散热器的风向，退出布局后自动关闭。

- **机箱风扇**　青绿色薄雾表示进风，浅橙色表示排风。风向由扇叶和安装朝向决定。
- **显卡**　正面的三把风扇分别显示青绿色进风提示。转到背面或拆开查看 PCB 时会隐藏提示。
- **CPU 风冷塔**　下方扇口的青绿色表示冷风吸入，上方鳍片出口的浅橙色表示热风排出。

薄雾只出现在扇口和鳍片出口附近。程序根据每个像素的场景深度裁掉被硬件挡住的部分。颜色仅提示方向和冷热侧，无法据此判断机内实际风道、空气温度或风量。

每把风扇的薄雾随对应的有效转速移动。CPU、显卡各通道和已绑定的机箱风扇在 `0 RPM` 或无读数时只保留静态提示，叶片停止转动。未绑定的机箱风扇仅用固定速度演示薄雾，叶片保持静止。隐藏或最小化窗口、关闭「风扇动画」或关闭 Windows 动画都会暂停薄雾。

选中一行后，点 **添加风扇** 或 **移除风扇** 调整布局。顶部有两个 120 mm 位置，底部有一个 120 mm 位置。侧面可选 [3 × 120 mm](docs/images/CH270-side-120.png) 或 [2 × 140 mm](docs/images/CH270-side-140.png)。切换规格只改变可用位置和尺寸，空位由你决定是否安装。

![风扇布局，左侧整机标出选中的风扇，右侧设置安装位置、尺寸和风向](docs/images/CH270-fans.png)

想看风扇正反面时，选中已安装的风扇，点底栏的 **查看风扇详情** 或按 `F4` 进入[单扇详情](#单扇详情)。模型把开放侧称为正面，另一面有电机支撑。正装时正面朝机箱内，反装时正面朝机箱外。风向由两个选项共同决定。

| 扇叶 | 正装 | 反装 |
| --- | --- | --- |
| 正叶 | 排风 | 进风 |
| 反叶 | 进风 | 排风 |

默认顶部两把正叶正装排风，侧面上、下两把反叶正装进风，底部一把正叶反装进风。侧面中间位初始为空。切换到 140 mm 后中间位停用，切回 120 mm 恢复之前的选择。移除风扇时保留该位置的设置和接口绑定，模型停止显示对应的风扇与读数。机箱已去除固定风扇的横条，底部防尘网独立保留。

点击 **转速接口** 即可选择或解除绑定，多把风扇共用同一接口时会提示「共用读数」。缺少采样会保留绑定并显示「暂无读数」，实际采到零转速时显示 `0 RPM`。也可以在 **动态监测** 中统一设置。正常运行时布局自动保存，只读预览的改动只在本次有效。修改模型不会调整实体风扇。压缩包中的 GLB 展示默认布局。

## 动态监测

打开 **机箱 → 动态监测** 或按 `F3`，可以分别开关风扇动画和温度着色。按 `F2` 可直接切换到底座显示。正常运行时会记住选择，`ch270.exe --preview` 只在本次预览内生效。

![动态监测页按位置绑定机箱风扇，未安装的位置停用](docs/images/CH270-dynamics.png)

| 模型位置 | 动画来源 |
| --- | --- |
| CPU 散热器 | 跟随底座显示里选定的风扇接口。点击主界面的 FAN 标注可查看单扇详情或更换转速接口 |
| 显卡 | 当前显卡的 1、2、3 号转速按从上到下的顺序分别驱动模型叶片。编号与实物位置可能不同。只有一路时只动对应的一把，缺失的通道不借用其他转速。DeepCool 服务当前未提供此读数 |
| 顶部左、右 | 以俯视图为准，在动态面板逐个选择主板风扇接口 |
| 侧面上、中、下和底部 | 侧面以左视图为准。使用分线器时，多把风扇可以绑定到同一接口 |
| 电源 | 电源风扇默认以固定速度做示意动画。关闭风扇动画可暂停。软件没有电源转速读数 |

机箱风扇默认未绑定。主板上的 System 编号无法确定实际接线位置。绑定前请核对接线，不确定时保留“未绑定”。换机或改线后请重新核对。选择接口只改变模型，不会调节风扇。CPU 风扇和显卡转速在有读数时会显示在动态面板中。0 RPM 表示传感器返回零转速。这些由传感器驱动的风扇在未绑定或读数缺失时保持静止。

为便于看清叶片，有读数的风扇按实际转速约 1/40 慢放，帧率较低或转速较高时会限制每帧转角。数字始终为传感器读数。系统关闭动画效果时停止旋转，温度和转速继续刷新。

v0.5.8 将 CPU 温度提示集中到散热器的通风孔点阵和饰条，显卡也采用局部着色，让大面积外壳保留材质原色。CPU 顶盖、两块 CCD、I/O 芯片、CPU 插座、GPU 核心、显存、主板供电、芯片组、内存和已绑定的 M.2 硬盘分别按实测温度着色。内存有多个测点时用最高温度。蓝、青绿、橙、红分别对应 30、50、70、90 °C，超出范围时显示端点颜色。色带只用于比较温度变化，不代表硬件报警阈值。切换到华氏度只改变数字和刻度。传感器数据失效时模型恢复原色。

## 3D 机箱

**v0.5.9 近景模型**　整机默认使用轻量模型。连续放大约三格时增加外壳、格栅、热管和扇叶等细节，约六格时显示完整结构。选中部件后，程序优先细化相关硬件组。退出详情可恢复原来的视角。三档画质与模型精度独立，随包的 `docs/CH270.glb` 包含默认风扇布局的完整模型。

**v0.5.8 材质与光照**　编译时生成摄影棚环境贴图，预计算漫反射和五档粗糙度的 GGX 反射。绘制时根据材质的金属度、粗糙度和观察角度调整高光。窗口沿用 Direct3D 11 和 GDI，保留软件渲染回退。传感器采集和实体底座控制保持不变。

| 视图 → 画质 | GPU 绘制方式 | 使用建议 |
| --- | --- | --- |
| 低功耗 | 原生分辨率，保留边缘平滑，关闭屏幕空间环境光遮蔽 | 日常常开，或希望降低显存开销 |
| 均衡（默认） | 优先 2 × 2 超采样，按相邻深度计算局部阴影 | 拖动、转场和查看实时读数 |
| 精细 | 优先 2 × 2 超采样，用两组采样半径加强缝隙阴影 | 近看鳍片、风扇和 PCB 等细节 |

软件渲染沿用自己的采样策略，菜单会保留你为 GPU 选择的档位。画质与温度显示、采集频率及风扇转速绑定相互独立。

在[单扇详情](#单扇详情)中滚动滚轮放大模型，可以近看叶尖、轮毂和进风口的曲面。使用 GPU 的均衡或精细档时，默认窗口在 100% 至 200% 的系统缩放下，拖动、惯性转动和静止均使用 2 × 2 超采样。顶板和侧板按网线覆盖面积绘制，减少斜视时的闪烁。窗口像素过多或显存分配失败时，回退到原生分辨率并平滑边缘。连续点选硬件时，镜头沿当前运动方向平滑转向新目标。

视角固定且只有扇叶转动时，显卡只重绘风扇及其附近的阴影区域，只将变化区域传回内存。软件渲染会缓存机箱与背景，使用原生分辨率。叶片静止且画面未变时复用上一帧，温度颜色、布局或视角变化时重新绘制。最小化或收进托盘后释放模型和画面缓冲，保留可复用的显卡连接，继续采集和刷新底座。

如显卡不支持 Direct3D 11 功能级别 11_0，或渲染设备失效，窗口会切换为 **软件渲染**。可用 `--software` 强制本次启动使用软件渲染。此选项与“显示模式”中的 GPU 页相互独立。GPU 页用于选择底座显示的传感器数据。

**单击硬件或标注**，镜头会转向并拉近选中的部件，底栏随之展开详情。可以直接切换到另一件硬件。再点同一部件、单击空白处或按 `Esc` 可回到查看详情前的视角。转场中可以接手拖动。关闭 Windows 动画效果时，切换会立即完成。

**点击 3D 机箱下方的数显底座**，即可打开[底座显示和四项读数预览](docs/images/CH270-settings.png)。熄屏时也能点。看不到底座时可按 `F2`，或右键点击托盘图标，选择“底座显示”。

**只想看 3D 效果**时，在程序所在目录打开 PowerShell，执行 `.\ch270.exe --preview`。预览可与旧版并行，读取已有设置和传感器，不写屏、不保存设置、不更新登录任务。预览仍需相应的传感器权限。

| 操作 | 效果 |
| --- | --- |
| 按住左键拖动、按住右键拖动、滚轮 | 左键快速转动、松手后短暂减速。右键平移，滚轮以鼠标位置为中心缩放 |
| 在“视图”中选[俯视](docs/images/CH270-top.png)、[左视](docs/images/CH270-left.png) | 正投影显示电源及当前安装的顶部、侧面风扇。拖动左键返回自由旋转，右键平移仍保留正投影 |
| 单击 CPU、显卡等部件或标注 | 镜头转向部件，右侧或底栏显示详情，实体屏保持当前模式 |
| 单击底部风扇或[滤网露出的边缘](docs/images/CH270-intake.png) | 点扇体查看单扇详情并绑定转速接口。点滤网边缘从下方查看 120 mm 底扇和镂空滤网 |
| “视图”中的硬件标注、拆解视图、重置视角 | 隐藏或显示读数，分开查看内部件，恢复初始视图 |
| 单击数显底座或按 `F2` | 调整显示模式、温度单位、第四栏和 CPU 风扇接口，或关闭数显。再次单击底座或按 `F2` 收起面板 |
| 点“完成”、面板右上角的 ×、面板外空白处或按 `Esc` | 恢复原来的视角和部件选择。切换过多个设置标签也只需返回一次。关闭面板不会撤销已保存的更改 |

外形参考 [CH270 DIGITAL 产品规格](https://global.deepcool.com/products/Cases/CH270-Digital-WH-High-Airflow-Vertical-M-ATX-Compact-Case-with-Data-Screen/2025/20033.shtml)。内部按一套装机样例近似建模，省略线材。尺寸标注用于查看模型，不能用于校核实际装机间隙。

常规视图的 FAN 读数来自选定的 CPU 风扇接口。主界面底栏显示底座连接状态，**设置 → 硬件来源** 显示各组的实际来源。

应用已内置模型，无需联网加载。压缩包另附 `docs/CH270.glb`，可在 Blender 中查看和编辑 15 组部件。静态模型同步了基础颜色、金属度和粗糙度。查看器的光照会影响外观，独立文件不含实时读数和动画。

<details>
<summary>建模参考资料</summary>

- CPU 封装参考 [处理器规格](https://www.amd.com/en/products/processors/desktops/ryzen/9000-series/amd-ryzen-9-9950x.html) 和 [AM5 芯片布局示意（第 7 页）](https://cdn.noctua.at/media/noctua_computex_2023_press_kit.pdf#page=7)。CPU 详情转正后，上方为 I/O 芯片，下方从左到右标注 CCD 1 和 CCD 2。
- 主板参考 [mATX 规格](https://www.msi.com/Motherboard/MPG-B850M-EDGE-TI-MAX-WIFI/Specification) 和 [主板手册第 23、27、28、36、41 页](https://download.msi.com/archive/mnu_exe/mb/MPGB850MEDGETIMAXWIFI_English.pdf#page=27)。
- 显卡参考 [外观资料](https://www.colorful.cn/home/new?id=88ba2eae-b2b3-47f6-a575-47ced04c8e7d)、[外形尺寸](https://www.kccshop.vn/vga-colorful-igame-geforce-rtx-5060-ti-ultra-z-oc-8gb-v/) 和 [同芯片显卡拆解](https://finance.sina.com.cn/stock/t/2025-06-20/doc-infasues0951254.shtml)。
- 电源参考 [ATX 电源外形规格](https://cn.deepcool.com/products/PowerSupplyUnits/powersupplyunits/PQ650P-ATX3.1-Modular-Power-Supply/2024/19146.shtml)。

</details>

## 适用范围

| 项目 | 支持情况 |
| --- | --- |
| 设备 | 单台 CH270 DIGITAL，USB 标识 `3633:0016`。其他型号尚未验证 |
| 系统 | Windows 10 / 11 x64。PawnIO 采集模块需要 .NET Framework 4.7.2 或更高版本 |
| CPU | 温度、封装功耗、总占用率，第四栏可选风扇转速或主频 |
| GPU | 核心温度、功耗、负载、核心频率 |
| PSU | 暂无电源遥测，页面保留占位 |
| 兼容性 | 3D 模型仅作示意。各项读数取决于硬件、驱动和采集来源，缺少数据的项目显示横线 |

v0.3.1 已在实体底座核对 CPU 页四项读数。v0.3.2 使用模拟唤醒通知验证重新采集，欢迎反馈真实睡眠和休眠后的表现。HWiNFO 读取器通过了模拟共享内存测试。

## 开发历程

| 版本 | 实测与改进 |
| --- | --- |
| v0.1.0 · 原型 | 通过原厂服务获取读数，用 USB HID 驱动底座。首次实测发现占用率正确，温度、功耗和转速却与窗口不符。 |
| [v0.2.0 · 历史测试版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.2.0) | 修正多字节数值的发送顺序，取消转速与频率轮播。用固定值连续测试 20 秒，实体屏正确显示 44 °C、36 W、2% 和 1105 RPM。此版仍需原厂服务。[查看当时的源码和界面](https://github.com/sttccc/CH270-Rust/tree/v0.2.0) |
| v0.3.0 · 内测 | 加入 PawnIO 和 HWiNFO 两种独立采集方式。实测发现，即使以管理员身份运行，部分硬件仍无法通过 PawnIO 取得完整读数。 |
| [v0.3.1](https://github.com/sttccc/CH270-Rust/releases/tag/v0.3.1) | 更新 PawnIO 采集模块，增加权限标识、管理员重启和逐项诊断。在已验证的硬件上，CPU 页四项实时读数均已恢复。 |
| [v0.3.2](https://github.com/sttccc/CH270-Rust/releases/tag/v0.3.2) | 唤醒后重建采集连接，过滤异常功耗。增加传感器安装选项和一次授权的 PawnIO 登录启动。 |
| [v0.4.0 · 单文件 3D 测试版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.4.0) | 3D 机箱、底座控制、传感器采集与诊断共用一个 EXE。点击模型底座弹出设置。支持拆解、俯视、左视和只读预览。 |
| [v0.4.1 · GPU 渲染测试版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.4.1) | 新增 Direct3D 11 硬件渲染和软件回退。切换视角、拆解、查看部件与打开底座时平滑过渡。改进高 DPI 点击定位、唤醒恢复与传感器异常处理。 |
| v0.5.0 · 本地测试版 | 风扇叶片根据实测 RPM 旋转，可手动绑定五把机箱风扇。CPU 散热器和显卡按各自温度着色。 |
| v0.5.1 · 本地测试版 | 显卡三路转速独立联动，六个温度区域独立着色。新增五个硬件详情页、按需磁盘采集、I/O 朝下的主板和翻面查看 M.2 的功能。电源风扇默认做示意动画。 |
| v0.5.2 · 本地测试版 | 手动绑定四个 M.2 槽位，支持翻面定位和盘温着色。新增显卡 PCB 视图，可查看核心、显存、整卡功耗和 PCIe 总线负载。 |
| [v0.5.3 · 公开测试版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.5.3) | 汇总 v0.5 系列的改进。主板正面显示分区温度，点 CPU 可查看双 CCD 开盖模型，支持旋转、缩放和合盖。 |
| [v0.5.4 · 公开测试版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.5.4) | 新增风扇布局。支持逐把增删、正反叶与正反装、侧面三把 120 mm 或两把 140 mm，以及独立转速绑定。点击底扇可从下方查看中空底座和进风网。 |
| v0.5.5 · 本地预览版 | 顶栏精简为视图、机箱、设置。动态监测和风扇布局可直接切换。数据来源和登录启动移到设置，底座只保留数显控制。 |
| [v0.5.6 · 正式版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.5.6) | 合入 v0.5.5 的导航改进。六类硬件独立选源，支持 NVML、测点别名和手动绑定。改进转场、旋转抗锯齿和风扇局部重绘。 |
| v0.5.7 · 本地预览版 | 支持自定义硬件名称。按 `F6` 集中管理，或直接在硬件详情和风扇布局中改名。 |
| v0.5.8 · 本地画质优化版 | 加入三档画质并优化拖动响应。改进 3D 材质、摄影棚光照和前玻璃反光。改用局部温度提示，保留芯片和 PCB 温区。 |
| [v0.5.9 · 正式版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.5.9) | 合入 v0.5.7 的硬件命名和 v0.5.8 的三档画质，随视角细化机箱和硬件。显卡先看风扇面与整卡功耗，可再拆开查看 PCB。点击单扇查看转速、安装和接口。 |
| v0.5.10 · 随 v0.5.12 发布 | 整机风扇定位、同级设置标签、硬件详情与来源及测点互相直达。可在单扇详情中直接选择其他风扇。 |
| v0.5.11 · 随 v0.5.12 发布 | 预览按程序路径复用，关闭预览释放连接，分组显示采集异常和最近成功时间，复用未变化的数显图像。 |
| [v0.5.12 · 正式版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.5.12) | 新增可单独开关的主界面气流、随视角遮挡的局部薄雾、模型选扇和布局页转速绑定。合入 v0.5.10 和 v0.5.11 的改进。 |
| v0.5.13 · 本地开发预览 | 曲线预演、实测转速对照、近 5 分钟温度趋势和候选控制通道。尚未正式发布。 |
| v0.6.1 · 本地合订版 | F7 可开启四路登录接管，按已确认的曲线直接启动，从托盘停止并恢复。 |
| v0.6.0 · 本地合订版 | 各路自动跟温、独立曲线和下限、可选固定输出，逐路试转、恢复核对，水泵接口仅监测。 |

后续验证计划见[开发路线](ROADMAP.md)。

## 开始使用

以下为 **v0.5.12 正式版** 的安装步骤。只预演曲线时，直接在开发包目录运行 `.\ch270.exe --preview` 即可，无需退出原控制程序。

1. 下载 `CH270-Rust-v0.5.12-Windows-x64.zip` 和同名 `.zip.sha256` 文件。在下载目录打开 PowerShell，运行 `Get-FileHash .\CH270-Rust-v0.5.12-Windows-x64.zip -Algorithm SHA256`，将结果与校验文件首列对照，大小写不影响比较。核对一致后解压到固定目录。从旧版升级时，先从托盘退出旧版，点主窗口 × 只会收进托盘。采集模块需要 .NET Framework 4.7.2 或更高版本。
2. 如正在运行 DeepCool 桌面程序，请从托盘退出它。无需卸载或停服务。若原厂软件同时负责调速，先确认退出它不会影响你的调速方案。
3. 打开 `ch270.exe`。未检测到 PawnIO、DeepCool 或可用的 HWiNFO 共享内存时，程序会显示“安装选项”。可以前往 [PawnIO 官网](https://pawnio.eu/) 安装标准签名版驱动，或访问 [DeepCool 下载中心](https://global.deepcool.com/downloadpage/)。也可跳过，之后从 **设置 → 常规 → 安装选项** 再打开。程序不会静默安装驱动。
4. 按 `Ctrl+,` 打开 **设置 → 常规**，选择全局来源，需要时在 **硬件来源** 为个别硬件单独选择。使用 PawnIO 读取 CPU 和主板风扇时，推荐按下方[登录启动](#登录启动)设置一次。只想本次使用时，点击“以管理员身份重启”。HWiNFO、DeepCool 服务和 NVML 可按普通权限读取。
5. 按 `F2` 打开 **底座显示**，核对预览与实体屏的四项读数。默认显示 CPU、摄氏度和 CPU 风扇转速。如主板使用通用接口名，请手动选择对应风扇接口。
6. 正式控制时关闭窗口会收进托盘。单击托盘图标可显示机箱，右键可打开底座显示、动态监测、风扇布局和设置。切回旧版前请点“退出程序”。显示设置自动保存到 `%APPDATA%\CH270-Rust\settings.json`。

## 登录启动

**从 v0.5.9 或其他旧版升级**　从托盘退出旧版，运行新目录中的 `ch270.exe`。旧设置保存在 `%APPDATA%\CH270-Rust\settings.json`。需要登录启动时，到新版「设置 → 常规」检查「登录时自动启动」，未勾选时重新启用。只使用 `--preview` 可保留现有启动项。

**用过 v0.5.12 预览包的用户**　如果只运行过 `--preview`，无需处理登录副本。只有曾用同版本的其他构建启用 PawnIO 登录启动，才需要核对受保护的 `ch270.exe`。登录任务按版本路径识别，勾选状态无法区分同版本的不同构建。程序不会自动覆盖内容不同的同名文件，重新启用时可能提示“程序文件不匹配”。

1. 确认正式版 ZIP 的校验值。运行 `whoami /user` 查看当前用户 SID，在任务计划程序中核对 `CH270-Rust-<用户 SID>` 的操作路径。只检查 `%ProgramFiles%\CH270 Rust\<用户 SID>\0.5.12\ch270.exe`。文件不存在或 SHA-256 与解压目录中的 `ch270.exe.sha256` 首列相同，即可跳过下面两步。
2. 文件不同且已确认是旧预览包时，在原程序的「设置 → 常规」取消「登录时自动启动」（若已勾选），从托盘退出旧程序，并关闭同版本预览窗口。用管理员权限将上一步核对过的 `ch270.exe` 改为未占用的备份文件名，例如 `ch270-preview.bak`。保留采集目录和其他版本的文件。
3. 从正式版的解压目录启动 `ch270.exe`，按下面的方法重新启用登录启动。程序会创建新的受保护副本。若错误指向采集模块或其他路径，请先核对报错文件，勿套用上述改名步骤。

**启用 PawnIO 登录启动**

1. 已安装 PawnIO 的用户在 **设置 → 常规** 选择全局“自动”或“PawnIO”，勾选“登录时自动启动”，阅读提示后确认 Windows 管理员授权。
2. 确认已启用管理员登录任务后，下次登录约 5 秒后程序会自动在托盘启动。若开机时主板驱动未就绪，采集模块会重试。原厂程序也在自启动时，请在原厂关闭桌面程序自启动以免争用底座。
3. 取消勾选可移除本程序的登录任务。安装了 PawnIO 时，只要 GPU 以外的任一组使用“自动”或“PawnIO”，登录启动就需要管理员授权。仅给 GPU 指定 NVML 不影响其他组的权限需求。

管理员登录任务仅适用于当前管理员账户。程序先核对采集模块的 SHA-256，将运行所需文件放入 `%ProgramFiles%\CH270 Rust\<用户 SID>\<版本>`，然后注册名为 `CH270-Rust-<用户 SID>` 的交互式登录任务。任务不保存密码。普通自启动使用当前用户的 Run 项。卸载前先取消自启动并退出程序，再删除自己的程序副本及对应版本的采集目录。

首次使用 PawnIO 时，程序核对内置组件并按需展开。普通权限使用 `%LOCALAPPDATA%\CH270-Rust\<版本号>\`，管理员权限使用 `%ProgramFiles%\CH270 Rust\<用户 SID>\<版本号>\`。后台采集进程 `ch270-sensors.exe` 由主程序管理，不需要手动启动。PawnIO 驱动仍需另外安装。使用 HWiNFO 或 DeepCool 时直接读取对应服务。

## 传感器来源

「硬件来源」按组显示状态。某组离线时，其他正常的组仍会刷新。若提示 DeepCool 连接已满，请先退出不用的预览。若提示权限不足，请核对当前采集来源和启动权限。来源不支持当前硬件组时，可为该组另选来源。切换来源或更改绑定时，对应组的成功采样时间会重置。

按 `Ctrl+,` 打开 **设置 → 常规**，全局可选自动、PawnIO、HWiNFO 或 DeepCool。切到 **硬件来源**，可分别设置 CPU、GPU、主板、内存、硬盘和风扇。举例来说，全局选 PawnIO，只把 GPU 改为 NVML，其余组保持“跟随全局”。

![硬件来源，CPU 需要权限时 GPU 等组仍能刷新](docs/images/CH270-sources.png)

图中的预览以普通权限运行。CPU 指定了需要管理员权限的 PawnIO，GPU 通过 NVML 独立读取。主板显示「不支持」是因为这一组跟随全局选择了 DeepCool，可以单独指定其他来源。

- **跟随全局** 会沿用常规页的选择。单独选 **自动** 会按下表顺序为这一组寻找完整读数，跳过不支持的来源。不同组可用不同来源，同一组只用一个来源。CPU 风扇接口属于风扇组。
- **指定来源** 后，断开时该组会提示异常并等待恢复，其他组继续采集。底座当前页面缺少必要读数时会暂停显示。仅缺少所选风扇时，界面显示横线，底座转速栏暂时为零。

| 选择 | 工作方式 |
| --- | --- |
| PawnIO | 随包的 LibreHardwareMonitorLib 0.9.7-pre746 采用官方 PawnIO.Modules 0.2.11，已在 PawnIO 驱动 2.2.0 上验证。随主程序按需启动和退出，无需另开硬件监控软件。CPU 温度、功耗及风扇可用性取决于驱动、权限及主板支持。 |
| HWiNFO | 运行独立版 HWiNFO64，打开传感器监控，在设置中启用 Shared Memory Support（共享内存支持）。非 Pro 版共享内存持续运行 12 小时会自动关闭，需手动重新启用。参见[版本说明](https://www.hwinfo.com/licenses/)。 |
| DeepCool | 兼容已有的 JZFS Sensor Bridge Service v2，选择或自动回退到此来源时需要原厂服务。已联调 DeepCool 1.2.13。 |
| [NVIDIA NVML](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html) | 仅限 GPU 组，读取 NVIDIA 驱动枚举的第 1 张卡（索引 0）。从 Windows 系统目录加载 `nvml.dll`，无需另装采集服务。可读核心温度、功耗、占用率和频率，显存和转速视驱动支持而定。 |

### 测点管理

按 `F5` 或打开 **设置 → 测点管理**。选择硬件组，用滚轮翻页。点选一行可以设置别名，或把读数绑定到同一组、同一量纲的显示项。例如，要让 GPU 功耗显示整卡读数，在 GPU 组中选中整卡功耗测点，再点“绑定到…”并选“GPU 功耗”。点击“解除绑定…”可逐项恢复自动匹配。设置别名时留空并保存，可以恢复原名。

![测点管理，查看实时读数、别名和手动绑定](docs/images/CH270-points.png)

- CPU 和 GPU 可绑定温度、功耗、占用率及频率。GPU 还支持热点、显存温度和三路风扇转速。主板可绑定 CPU、系统、供电、芯片组温度，内存可绑定频率和占用率。
- 没有对应显示项的读数仅供查看，电压和硬盘健康度取决于驱动支持。无法区分的同名测点不能绑定。CPU 风扇接口在底座显示（`F2`）选择，机箱风扇在动态监测（`F3`）分配，硬盘仍在硬盘详情页指定 M.2 插槽。
- 换源或测点消失时，程序保留绑定并提示，暂用当前组内自动匹配的读数。切回原来源且测点恢复后，原绑定会再次生效。

## 显示与启动

- CPU 前三项为温度、封装功耗和总占用率，第四项手动选择转速或频率。没有手动绑定频率时，独立采集优先使用当前各核心的最高时钟，缺少单核时钟时使用可用的整体时钟。第四栏不自动轮播。
- GPU 为核心温度、功耗、负载和频率。PawnIO 和 HWiNFO 优先选择数据完整且可识别的独显，DeepCool 沿用原厂服务的选择，NVML 固定读取索引 0。不同工具的传感器口径、采样时刻和取整方式可能不同。
- PSU 仅保留原有页面和手动选项，尚无电源遥测。窗口显示横线，底座对应栏位为 0。
- 可切换 °C / °F 和熄屏。日常数显和监控不会自动调速，也不控制灯效、水泵或其他屏幕。温度、功耗、风扇及显卡监控能否完整读取取决于具体硬件。
- Windows 通知唤醒或检测到采样中断至少 5 秒时，程序会释放旧连接并重新采样。CPU 或 GPU 的单个功耗值超过 1500 W 时会丢弃该组读数，防止将异常值写入屏幕。等待有效数据期间可能短暂熄屏。界面在采样中断 5 秒时隐藏过期读数。超出四位显示范围的转速和主频按缺失处理，CPU 转速页可在主频缺失时继续使用。
- 升级时请从托盘退出旧版。已有显示设置会保留。启用了开机自启的用户请核对新版的[登录启动](#登录启动)设置。
- 仅支持一台 CH270 DIGITAL。运行中检测到 DeepCool.exe 时会停止写屏。设备重连后会自动重试。

## 诊断

在 `ch270.exe` 所在目录打开 PowerShell。诊断已合入主程序，原来的 `ch270-check.exe` 命令改用 `ch270.exe --check`。下列命令均不写屏，诊断参数不会保存到设置。`| Out-Host` 让 PowerShell 等待图形程序的命令行输出。使用 `--report` 时在当前目录生成 ch270-report-进程号.txt，包含进程权限、硬件型号、所选设置、读数、报文和错误信息。使用 PawnIO 时，第一帧还会列出驱动版本、采集模块权限和原始传感器读数。分享前请检查内容。

默认按已保存的设置诊断。指定 `--source` 时，本次忽略分组来源和测点绑定，便于核对单个来源。NVML 仅适用于 GPU，示例如下。

```powershell
.\ch270.exe --preview
.\ch270.exe --preview --software
.\ch270.exe --check-renderer | Out-Host
.\ch270.exe --verify | Out-Host
.\ch270.exe --check | Out-Host
.\ch270.exe --check --source pawnio --mode cpu --samples 5 --report | Out-Host
.\ch270.exe --check --source pawnio --mode gpu --samples 3 | Out-Host
.\ch270.exe --check --source nvml --mode gpu | Out-Host
.\ch270.exe --check --source hwinfo | Out-Host
.\ch270.exe --check --source deepcool | Out-Host
```

`--check-renderer` 单独渲染一帧并检查底座位置，输出显卡型号。它不访问传感器或底座。硬件渲染失败时该命令返回非零退出码，主程序仍可用软件渲染。

`--verify` 只校验内置采集文件，成功返回退出码 0。单独保留 EXE 的用户可在可写目录中执行 `.\ch270.exe --licenses | Out-Host`，将许可、来源说明和模块源码导出到新目录 `CH270-licenses-v<版本号>`。

若需单独核对数字编码，先退出所有写屏程序，并确认有可用的实时来源，再执行 `.\ch270.exe --check --test | Out-Host`。该命令会向底座写入固定的 **44 °C、36 W、2%、1105 RPM** 共 20 秒。完成后按设置写入一帧实时数据，然后退出。需要持续刷新时重新打开主程序。

## 开发文档

[工作区与构建产物](docs/development/工作区.md) · [软件架构](docs/architecture/架构说明.md) · [底座通信协议](docs/protocol/底座通信.md) · [版本记录](CHANGELOG.md) · [开发路线](ROADMAP.md)

## 从源码构建

在 Windows 上安装 Rust stable（MSVC x64）、Visual Studio C++ 生成工具和 Windows 10 或 11 SDK（含 x64 的 `fxc.exe`）。构建时编译并嵌入着色器，运行时无需安装 SDK。首次构建需要从 crates.io 和 NuGet 下载依赖。若正在运行当前目录里的同版程序，请先从托盘退出，以便更新可执行文件。

```powershell
.\build.ps1 -Package
```

当前源码的构建结果位于 `dist\preview\CH270-Rust-v0.6.1-Windows-x64\`。使用 `-Package` 时，`CH270-Rust-v0.6.1-Windows-x64.zip` 及其 `.sha256` 文件会生成在 `dist\packages\`。[GitHub Actions](https://github.com/sttccc/CH270-Rust/actions/workflows/windows.yml) 会对主分支、拉取请求和 `v*` 标签执行格式检查、Clippy、单元测试与打包。云端任务不写入硬件，正式的下载文件请从 Releases 获取。

- 主程序使用 Rust 2024、MSVC x64 工具链和 Windows SDK。sensors/Collector.cs 使用 .NET Framework 自带的 x64 C# 编译器构建。采集子进程只接受读取请求，通过标准输入输出和 Rust 传输数据。用 `build.ps1` 构建会把采集模块、所需 DLL 和校验清单嵌入主程序。直接使用 `cargo build` 的开发版不含 PawnIO 采集组件，不能注册管理员登录任务。
- 有完整依赖缓存时可加 `-Offline`。`sensors/packages.json` 列出了每个 NuGet 包的版本、文件及 SHA-256。第三方许可与源码说明随包附在 licenses 目录。
- `src/chassis.rs` 生成三维网格，`src/ui/twin` 负责相机、拾取、深度缓冲和屏幕投影。独立导出可运行 `cargo run --locked --example export_glb -- CH270.glb`，需要指定尚不存在的输出文件。
- `src/sensors` 管理来源选择、独立采集和 [HWiNFO 共享内存](https://www.hwinfo.com/forum/threads/shared-memory-interface-v2.1032/)。`src/bridge.rs` 只用于原厂兼容模式。USB 报文沿用 v0.2.0 已验证的大端格式，参见 [CH 系列第二代映射表](https://github.com/Nortank12/deepcool-digital-linux/blob/main/device-list/tables/ch-series-gen2.md)。
- 在有 Direct3D 11 硬件和本地依赖缓存的开发机上运行 `.\tools\benchmark\studio.ps1 -Runs 3`，用模拟读数生成十个固定视角的 BMP，并报告单帧耗时的中位数（P50）和第 95 百分位（P95）。计时含像素回读与模拟底座画面更新，不含 GDI 界面合成和屏幕显示。
- 有支持 Direct3D 11 的显卡时，执行 `cargo test --locked --release --bin ch270 hardware_matches_software -- --ignored --nocapture`，对照软硬件渲染结果并测量拖动场景的单帧耗时，计时包括回读，不包括 GDI 和显示器刷新。
- `cargo test --locked` 运行单元测试。连接底座并运行 JZFS 服务时，可执行 `cargo test --locked --test hardware -- --ignored --test-threads=1` 进行只读集成测试。

## 反馈与许可

欢迎在 [Issues](https://github.com/sttccc/CH270-Rust/issues/new/choose) 报告兼容性问题。请注明软件版本、主板型号、受影响硬件组的实际来源、权限、手动绑定和异常栏位。发布照片或诊断信息前，请遮盖个人信息。

本项目由社区独立开发，与 DeepCool 无官方关联。CH270 Rust 自有代码使用 [MIT 许可证](LICENSE)，著作权归 sttccc 所有。第三方库与模块各自保留原许可，详见[第三方来源和许可清单](https://github.com/sttccc/CH270-Rust/blob/main/sensors/notices/Sources.txt)。Windows 发布包内也附有 `licenses` 目录。

## English

CH270 Rust is an unofficial Windows x64 controller for the **DeepCool CH270 DIGITAL** case display (USB `3633:0016`). Inspect live temperatures in the 3D case while your physical display keeps showing the CPU or GPU page you chose. The app reads fan speeds without changing fan curves.

**Latest stable release**　[Download v0.5.12 for Windows x64](https://github.com/sttccc/CH270-Rust/releases/download/v0.5.12/CH270-Rust-v0.5.12-Windows-x64.zip) · [SHA-256](https://github.com/sttccc/CH270-Rust/releases/download/v0.5.12/CH270-Rust-v0.5.12-Windows-x64.zip.sha256) · [Release notes](https://github.com/sttccc/CH270-Rust/releases/tag/v0.5.12) · [19-second demo](docs/images/CH270-tour.webp)

Verify the ZIP against the SHA-256 file and extract it to a permanent folder. Exit the old controller from the tray before starting `ch270.exe`. To try the new UI alongside an older installation, run `.\ch270.exe --preview` in PowerShell. Preview mode leaves the display, saved settings and startup entry unchanged.

### Fan curve preview in the local v0.6.1 build

This combined build is local. Launch ch270.exe once for display and fan management. F2 opens the base settings. F7 opens the fan dashboard. No fan channel is armed at sign-in. Use a local build with `.\ch270.exe --preview` and press `F7` to open **机箱 → 风扇调控 → 单路预演**. The stable v0.5.12 download does not include this page.

Compare live temperatures with idle, gaming, CPU rendering or custom inputs. The default mode calculates CPU and GPU demand separately and takes the higher percentage. Both temperatures must be available. CPU-only, GPU-only and fixed duty modes are also available. Each curve accepts 2–12 points at 20–100 °C and 0–100% duty. Click to add, drag to adjust, double-click to edit precisely or right-click to delete.

Compare the estimate with measured RPM or open **趋势与通道** for five minutes of real temperatures and any candidate motherboard controls reported through PawnIO. Readings do not establish fan wiring or write support. **保存曲线** saves the profile in normal mode. **暂存曲线** keeps it in memory until the preview exits. Editing or saving curves never starts a physical fan test.

### Automatic fan control in v0.6.1

After verifying all four headers, save your automatic profiles and enable **登录自动接管** in F7 on the installed PawnIO logon task. This opt-in starts CPU_FAN and SYS_FAN1, 2 and 4 directly at the calculated duty after Windows sign-in. There is no full-speed trial on this path. Use F7 or the tray to stop and restore. Turn off the F7 option to disable future starts. Changes to the saved profiles require confirmation again. Missing profiles never trigger a fallback to default curves.

Open **打开自动调速** from F7 or the tray, or use `.\ch270.exe --fan-auto-demo` for a simulated run. The separate elevated `.\ch270.exe --fan-auto` window requires PawnIO and the MS-7E92 with NCT6687DR. A GPU-based source requires a valid NVIDIA NVML temperature. No header is selected when launching the standalone editor. Stop control and verify recovery in the old window before switching.

CPU_FAN defaults to CPU temperature. SYS_FAN1, 2 and 4 each have a separate graph evaluated at the hotter of the CPU and GPU temperatures. Choose either sensor separately or switch individual headers to a fixed output. SYS_FAN3 is disabled and PUMP_SYS is read-only. Use only direct connections to the CPU cooler fan or independent case fans.

Drag 2–12 nodes and pick a stable minimum for each fan (1–100% duty). Automatic control interpolates between points, holds endpoint values and enforces the selected minimum. Falling demand must persist for three samples before the first reduction. Decreases are limited to five points per sample. Thermal protection can request full duty. Changes during a run require **应用本路曲线**. Save points, sources and limits after stopping. The 4.x file is read only when seeding a missing `fan-control.json`. Saving never starts control. The `--fan-manual` and `--fan-manual-demo` entry points default to fixed outputs.

For attended validation, stay present under low load, verify wiring and exclude competing writers. Check readings, confirm each 3-second 100% trial separately and verify restoration. Late tachometer responses are checked during read-only recovery without extending the full-duty trial. The SYS_FAN1 demo exercises this path. Review targets before starting. Stop and check restoration for every selected header. Hardware stalls, forced termination or power loss can prevent recovery. The older single-header experiments below remain separate.

### Earlier single-header control in Alpha 3.2

The controller allows brief contention for the motherboard bus within the current sample deadline. A timeout stops control and triggers a restoration attempt. The most recent verified output during control is shown separately from the restored baseline.

Use `.\ch270.exe --fan-curve-demo` to rehearse with simulated data. Hardware operation remains unverified. The separate elevated `.\ch270.exe --fan-curve` window requires PawnIO and one independently wired case fan on SYS_FAN1 of the MS-7E92 with NCT6687DR. It uses your saved F7 profile. If no profile exists, you can explicitly opt into the built-in mixed curve for this session only. Incomplete profiles block startup. Exit competing controllers and their services first. CPU uses the board's CPU Core reading. GPU and mixed profiles require NVIDIA GPU 0 via NVML.

The control window defaults to a temporary 60% manual slider. It never saves the slider value to the curve profile. Pick the adjacent curve option to use the selected profile. The manual path uses board CPU and system temperatures and does not require NVML. Changing modes disarms the session. The worker keeps one motherboard instance across inspection, trial and control. It checks both the initial command and actual output before reporting active control. No write is repeated while waiting for readback.

If MSI Center is running, the SYS_FAN1 window checks its known component layout. Only continue after confirming that MSI and other software do not manage this header. Unknown layouts, recognized motherboard fan modules and changes to the monitored background processes block or interrupt control. The separate single-header test still requires MSI to be closed.

Stay present. Check the original mode and feedback, acknowledge the wiring and confirm a three-second full-speed test. The read-only check after release allows up to 15 seconds for the fan to slow down. It requires two consecutive stable readings and a separate check of the original mode and command. Only after verified recovery can you start continuous control separately. It begins at full speed with a floor of at least 40% and the original duty. Stop from the dialog and check the read-back. An initially manual header returns to its original manual command. Terminating the helper or blocking the driver can leave the last duty in effect. Control never starts automatically at logon.

### Single case fan test

Use `.\ch270.exe --fan-demo` for an offline simulation with no driver access. For an attended test only, launch `.\ch270.exe --fan-test` separately as administrator with PawnIO. The initial target is one independently wired case fan on SYS_FAN1, SYS_FAN2 or SYS_FAN4 of the MS-7E92 with NCT6687DR. Check the wiring and exit competing fan controllers first. Never select a pump, CPU fan or shared header.

A read-only check, acknowledgement and confirmation are required before each pulse. The request is 100% duty for a nominal three seconds, followed by an attempt to restore the original mode and command and verify feedback. Stop the test from the dialog. Hardware calls may delay recovery. Forced termination can leave the fan at full speed. Check RPM and restart to verify BIOS settings if necessary. Physical response and fault recovery await supervised validation.

### Changes in v0.5.12 since v0.5.9

The v0.5.12 release includes the navigation changes from v0.5.10 and the preview and sensor improvements from v0.5.11.

Turn on **视图 → 主界面气流** to [show airflow on the main screen](docs/images/CH270-home-airflow.png). It is off by default. The app remembers this choice in normal mode. Mist follows the hardware as you orbit, switch to top or left views, or separate components in the exploded view. Turning fan animation off keeps the cues visible and still. The main switch is independent of **全部风向** in the layout and does not change hardware detail views.

Select a case fan in the model or the list under **机箱 → 风扇布局**. By default, only that fan shows mist. Teal indicates intake and light orange indicates exhaust. Changing the blade type or flipping the mount reverses the indicated direction. Drag to orbit, right-drag to pan, and scroll to zoom. Use **转速接口** to assign or clear an RPM source. Shared readings are marked.

Enable **全部风向** to see all installed case fans, the three front intakes on the graphics card and both sides of the CPU tower cooler. Teal marks the cool intake below the tower. Light orange marks the warm outlet above the fins. Leaving the layout turns this option off. The full-card view also shows the intakes. They disappear on the back of the card and in the PCB view. Press `F4` in the layout to inspect one fan. Choose the CPU fan under **选择风扇** to see its intake alone, without the tower.

Mist stays near fan openings and the fin outlet. Per-pixel scene depth hides mist behind hardware. The colors indicate direction and the cool or warm side only. They do not predict airflow paths, air temperature or flow rate inside the case.

Mist speed follows the measured RPM of each fan. At zero or with no reading, the CPU fan, each affected GPU fan and any assigned case fan show a static direction cue with stationary blades. Unassigned case fans use a fixed mist speed with stationary blades. Hiding or minimizing the window, disabling fan animation or turning off Windows animations pauses the effect. The animation never changes physical fan speeds.

### Preview and sensor changes from v0.5.11

Reopening a preview from the same executable in the same Windows user session restores its window and temporary edits. Closing the preview exits and releases its sensor connections. The normal controller still stays in the tray. Open **设置 → 硬件来源** for the affected hardware group, retry status and last successful sample time. The renderer reuses unchanged display digits when possible.

### Navigation changes from v0.5.10

The fan layout keeps the full case in view and highlights the selected fan in place. You can switch directly between all four settings tabs. Click the source badge in a hardware inspector to view its data source, or press `F5` to check readings. From the GPU PCB, press `Esc` to return to the card or click × to return directly to the case.

### Hardware inspection

Hover over a fan in the case to see its speed. Click a case, CPU or power supply fan to inspect both faces. Use **选择风扇** to pick a fan directly or the arrow keys to cycle through them and `Esc` to return. Case fans show position, size, airflow and header assignment. A dash means no reading. Zero means the sensor reported a stopped fan. The power supply fan is illustrative.

Click a component to inspect the CPU package, graphics card PCB, motherboard connectors or memory. The individual fan view shows both faces and the mounting holes. Zooming in on the whole case adds exterior details first, then the full assembly. The included GLB contains the full default assembly. Component geometry and placement are approximate.

### Materials and lighting

Run `.\ch270.exe --preview` to see the [new window](docs/images/CH270-studio.png) alongside your current version. Rotate the case to compare glass reflections, metal and plastic. Press `F3` to open the thermal and fan animation settings. The CPU cooler uses its vent pattern and trim for temperature cues. The graphics card uses local accents. Chip and PCB readings retain their individual color zones.

Open **视图 → 画质** to switch between Eco (native resolution), Balanced (default) and High (wider contact shadows). Changes apply immediately to the GPU viewport. Software rendering uses its own sampling policy. Preview mode does not save your choice.

The build generates a studio environment map with diffuse lighting and five GGX roughness levels. The included GLB shares the base colors, metallic and roughness values. Direct3D 11 rendering, the software fallback, GDI composition, sensor collection and physical display control follow the existing design.

With a Direct3D 11 device and cached build dependencies, run `.\tools\benchmark\studio.ps1 -Runs 3` from the source tree. The benchmark uses simulated readings, exports ten fixed-view BMPs and reports median and 95th-percentile frame times. Timing includes readback and simulated display updates. It excludes UI composition and screen presentation.

### Custom hardware names since v0.5.7

Press `F6` or open **设置 → 硬件名称** ([Hardware names](docs/images/CH270-names.png)). Choose **核心硬件** (components), **风扇** (fans) or **硬盘** (drives). Click a row, enter up to 30 characters and select **保存** (Save). You can also select **改名** (Rename) in a hardware detail panel or for an installed fan in the fan layout. Press `Esc` once to return to the previous view. The screenshot shows the v0.5.10 layout. The demo was recorded with v0.5.6.

Your names appear in 3D labels and hardware details. The detail panel keeps the detected model visible when available. Hover over a shortened name to read it in full.

- Name the CPU, GPU, motherboard, memory, PSU and CPU cooler independently. Changing sensor sources preserves these names. If the same source reports a different CPU, GPU or motherboard model, review the name and save it again to acknowledge the change.
- The CPU fan has its own name. Case fan names stay with the mounting positions when you change headers. A drive keeps its name across slot changes while its unique identifier stays the same. A different source may supply a different identifier. Ambiguous drives cannot be renamed.
- To restore a single name, clear the field or choose **恢复默认**, then save. To reset every hardware name, choose **恢复全部默认** and confirm. Sensor aliases, bindings and the physical display stay unchanged. Names persist in normal mode. Changes made with `--preview` last only for that session.

### Sensor sources and controls

Press `Ctrl+,` to open **设置 → 常规** and choose a global source. In [硬件来源 (Hardware sources)](docs/images/CH270-sources.png), each group can follow the global setting, use automatic selection or use a specific source. Automatic selection tries PawnIO, HWiNFO, DeepCool and then NVIDIA NVML (GPU index 0 only), skipping unsupported sources. Each group uses one source at a time. If a pinned source goes offline, that group reports the problem while the others continue.

Press `F5` to open [测点管理 (Sensor readings)](docs/images/CH270-points.png). Choose a group, scroll through the pages and click a row to set an alias or assign a compatible reading. If a reading disappears, the app keeps the assignment and temporarily uses automatic matching within the group. For a standalone GPU check run `ch270.exe --check --source nvml --mode gpu`. Specifying `--source` ignores group overrides and bindings for that run.

When upgrading, exit the old app from the tray before starting the new version. Check automatic startup in [Settings](docs/images/CH270-general.png). The base panel controls the physical display.

**Earlier v0.5.12 builds with PawnIO startup**　The scheduled task can still run an older copy at the same path. Running only `--preview` does not create this task. If you enabled PawnIO startup in a previous v0.5.12 build, check the task action and compare `%ProgramFiles%\CH270 Rust\<your SID>\0.5.12\ch270.exe` with the hash in the extracted `ch270.exe.sha256`. Find your SID with `whoami /user`. If you confirm the file is an older build, turn off startup in that build, exit from the tray and close all v0.5.12 previews. With administrator permissions, rename just that executable to an unused backup name. Run the verified release from its extracted folder and enable startup again. The app will create a new protected copy. Leave the sensor folders and other versions intact.

Drag with the left mouse button to orbit, right-drag to pan and scroll to zoom. Click a component to inspect it or select **视图 → 拆解视图** for an exploded view. Click the display base or press **F2** to open [display settings](docs/images/CH270-settings.png). Click the source badge in a hardware inspector to open its source settings. Use the footer button or **F4** to inspect the selection in the sources, sensor or fan layout panel. Press **Esc** or click an empty area outside the panel to return to the previous view or component. Changes take effect immediately in normal mode. Run `ch270.exe --preview` for a read-only session alongside an older installation. The case interior is illustrative. The included `docs/CH270.glb` is a static model.

Click the CPU or its temperature on the motherboard to inspect the [CPU package](docs/images/CH270-cpu.png). Each CCD uses one measured temperature. The I/O die stays untinted unless a separate hotspot or average reading is available. Drag to rotate, scroll to zoom or select **合上顶盖** to replace the lid. The board view labels the CPU, VRM, chipset and hottest memory reading. System temperature appears beside the board name. Screens marked **采样回放** use recorded readings for illustration.

Click the GPU housing or one of its fans, or press `F4` in the case view to see the fan side of the entire card, with up to three independent RPM readings and total board power. Each GPU fan has a read-only speed label. Clicking a fan or its reading keeps the card in view. Select **拆开查看 PCB** to expose the circuit board. The die, memory, power connector and PCIe edge show live sensor readings when available. The four memory packages share one junction temperature. Select **查看整卡** to return to the cooler. The actual adapter name appears in the side panel.

Under **硬盘**, use the arrow keys to pick a drive and assign M2_1 through M2_4 by hand. M2_4 is on the back of the motherboard model. **未绑定** clears the assignment. Assignments persist in normal mode only. PawnIO queries storage while viewing drive details, drive names, drive sensor readings or a board with assigned drives. Anonymous or ambiguous readings cannot be assigned. Inspecting parts leaves the selected base page unchanged.

Select **机箱 → 风扇布局** to [edit case fans](docs/images/CH270-fans.png). The layout keeps the entire case in view. Select an installed fan to see it pulse gently in place. Empty positions have no highlight. With Windows animations disabled, the selected fan stays highlighted. Click **查看风扇详情** or press `F4` to inspect both faces of the selected fan. You can add or remove fans and choose three 120 mm or two 140 mm side positions. The open face points into the case in the normal mounting position. Reversing the blade pitch or flipping the mount reverses the indicated airflow. These settings affect only the model.

Open **机箱 → 动态监测** (`F3`) to control fan animation and thermal colors. The CPU fan follows the selected motherboard header. GPU channels 1–3 drive the three modeled rotors individually from top to bottom. Sensor-driven blades stop if the reading is missing or zero. Case fan positions start unassigned. A splitter can share one reading across several positions. Animation runs in slow motion while the numbers show measured RPM. The PSU fan spins by default as a visual effect without reporting RPM. Thermal colors use a shared visual scale. No physical fan controls are changed.

The app renders the case on a Direct3D 11 GPU. Click a component to move the camera closer and reveal live details. Press Esc or click empty space to return to your earlier view. You can interrupt a transition by dragging. The app follows the Windows animation setting. Run `ch270.exe --check-renderer` for a standalone hardware test, or `ch270.exe --preview --software` to compare the CPU fallback. Minimizing the window releases the scene while monitoring continues.

1. Extract the ZIP and start `ch270.exe`. The executable can run on its own. Run `ch270.exe --check` for diagnostics, `--verify` to check the bundled collector or `--licenses` to export license notices and module sources.
2. Install [PawnIO](https://pawnio.eu/) and run `ch270.exe` as administrator for CPU and motherboard readings. The app extracts its verified collector on demand. Alternatively, run HWiNFO64 with **Shared Memory Support** enabled. The DeepCool sensor service is optional.
3. Exit other programs that write to the same case display. The Chinese UI defaults to CPU temperature, package power, usage and fan RPM. Select **频率** for clock speed or **转速** for RPM.
4. **设置 → 常规 → 安装选项** opens the sensor setup choices. With PawnIO installed, select **自动** or **PawnIO** as the global source, enable **登录时自动启动** and approve elevation once. A per-user logon task starts the verified copy from Program Files at subsequent logins. Uncheck the option to remove the task. Non-GPU groups set to PawnIO or automatic selection can still require elevation when other groups use different sources.
5. Closing the window minimizes it to the tray. Use **设置 → 常规 → 退出程序** to exit. The app reconnects to sensors after wake and rejects implausible package power.

PSU telemetry is unavailable. Motherboard sensor coverage varies. Please report compatibility issues [here](https://github.com/sttccc/CH270-Rust/issues).
