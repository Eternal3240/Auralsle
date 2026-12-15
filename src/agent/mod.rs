//! BrimDeck Agent 会话监控、审批与提问系统。
//!
//! 架构对齐 BrimDeck (`BrimDeck.Core.Agents` + `BrimDeck.Protocol`)：
//! - `protocol`: 4 字节小端长度前缀帧 + JSON 协议，以及 12 种 hook payload 解析与标准输出回包生成。
//! - `pipe`: 仅当前用户可访问的 Windows 命名管道服务端（拒绝网络访问，最多 16 路并发等待审批）。
//! - `harnesses`: 16 种编程工具的安全 hook 检测/安装/卸载（写入前自动 `.auralsle-backup` 备份）。
//! - `sessions`: 会话生命周期与 20 轮历史、折叠药丸最多 5 枚按紧急程度聚合排序。
//! - `transcripts`: 3 秒间隔本地盘转录尾随与会话标题读取。
//! - `asks`: 按工具持久化审批与提问处理模式（仅提醒 vs 仅在岛上处理）。
//! - `styles`: 默认与自定义 Agent 提示样式（4 个时刻独立配置）。
//! - `center`: 全局 Agent 会话/待处理审批协调中心，串联通知与设置页。
//! - `ui`: 折叠态圆环徽标、横幅快捷按钮、展开态会话详情与多问题表单、设置 Tab 12 `Agent`。

pub mod protocol;
pub mod pipe;
pub mod harnesses;
pub mod sessions;
pub mod transcripts;
pub mod asks;
pub mod styles;
pub mod center;
pub mod doubao;
pub mod focus;
pub mod wsl;
pub mod ui;
