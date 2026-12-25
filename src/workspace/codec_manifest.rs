use super::SCHEMA_VERSION;
use super::clusters::{validate_cluster_id, validate_cluster_name};
use super::codec_state::{
    decode_path_value, escape_value, parse_bool, path_to_utf8, unescape_value,
};
use super::fs_utils::{
    same_clean_path, validate_manifest, validate_workspace_id, validate_workspace_name,
};
use super::models::{
    Cluster, WorkspaceManifest, WorkspaceProjectRef, WorkspaceSettings, default_cluster_colors,
};
use super::projects::{allocate_unique_project_id, validate_project_id};
use std::collections::HashSet;
use std::path::PathBuf;

pub(super) fn serialize_manifest(manifest: &WorkspaceManifest) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("schema_version={}\n", manifest.schema_version));
    out.push_str(&format!("id={}\n", escape_value(&manifest.id)));
    out.push_str(&format!("name={}\n", escape_value(&manifest.name)));
    out.push_str(&format!(
        "created_at_epoch_secs={}\n",
        manifest.created_at_epoch_secs
    ));
    out.push_str(&format!(
        "updated_at_epoch_secs={}\n",
        manifest.updated_at_epoch_secs
    ));

    let s = &manifest.settings;
    out.push_str(&format!("setting.auto_save_run={}\n", s.auto_save_run));
    if let Some(jdk_home) = s.jdk_home.as_deref() {
        out.push_str(&format!(
            "setting.jdk_home={}\n",
            escape_value(path_to_utf8(jdk_home)?)
        ));
    }
    out.push_str(&format!("setting.font_size={}\n", s.font_size));
    out.push_str(&format!("setting.explorer_open={}\n", s.explorer_open));
    out.push_str(&format!("setting.console_open={}\n", s.console_open));
    out.push_str(&format!(
        "setting.show_sample_demo={}\n",
        s.show_sample_demo
    ));
    if let Some(active_file) = s.active_file.as_deref() {
        out.push_str(&format!(
            "setting.active_file={}\n",
            escape_value(path_to_utf8(active_file)?)
        ));
    }
    for open_file in &s.open_files {
        out.push_str(&format!(
            "setting.open_file={}\n",
            escape_value(path_to_utf8(open_file)?)
        ));
    }
    if let Some(split_layout) = s.split_layout.as_deref() {
        out.push_str(&format!(
            "setting.split_layout={}\n",
            escape_value(split_layout)
        ));
    }

    for cluster_id in &manifest.cluster_ids {
        out.push_str(&format!("cluster_id={}\n", escape_value(cluster_id)));
    }

    for project in &manifest.projects {
        out.push_str("project.start\n");
        if !project.id.is_empty() {
            out.push_str(&format!("project.id={}\n", escape_value(&project.id)));
        }
        out.push_str(&format!(
            "project.path={}\n",
            escape_value(path_to_utf8(&project.path)?)
        ));
        if let Some(label) = project.label.as_deref() {
            out.push_str(&format!("project.label={}\n", escape_value(label)));
        }
        if let Some(jdk_home) = project.jdk_home.as_deref() {
            out.push_str(&format!(
                "project.jdk_home={}\n",
                escape_value(path_to_utf8(jdk_home)?)
            ));
        }
        out.push_str("project.end\n");
    }

    Ok(out)
}

#[derive(Default)]
struct PendingProject {
    id: Option<String>,
    path: Option<PathBuf>,
    label: Option<String>,
    jdk_home: Option<PathBuf>,
}

pub(super) fn deserialize_manifest(input: &str) -> Result<WorkspaceManifest, String> {
    let mut schema_version: Option<u32> = None;
    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut created_at_epoch_secs: u64 = 0;
    let mut updated_at_epoch_secs: u64 = 0;
    let mut settings = WorkspaceSettings::default();
    let mut projects: Vec<WorkspaceProjectRef> = Vec::new();
    let mut cluster_ids: Vec<String> = Vec::new();
    let mut seen_clusters: HashSet<String> = HashSet::new();
    let mut current_project: Option<PendingProject> = None;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "project.start" {
            if current_project.is_some() {
                return Err(format!(
                    "Bloco 'project.start' aninhado sem 'project.end' (linha {}).",
                    line_idx + 1
                ));
            }
            current_project = Some(PendingProject::default());
            continue;
        }
        if line == "project.end" {
            let pending = current_project.take().ok_or_else(|| {
                format!(
                    "'project.end' encontrado sem 'project.start' (linha {}).",
                    line_idx + 1
                )
            })?;
            let path = pending.path.ok_or_else(|| {
                format!(
                    "Bloco de projeto sem 'project.path' (linha {}).",
                    line_idx + 1
                )
            })?;
            let proj_id = match pending.id {
                Some(explicit) => explicit,
                None => allocate_unique_project_id(&projects, &path),
            };
            projects.push(WorkspaceProjectRef {
                id: proj_id,
                path,
                label: pending.label,
                jdk_home: pending.jdk_home,
            });
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em workspace.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };

        if let Some(pending) = current_project.as_mut() {
            match key {
                "project.id" => {
                    let decoded = unescape_value(value)?;
                    validate_project_id(&decoded)?;
                    pending.id = Some(decoded);
                }
                "project.path" => {
                    let decoded = decode_path_value(value, "project.path")?;
                    pending.path = Some(decoded);
                }
                "project.label" => {
                    let decoded = unescape_value(value)?;
                    if decoded.contains('\0') {
                        return Err("Rótulo de projeto contém byte NUL inválido.".to_owned());
                    }
                    pending.label = Some(decoded);
                }
                "project.jdk_home" => {
                    let decoded = decode_path_value(value, "project.jdk_home")?;
                    pending.jdk_home = Some(decoded);
                }
                _ => {
                    return Err(format!(
                        "Chave inesperada dentro de bloco de projeto (linha {}): '{key}'.",
                        line_idx + 1
                    ));
                }
            }
            continue;
        }

        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em workspace.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                id = Some(decoded);
            }
            "name" => {
                let decoded = unescape_value(value)?;
                validate_workspace_name(&decoded)?;
                name = Some(decoded);
            }
            "created_at_epoch_secs" => {
                created_at_epoch_secs = value.parse::<u64>().map_err(|_| {
                    format!("created_at_epoch_secs inválido em workspace.dat: '{value}'.")
                })?;
            }
            "updated_at_epoch_secs" => {
                updated_at_epoch_secs = value.parse::<u64>().map_err(|_| {
                    format!("updated_at_epoch_secs inválido em workspace.dat: '{value}'.")
                })?;
            }
            "cluster_id" => {
                let decoded = unescape_value(value)?;
                validate_cluster_id(&decoded)?;
                if seen_clusters.insert(decoded.clone()) {
                    cluster_ids.push(decoded);
                }
            }
            "setting.auto_save_run" => {
                settings.auto_save_run = parse_bool(value, "setting.auto_save_run")?;
            }
            "setting.jdk_home" => {
                settings.jdk_home = Some(decode_path_value(value, "setting.jdk_home")?);
            }
            "setting.font_size" => {
                let parsed = value.parse::<f32>().map_err(|_| {
                    format!("setting.font_size inválido em workspace.dat: '{value}'.")
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    return Err(format!(
                        "setting.font_size fora do intervalo válido: '{value}'."
                    ));
                }
                settings.font_size = parsed;
            }
            "setting.explorer_open" => {
                settings.explorer_open = parse_bool(value, "setting.explorer_open")?;
            }
            "setting.console_open" => {
                settings.console_open = parse_bool(value, "setting.console_open")?;
            }
            "setting.show_sample_demo" => {
                settings.show_sample_demo = parse_bool(value, "setting.show_sample_demo")?;
            }
            "setting.active_file" => {
                settings.active_file = Some(decode_path_value(value, "setting.active_file")?);
            }
            "setting.open_file" => {
                settings
                    .open_files
                    .push(decode_path_value(value, "setting.open_file")?);
            }
            "setting.split_layout" => {
                let decoded = unescape_value(value)?;
                if decoded.contains('\0') {
                    return Err("setting.split_layout contém byte NUL inválido.".to_owned());
                }
                settings.split_layout = if decoded.trim().is_empty() {
                    None
                } else {
                    Some(decoded)
                };
            }
            _ => {
                return Err(format!(
                    "Chave desconhecida em workspace.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    if current_project.is_some() {
        return Err("Bloco 'project.start' não foi encerrado com 'project.end'.".to_owned());
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em workspace.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em workspace.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }
    let id = id.ok_or_else(|| "Campo obrigatório 'id' ausente em workspace.dat.".to_owned())?;
    let name =
        name.ok_or_else(|| "Campo obrigatório 'name' ausente em workspace.dat.".to_owned())?;

    let manifest = WorkspaceManifest {
        schema_version: version,
        id,
        name,
        created_at_epoch_secs,
        updated_at_epoch_secs,
        projects,
        cluster_ids,
        settings,
    };
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn format_rgba(rgba: [u8; 4]) -> String {
    format!("{},{},{},{}", rgba[0], rgba[1], rgba[2], rgba[3])
}

fn parse_rgba(value: &str, field: &str) -> Result<[u8; 4], String> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() != 4 {
        return Err(format!(
            "Cor RGBA inválida em '{field}': esperado 'r,g,b,a', encontrado '{value}'."
        ));
    }
    let mut out = [0u8; 4];
    for (idx, part) in parts.iter().enumerate() {
        out[idx] = part
            .trim()
            .parse::<u8>()
            .map_err(|_| format!("Componente de cor inválido em '{field}': '{value}'."))?;
    }
    Ok(out)
}

pub(super) fn serialize_clusters(clusters: &[Cluster]) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("schema_version={SCHEMA_VERSION}\n"));
    for cluster in clusters {
        out.push_str("cluster.start\n");
        out.push_str(&format!("cluster.id={}\n", escape_value(&cluster.id)));
        out.push_str(&format!("cluster.name={}\n", escape_value(&cluster.name)));
        out.push_str(&format!(
            "cluster.bg_color={}\n",
            format_rgba(cluster.bg_color)
        ));
        out.push_str(&format!(
            "cluster.accent_color={}\n",
            format_rgba(cluster.accent_color)
        ));
        if let Some(preset_id) = cluster.preset_id.as_deref() {
            out.push_str(&format!("cluster.preset_id={}\n", escape_value(preset_id)));
        }
        if let Some(local_ws_id) = cluster.local_workspace_id.as_deref() {
            out.push_str(&format!(
                "cluster.local_workspace_id={}\n",
                escape_value(local_ws_id)
            ));
        }
        for path in &cluster.project_paths {
            out.push_str(&format!(
                "cluster.project_path={}\n",
                escape_value(path_to_utf8(path)?)
            ));
        }
        out.push_str("cluster.end\n");
    }
    Ok(out)
}

#[derive(Default)]
struct PendingCluster {
    id: Option<String>,
    name: Option<String>,
    bg_color: Option<[u8; 4]>,
    accent_color: Option<[u8; 4]>,
    preset_id: Option<String>,
    local_workspace_id: Option<String>,
    project_paths: Vec<PathBuf>,
}

pub(super) fn deserialize_clusters(input: &str) -> Result<Vec<Cluster>, String> {
    let mut schema_version: Option<u32> = None;
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut current: Option<PendingCluster> = None;
    let (default_bg, default_accent) = default_cluster_colors();

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "cluster.start" {
            if current.is_some() {
                return Err(format!(
                    "Bloco 'cluster.start' aninhado sem 'cluster.end' (linha {}).",
                    line_idx + 1
                ));
            }
            current = Some(PendingCluster::default());
            continue;
        }
        if line == "cluster.end" {
            let pending = current.take().ok_or_else(|| {
                format!(
                    "'cluster.end' encontrado sem 'cluster.start' (linha {}).",
                    line_idx + 1
                )
            })?;
            let id = pending.id.ok_or_else(|| {
                format!(
                    "Bloco de cluster sem 'cluster.id' (linha {}).",
                    line_idx + 1
                )
            })?;
            let name = pending.name.ok_or_else(|| {
                format!(
                    "Bloco de cluster sem 'cluster.name' (linha {}).",
                    line_idx + 1
                )
            })?;
            validate_cluster_id(&id)?;
            validate_cluster_name(&name)?;
            if seen_ids.insert(id.clone()) {
                clusters.push(Cluster {
                    id,
                    name,
                    project_paths: pending.project_paths,
                    bg_color: pending.bg_color.unwrap_or(default_bg),
                    accent_color: pending.accent_color.unwrap_or(default_accent),
                    preset_id: pending.preset_id,
                    local_workspace_id: pending.local_workspace_id,
                });
            }
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em clusters.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };

        if let Some(pending) = current.as_mut() {
            match key {
                "cluster.id" => {
                    let decoded = unescape_value(value)?;
                    validate_cluster_id(&decoded)?;
                    pending.id = Some(decoded);
                }
                "cluster.name" => {
                    let decoded = unescape_value(value)?;
                    validate_cluster_name(&decoded)?;
                    pending.name = Some(decoded);
                }
                "cluster.bg_color" => {
                    pending.bg_color = Some(parse_rgba(value, "cluster.bg_color")?);
                }
                "cluster.accent_color" => {
                    pending.accent_color = Some(parse_rgba(value, "cluster.accent_color")?);
                }
                "cluster.preset_id" => {
                    let decoded = unescape_value(value)?;
                    if !decoded.trim().is_empty() {
                        pending.preset_id = Some(decoded);
                    }
                }
                "cluster.local_workspace_id" => {
                    let decoded = unescape_value(value)?;
                    if !decoded.trim().is_empty() {
                        validate_workspace_id(&decoded)?;
                        pending.local_workspace_id = Some(decoded);
                    }
                }
                "cluster.project_path" => {
                    let decoded = decode_path_value(value, "cluster.project_path")?;
                    if !pending
                        .project_paths
                        .iter()
                        .any(|existing| same_clean_path(existing, &decoded))
                    {
                        pending.project_paths.push(decoded);
                    }
                }
                _ => {
                    return Err(format!(
                        "Chave inesperada dentro de bloco de cluster (linha {}): '{key}'.",
                        line_idx + 1
                    ));
                }
            }
            continue;
        }

        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em clusters.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            _ => {
                return Err(format!(
                    "Chave desconhecida em clusters.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    if current.is_some() {
        return Err("Bloco 'cluster.start' não foi encerrado com 'cluster.end'.".to_owned());
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em clusters.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em clusters.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }

    Ok(clusters)
}
