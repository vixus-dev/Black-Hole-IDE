use super::build::{BuildError, CompiledSnapshot, SnapshotCacheMeta};
use super::diagnostics::parse_javac_diagnostics;
use super::java_source::{DiskSourceCacheEntry, resolve_main_class_from_inputs};
use super::jdk::{configure_child_command, jvm_safe_path};
use super::next_sequence;
use super::project_config::{
    ResolvedProjectRuntimeConfig, ensure_compatible_jdk_release, merge_classpath_entries,
};
use super::types::{JdkInfo, RunTargetPlan};
use super::workspace::{copy_dir_contents, prepare_build_root, promote_staging_snapshot};
use crate::documents::same_file_path;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[allow(clippy::too_many_arguments)]
pub(super) fn compile_maven_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    mvn_bin: &Path,
    workspace_root: &Path,
    module_dir: &Path,
    current_hashes: &HashMap<String, u64>,
    current_file_meta: &HashMap<String, DiskSourceCacheEntry>,
    current_pom_hash: Option<u64>,
    current_resources_hash: Option<u64>,
    workspace_libs: &[PathBuf],
    current_workspace_libs_hash: Option<u64>,
    project_config: &ResolvedProjectRuntimeConfig,
    cached_maven_cp: Option<Vec<PathBuf>>,
    log: &dyn Fn(String),
) -> Result<CompiledSnapshot, BuildError> {
    ensure_compatible_jdk_release(jdk, project_config.java_release)
        .map_err(BuildError::Infrastructure)?;
    let build_root = prepare_build_root(&plan.project_key).map_err(BuildError::Infrastructure)?;
    let seq = next_sequence();
    let staging_dir = build_root.join(format!("staging-{seq}"));
    let staging_classes = staging_dir.join("classes");
    fs::create_dir_all(&staging_classes).map_err(|error| {
        BuildError::Infrastructure(format!(
            "Não foi possível criar diretório de staging {}: {error}.",
            staging_classes.display()
        ))
    })?;

    let is_submodule = !same_file_path(workspace_root, module_dir);
    let module_rel = if is_submodule {
        module_dir
            .strip_prefix(workspace_root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    } else {
        None
    };

    let run_dir = if module_rel.is_some() {
        workspace_root
    } else {
        module_dir
    };

    let mut compile_cmd = Command::new(mvn_bin);
    configure_child_command(&mut compile_cmd);
    compile_cmd
        .current_dir(jvm_safe_path(run_dir))
        .env("JAVA_HOME", jvm_safe_path(&jdk.home))
        .arg("-B");
    if let Some(rel) = &module_rel {
        compile_cmd.args(["-pl", rel, "-am"]);
    }
    compile_cmd
        .arg("compile")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = compile_cmd.output().map_err(|error| {
        let _ = fs::remove_dir_all(&staging_dir);
        BuildError::Infrastructure(format!(
            "Falha ao executar Maven em {}: {error}.",
            mvn_bin.display()
        ))
    })?;

    if !output.status.success() {
        let raw_stderr = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let diagnostics = parse_javac_diagnostics(&raw_stderr);
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(BuildError::CompileFailed {
            diagnostics,
            raw_stderr,
        });
    }

    let target_classes = module_dir.join("target").join("classes");
    if !target_classes.is_dir() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(BuildError::Infrastructure(format!(
            "O build Maven terminou sem gerar {}. Verifique se o pom.xml possui fontes Java.",
            target_classes.display()
        )));
    }
    copy_dir_contents(&target_classes, &staging_classes).map_err(|error| {
        let _ = fs::remove_dir_all(&staging_dir);
        BuildError::Infrastructure(error)
    })?;

    // Resolve o classpath das dependências do pom.xml (reaproveita cache se pom.xml não mudou)
    let mut maven_cp = Vec::new();
    if let Some(cached) = cached_maven_cp {
        maven_cp = cached;
    } else if pom_declares_external_dependencies(&module_dir.join("pom.xml")) {
        log("Resolvendo classpath das dependências Maven…".to_owned());
        let cp_file = staging_dir.join("maven-runtime.cp");
        if let Some(deps) =
            resolve_maven_runtime_classpath(mvn_bin, jdk, run_dir, module_rel.as_deref(), &cp_file)
        {
            maven_cp = deps;
        }
    }
    let combined_libs = merge_classpath_entries(&project_config.project_classpath, workspace_libs);
    let extra_classpath = merge_classpath_entries(&maven_cp, &combined_libs);

    let main_class =
        match resolve_main_class_from_inputs(&plan.sources, plan.main_source_hint.as_deref()) {
            Ok(main_class) => main_class,
            Err(reason) => {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(BuildError::Infrastructure(reason));
            }
        };

    log(format!(
        "Build Maven concluído com sucesso (classe principal: {main_class})."
    ));

    let cache_meta = SnapshotCacheMeta {
        jdk_home: jdk.home.clone(),
        java_release: project_config.java_release_major(),
        pom_hash: current_pom_hash,
        resources_hash: current_resources_hash,
        workspace_libs_hash: current_workspace_libs_hash,
        project_classpath_hash: project_config.project_classpath_hash,
        file_hashes: current_hashes.clone(),
        file_meta: current_file_meta.clone(),
    };
    let summary = promote_staging_snapshot(
        &build_root,
        &staging_dir,
        &plan.project_key,
        &plan.display_name,
        main_class,
        extra_classpath,
        Some(&cache_meta),
    )?;
    Ok(CompiledSnapshot {
        summary,
        maven_cp: Some(maven_cp),
    })
}

pub(super) fn resolve_maven_runtime_classpath(
    mvn_bin: &Path,
    jdk: &JdkInfo,
    run_dir: &Path,
    module_rel: Option<&str>,
    cp_file: &Path,
) -> Option<Vec<PathBuf>> {
    let safe_cp_file = jvm_safe_path(cp_file);
    let out_arg = format!("-Dmdep.outputFile={}", safe_cp_file.display());
    for offline in [true, false] {
        let mut cmd = Command::new(mvn_bin);
        configure_child_command(&mut cmd);
        cmd.current_dir(jvm_safe_path(run_dir))
            .env("JAVA_HOME", jvm_safe_path(&jdk.home))
            .arg("-B");
        if offline {
            cmd.arg("-o");
        }
        if let Some(rel) = module_rel {
            cmd.args(["-pl", rel]);
        }
        cmd.args([
            "dependency:build-classpath",
            "-DincludeScope=runtime",
            &out_arg,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if let Ok(status) = cmd.status()
            && status.success()
            && safe_cp_file.is_file()
            && let Ok(raw) = fs::read_to_string(&safe_cp_file)
        {
            let sep = if cfg!(windows) { ';' } else { ':' };
            let entries: Vec<PathBuf> = raw
                .trim()
                .split(sep)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.exists())
                .map(|p| jvm_safe_path(&p))
                .collect();
            let _ = fs::remove_file(&safe_cp_file);
            return Some(entries);
        }
    }
    None
}

pub(super) fn pom_declares_external_dependencies(pom_path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(pom_path) else {
        return false;
    };
    text.contains("<dependency>") || text.contains("<parent>")
}

pub(crate) fn probe_maven(workspace_root: &Path, module_dir: &Path) -> Option<PathBuf> {
    let wrapper_name = if cfg!(windows) { "mvnw.cmd" } else { "mvnw" };
    for dir in [module_dir, workspace_root] {
        let wrapper = dir.join(wrapper_name);
        if wrapper.is_file() {
            return Some(jvm_safe_path(&wrapper));
        }
    }

    probe_system_maven()
}

pub(crate) fn probe_system_maven() -> Option<PathBuf> {
    let mvn_names: &[&str] = if cfg!(windows) {
        &["mvn.cmd", "mvn.bat", "mvn"]
    } else {
        &["mvn"]
    };

    for env_var in ["MAVEN_HOME", "M2_HOME"] {
        if let Some(home) = std::env::var_os(env_var) {
            let bin = PathBuf::from(home).join("bin");
            for name in mvn_names {
                let cand = bin.join(name);
                if cand.is_file() {
                    return Some(jvm_safe_path(&cand));
                }
            }
        }
    }

    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in mvn_names {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(jvm_safe_path(&cand));
                }
            }
        }
    }

    #[cfg(windows)]
    {
        for base in [
            Path::new(r"C:\Program Files"),
            Path::new(r"C:\Program Files (x86)"),
            Path::new(r"C:\ProgramData\chocolatey\lib\maven"),
        ] {
            if let Ok(entries) = fs::read_dir(base) {
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if fname.contains("maven") {
                        let cand = entry.path().join("bin").join("mvn.cmd");
                        if cand.is_file() {
                            return Some(jvm_safe_path(&cand));
                        }
                    }
                }
            }
        }
    }

    None
}
