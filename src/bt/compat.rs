//! 宿主内置的接收器识别表与插件集市提供的扩展数据。
//!
//! 4.7.0 的源码包缺少本文件（`bt.rs` 未声明、`spike/local.rs` 却在用），
//! 这里按插件清单格式补齐最小实现：只保留集市无线数据包校验需要的
//! `Package::parse` / `version` 与供 USB 枚举线程读取的 `Store`。

use serde::Deserialize;
use std::sync::{Arc, Mutex};

/// 无线数据包固定的插件 ID。
pub(crate) const PACKAGE_ID: &str = "daozai.wireless-receivers";

#[derive(Clone, Deserialize)]
struct Manifest {
    id: String,
    api_version: u32,
    version: String,
    #[serde(default)]
    receivers: Vec<Receiver>,
}

#[derive(Clone, Deserialize)]
struct Receiver {
    vid: String,
    pid: String,
    #[serde(default)]
    name: String,
}

/// 已校验通过的无线接收器数据包。
#[derive(Clone)]
pub(crate) struct Package {
    manifest: Manifest,
    /// `VID_046D&PID_C542` → 展示名。
    names: std::collections::BTreeMap<String, String>,
}

impl Package {
    /// 解析并校验插件集市下发的无线数据包。
    pub(crate) fn parse(raw: &[u8]) -> Result<Self, &'static str> {
        let manifest: Manifest =
            serde_json::from_slice(raw).map_err(|_| "无线设备兼容数据格式无效")?;
        if manifest.id != PACKAGE_ID {
            return Err("无线设备兼容数据的插件 ID 不匹配");
        }
        if manifest.api_version != 1 {
            return Err("无线设备兼容数据的接口版本不受支持");
        }
        if manifest.version.trim().is_empty() {
            return Err("无线设备兼容数据缺少版本号");
        }
        let mut names = std::collections::BTreeMap::new();
        for receiver in &manifest.receivers {
            let vid = receiver.vid.trim().to_ascii_uppercase();
            let pid = receiver.pid.trim().to_ascii_uppercase();
            if vid.len() != 4 || pid.len() != 4 {
                return Err("无线设备兼容数据里的 VID/PID 必须是 4 位十六进制");
            }
            if !vid.chars().chain(pid.chars()).all(|c| c.is_ascii_hexdigit()) {
                return Err("无线设备兼容数据里的 VID/PID 含有非十六进制字符");
            }
            names.insert(
                format!("VID_{vid}&PID_{pid}"),
                receiver.name.trim().to_string(),
            );
        }
        Ok(Self { manifest, names })
    }

    /// 数据包版本，需与插件清单里的 `version` 一致。
    pub(crate) fn version(&self) -> &str {
        &self.manifest.version
    }

    /// 按硬件 ID 查询接收器展示名（`&MI_xx` 之类的子节点不会命中）。
    pub(crate) fn receiver_name(&self, hardware_id: &str) -> Option<&str> {
        self.names.get(hardware_id).map(String::as_str)
    }
}

/// 供 USB 枚举线程读取当前启用的插件数据。安装状态由集市保存。
#[derive(Clone, Default)]
pub(crate) struct Store(Arc<Mutex<Option<Arc<Package>>>>);

impl Store {
    pub(crate) fn set(&self, package: Option<Package>) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = package.map(Arc::new);
    }

    pub(crate) fn package(&self) -> Option<Arc<Package>> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}