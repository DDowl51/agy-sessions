//! 系统服务 `lock-probe-flock`：通过标准库 `File::try_lock_shared` 非阻塞探测文件锁。
//!
//! 尝试获取共享锁：若返回 `WouldBlock`，说明有其他进程正持有排他锁；
//! 若获取成功则立即关闭句柄释放，不干扰其他读取者，且不需要任何 `unsafe` 代码。

use std::collections::BTreeSet;
use std::fs::{OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel_api::{
    AppError, Component, ConfigSection, Host, Kind, Manifest, async_trait, register_component,
};
use lock_probe_contract::{LOCK_PROBE, LockProbe, validate_rel_path};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
struct Config {
    /// 探测的根目录（支持 `~/` 展开），通常由启动器设置默认值。
    root: Option<String>,
}

fn expand_path(raw: &str) -> Result<PathBuf, AppError> {
    if let Some(rest) = raw.strip_prefix("~/") {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| AppError::config("lock-probe-flock.root 使用了 ~，但环境中没有 HOME"))?;
        Ok(PathBuf::from(home).join(rest))
    } else {
        Ok(PathBuf::from(raw))
    }
}

fn is_locked(full_path: &Path) -> bool {
    let Ok(file) = OpenOptions::new().read(true).open(full_path) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

struct Service {
    root: PathBuf,
}

#[async_trait]
impl LockProbe for Service {
    async fn held(&self, paths: Vec<String>) -> Result<Vec<String>, AppError> {
        let mut resolved = Vec::with_capacity(paths.len());
        let mut seen = BTreeSet::new();
        for p in paths {
            let parts = validate_rel_path(&p)?;
            if seen.insert(p.clone()) {
                let mut full = self.root.clone();
                for part in parts {
                    full.push(part);
                }
                resolved.push((p, full));
            }
        }
        tokio::task::spawn_blocking(move || {
            resolved
                .into_iter()
                .filter_map(|(rel, full)| is_locked(&full).then_some(rel))
                .collect()
        })
        .await
        .map_err(|e| AppError::unavailable(format!("锁探测任务异常退出：{e}")))
    }
}

/// 系统服务组件：`lock-probe-flock`。
pub struct LockProbeFlock;

impl Component for LockProbeFlock {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "lock-probe-flock",
            kind: Kind::Service,
            summary: "非阻塞探测指定根目录下的文件锁占用状态",
            provides: vec![LOCK_PROBE.id()],
            requires: vec![],
            optional_requires: vec![],
        }
    }

    fn start(&self, config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
        let cfg: Config = config.parse()?;
        let raw_root = cfg.root.ok_or_else(|| {
            AppError::config(
                "缺少探测根目录：请在 [components.lock-probe-flock] 中配置 root（启动器通常会提供默认值）",
            )
        })?;
        let root = expand_path(&raw_root)?;
        host.provide(&LOCK_PROBE, Arc::new(Service { root }))
    }

    fn config_defaults(&self) -> Option<ConfigSection> {
        ConfigSection::defaults::<Config>()
    }
}

register_component!(LockProbeFlock);

#[cfg(test)]
mod tests {
    use super::*;
    use lock_probe_contract::testing::lock_probe_contract;

    #[tokio::test]
    async fn real_flock_passes_contract() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("locks")).unwrap();
        let locked_file_path = dir.path().join("locks/a.lock");
        let free_file_path = dir.path().join("locks/b.lock");
        std::fs::write(&locked_file_path, b"").unwrap();
        std::fs::write(&free_file_path, b"").unwrap();

        // 持有独立打开描述上的排他锁
        let holder = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&locked_file_path)
            .unwrap();
        holder.try_lock().unwrap();

        let app = testkit::app()
            .with(LockProbeFlock)
            .config(
                "lock-probe-flock",
                serde_json::json!({ "root": dir.path().to_string_lossy() }),
            )
            .unwrap()
            .boot()
            .await
            .unwrap();
        let svc = app.resolve(&LOCK_PROBE).unwrap();
        lock_probe_contract(svc, "locks/a.lock", "locks/b.lock")
            .await
            .unwrap();

        drop(holder);
        app.stop().await;
    }
}
