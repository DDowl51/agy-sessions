//! 契约：非阻塞探测文件锁占用状态。
//!
//! 路径均为配置根目录下的相对路径（以 `/` 分隔，不允许绝对路径与 `..`）。

use kernel_api::{AppError, contract};

contract! {
    /// 文件锁探测。
    pub trait LockProbe as LOCK_PROBE = service("lock-probe", 1) {
        /// 返回入参中当前正被其他进程持有文件锁的相对路径列表（按输入顺序去重）。
        /// 不存在的文件视为未加锁；非法路径返回 `validation`。
        async fn held(&self, paths: Vec<String>) -> Result<Vec<String>, AppError>;
    }
}

/// 校验相对路径合法性，保证全部实现具有一致的路径约束。
pub fn validate_rel_path(path: &str) -> Result<Vec<&str>, AppError> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return Err(AppError::validation(format!(
            "`{path}` 必须是根目录下的非空相对路径"
        )));
    }
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty() || parts.contains(&"..") {
        return Err(AppError::validation(format!("`{path}` 不能包含 `..`")));
    }
    Ok(parts)
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    //! 契约测试与内存假实现。

    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex, PoisonError};

    use kernel_api::{
        AppError, Component, ConfigSection, ErrorKind, Host, Kind, Manifest, async_trait,
    };

    use super::{LOCK_PROBE, LockProbe, validate_rel_path};

    fn check(ok: bool, what: &str) -> Result<(), AppError> {
        if ok {
            Ok(())
        } else {
            Err(AppError::validation(format!("契约不满足：{what}")))
        }
    }

    /// 契约测试：调用方需确保 `locked_path` 已被加锁、`free_path` 未加锁。
    pub async fn lock_probe_contract(
        probe: Arc<dyn LockProbe>,
        locked_path: &str,
        free_path: &str,
    ) -> Result<(), AppError> {
        let got = probe
            .held(vec![
                locked_path.to_owned(),
                free_path.to_owned(),
                "missing/no-such-file.lock".to_owned(),
                locked_path.to_owned(),
            ])
            .await?;
        check(
            got == vec![locked_path.to_owned()],
            "仅返回已加锁且去重后的路径",
        )?;

        let bad_abs = probe.held(vec!["/etc/passwd".to_owned()]).await;
        check(
            matches!(bad_abs, Err(ref e) if e.kind == ErrorKind::Validation),
            "绝对路径返回 validation",
        )?;

        let bad_up = probe.held(vec!["../escape.lock".to_owned()]).await;
        check(
            matches!(bad_up, Err(ref e) if e.kind == ErrorKind::Validation),
            "含 .. 路径返回 validation",
        )
    }

    /// 内存假实现。
    #[derive(Clone, Default)]
    pub struct FakeLockProbe(Arc<Mutex<BTreeSet<String>>>);

    impl FakeLockProbe {
        pub fn mark_held(&self, path: impl Into<String>) -> &Self {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(path.into());
            self
        }

        pub fn clear(&self) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
    }

    #[async_trait]
    impl LockProbe for FakeLockProbe {
        async fn held(&self, paths: Vec<String>) -> Result<Vec<String>, AppError> {
            for p in &paths {
                validate_rel_path(p)?;
            }
            let set = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let mut seen = BTreeSet::new();
            let mut out = Vec::new();
            for p in paths {
                if set.contains(&p) && seen.insert(p.clone()) {
                    out.push(p);
                }
            }
            Ok(out)
        }
    }

    impl Component for FakeLockProbe {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "lock-probe-fake",
                kind: Kind::Service,
                summary: "测试用的内存文件锁探测服务",
                provides: vec![LOCK_PROBE.id()],
                requires: vec![],
                optional_requires: vec![],
            }
        }

        fn start(&self, _config: &ConfigSection, host: &mut Host<'_>) -> Result<(), AppError> {
            host.provide(&LOCK_PROBE, Arc::new(self.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::testing::{FakeLockProbe, lock_probe_contract};

    #[tokio::test]
    async fn fake_satisfies_contract() {
        let fake = FakeLockProbe::default();
        fake.mark_held("locks/a.lock");
        lock_probe_contract(Arc::new(fake), "locks/a.lock", "locks/b.lock")
            .await
            .unwrap();
    }
}
