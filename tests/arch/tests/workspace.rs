//! 对真实的 workspace 跑架构检查。

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

use arch::{Dep, DepKind, Pkg, Role, check, classify};
use serde::Deserialize;

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<MetaPackage>,
    workspace_root: PathBuf,
}

#[derive(Deserialize)]
struct MetaPackage {
    name: String,
    manifest_path: PathBuf,
    dependencies: Vec<MetaDep>,
}

#[derive(Deserialize)]
struct MetaDep {
    name: String,
    kind: Option<String>,
    optional: bool,
    path: Option<PathBuf>,
}

/// 包相对于它所在仓库根目录的路径。
fn rel_dir(root: &Path, dir: &Path) -> String {
    let base = if dir.starts_with(root) {
        root.to_path_buf()
    } else {
        dir.ancestors()
            .skip(1)
            .find(|a| {
                std::fs::read_to_string(a.join("Cargo.toml"))
                    .is_ok_and(|t| t.lines().any(|l| l.trim() == "[workspace]"))
            })
            .map_or_else(|| dir.to_path_buf(), Path::to_path_buf)
    };
    dir.strip_prefix(&base)
        .unwrap_or(dir)
        .to_string_lossy()
        .replace('\\', "/")
}

fn load() -> Vec<Pkg> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("运行 cargo metadata");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: Metadata = serde_json::from_slice(&out.stdout).expect("解析 cargo metadata");

    let role_of = |dir: &Path| -> Role {
        let rel = rel_dir(&meta.workspace_root, dir);
        classify(&rel).unwrap_or_else(|| {
            panic!(
                "包所在的目录 `{rel}` 不属于任何角色。把它放到 crates/ contracts/ services/ features/<id>/{{contracts,core,component}} apps/ 之一"
            )
        })
    };

    meta.packages
        .iter()
        .map(|p| {
            let dir = p.manifest_path.parent().expect("manifest 有父目录");
            let deps = p
                .dependencies
                .iter()
                .map(|d| Dep {
                    name: d.name.clone(),
                    kind: match d.kind.as_deref() {
                        Some("dev") => DepKind::Dev,
                        Some("build") => DepKind::Build,
                        _ => DepKind::Normal,
                    },
                    optional: d.optional,
                    internal: d.path.as_deref().map(role_of),
                })
                .collect();
            Pkg {
                name: p.name.clone(),
                role: role_of(dir),
                deps,
            }
        })
        .collect()
}

#[test]
fn workspace_obeys_architecture_rules() {
    let pkgs = load();
    assert!(!pkgs.is_empty());
    let violations = check(&pkgs);
    let text: Vec<String> = violations.iter().map(ToString::to_string).collect();
    assert!(violations.is_empty(), "违反架构规则：\n{}", text.join("\n"));
}

/// 业务名词禁词表：本仓库 `contracts/` 和 `services/` 中的系统服务不能包含任何业务名词，
/// 以便将来第二个项目复用时原样挪进 mk-kit。
const BUSINESS_WORDS: &[&str] = &[
    "agy",
    "agys",
    "antigravity",
    "conversation",
    "subagent",
    "transcript",
    "会话",
    "子代理",
];

fn rust_and_toml_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target") {
                rust_and_toml_files(&p, out);
            }
        } else if p
            .extension()
            .is_some_and(|x| x == "rs" || x == "toml" || x == "md")
        {
            out.push(p);
        }
    }
}

#[test]
fn system_services_have_no_business_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for d in ["contracts", "services"] {
        rust_and_toml_files(&root.join(d), &mut files);
    }
    let mut hits = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f)
            .unwrap_or_default()
            .to_lowercase();
        for (n, line) in text.lines().enumerate() {
            for w in BUSINESS_WORDS {
                if line.contains(w) {
                    hits.push(format!("{}:{}：出现「{w}」", f.display(), n + 1));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "系统服务里出现了业务名词（它们将来要能原样挪进 mk-kit）：\n{}",
        hits.join("\n")
    );
}
