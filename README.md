# CH270 Rust

**[v0.6.7 正式版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.6.7) · Windows 10 / 11 x64**　[下载 ZIP](https://github.com/sttccc/CH270-Rust/releases/download/v0.6.7/CH270-Rust-v0.6.7-Windows-x64.zip) · [SHA-256 校验文件](https://github.com/sttccc/CH270-Rust/releases/download/v0.6.7/CH270-Rust-v0.6.7-Windows-x64.zip.sha256) · [v0.6.2 演示 MP4](https://github.com/sttccc/CH270-Rust/releases/download/v0.6.2/CH270-Rust-v0.6.2-demo.mp4) · [English](#english)

CH270 Rust 是为九州风神 **CH270 DIGITAL** 机箱开发的非官方 Windows 工具。转动 3D 机箱，点开显卡看功耗、查看主板温度，实体底座可以一直显示你选好的 CPU 或 GPU 数据。

- **数显底座**　点模型底座或按 `F2`，切换显示模式、温度单位和熄屏。CPU 第四栏固定显示风扇转速或主频。
- **3D 监测**　点选部件查看实时读数，按 `F3` 配置温度着色和风扇动画。开启[主界面气流](#主界面气流)可以查看各扇口的进排风方向。
- **四路风扇调控**　按 `F7` 在主窗口拖动曲线、设定每路下限、查看温度趋势，也可选择登录后接管。**调速仅支持指定主板和接线**，请先核对[适用条件](#四路自动调速)。单独使用数显和监测无需启用调速。

**v0.6.7 更新**　可为每路风扇单独设置响应速度，减少温度短暂上升时的转速波动。按 `F3` 查看转速、风向和温度，按 `F7` 在全宽曲线图上调整节点。[查看风扇模型](#机箱风扇模型) · [从旧版升级](#升级常见问题)

![CH270 Rust v0.6.7 整机高画质视图，示例读数](docs/images/CH270-case-067.png)

<details>
<summary>展开查看 v0.6.2 的基本操作演示</summary>

![CH270 Rust v0.6.2 主窗口操作演示](docs/images/CH270-tour.webp)

动图、[完整 MP4](https://github.com/sttccc/CH270-Rust/releases/download/v0.6.2/CH270-Rust-v0.6.2-demo.mp4) 来自 v0.6.2。

</details>

截图随对应功能更新，调控页和温度趋势截图来自 v0.6.4。读数均为离线示例。3D 模型按参考装机绘制，尺寸和位置为近似值。ZIP 附使用说明、可编辑的 GLB 模型和第三方许可。

## 开始使用

1. 下载 ZIP 和校验文件。在下载目录用 PowerShell 运行 `Get-FileHash .\CH270-Rust-v0.6.7-Windows-x64.zip -Algorithm SHA256`，与 `CH270-Rust-v0.6.7-Windows-x64.zip.sha256` 首列对照。核对一致后解压到固定目录。升级前请[按原版本选择迁移方式](#升级常见问题)。
2. 如果 DeepCool 桌面程序正在写屏，先确认退出它不会影响散热，再从托盘退出。可以保留原厂传感器服务。使用 PawnIO 或 HWiNFO 监测时，无需安装原厂软件。
3. 运行 `ch270.exe`。若缺少可用来源，程序会显示「安装选项」。可前往 [PawnIO 官网](https://pawnio.eu/) 安装标准签名版驱动或访问 [DeepCool 下载中心](https://global.deepcool.com/downloadpage/)，也可跳过，稍后在「设置 → 常规」重新打开。程序不会静默安装驱动。
4. 按 `Ctrl+,` 选择[传感器来源](#传感器来源)。用 PawnIO 读取 CPU 和主板风扇时，点击「以管理员身份重启」或配置[登录启动](#登录启动)。HWiNFO 共享内存、DeepCool 服务和 NVIDIA NVML 可按普通权限读取。
5. 按 `F2` 对照预览与底座的四项读数。默认显示 CPU、摄氏度和风扇转速。若主板使用通用接口名，请手动选对应风扇接口。点主窗口 × 会收进托盘，单击托盘图标可重新打开。

## 四路自动调速

按 `F7` 或打开 **机箱 → 风扇调控**。四张卡片对应 CPU_FAN、SYS_FAN1、SYS_FAN2 和 SYS_FAN4。选择卡片只切换编辑对象，**开始调速会接管全部四路**。SYS_FAN3 禁用，PUMP_SYS 只显示读数。

**接管前请核对硬件和散热条件。** 当前仅支持 MSI MPG B850M EDGE TI MAX WIFI（MS-7E92）上的 NCT6687DR 控制器，需要管理员权限和 PawnIO。CPU_FAN 应连接 CPU 散热风扇，三路 SYS_FAN 各接独立机箱风扇。请勿将水泵、分线器或集线器接入受控接口。先退出其他调速软件，确认没有后台服务同时调速。占空比过低可能导致风扇停转。

![F7 风扇调控页，四路风扇与全宽温度曲线，使用示例读数](docs/images/CH270-control-wide.png)

[拖动曲线节点](docs/images/CH270-control-drag.png) · [响应灵敏度](docs/images/CH270-response.png) · [温度趋势](docs/images/CH270-history.png)

1. **选择温度。** 点一张卡片，选 CPU、GPU 或「两者取高」。CPU_FAN 默认跟随 CPU，机箱风扇默认用两个温度中较高的一个查询各自的曲线。使用 GPU 或「两者取高」需有 NVIDIA NVML 温度读数。
2. **调整曲线。** 横轴是温度（°C），纵轴是占空比（%）。拖动节点时查看温度和占空比，选中后用方向键或图下方的加减按钮微调。点空白处加点，右键点节点删除。按风扇能稳定运转的范围设置最低占空比。
3. **保存并运行。** 空闲时点「保存曲线」或点「开始调速」并按提示确认。运行中改好曲线后点「保存并应用」。运行中如需临时固定输出，选「固定输出」，上下拖动水平线设置占空比，再点「保存并应用」。RPM 显示实际转速，点「温度趋势」查看近期温度。
4. **停止并检查。** 主窗口点 × 会收进托盘并继续调速。要结束控制，在 `F7` 或托盘点「停止并恢复」，等程序核对接管前的模式和指令。若恢复未确认，请检查实际散热和主板控制状态，避免强制结束程序。

锁屏、挂起或反馈异常时，程序会尝试恢复接管前的模式和指令。若接管前处于手动模式，恢复后仍是手动模式。强退、驱动阻塞或掉电时无法保证恢复。

### 响应灵敏度

在 `F7` 点风扇卡片，逐路选预设或「自定义」，运行中点「保存并应用」。旧曲线和下限保留，未设置响应时 CPU_FAN 用「均衡」，机箱风扇用「静音」。想减少短时升温带来的转速波动，可先试「静音」。实测温度仍显示当前读数，调速温度用于查曲线。

| 预设 | 中值窗口（次） | 升速等待（轮） | 降速确认（轮） | 每轮最多升 / 降（百分点） | 温差（°C） |
| --- | ---: | ---: | ---: | ---: | ---: |
| 即时 | 1 | 0 | 3 | 100 / 5 | 0 |
| 灵敏 | 3 | 1 | 3 | 15 / 5 | 1 |
| 均衡 | 5 | 2 | 5 | 8 / 4 | 2 |
| 静音 | 7 | 3 | 8 | 5 / 3 | 3 |
| 自定义 | 1、3、5、7 | 0–5 | 1–10 | 各 1–100 | 0–5 |

每轮约 1 秒，平滑和等待同时进行。「即时」升速不等待，降速仍需确认。**v0.6.7 不会因达到固定温度而强制满速。** 请检查曲线高温端和固定占空比，尤其是持续负载下的温度。固定输出不随温度变化。必要读数异常时仍会尝试恢复原控制。

### 登录后直接接管

先在「设置 → 常规」启用 [PawnIO 管理员登录启动](#登录启动)，在安装版的 `F7` 页保存四路曲线，打开「登录接管」。下次登录时，程序会等待传感器就绪，核对硬件和读数后按曲线调速。**固定输出只在本次调速生效。**

开启登录接管后，在本页保存曲线会同步更新登录曲线。手动停止后本次登录不会自动重启调速。若要停用以后的登录接管，请另将「登录接管」切到「关」。更换接线前请先完成这两步。缺少有效曲线或必要读数时，程序不会套用默认曲线接管。

**v0.6.7 的恢复规则**

- 已确认主板、但未检测到控制器时，程序会在首次写入前分别等待 2、5、10 秒再试。首次探测与重新绑定共用三次重试机会。可在 F7 或托盘取消。识别到错误或重复的控制器、发现调速冲突时会停止。
- 只有睡眠或锁屏之前四路正在调速、登录接管已开启且四路均已确认恢复原控制时，才会在唤醒并解锁后重新检查授权和硬件。新会话用已确认的曲线，临时固定输出会清除。
- 「正在恢复」期间，四路共用 15 秒回读窗口，每路至少两次连续核验。自动模式允许主板按当前负载改变转速，手动模式还要匹配原指令与原反馈。若未能核实恢复，请检查实际转速与控制模式。关闭登录接管可取消尚在等待或探测的自动接管，已经运行的四路调速仍需单独点「停止并恢复」。

## 操作入口

以下界面截图使用离线模拟数据，实际读数取决于硬件和传感器来源。

[整机视图](docs/images/CH270-studio.png) · [正面视角](docs/images/CH270.png) · [拆解视图](docs/images/CH270-exploded.png) · [风扇特写](docs/images/CH270-closeup.png) · [反馈兼容性](https://github.com/sttccc/CH270-Rust/issues/new/choose)

| 入口 | 常用操作 | 快捷键 |
| --- | --- | --- |
| [视图](docs/images/CH270-view.png) | 俯视、左视、硬件标注、主界面气流、拆解视图、重置视角、画质 | — |
| 机箱 | 在[风扇与温度](docs/images/CH270-fans.png)查看温度与转速、修改风扇布局和绑定接口，在风扇调控中编辑曲线 | `F3` 风扇与温度，`F7` 风扇调控 |
| 机箱 → [风扇调控](#四路自动调速) | 四路转速、温度趋势、曲线编辑、启停调速和登录接管 | `F7` |
| 设置 → [常规](docs/images/CH270-general.png) | 选择全局来源、打开安装选项、检查权限、管理登录启动或退出程序 | `Ctrl+,` |
| 设置 → [硬件来源](docs/images/CH270-sources.png) | 为六类硬件分别选源，查看各组实际来源和异常提示 | — |
| 设置 → [测点管理](docs/images/CH270-points.png) | 查看读数、修改别名、绑定测点 | `F5` |
| 设置 → [硬件名称](#硬件名称管理) | 给部件、风扇和硬盘改名，恢复默认名称（v0.5.7 起） | `F6` |
| [点击数显底座](docs/images/CH270-settings.png) | 预览四项读数，切换数显开关、显示模式、温度单位、第四栏和 CPU 风扇接口 | `F2` |
| 点击硬件或标注 | 显卡先显示整卡风扇面，点「拆开查看 PCB」进入电路板 | `F4` 依次查看 |
| 点击机箱、CPU 或电源风扇 | 查看单扇详情，切换正反面或调整机箱风扇配置 | `←` / `→` 切换，`Esc` 返回 |

「机箱」和「设置」各自记住本次运行最后查看的标签。要直接打开固定页面，可用上表快捷键。切换标签后，点「完成」、面板的 ×、空白处或按一次 `Esc`，即可回到之前的部件和视角。

- **从模型进入详情。** 在设置、风扇与温度或底座显示中，直接点左侧机箱里的内存条即可查看内存详情。打开「视图」菜单后，露出的整机和标注仍然可以点选。
- **在详情和设置之间切换。** 点击硬件或风扇详情里的来源标记，打开对应的「硬件来源」。按 `F5` 查看当前硬件的测点。从「硬件来源」「测点管理」或「风扇与温度」选好目标后，点底栏的详情按钮或按 `F4` 进入详情。空风扇位没有详情。
- **返回机箱。** 点击详情右上角的 × 直接回到进入前的整机视角。按 `Esc` 则逐级返回，例如从显卡 PCB 回到整卡，再回到机箱。

## 硬件名称管理

按 `F6`，或打开 **设置 → 硬件名称**。选择「核心硬件」「风扇」或「硬盘」，点击要改名的那一行，输入最多 30 个字符，点「保存」。也可以在硬件详情里点名称旁的「改名」，或在「机箱 → 风扇与温度」选中已安装的风扇后点「改名」。

![硬件名称](docs/images/CH270-names.png)

| 分类 | 名称如何保留 |
| --- | --- |
| 核心硬件 | CPU、显卡、主板、内存、电源和 CPU 散热器可分别命名。切换传感器来源会保留名称。若同一来源报告的 CPU、显卡或主板型号发生变化，程序会提示核对。确认后再保存即可。 |
| 风扇 | CPU 风扇可单独命名。机箱风扇的名称跟随安装位置，更换转速接口或移除后重新添加风扇都会保留。 |
| 硬盘 | 名称跟随可唯一识别的设备。同一设备标识下，调整 M.2 插槽或磁盘顺序仍能保留名称。换源后设备标识可能不同，无法唯一识别的硬盘会停用改名。 |

自定义名称会出现在对应的 3D 标注和详情中。详情保留可读取的原始型号，鼠标悬停可查看被省略的长名称。改名只影响软件显示，实体底座的数字、传感器来源、`F5` 测点别名和绑定保持不变。

**恢复单项**时，清空输入框或点「恢复默认」，再点「保存」。**恢复全部**时，在名称管理页点「恢复全部默认」并确认。名称保存在本机。

## 硬件详情

单击 CPU、显卡、主板、内存、M.2 模组或对应标注，右侧会展开详情。按 `F4` 可直接查看显卡，再按一次切换到下一项。切换标签时镜头会跟随部件，查看主板、内存和硬盘时会移开挡住视线的部件。按 `Esc`、点 × 或单击空白处可返回。查看详情不会切换实体底座的显示页。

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
- 如需查看独立 CCD 和主板温度，可尝试以管理员身份运行，在 **设置 → 硬件来源** 分别为 CPU 和主板选择 **PawnIO**。原厂服务的 CPU 数据不含独立 CCD 温度。

### 显卡整卡与 PCB

在整机视图点显卡外壳、显卡风扇、GPU 标注或按 `F4`，也可以在硬件详情里选 GPU 标签。镜头会转到横放的整卡风扇面。上方标注各通道的转速，下方显示整卡功耗。模型沿用机箱中的原编号，横放后从左到右是 3、2、1，转动时连线跟随扇心。编号对应软件转速通道，实际接线由显卡厂商决定。

![显卡正面、三路风扇转速与总功耗](docs/images/CH270-card.png)

[查看旋转后的整卡视角](docs/images/CH270-gpu.png)

整卡正面的三把风扇各自标注转速，扇口的青绿色薄雾表示进风。转到背面或选 **拆开查看 PCB** 后，进风提示隐藏。点击扇体、转速标注或侧栏读数都会留在整卡视图。拖动旋转，滚轮缩放。选 **查看整卡** 或按 `Esc` 会恢复拆开前的整卡视角。再按 `Esc` 返回机箱。

- `0 RPM` 表示该通道报告停转，横线表示没有读数。不同采集来源提供的通道数可能不同。NVIDIA 用户可在 **设置 → 硬件来源** 将 GPU 设为 **NVML**，其他硬件组可以继续使用原来的来源。

![显卡 PCB 与温度、功耗、频率标注](docs/images/CH270-pcb.png)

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

整机中主板保持后置 I/O 朝下。点内存条或「内存」标签可直接查看[正放的主板和内存读数](docs/images/CH270-memory.png)。正面左侧是后置 I/O，右侧是竖向内存槽，PCIe 横置在下方。模型正面有三个 M.2 槽位，背面有一个。首次使用时需要按实际安装位置手动绑定硬盘。

1. 在 **硬盘** 页用左右箭头选盘，点对应的 **M2_1** 至 **M2_4**。软件不会根据磁盘列表顺序猜测安装位置。
2. 已绑定的槽位显示盘温，缺少盘温时显示当前列表中的硬盘编号。切换硬盘会自动转到对应面。也可以手动翻面，也可在主板、内存或硬盘页点击已绑定的插槽标签选盘。
3. 换位置会释放原插槽。下划线表示已有其他盘，替换前需要确认。选 **未绑定** 可解除当前盘的绑定。绑定自动保存在本机。

绑定只保存在本机的设置文件里。PawnIO 使用磁盘名称和可用的 Windows 设备实例摘要，HWiNFO 使用可区分的原始设备组名称。更换采集来源、移动硬盘或更改控制器后，请核对绑定。只有匿名汇总数据的 DeepCool 服务或无法唯一识别的同名硬盘会禁用选择。

| [查看主板正面](docs/images/CH270-board.png) | [翻到背面](docs/images/CH270-board-rear.png) |
| --- | --- |
| ![主板正面的芯片组、左侧 I/O 和三个 M.2 位](docs/images/CH270-board.png) | ![主板背板和 M2_4 插槽](docs/images/CH270-board-rear.png) |
| 芯片组在右下方。PCIe 插槽下方从上到下为 M2_1、M2_2、M2_3。 | M2_4 位于背面。灰色槽位尚未手动绑定。 |

## 主界面气流

![整机气流，青绿色标示进风，浅橙色标示排风](docs/images/CH270-home-airflow.png)

打开 **视图 → 主界面气流** 即可在整机上看风向。首次使用默认关闭。程序会记住开关状态。

- **整机视图**　旋转、缩放、切换俯视或左视时，薄雾会跟随扇口。打开拆解视图，CPU 风扇的进风提示和散热塔的排风提示会随各自部件分开。
- **风扇与温度**　「全部风向」只影响当前页。它不会改变主界面的设置，关闭主界面气流也不影响这一页的风向提示。
- **部件详情**　显卡正面显示进风，背面和 PCB 隐藏提示。CPU 单扇只显示冷风入口。这些详情不受主界面开关影响。

要保留静态风向，可按 `F3` 打开「风扇与温度」，再关闭「风扇动画」。要在整机上完全隐藏薄雾，关闭「主界面气流」即可。

## 风扇与温度

按 `F3` 或打开 **机箱 → 风扇与温度**。上方显示六组温度、CPU 风扇和显卡各风扇转速。点左侧模型里的机箱风扇，右侧列表会选中对应位置。也可以点右侧列表中的位置，让模型转到便于观察该位置的角度。左键拖动旋转，右键拖动平移，滚轮缩放。关闭风扇动画仍可查看定位提示，关闭 Windows 动画效果时所选风扇持续高亮。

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

直接点每行右半边的[接口或转速](docs/images/CH270-dynamics.png)选择或解除绑定。多把风扇使用同一接口时会标出「共用」。没有读数时显示横线，实测为零时显示 0。布局和接口会自动保存，修改模型不会调节实体风扇。压缩包中的 GLB 展示默认布局。

### 实时读数和动画

页首可以分别开关风扇动画和温度着色。关闭动画后，转速读数仍会更新。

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

视角固定且只有扇叶转动时，显卡只重绘风扇及其附近的阴影区域，只将变化区域传回内存。软件渲染会缓存机箱与背景，使用原生分辨率。叶片静止且画面未变时复用上一帧，温度颜色、布局或视角变化时重新绘制。最小化或收进托盘后释放模型和画面缓冲，继续采集和刷新底座。v0.6.4在调控和趋势页也暂停 3D 渲染，连续 5 秒未使用 3D 视图时释放空闲的显卡连接。

如显卡不支持 Direct3D 11 功能级别 11_0，或渲染设备失效，窗口会切换为 **软件渲染**。可用 `--software` 强制本次启动使用软件渲染。此选项与“显示模式”中的 GPU 页相互独立。GPU 页用于选择底座显示的传感器数据。

**单击硬件或标注**，镜头会转向并拉近选中的部件，底栏随之展开详情。可以直接切换到另一件硬件。再点同一部件、单击空白处或按 `Esc` 可回到查看详情前的视角。转场中可以接手拖动。关闭 Windows 动画效果时，切换会立即完成。

**点击 3D 机箱下方的数显底座**，即可打开[底座显示和四项读数预览](docs/images/CH270-settings.png)。熄屏时也能点。看不到底座时可按 `F2`，或右键点击托盘图标，选择“底座显示”。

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
| 四路调速 | 仅限 [MS-7E92 指定接线](#四路自动调速)，需要管理员权限和 PawnIO |
| 兼容性 | 3D 模型仅作示意。各项读数取决于硬件、驱动和采集来源，缺少数据的项目显示横线 |

v0.3.1 已在实体底座核对 CPU 页四项读数。v0.3.2 使用模拟唤醒通知验证重新采集，欢迎反馈真实睡眠和休眠后的表现。HWiNFO 读取器通过了模拟共享内存测试。

## 登录启动

**启用 PawnIO 登录启动**

1. 已安装 PawnIO 的用户在 **设置 → 常规** 选择全局“自动”或“PawnIO”，勾选“登录时自动启动”，阅读提示后确认 Windows 管理员授权。
2. 确认已启用管理员登录任务后，下次登录约 5 秒后程序会自动在托盘启动。若开机时主板驱动未就绪，采集模块会重试。原厂程序也在自启动时，请在原厂关闭桌面程序自启动以免争用底座。
3. 取消勾选可移除本程序的登录任务。安装了 PawnIO 时，只要 GPU 以外的任一组使用“自动”或“PawnIO”，登录启动就需要管理员授权。仅给 GPU 指定 NVML 不影响其他组的权限需求。

管理员登录任务仅适用于当前管理员账户。程序先核对采集模块的 SHA-256，将运行所需文件放入 `%ProgramFiles%\CH270 Rust\<用户 SID>\<版本>`，然后注册名为 `CH270-Rust-<用户 SID>` 的交互式登录任务。任务不保存密码。普通自启动使用当前用户的 Run 项。卸载前先取消自启动并退出程序，再删除自己的程序副本及对应版本的采集目录。

首次使用 PawnIO 时，程序核对内置组件并按需展开。普通权限使用 `%LOCALAPPDATA%\CH270-Rust\<版本号>\`，管理员权限使用 `%ProgramFiles%\CH270 Rust\<用户 SID>\<版本号>\`。后台采集进程 `ch270-sensors.exe` 由主程序管理，不需要手动启动。PawnIO 驱动仍需另外安装。使用 HWiNFO 或 DeepCool 时直接读取对应服务。

## 机箱风扇模型

点整机上的 120 mm 机箱风扇，拖动查看电机窗、绕组和侧框，切到「从机箱外看」核对安装方向。机箱风扇按 [SUDOKOO MACH120 WH 规格](https://cn.sudokoo.com/products/Cooling/fans/MACH120-WH-30mm-Thick-LCP-Hybrid-Hydraulic-Bearing-Aerodynamic-Fan/2026/23137.shtml) 建模，外框为 120 × 120 × 30 mm。内部曲面与线圈按外观近似绘制。型号是参考外观，软件不从转速推断硬件型号，也不读取或控制电机灯。140 mm 侧扇继续使用 25 mm 厚的通用模型。

![MACH120 WH 参考模型](docs/images/CH270-mach120.png)

保留正反叶、安装方向、转速绑定、温度着色和气流动画。均衡和高画质会根据装机位置计算内部遮光。收进托盘后停止绘制，持续隐藏时释放渲染资源。数显、温度历史及已启用的风扇调控继续工作。

## 升级常见问题

**v0.6.7 如何检查更新？** 右键托盘图标，点「检查更新」才会查询 GitHub 正式版。确认下载后验证长度与 SHA-256，只保存 ZIP。管理员版保存到 `%ProgramFiles%\CH270 Rust\Downloads`，普通版保存到系统下载目录，已存在的同名文件不会覆盖。请自行解压可信来源的包。校验值不能代替发布者签名。

**从 v0.6.2 正式版升级**　若正在调速，在旧版 `F7` 点击「停止并恢复」，确认恢复成功后从托盘退出。将新版完整解压到新目录，运行 `ch270.exe`，在「设置 → 常规」核对登录启动。需要自动调速时，从新版安装副本的托盘打开 `F7`，检查曲线高温端、下限和响应设置，再确认「登录接管」。若恢复失败或状态不明，请暂停升级。

**从 v0.6.4、v0.6.5、v0.6.6-alpha.1 或 v0.6.6 的 PawnIO 登录任务升级**

1. 保留旧版运行，把新版解压到新目录，保留 `ch270.exe.sha256`。双击新版 ch270.exe，若未提示升级，在解压目录运行 `.\ch270.exe --upgrade`。
2. 用当前账户授权一次。程序会在独立目录预置新版。从 v0.6.6 本地测试版升级时，请保持旧版运行。升级程序会请求旧版恢复、核对回执并等待正常退出。v0.6.4、v0.6.5 和 v0.6.6-alpha.1 需要手动确认。若正在调速，请在旧版 F7 点「停止并恢复」，确认成功后从托盘退出，再在升级窗口选「是」。过早确认可以重试。若恢复失败或状态不明，请取消升级。
3. 旧程序、设置和已保存曲线保留。仅当原登录接管已授权、且曲线文件完全一致时才沿用授权，开启后新版将自动接管。原来关闭则保持关闭。临时固定输出不保留。
4. 成功后检查托盘、数显和 F7。若启动请求失败且确认没有新控制器运行，程序会尝试还原旧登录任务。若状态不明确，不会自动重启旧程序，请先核实任务和风扇状态。

**其他版本和便携版如何升级并保留配置？** 旧版若正在调速，先点「停止并恢复」并等待确认，再从托盘退出旧版。解压到新目录运行 `ch270.exe`。显示设置和已保存的曲线分别位于 `%APPDATA%\CH270-Rust\settings.json` 和 `%APPDATA%\CH270-Rust\fan-control.json`。请在新版「设置 → 常规」核对登录启动，需要时重新启用。

**为什么能自动启动却没有调速？** 数显自启动和[登录接管](#登录后直接接管)是两个开关。请等当前版本的 PawnIO 管理员登录任务启动后，从托盘打开主窗口。按 `F7`，核对接线、温度来源和四路曲线，保存后确认「登录接管」已开启。外部修改曲线文件后需要重新确认。

**同版本升级提示「程序文件不匹配」怎么办？** 若曾用相同版本号的其他构建启用 PawnIO 登录启动，登录任务可能仍指向旧副本。仅在提示与受保护的主程序有关时按以下步骤核对。

1. 运行 `whoami /user` 查看当前用户 SID，在任务计划程序中检查 `CH270-Rust-<用户 SID>` 的操作路径。核对 `%ProgramFiles%\CH270 Rust\<用户 SID>\<版本号>\ch270.exe` 与解压目录中 `ch270.exe.sha256` 首列的 SHA-256。文件不存在或校验值一致时无需更名。
2. 若已确认该文件为同版本旧构建，先停止调速并确认恢复，在原程序「设置 → 常规」取消登录启动，再从托盘退出。用管理员权限将该文件改为未占用的备份名称，如 `ch270-preview.bak`。保留采集目录和其他版本文件。
3. 从核验过的解压目录运行 `ch270.exe`，重新启用登录启动，创建新的受保护副本。若报错指向采集模块或其他路径，请先核对具体报错文件。

## 传感器来源

「硬件来源」按组显示状态。某组离线时，其他正常的组仍会刷新。若提示 DeepCool 连接已满，请先退出不再使用的采集程序。若提示权限不足，请核对当前采集来源和启动权限。来源不支持当前硬件组时，可为该组另选来源。切换来源或更改绑定时，对应组的成功采样时间会重置。

按 `Ctrl+,` 打开 **设置 → 常规**，全局可选自动、PawnIO、HWiNFO 或 DeepCool。切到 **硬件来源**，可分别设置 CPU、GPU、主板、内存、硬盘和风扇。举例来说，全局选 PawnIO，只把 GPU 改为 NVML，其余组保持“跟随全局”。

![硬件来源与分组采集状态](docs/images/CH270-sources.png)

例如，CPU 指定了需要管理员权限的 PawnIO 时，GPU 仍可通过 NVML 独立读取。若主板组跟随全局使用 DeepCool 并提示「不支持」，可为该组单独指定其他来源。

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
- 没有对应显示项的读数仅供查看，电压和硬盘健康度取决于驱动支持。无法区分的同名测点不能绑定。CPU 风扇接口在底座显示（`F2`）选择，机箱风扇在风扇与温度（`F3`）分配，硬盘仍在硬盘详情页指定 M.2 插槽。
- 换源或测点消失时，程序保留绑定并提示，暂用当前组内自动匹配的读数。切回原来源且测点恢复后，原绑定会再次生效。

## 显示与启动

- CPU 前三项为温度、封装功耗和总占用率，第四项手动选择转速或频率。没有手动绑定频率时，独立采集优先使用当前各核心的最高时钟，缺少单核时钟时使用可用的整体时钟。第四栏不自动轮播。
- GPU 为核心温度、功耗、负载和频率。PawnIO 和 HWiNFO 优先选择数据完整且可识别的独显，DeepCool 沿用原厂服务的选择，NVML 固定读取索引 0。不同工具的传感器口径、采样时刻和取整方式可能不同。
- PSU 仅保留原有页面和手动选项，尚无电源遥测。窗口显示横线，底座对应栏位为 0。
- 可切换 °C / °F 和熄屏。日常数显和监控不会自动调速，也不控制灯效、水泵或其他屏幕。温度、功耗、风扇及显卡监控能否完整读取取决于具体硬件。
- Windows 通知唤醒或检测到采样中断至少 5 秒时，程序会释放旧连接并重新采样。CPU 或 GPU 的单个功耗值超过 1500 W 时会丢弃该组读数，防止将异常值写入屏幕。等待有效数据期间可能短暂熄屏。界面在采样中断 5 秒时隐藏过期读数。超出四位显示范围的转速和主频按缺失处理，CPU 转速页可在主频缺失时继续使用。
- 升级前请[按原版本选择迁移方式](#升级常见问题)。已有显示设置会保留。启用了开机自启的用户请核对新版的[登录启动](#登录启动)设置。
- 仅支持一台 CH270 DIGITAL。运行中检测到 DeepCool.exe 时会停止写屏。设备重连后会自动重试。

## 诊断

在 `ch270.exe` 所在目录打开 PowerShell。诊断已合入主程序，原来的 `ch270-check.exe` 命令改用 `ch270.exe --check`。下列命令均不写屏，诊断参数不会保存到设置。`| Out-Host` 让 PowerShell 等待图形程序的命令行输出。使用 `--report` 时在当前目录生成 ch270-report-进程号.txt，包含进程权限、硬件型号、所选设置、读数、报文和错误信息。使用 PawnIO 时，第一帧还会列出驱动版本、采集模块权限和原始传感器读数。分享前请检查内容。

默认按已保存的设置诊断。指定 `--source` 时，本次忽略分组来源和测点绑定，便于核对单个来源。NVML 仅适用于 GPU，示例如下。

```powershell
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
| v0.5.13 · 开发版 | 曲线预演、实测转速对照、近 5 分钟温度趋势和候选控制通道。 |
| v0.6.0 · 开发版 | 数显和四路调速合并，各路独立设置温度来源、曲线和下限，支持临时固定输出和恢复核对。 |
| v0.6.1 · 开发版 | 按已确认的四路曲线登录接管，可从托盘停止并恢复。 |
| [v0.6.2 · 正式版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.6.2) | 在主窗口按 `F7` 编辑四路曲线，查看转速和趋势，启停调速或管理登录接管。 |
| v0.6.3 · 本地版 | 四路独立调整响应灵敏度，分开显示实测温度和调速温度，取消软件高温强制满速。 |
| v0.6.4 · 本地版 | 全宽曲线编辑、节点微调与双栏趋势。调控和趋势页暂停 3D 渲染。 |
| v0.6.5 · 本地测试版 | 暂时缺少控制器时有限重试。睡眠和锁屏后按四路恢复结果决定是否重新接管。已做离线模拟，实机验收待完成。 |
| [v0.6.7 · 正式版](https://github.com/sttccc/CH270-Rust/releases/tag/v0.6.7) | 细化 MACH120 WH 风扇、玻璃与机箱内部阴影，精简托盘刷新和调速等待，支持从 v0.6.6 自动核对恢复回执。 |
| v0.6.6 · 本地测试版 | 四路恢复区分自动和手动模式。改善唤醒后的采集与 USB 重连。支持手动检查更新和迁移已验证的登录曲线。 |
| v0.6.6-alpha.1 · 本地界面预览 | 风扇位置、温度和转速合并到一页。点内存直接查看正放的主板，机箱白色外壳和底座调亮。 |

后续验证计划见[开发路线](ROADMAP.md)。

## 开发文档

[工作区与构建产物](docs/development/工作区.md) · [软件架构](docs/architecture/架构说明.md) · [底座通信协议](docs/protocol/底座通信.md) · [版本记录](CHANGELOG.md) · [开发路线](ROADMAP.md)

## 从源码构建

在 Windows 上安装 Rust stable（MSVC x64）、Visual Studio C++ 生成工具和 Windows 10 或 11 SDK（含 x64 的 `fxc.exe`）。构建时编译并嵌入着色器，运行时无需安装 SDK。首次构建需要从 crates.io 和 NuGet 下载依赖。若正在运行当前目录里的同版程序，请先停止调速、确认恢复并从托盘退出，以便更新可执行文件。

```powershell
.\build.ps1 -Package
```

当前源码的构建结果位于 `dist\preview\CH270-Rust-v0.6.7-Windows-x64\`。使用 `-Package` 时，`CH270-Rust-v0.6.7-Windows-x64.zip` 及其 `.sha256` 文件会生成在 `dist\packages\`。[GitHub Actions](https://github.com/sttccc/CH270-Rust/actions/workflows/windows.yml) 会对主分支、拉取请求和 `v*` 标签执行格式检查、Clippy、单元测试与打包。云端任务不写入硬件，正式的下载文件请从 Releases 获取。

- 主程序使用 Rust 2024、MSVC x64 工具链和 Windows SDK。sensors/Collector.cs 使用 .NET Framework 自带的 x64 C# 编译器构建。监测时，采集子进程通过标准输入输出与 Rust 交换读数。启用四路调速后，后台助手另行执行硬件核对、调速和恢复。用 `build.ps1` 构建会把采集模块、所需 DLL 和校验清单嵌入主程序。直接使用 `cargo build` 的开发版不含 PawnIO 采集组件，不能注册管理员登录任务。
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

**[CH270 Rust v0.6.7](https://github.com/sttccc/CH270-Rust/releases/tag/v0.6.7) · Windows 10 / 11 x64**　[Download ZIP](https://github.com/sttccc/CH270-Rust/releases/download/v0.6.7/CH270-Rust-v0.6.7-Windows-x64.zip) · [SHA-256](https://github.com/sttccc/CH270-Rust/releases/download/v0.6.7/CH270-Rust-v0.6.7-Windows-x64.zip.sha256) · [v0.6.2 MP4 demo](https://github.com/sttccc/CH270-Rust/releases/download/v0.6.2/CH270-Rust-v0.6.2-demo.mp4)

CH270 Rust is an unofficial controller for one DeepCool CH270 DIGITAL case display (USB `3633:0016`). Inspect temperatures, power and fan speeds in the interactive 3D case while the physical display keeps showing your selected CPU or GPU data. The demo and new screenshots use offline sample readings.

1. Verify the ZIP checksum and extract the archive to a new folder. When upgrading from v0.6.2, stop active fan control, confirm restoration and exit from the tray before starting `ch270.exe`. For an installed v0.6.6 PawnIO logon task, leave the old app running for the upgrade prompt. Review sign-in and fan settings after switching.
2. Use `Ctrl+,` to choose PawnIO, HWiNFO shared memory or the DeepCool sensor service. NVIDIA GPUs can also use NVML. PawnIO requires a separate driver, .NET Framework 4.7.2 or later and administrator privileges for CPU and motherboard readings.
3. Press `F2` to configure the display, `F3` for fan layout, RPM bindings and temperature monitoring, `F5` for sensor assignments or `F6` for custom names. Closing the window keeps the app running in the tray.

**Optional fan control (`F7`)** requires PawnIO, administrator privileges and the MS-7E92 motherboard with an NCT6687DR controller. Starting control affects **all four headers at once**. Connect the CPU cooler to CPU_FAN and independent case fans to SYS_FAN1, SYS_FAN2 and SYS_FAN4. SYS_FAN3 is disabled and PUMP_SYS is read-only. Stop other fan controllers first and verify a stable minimum duty for each fan. Low duty can stall a fan. GPU-based curves require NVIDIA NVML temperatures.

**Release v0.6.7** models 120 mm chassis fans after the white MACH120. The 140 mm layout and CPU, GPU and PSU fans keep their own designs. The 3D view stops drawing when hidden. The display and active fan controls continue to run. Keep v0.6.6 running while upgrading so it can confirm restoration before handing over the logon task.

**Recovery and updates.** The app verifies automatic and manual fan restoration separately. It pauses display updates during suspend, waits for fresh HWiNFO data on wake and retries a disconnected display independently. The tray update check is manual. It verifies the ZIP and never launches it. Existing PawnIO logon tasks from v0.6.4, v0.6.5 and v0.6.6-alpha.1 require a manual release confirmation before switching.

**The F3 panel** combines monitoring and fan layout. Click a memory module to see its readings on the upright motherboard. The case keeps the installed orientation and uses a brighter white finish.

**Controller discovery.** The app retries a missing controller up to three times before the first write. A previously active, approved session can resume after wake and unlock only if the helper confirmed restoration on all four channels and exited normally. A manual stop cancels automatic recovery. Temporary fixed speeds do not carry over.

The curve editor spans the window. Select a point and use the arrow keys or the +/− buttons to fine-tune it. The model pauses while the editor or temperature history is visible. Each fan keeps its own response settings. Existing curves default to Balanced for CPU_FAN and Quiet for case fans. The app no longer forces full speed at high temperatures. Check the upper end of each curve and monitor temperatures under load, especially with fixed duty.

Use **停止并恢复** in `F7` or the tray and confirm restoration before exiting or changing wiring. The app attempts to restore the previous mode and command on lock, suspend or lost feedback. Forced termination, driver stalls or power loss can prevent restoration. Automatic control at sign-in requires a separate opt-in in the installed app and uses saved curves. Fixed outputs apply to the current control session only.

[Build instructions](#从源码构建) · [Issue tracker](https://github.com/sttccc/CH270-Rust/issues/new/choose) · [MIT license](LICENSE) · [Third-party notices](https://github.com/sttccc/CH270-Rust/blob/main/sensors/notices/Sources.txt)
