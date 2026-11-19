use super::diagnostics::parse_javac_diagnostics;
use super::java_source::{
    StagedSource, is_valid_java_identifier, parse_package_name, resolve_main_class,
};
use super::jdk::{configure_child_command, jvm_safe_path};
use super::maven::{compile_maven_snapshot, pom_declares_external_dependencies, probe_maven};
use super::next_sequence;
use super::types::{
    BuildMode, CompileDiagnostic, JdkInfo, ProjectKey, RunTargetPlan, SnapshotSummary, SourceInput,
};
use super::workspace::{copy_dir_contents, prepare_build_root, promote_staging_snapshot};
use crate::documents::same_file_path;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub(super) struct SnapshotCacheMeta {
    pub(super) jdk_home: PathBuf,
    pub(super) pom_hash: Option<u64>,
    pub(super) file_hashes: HashMap<String, u64>,
}

pub(super) enum BuildError {
    CompileFailed {
        diagnostics: Vec<CompileDiagnostic>,
        raw_stderr: String,
    },
    Infrastructure(String),
}

pub(super) fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

pub(super) fn source_cache_key(src: &SourceInput) -> String {
    match &src.path {
        Some(p) => p.to_string_lossy().into_owned(),
        None => format!("mem://{}", src.name),
    }
}

pub(super) fn compute_source_hashes(sources: &[SourceInput]) -> HashMap<String, u64> {
    let mut map = HashMap::with_capacity(sources.len());
    for src in sources {
        map.insert(source_cache_key(src), fnv1a_64(src.text.as_bytes()));
    }
    map
}

pub(super) fn compute_pom_hash(build_mode: &BuildMode) -> Option<u64> {
    match build_mode {
        BuildMode::Maven { module_dir, .. } => {
            let bytes = fs::read(module_dir.join("pom.xml")).ok()?;
            Some(fnv1a_64(&bytes))
        }
        BuildMode::BaseJavac { .. } => None,
    }
}

pub(super) fn compile_project_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    current_hashes: &HashMap<String, u64>,
    current_pom_hash: Option<u64>,
    prev_snapshot: Option<(&SnapshotSummary, &SnapshotCacheMeta)>,
    cached_maven_cp: Option<Vec<PathBuf>>,
    log: &dyn Fn(String),
) -> Result<SnapshotSummary, BuildError> {
    match &plan.build_mode {
        BuildMode::Maven {
            workspace_root,
            module_dir,
            source_roots,
            target_source,
        } => match probe_maven(workspace_root, module_dir) {
            Some(mvn_bin) => compile_maven_snapshot(
                jdk,
                plan,
                &mvn_bin,
                workspace_root,
                module_dir,
                current_hashes,
                current_pom_hash,
                cached_maven_cp,
                log,
            ),
            None => {
                if pom_declares_external_dependencies(&module_dir.join("pom.xml")) {
                    Err(BuildError::Infrastructure(
                        "Projeto Maven detectado (pom.xml com dependências), mas o executável Maven (mvn/mvnw) não foi encontrado no PATH ou MAVEN_HOME.".to_owned(),
                    ))
                } else {
                    log(
                        "Maven (mvn) não encontrado no sistema; usando motor base (javac) como fallback…"
                            .to_owned(),
                    );
                    compile_base_javac_snapshot(
                        jdk,
                        plan,
                        source_roots,
                        target_source.as_deref(),
                        current_hashes,
                        current_pom_hash,
                        prev_snapshot,
                        log,
                    )
                }
            }
        },
        BuildMode::BaseJavac {
            source_roots,
            target_source,
        } => compile_base_javac_snapshot(
            jdk,
            plan,
            source_roots,
            target_source.as_deref(),
            current_hashes,
            current_pom_hash,
            prev_snapshot,
            log,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn compile_base_javac_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    source_roots: &[PathBuf],
    target_source: Option<&Path>,
    current_hashes: &HashMap<String, u64>,
    current_pom_hash: Option<u64>,
    prev_snapshot: Option<(&SnapshotSummary, &SnapshotCacheMeta)>,
    log: &dyn Fn(String),
) -> Result<SnapshotSummary, BuildError> {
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

    let staged_sources = materialize_sources(&plan.project_key, &staging_dir, &plan.sources)
        .map_err(BuildError::Infrastructure)?;

    let mut effective_sourcepath: Vec<PathBuf> = Vec::new();
    let materialized_src = staging_dir.join("src");
    if materialized_src.is_dir() {
        effective_sourcepath.push(jvm_safe_path(&materialized_src));
    }
    for root in source_roots {
        if root.is_dir() {
            let safe = jvm_safe_path(root);
            if !effective_sourcepath
                .iter()
                .any(|existing| same_file_path(existing, &safe))
            {
                effective_sourcepath.push(safe);
            }
        }
    }

    // Compilação incremental no motor base: se nenhum arquivo foi removido e apenas parte
    // dos fontes mudou, reaproveita os .class do último snapshot válido e recompila só os alterados.
    let mut compiled_incrementally = false;
    if let Some((prev_snap, prev_meta)) = prev_snapshot
        && prev_meta
            .file_hashes
            .keys()
            .all(|k| current_hashes.contains_key(k))
    {
        let changed_sources: Vec<StagedSource<'_>> = plan
            .sources
            .iter()
            .zip(staged_sources.iter())
            .filter(|(src_input, _)| {
                let key = source_cache_key(src_input);
                match (prev_meta.file_hashes.get(&key), current_hashes.get(&key)) {
                    (Some(old_h), Some(new_h)) => old_h != new_h,
                    _ => true,
                }
            })
            .map(|(_, staged)| staged.clone())
            .collect();

        if !changed_sources.is_empty()
            && changed_sources.len() < staged_sources.len()
            && copy_dir_contents(&prev_snap.classes_dir, &staging_classes).is_ok()
        {
            if run_javac_compile(
                jdk,
                &staging_dir,
                &staging_classes,
                Some(&staging_classes),
                &effective_sourcepath,
                &changed_sources,
            )
            .is_ok()
            {
                compiled_incrementally = true;
                log(format!(
                    "Compilação incremental: {} de {} arquivo(s) recompilado(s) (reaproveitando .class).",
                    changed_sources.len(),
                    staged_sources.len()
                ));
            } else {
                // Limpa staging_classes para tentar compilação limpa completa.
                let _ = fs::remove_dir_all(&staging_classes);
                let _ = fs::create_dir_all(&staging_classes);
            }
        }
    }

    if !compiled_incrementally {
        let first_attempt = run_javac_compile(
            jdk,
            &staging_dir,
            &staging_classes,
            None,
            &effective_sourcepath,
            &staged_sources,
        );

        if let Err(first_err) = first_attempt {
            // Fallback focado: se o projeto tem múltiplos arquivos e algum arquivo não referenciado
            // quebrou a compilação, tenta compilar apenas a classe alvo com -sourcepath.
            let target_staged = find_target_staged_source(
                &staged_sources,
                target_source,
                plan.main_source_hint.as_deref(),
            );
            if staged_sources.len() > 1
                && let Some(target_src) = target_staged
                && !effective_sourcepath.is_empty()
            {
                let _ = fs::remove_dir_all(&staging_classes);
                let _ = fs::create_dir_all(&staging_classes);
                let focused_sources = vec![target_src.clone()];
                if run_javac_compile(
                    jdk,
                    &staging_dir,
                    &staging_classes,
                    None,
                    &effective_sourcepath,
                    &focused_sources,
                )
                .is_ok()
                {
                    log(format!(
                        "Compilação focada em '{}' concluída via -sourcepath (outros arquivos não referenciados foram ignorados).",
                        target_src.source.name
                    ));
                } else {
                    let _ = fs::remove_dir_all(&staging_dir);
                    return Err(first_err);
                }
            } else {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(first_err);
            }
        }
    }

    let main_class = match resolve_main_class(
        staged_sources
            .iter()
            .map(|s| (s.source.name.as_str(), s.source.text.as_str())),
        plan.main_source_hint.as_deref(),
    ) {
        Ok(main_class) => main_class,
        Err(reason) => {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(BuildError::Infrastructure(reason));
        }
    };

    let cache_meta = SnapshotCacheMeta {
        jdk_home: jdk.home.clone(),
        pom_hash: current_pom_hash,
        file_hashes: current_hashes.clone(),
    };
    promote_staging_snapshot(
        &build_root,
        &staging_dir,
        &plan.project_key,
        &plan.display_name,
        main_class,
        Vec::new(),
        Some(&cache_meta),
    )
}

fn find_target_staged_source<'a>(
    staged_sources: &'a [StagedSource<'a>],
    target_source: Option<&Path>,
    main_source_hint: Option<&str>,
) -> Option<&'a StagedSource<'a>> {
    if let Some(target_path) = target_source
        && let Some(found) = staged_sources
            .iter()
            .find(|s| same_file_path(&s.file_path, target_path))
    {
        return Some(found);
    }
    if let Some(hint) = main_source_hint
        && let Some(found) = staged_sources
            .iter()
            .find(|s| s.source.name.eq_ignore_ascii_case(hint))
    {
        return Some(found);
    }
    None
}

fn run_javac_compile(
    jdk: &JdkInfo,
    staging_dir: &Path,
    staging_classes: &Path,
    extra_cp: Option<&Path>,
    sourcepath: &[PathBuf],
    sources: &[StagedSource<'_>],
) -> Result<(), BuildError> {
    let argfile_path = staging_dir.join("javac.args");
    write_javac_argfile(
        &argfile_path,
        staging_classes,
        extra_cp,
        sourcepath,
        sources,
    )
    .map_err(BuildError::Infrastructure)?;

    let mut cmd = Command::new(&jdk.javac_bin);
    configure_child_command(&mut cmd);
    let argfile_arg = format!("@{}", jvm_safe_path(&argfile_path).display());
    cmd.args([
        "-J-Dfile.encoding=UTF-8",
        "-J-Dstdout.encoding=UTF-8",
        "-J-Dstderr.encoding=UTF-8",
        "-encoding",
        "UTF-8",
        "-Xlint:none",
        &argfile_arg,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let output = cmd.output().map_err(|error| {
        BuildError::Infrastructure(format!(
            "Falha ao iniciar javac em {}: {error}.",
            jdk.javac_bin.display()
        ))
    })?;

    if !output.status.success() {
        let raw_stderr = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let diagnostics = parse_javac_diagnostics(&raw_stderr);
        return Err(BuildError::CompileFailed {
            diagnostics,
            raw_stderr,
        });
    }
    Ok(())
}

fn materialize_sources<'a>(
    project_key: &ProjectKey,
    staging_dir: &Path,
    sources: &'a [SourceInput],
) -> Result<Vec<StagedSource<'a>>, String> {
    let mut out = Vec::with_capacity(sources.len());
    let materialized_root = staging_dir.join("src");

    for src in sources {
        if !src.name.to_ascii_lowercase().ends_with(".java") {
            continue;
        }
        let file_path = match (&src.path, project_key) {
            (Some(disk_path), ProjectKey::Directory(_)) if src.from_disk => {
                jvm_safe_path(disk_path)
            }
            (Some(disk_path), ProjectKey::Directory(_)) if disk_path.is_file() => {
                let disk_text = fs::read_to_string(disk_path).ok();
                if disk_text.as_deref() == Some(src.text.as_str()) {
                    jvm_safe_path(disk_path)
                } else {
                    write_staged_source(&materialized_root, &src.name, &src.text)?
                }
            }
            _ => write_staged_source(&materialized_root, &src.name, &src.text)?,
        };
        out.push(StagedSource {
            file_path,
            source: src,
        });
    }
    if out.is_empty() {
        return Err("Nenhum código-fonte .java disponível para compilação.".to_owned());
    }
    Ok(out)
}

fn write_staged_source(root: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let safe_name = Path::new(name)
        .file_name()
        .ok_or_else(|| format!("Nome de arquivo Java inválido: {name}."))?;
    let mut target_dir = root.to_path_buf();
    if let Some(pkg) = parse_package_name(text) {
        for segment in pkg.split('.') {
            if is_valid_java_identifier(segment) {
                target_dir.push(segment);
            }
        }
    }
    fs::create_dir_all(&target_dir).map_err(|error| {
        format!(
            "Não foi possível criar pasta de fontes em {}: {error}.",
            target_dir.display()
        )
    })?;
    let destination = target_dir.join(safe_name);
    fs::write(&destination, text.as_bytes()).map_err(|error| {
        format!(
            "Não foi possível materializar o arquivo {}: {error}.",
            destination.display()
        )
    })?;
    Ok(jvm_safe_path(&destination))
}

fn write_javac_argfile(
    argfile_path: &Path,
    classes_dir: &Path,
    extra_cp: Option<&Path>,
    sourcepath: &[PathBuf],
    sources: &[StagedSource<'_>],
) -> Result<(), String> {
    let mut content = String::new();
    content.push_str("-d ");
    content.push_str(&quote_argfile_path(&jvm_safe_path(classes_dir))?);
    content.push('\n');
    if let Some(cp_dir) = extra_cp {
        content.push_str("-cp ");
        content.push_str(&quote_argfile_path(&jvm_safe_path(cp_dir))?);
        content.push('\n');
    }
    if !sourcepath.is_empty() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let joined: String = sourcepath
            .iter()
            .map(|p| jvm_safe_path(p).to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(sep);
        content.push_str("-sourcepath ");
        content.push_str(&quote_argfile_path(Path::new(&joined))?);
        content.push('\n');
    }
    for src in sources {
        content.push_str(&quote_argfile_path(&src.file_path)?);
        content.push('\n');
    }
    let mut file = File::create(argfile_path).map_err(|error| {
        format!(
            "Não foi possível criar argfile {}: {error}.",
            argfile_path.display()
        )
    })?;
    file.write_all(content.as_bytes()).map_err(|error| {
        format!(
            "Não foi possível gravar argfile {}: {error}.",
            argfile_path.display()
        )
    })
}

pub(super) fn quote_argfile_path(path: &Path) -> Result<String, String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(format!(
            "O caminho contém caracteres de controle inválidos para o compilador: {}.",
            path.display()
        ));
    }
    let mut escaped = String::with_capacity(raw.len() + 8);
    escaped.push('"');
    for ch in raw.chars() {
        if ch == '\\' || ch == '"' {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('"');
    Ok(escaped)
}
