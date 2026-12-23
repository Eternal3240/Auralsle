//! 无线设备兼容资源包（`daozai.wireless-receivers`）解析与运行时共享存储。

use std::sync::{Arc, RwLock};

#[derive(Clone, Debug, serde::Deserialize)]
#[allow(dead_code)]
pub(crate) struct ReceiverEntry {
    pub(crate) vid: String,
    pub(crate) pid: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) battery_protocol: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Package {
    version: String,
    receivers: Vec<ReceiverEntry>,
}

#[derive(serde::Deserialize)]
struct RawPackage {
    version: String,
    #[serde(default)]
    receivers: Vec<ReceiverEntry>,
}

impl Package {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let raw: RawPackage = serde_json::from_slice(bytes)
            .map_err(|e| format!("无法解析无线设备兼容数据：{e}"))?;
        let version = raw.version.trim().to_owned();
        if version.is_empty() {
            return Err("无线设备兼容数据缺少版本号".to_owned());
        }
        Ok(Self {
            version,
            receivers: raw.receivers,
        })
    }

    pub(crate) fn version(&self) -> &str {
        &self.version
    }

    #[allow(dead_code)]
    pub(crate) fn receivers(&self) -> &[ReceiverEntry] {
        &self.receivers
    }
}

#[derive(Clone, Default)]
pub(crate) struct Store(Arc<RwLock<Option<Arc<Package>>>>);

impl Store {
    pub(crate) fn set(&self, package: Option<Package>) {
        if let Ok(mut guard) = self.0.write() {
            *guard = package.map(Arc::new);
        }
    }

    #[allow(dead_code)]
    pub(crate) fn package(&self) -> Option<Arc<Package>> {
        self.0.read().ok().and_then(|g| g.clone())
    }
}
