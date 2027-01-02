<div align="center">

<img src="assets/auralsle-logo.png" width="108" alt="灵屿 AuraIsle Logo" />

# 灵屿 · AuraIsle

**一座悬浮在屏幕边缘的原生桌面灵动岛，搭配原生 Android 伴侣 App「灵屿互联」，打通你的电脑桌面、AI 工作流与随身手机。**

基于 **Rust + egui / eframe (`wgpu` Direct3D 12 / Vulkan & WGL/OpenGL)** 构建的原生 Windows 桌面信息岛，零 Electron / WebView 重型运行时开销；同时提供零第三方重依赖、纯 Android SDK 35 构建的 **Android 伴侣 App（`v6.40.0`）**，将文件快传、截屏极速剪贴板、通知双向镜像、AI 远程审批、媒体歌词、交互周课表、硬件实时监控与外设电量无缝收拢于指尖。

[![Release](https://img.shields.io/github/v/release/Eternal3240/Auralsle?display_name=tag&style=flat-square&color=0A84FF)](https://github.com/Eternal3240/Auralsle/releases/latest)
[![Windows](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0A84FF?style=flat-square&logo=windows)](https://github.com/Eternal3240/Auralsle/releases/latest)
[![Android Companion](https://img.shields.io/badge/Android%20App-v6.40.0-10B981?style=flat-square&logo=android)](https://github.com/Eternal3240/Auralsle/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Rust-eframe%20%2F%20egui%200.31-EA580C?style=flat-square&logo=rust)](#从源码构建)
[![Renderer](https://img.shields.io/badge/GPU-Direct3D%2012%20(4x%20MSAA)%20%7C%20Vulkan-6366F1?style=flat-square)](#图形字体与窗口引擎)
[![License: MIT](https://img.shields.io/badge/License-MIT-10B981?style=flat-square)](LICENSE)

[最新版本](#-最新版本-v621pc-桌面端--原生-android-伴侣-app-v6400) · [核心特性](#-核心特性总览) · [Android 伴侣 App](#-灵屿互联--原生-android-伴侣-app-v6400) · [实机图鉴](#-全模块实机图鉴) · [安装与更新](#-安装与更新) · [从源码构建](#-从源码构建) · [开源致谢](#-开源许可与致谢)

<br />

<img src="docs/images/hero-island-bar.png" alt="灵屿 AuraIsle 收起态主岛与无线外设胶囊实机效果" width="100%" />

<sub>▲ 顶部收起态实机渲染：左侧为四合一无线外设电量胶囊（支持低电红色预警），中部为专辑封面 + 矢量吉祥物 + 逐字歌词摘要，右侧为通知应用微标。</sub>

</div>

---

## 🆕 最新版本 v6.2.1（PC 桌面端 + 原生 Android 伴侣 App v6.40.0）

- **纯黑息屏（不锁屏 · 任务不停）**：默认息屏重构为「全屏纯黑遮罩（`WS_EX_NOACTIVATE` 不抢焦点）+ 硬件背光调暗 + `PowerCreateRequest`（显示/系统/执行三路保活）」，现代待机（S0）笔记本也不再误触自动锁屏与任务降频，移动鼠标或按键即刻退出并恢复原亮度；仅在设置中手动开启「同时发送硬件断电信号（DPMS）」时才额外发送 `SC_MONITORPOWER=2`。
- **Windows Hello 与 PIN / 登录密码解锁修复**：锁屏唤醒工作进程升级 `IUIAutomation` 自动掀开锁屏幕布并切入 Windows Hello 登录选项，改用 `VkKeyScanW` + `MapVirtualKeyW` 物理键码输入（支持 CapsLock 纠正、数字 PIN 自动提交）；明确区分 PIN 与登录密码，新增无缓存实时锁屏查询并回传结构化错误码。
- **Android 电源控制与解锁弹窗精简重构（v6.40.0）**：电源控制合并为 3×2 布局（`息屏（不锁屏）/ 唤醒解锁`、`锁屏 / 静音锁屏`、`休眠 / 关机`），快捷设置磁贴切换为 `hangup_toggle`；解锁弹窗新增 `Windows Hello PIN / 登录密码` 分段胶囊，数字 PIN 默认数字键盘并按电脑独立记忆。
- **游戏模式帧率浮窗与主岛自由拖拽（v6.2.0）**：识别前台/全屏游戏自动弹出零干扰穿透帧率浮窗（DXGI ETW 精准采集，未授权时平滑降级 DWM 合成帧率）；主岛可拖离边缘自由停靠并磁吸归位，顶栏按钮统一跟随主题色；新增 LocalSend 三档互通避让与多项渲染修复。
- **Android 极速自动连接与并发漫游（v6.39.0）**：自动缓存最多 4 个历史 IP 并发竞速探测，SSE 首错即快切重连与短退避；同步新增远程熄屏挂机与锁屏唤醒解锁入口。

> 完整更新记录（PC 与 App）见 [CHANGELOG.md](CHANGELOG.md) 与 [dist/release-notes.md](dist/release-notes.md)。

---

## ✨ 核心特性总览

| 模块 | 能力亮点 |
| --- | --- |
| **📱 灵屿互联与安卓伴侣 App** | 同局域网 PC ↔ PC / PC ↔ 手机 `ring` AES-256-GCM 分块流式加密快传、HTTP Range 断点续传、左右弹性分舱拖拽、mDNS + 多路极速发现与无感配对、双向剪贴板与截屏极速 `Ctrl+V`；附独立原生 Android 伴侣 APK **`v6.40.0`** 与免安装扫码 PWA。 |
| **🚀 旗舰工作流套件** | **AI 编队黑板**（并发甘特条 + 撞文件冲突预警 + 内联审批）、**日终时光胶囊**（本地人生小票 PNG 导出）、**真·重力桌宠沙盒**（窗口标题栏站立与荡腿）、**悬浮钉图**（解二维码 / OCR 表格转 CSV / 丢给 AI）、**自然语言宏流水线**（`Alt+Space` + 可选 Ollama）、**硬件热力边框 & OpenRGB**。 |
| **🎭 形态、皮肤与双仔体系** | 支持顶部 / 左侧 / 右侧三边停靠、刘海 / 胶囊双形态与多款主题皮肤；日常岛仔与独立 AI 仔解耦并行（Claude 螃蟹 × Ollama 小羊驼等 48 款 AI 造型 + 经典/灵动自由形态），支持抛掷重力物理、全屏扒边偷看与跨屏隔空击掌。 |
| **🤖 AI 工作状态与额度** | 本地只读监听 16 款 AI 客户端窗口、进程与会话日志，提供呼吸灯、审批微卡及全局快捷键审批（`Ctrl+Alt+Y/N/T`）；多服务商 AI 剩余额度与重置周期一处总览。 |
| **🎵 媒体控制与逐字歌词** | 接入 Windows SMTC 与网易云 / QQ / 酷狗 / 汽水 / 波点 / Apple Music；支持横条 / 卡片 / 舞台三态展开、歌词岛一键返回主岛及手机端相对滑条调音调光。 |
| **💬 消息聚合与通知历史** | 聚合本机微信多开 / QQ / 办公通知、邮箱验证码及手机镜像通知（支持 OPPO 互联跨通道去重、应用原图标显示、双向消除与内联快捷回复）；外圈呼吸辉光提醒与隐私遮罩。 |
| **📋 置物架与图文剪贴板** | 临时文件拖放中转站 + 图文剪贴板历史，非敏感条支持一键「↗」直推手机；PC 写入手机图片直写 24-bit `CF_DIB` 跳过冗余重编码；内置敏感信息跳过与防回环保护。 |
| **🖥️ 统一设备与亮度调控** | 统一管理 DDC/CI / WMI 显示器亮度与蓝牙 / 2.4GHz 无线外设电量胶囊；内置 **互联通道健康度诊断** 卡片与 PawnIO 免管理员后台采集自动配置。 |
| **⚡ 硬件遥测、天气与课表** | 曲线 / 圆环 / 分栏系统监控、街道级 24H 天气趋势卡（Open-Meteo）、重构版周课表总览（`.xlsx` 导入）、多邮箱 IMAP 验证码识别及多引擎 AI 翻译。 |

---

## 📱 灵屿互联 · 原生 Android 伴侣 App (`v6.40.0`)

独立原生伴侣应用源码位于 [mobile/android-app/](mobile/android-app/)（`minSdk 26` / `targetSdk 35`），直接随 Release 发布已签名 APK `AuraIsle-Companion-v6.40.0.apk`：

- **四页签沉浸式布局与纯净液态玻璃底栏**：包含 **连接 / 快传 / 灵岛 / 遥控** 四页弹簧滑动切换；底栏采用双层光学渲染（柔焦磨砂底座 + AGSL SDF 纯净折射水滴透镜，已移除散色与中心光斑），顶栏渐进式高斯模糊，完整适配深色、浅色与 Material You 动态取色。
- **秒级多路发现与无感重连**：`t=0ms` 并发探测上次 IP、全部已保存电脑、Wi-Fi 网关与 `/proc/net/arp` 邻居，叠加组播与 mDNS 查询；配对走 Condvar 长轮询（`?wait=1`）瞬时放行，启动/恢复时后台静默直连且连接后不强制跳转页面。
- **无保存预览与多视图切换**：「电脑剪贴板」与「电脑置物架」均支持 **`列表 / 大图标 / 紧凑`** 三种视图（大图标为 2 列异步缩略图网格）；点击内容仅读入内存预览、不自动落盘，弹窗内提供「保存到相册 / 保存为 TXT / 保存到手机」按钮。
- **截屏 → 电脑 `Ctrl+V` 极速直传**：`FileObserver` 直接捕获 `.pending-*` 临时完成文件（15ms 校验 + 30s 规范化去重）并立即读取 `IS_PENDING=1`；小图零编解码原字节直发，大图采用硬件子采样 + `RGB_565` + JPEG 86 快压，结合低延迟 `WifiLock` 与 PC 端 `CF_DIB` 直写大幅提速。
- **应用列表镜像通知白名单**：后台异步读取手机全部已安装应用与真实图标，支持搜索、「显示系统应用」开关、一键预设（「仅微信/QQ」「全选当前」「清空」）、始终转发短信验证码与 PC ↔ 手机免打扰双向联动。
- **掌上活体灵岛与电脑遥控台**：隔空逗岛仔（摸头 / 喂饼干 / 比心 / 击掌 / 哄睡 / 传话 / 摇一摇击掌）、番茄专注 / 饮水打卡 / 待办同步；2×2 电脑性能卡片（点击查看每核负载 / 内存 / GPU / 磁盘 / 供电详情）、AI 编队与远程审批（含通知快捷允许/拒绝）、实景控屏、全屏与陀螺仪飞鼠、低 DPI 无线鼠标（默认收起，`0.6x–1.8x` 快捷切换）、WoL 唤醒与五项电源控制（含二次确认关机）。
- **通知栏重构、隐藏后台卡片与普通用户四维保活**：纯白单色灵动岛胶囊状态栏小图标、隐藏过时时间戳、副标题状态徽章、实时 `CPU / 内存` 正文摘要与「推剪贴板 / 断开」快捷按钮；新增「隐藏最近任务卡片」开关；为无 Root / 无 Shizuku 普通用户提供电池白名单、通知监听重绑、15 分钟持久化 `JobScheduler` 守护与常见国产/三星厂商自启动一键直达向导（同时继续支持 Root / Shizuku 增强保活）。

> 详情与离线 SDK 35 编译说明见 [mobile/android-app/README.md](mobile/android-app/README.md)。

---

## 📸 全模块实机图鉴

### 1. 自绘圆角设置中心、全局搜索与通知历史
- **现代设置框架**：无边框圆角窗口支持 `Ctrl K` 快捷搜索定位设置项、五子类拆分式「常规」设置与 `120Hz` 四次缓出平滑滚动；所有输入框统一显示闪烁光标，聚焦只保留柔和中性描边；放大或最大化后自动自适应扩展阅读栏宽并保持左右边距对称。
- **通知与提醒历史**：自动汇总系统通知与应用消息（含手机镜像通知），支持按应用折叠查看、快速定位验证码大卡及一键清空记录。

<p align="center">
  <img src="docs/images/settings-general.png" width="48.5%" alt="灵屿 AuraIsle 常规设置、Ctrl K 全局搜索与硬件图形管线面板" />
  &nbsp;
  <img src="docs/images/settings-notifications.png" width="48.5%" alt="通知历史中心" />
</p>

### 2. Aora Bot 矢量吉祥物工坊 & 图文剪贴板
- **吉祥物工坊**：精简保留经典与灵动自由形态及 48 款 AI 品牌专属造型，支持双仔协同、独立配色与重力物理沙盒。
- **置物架与剪贴板**：同时承载文件暂存拖拽、局域网快传与图文混合剪贴板，支持搜索筛选、备注、图片缩略图快速回填粘贴与一键「↗」推手机。

<p align="center">
  <img src="docs/images/settings-mascot.png" width="48.5%" alt="灵屿 AuraIsle 吉祥物工坊" />
  &nbsp;
  <img src="docs/images/settings-clipboard.png" width="48.5%" alt="文件置物架与图文剪贴板策略配置" />
</p>

### 3. AI 额度看板 & AI Agent 工作状态联动
- **AI 额度**：集中查看 Claude、Codex、Gemini、豆包、Kiro、OpenCode Go、MiniMax、GLM 及主流中转站账户余额与周期额度。
- **AI 工作状态**：本地只读增量监听 16 款 AI 客户端，在岛内与独立 **AI 编队黑板** 中呈现并发状态、撞文件预警、等待审批卡片及全局快捷键审批（`Ctrl+Alt+Y` / `N` / `T`）。

<p align="center">
  <img src="docs/images/settings-ai-quota.png" width="48.5%" alt="多服务商 AI 额度管理看板" />
  &nbsp;
  <img src="docs/images/settings-ai-status.png" width="48.5%" alt="AI 工作状态呼吸灯与 Agent 生命周期钩子" />
</p>

### 4. 硬件监控、街道级天气、交互周课表与快捷翻译
<p align="center">
  <img src="docs/images/settings-plugins-monitor.png" width="48.5%" alt="硬件监控曲线卡片预览" />
  &nbsp;
  <img src="docs/images/settings-weather.png" width="48.5%" alt="现代卡片街道级天气实时预览" />
</p>
<p align="center">
  <img src="docs/images/settings-course.png" width="48.5%" alt="交互式周课表总览" />
  &nbsp;
  <img src="docs/images/settings-translate.png" width="48.5%" alt="多引擎 AI 快捷翻译实时预览" />
</p>

### 5. 统一设备管理、内存治理与开源关于页
<p align="center">
  <img src="docs/images/settings-devices.png" width="48.5%" alt="统一设备管理：显示器亮度与无线外设胶囊" />
  &nbsp;
  <img src="docs/images/settings-modules.png" width="48.5%" alt="功能模块总开关与实时内存资源监控" />
</p>
<p align="center">
  <img src="docs/images/settings-about.png" width="76%" alt="关于 灵屿 AuraIsle 与开源致谢列表" />
</p>

---

## 🔋 无线外设与四态设备胶囊

桌面侧翼外设胶囊（蓝牙 & 2.4GHz 鼠标 / 键盘 / 耳机 / 手柄）严格统一主岛圆角与深色玻璃材质，低电量（≤20%）自动切换红色警示条，并提供 **4 套 UI 样式** 自由切换：

<div align="center">
  <img src="docs/images/device-capsules-4styles.png" width="96%" alt="四款无线外设设备胶囊 UI 风格对比" />
</div>

---

## ⚙️ 图形、字体与窗口引擎

- **多后端硬件加速与 4x MSAA**：支持在 **设置 → 常规 → 硬件渲染后端** 或环境变量 `AURALSLE_RENDERER`（`dx12` / `vulkan` / `glow`）切换底层 `wgpu` 与 OpenGL 管线；Direct3D 12 与 Vulkan 默认开启 **4x MSAA 硬件抗锯齿**，驱动异常自动回退兼容后端。
- **高一致性多语言字体**：内置精简 `MiSans Latin` 作为默认西文/数字字体，并映射 Windows 系统简繁中日韩泰印及表情字体，零乱码且低内存占用。
- **自定义 Win11 无边框窗口**：设置窗保留原生标题栏拖拽、贴靠、八向拉伸缩放及最小尺寸锁定（`1024×720` 起步可自由放大/最大化），静态链接运行库可单文件独立运行。

---

## 📥 安装与更新

前往 **[GitHub Releases](https://github.com/Eternal3240/Auralsle/releases/latest)** 下载对应平台产物：

| 平台 | 文件 | 说明 |
| --- | --- | --- |
| Windows 安装包 | `AuraIsle-Setup-v6.2.1-x64.exe` | 推荐，支持覆盖升级与自动配置 PawnIO 后台采集 |
| Windows 便携版 | `AuraIsle-v6.2.1-windows-x64.zip` | 解压即用（含 `AuraIsle.exe` 与 `aura.exe`） |
| Android 伴侣 App | `AuraIsle-Companion-v6.40.0.apk` | 原生伴侣「灵屿互联」（Android 8.0+ / API 26+） |
| Linux | `AuraIsle-6.2.1-linux-amd64.deb` / `.tar.gz` | 由 GitHub Actions 自动构建（若当前 Release 已附带） |
| 校验文件 | `SHA256SUMS.txt` | 所有发布产物的 SHA-256 哈希清单 |

- 已安装用户可在 **设置 → 关于 → 检查更新** 内触发自动检测，校验 SHA-256 哈希后自动完成升级替换。
- 配置与历史数据统一存于 `%APPDATA%\Auralsle`。
- **关于首次运行 Windows SmartScreen 提示**：未经过商业 Authenticode 签名的构建会显示「发布者未知」；建议先对比 `SHA256SUMS.txt` 校验完整性，然后点击 **「更多信息」→「仍要运行」**，或在 PowerShell 执行 `Unblock-File .\AuraIsle-Setup-v6.2.1-x64.exe`。

---

## 🛠 从源码构建

### Windows 桌面端
- 环境要求：Windows 10 / 11 x64、[Rust stable](https://rustup.rs/)（`x86_64-pc-windows-msvc`）、VS C++ Build Tools & Windows SDK（打包另需 NSIS 3.x）。

```powershell
git clone https://github.com/Eternal3240/Auralsle.git
cd Auralsle
rustup default stable-x86_64-pc-windows-msvc

# 构建 Release 主程序
cargo build --locked --target x86_64-pc-windows-msvc --release --features sdk-js,sdk-material --bin AuraIsle --bin aura

# 启动 灵屿 AuraIsle
.\target\x86_64-pc-windows-msvc\release\AuraIsle.exe

# 直接打开设置窗口（可配合 AURALSLE_SETTINGS_TAB 跳转指定分页）
.\target\x86_64-pc-windows-msvc\release\AuraIsle.exe --settings

# 一键验证运行库依赖并生成 dist/ 安装包、便携 ZIP 与 SHA256SUMS.txt
.\scripts\package.ps1
```

### Android 伴侣 App (`v6.40.0`)
- 详见 [mobile/android-app/README.md](mobile/android-app/README.md)（仅需 JDK 21 与 Android SDK 35，无 Gradle / Kotlin / Maven 依赖）。

### 常用开发者环境变量

| 变量 | 说明 |
| --- | --- |
| `AURALSLE_RENDERER` | 强制指定图形后端：`dx12`、`vulkan` 或 `glow`（OpenGL） |
| `AURALSLE_SETTINGS_TAB` | 启动直达设置分页索引（`0` 常规、`5` 置物剪贴板、`9` 关于、`11` AI额度、`12` AI工作状态、`16` 通知历史、`17` 吉祥物、`18` 天气、`20` 设备/灵屿互联、`21` 功能模块） |
| `AURALSLE_DEMO_DEVICES=1` | 注入模拟鼠标 / 键盘 / 耳机 / 手柄外设用于调试设备胶囊与亮度页 |
| `AURALSLE_PILL_PIN=1` | 常驻固定显示无线外设侧翼胶囊 |
| `AURALSLE_DATA_DIR` | 指定隔离的独立配置与日志数据目录 |

---

## 🔒 数据与隐私

- **纯本地存储与局域网直连**：设置、待办、课程表、时光胶囊、剪贴板历史及诊断日志全部保存在本机，无远端埋点或遥测上传；局域网快传与手机互联仅在同网络设备间进行，默认启用 `ring` AES-256-GCM 端到端加密。
- **凭据安全**：邮箱授权码与 API Key 存入 Windows 凭据管理器；远程关机/锁屏/熄屏/休眠/实景控屏等高权限指令仅向 PC 审批后的「已信任设备」开放。
- **零侵入策略**：识别密码管理器敏感剪贴板时自动跳过记录与跨端同步；只读读取微信/QQ 提醒与 AI 客户端状态文件，不修改第三方应用配置。

---

## 🙏 开源许可与致谢

本项目原创代码基于 **[MIT License](LICENSE)** 开源，第三方依赖与字体的完整版权声明见 [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt)；参与贡献与版本记录请参阅 [CONTRIBUTING.md](CONTRIBUTING.md)、[CHANGELOG.md](CHANGELOG.md) 与 [SECURITY.md](SECURITY.md)。

**灵屿 · AuraIsle** 在演进过程中参考并致谢以下优秀开源项目与资源：

- **xiaotang-daozai** ([Renly1994/xiaotang-daozai](https://github.com/Renly1994/xiaotang-daozai)) — 原生桌面灵动岛核心底座、物理弹簧动画与系统服务架构
- **DotIsle 点屿** ([Heiamer/DotIsle](https://github.com/Heiamer/DotIsle)) — Windows 桌面歌词、音乐控制、通知提醒及开屏/引导交互参考
- **AndroidLiquidGlass** ([Kyant0/AndroidLiquidGlass](https://github.com/Kyant0/AndroidLiquidGlass)) — Android 伴侣 App 底栏 SDF 圆角折射与液态玻璃胶囊设计参考
- **Liquid-Glass-Android** ([QWEA0/Liquid-Glass-Android](https://github.com/QWEA0/Liquid-Glass-Android)) — Android View/ViewGroup 实时背景模糊与 AGSL 快路径思路参考
- **PrismalAGSL** ([styropyr0/PrismalAGSL](https://github.com/styropyr0/PrismalAGSL)) — Android 边缘透镜折射与低版本优雅降级参考
- **BrimDeck** ([MoFeng2223/BrimDeck](https://github.com/MoFeng2223/BrimDeck)) — 图文剪贴板与四合一无线外设低电设备胶囊交互参考
- **fly-island** ([flyl1u/fly-island](https://github.com/flyl1u/fly-island)) — 剪贴板历史、消息聚合、快捷翻译与 Agent 审批钩子思路
- **React Bits** ([DavidHDev/react-bits](https://github.com/DavidHDev/react-bits)) — `AnimatedContent`、`MagnetSpring`、`ClickSpark` 等动效灵感
- **shadcn/ui** ([shadcn-ui/ui](https://github.com/shadcn-ui/ui)) — 现代极简卡片容器与视觉层级规范
- **Voltide** ([sdparklab/Voltide](https://github.com/sdparklab/Voltide)) — 2.4GHz / 蓝牙无线外设电量胶囊样式参考
- **AiNiee** ([NEKOparapa/AiNiee](https://github.com/NEKOparapa/AiNiee)) — 多服务商 AI 大模型翻译引擎架构参考
- **Aora Bot** ([sam70361/aora-bot](https://github.com/sam70361/aora-bot)) — 参数化矢量吉祥物表情、画风与角色形态系统
- **MiSans Latin** — 内置西文与数字排版主字体

<div align="center">

如果 **灵屿 · AuraIsle** 让你的桌面与手机协作更加趁手，欢迎在 **[Eternal3240/Auralsle](https://github.com/Eternal3240/Auralsle)** 点亮 **Star** ⭐

</div>
