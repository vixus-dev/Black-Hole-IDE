use super::super::BlackHoleApp;
use super::super::state::{
    ExplorerClipboard, ExplorerSelection, ExportToast, NewItemMockKind, PendingDelete,
};
use super::tree::{
    ExplorerNodeKind, disk_node_key, expand_ancestors_for_file, expand_project_defaults,
};
use crate::{
    documents::{read_project_tree, same_file_path},
    explorer_ops::{self, ExportFormat, ExportSource},
    workspace,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl BlackHoleApp {
    pub(in crate::app) fn run_explorer_java_target(&mut self, target: ExplorerSelection) {
        if let Some(path) = target.disk_path {
            if self.open_path(path) {
                self.trigger_run();
            }
        } else if let Some(sample_name) = target.sample_file {
            self.sample(sample_name);
            self.trigger_run();
        }
    }

    pub(in crate::app) fn add_project_path(&mut self, path: &Path) {
        self.ensure_active_workspace_for_persistence();
        if self.workspace.active.is_some() {
            let add_result = {
                let manifest = self.workspace.active.as_mut().unwrap();
                workspace::add_project(manifest, path)
            };
            match add_result {
                Ok(true) => {
                    self.ui.explorer_open = true;
                    self.persist_active_workspace();
                    self.remount_active_workspace();
                    self.ui.notification = Some(("Projeto adicionado ao workspace".into(), false));
                }
                Ok(false) => {
                    self.ui.notification =
                        Some(("Este projeto já está no workspace".into(), false));
                }
                Err(error) => self.failure(error),
            }
            return;
        }
        if self
            .explorer
            .projects
            .iter()
            .any(|p| same_file_path(&p.path, path))
        {
            self.ui.notification = Some(("Este projeto já está no explorador".into(), false));
            return;
        }
        match read_project_tree(path) {
            Ok(root) => {
                expand_project_defaults(&root, &mut self.explorer.expanded_nodes);
                self.explorer.projects.push(root);
                self.ui.explorer_open = true;
                self.ui.notification = Some((
                    "Projeto importado para o explorador desta sessão".into(),
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn refresh_projects(&mut self) {
        if self.workspace.active.is_some() {
            self.remount_active_workspace();
            return;
        }
        for project in &mut self.explorer.projects {
            if let Ok(fresh) = read_project_tree(&project.path) {
                *project = fresh;
            }
        }
    }

    pub(in crate::app) fn copy_explorer_target(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            self.ui.notification = Some((
                "Selecione um arquivo, pasta ou projeto para copiar".into(),
                false,
            ));
            return;
        };
        if item.kind == ExplorerNodeKind::MissingProject {
            self.ui.notification = Some((
                "Projeto ausente não pode ser copiado; realoque a pasta ou remova do workspace"
                    .into(),
                false,
            ));
            return;
        }
        let Some(path) = item.disk_path else {
            self.ui.notification = Some((
                "Exemplo em memória: importe um projeto em disco para copiar e colar".into(),
                false,
            ));
            return;
        };
        let name = item.name.clone();
        self.explorer.clipboard = Some(ExplorerClipboard {
            name: item.name,
            kind: item.kind,
            path,
        });
        self.ui.notification = Some((format!("Copiado: {name} (Ctrl+V para colar)"), false));
    }

    fn resolve_paste_destination(
        &self,
        clip: &ExplorerClipboard,
        target: Option<&ExplorerSelection>,
    ) -> Result<(PathBuf, bool), String> {
        let effective = target.or(self.explorer.selected.as_ref());
        match effective.and_then(|sel| sel.disk_path.as_ref().map(|p| (sel.kind, p))) {
            Some((ExplorerNodeKind::MissingProject, _)) => Err(
                "Não é possível colar em um projeto ausente; realoque a pasta primeiro.".to_owned(),
            ),
            Some((ExplorerNodeKind::File, file_path)) => {
                let parent = file_path.parent().ok_or_else(|| {
                    "Não foi possível localizar a pasta pai do arquivo selecionado.".to_owned()
                })?;
                Ok((parent.to_path_buf(), false))
            }
            Some((kind, dir_path)) => {
                if same_file_path(&clip.path, dir_path) {
                    let parent = dir_path.parent().ok_or_else(|| {
                        "Não foi possível localizar a pasta pai para duplicar este item.".to_owned()
                    })?;
                    let add_project =
                        clip.kind == ExplorerNodeKind::Project || kind == ExplorerNodeKind::Project;
                    Ok((parent.to_path_buf(), add_project))
                } else {
                    Ok((dir_path.clone(), false))
                }
            }
            None => {
                if clip.kind == ExplorerNodeKind::Project {
                    let parent = clip.path.parent().ok_or_else(|| {
                        "Não foi possível localizar a pasta pai para duplicar o projeto.".to_owned()
                    })?;
                    Ok((parent.to_path_buf(), true))
                } else if self.explorer.projects.len() == 1 {
                    Ok((self.explorer.projects[0].path.clone(), false))
                } else {
                    Err(
                        "Selecione uma pasta ou projeto em disco no explorador antes de colar."
                            .to_owned(),
                    )
                }
            }
        }
    }

    pub(in crate::app) fn paste_into_explorer_target(&mut self, target: Option<ExplorerSelection>) {
        let Some(clip) = self.explorer.clipboard.clone() else {
            self.ui.notification = Some(("Nada copiado no explorador para colar".into(), false));
            return;
        };
        let (dest_dir, add_as_project) =
            match self.resolve_paste_destination(&clip, target.as_ref()) {
                Ok(resolved) => resolved,
                Err(message) => {
                    self.ui.notification = Some((message, true));
                    return;
                }
            };
        match explorer_ops::copy_entry_to_dir(&clip.path, &dest_dir) {
            Ok(created) => {
                let created_canon = std::fs::canonicalize(&created).unwrap_or(created);
                let created_name = created_canon
                    .file_name()
                    .unwrap_or(created_canon.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                if add_as_project {
                    self.add_project_path(&created_canon);
                } else {
                    self.explorer
                        .expanded_nodes
                        .insert(disk_node_key(&dest_dir));
                    self.refresh_projects();
                    expand_ancestors_for_file(
                        &self.explorer.projects,
                        &created_canon,
                        &mut self.explorer.expanded_nodes,
                    );
                }
                let created_kind = if created_canon.is_dir() {
                    if add_as_project {
                        ExplorerNodeKind::Project
                    } else if clip.kind == ExplorerNodeKind::Package {
                        ExplorerNodeKind::Package
                    } else {
                        ExplorerNodeKind::Folder
                    }
                } else {
                    ExplorerNodeKind::File
                };
                self.explorer.selected = Some(ExplorerSelection {
                    key: disk_node_key(&created_canon),
                    name: created_name.clone(),
                    kind: created_kind,
                    disk_path: Some(created_canon),
                    sample_file: None,
                });
                self.ui.notification = Some((format!("Colado: {created_name}"), false));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn export_explorer_target(
        &mut self,
        target: Option<ExplorerSelection>,
        format: ExportFormat,
    ) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            self.ui.notification = Some((
                "Selecione um arquivo, pasta ou projeto para exportar".into(),
                false,
            ));
            return;
        };
        if item.kind == ExplorerNodeKind::MissingProject {
            self.ui.notification = Some((
                "Projeto ausente não pode ser exportado; realoque a pasta primeiro".into(),
                true,
            ));
            return;
        }
        let source = if let Some(path) = item.disk_path {
            ExportSource::Disk(path)
        } else if let Some(sample_name) = item.sample_file {
            let base = Path::new(sample_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(sample_name)
                .to_owned();
            ExportSource::InMemory {
                base_name: base,
                files: vec![(
                    sample_name.to_owned(),
                    self.editor.sample_document_bytes(sample_name),
                )],
            }
        } else {
            ExportSource::InMemory {
                base_name: "orbit-demo".to_owned(),
                files: vec![
                    (
                        "src/main/java/dev/blackhole/orbit/Main.java".to_owned(),
                        self.editor.sample_document_bytes("Main.java"),
                    ),
                    (
                        "src/main/java/dev/blackhole/orbit/Greeter.java".to_owned(),
                        self.editor.sample_document_bytes("Greeter.java"),
                    ),
                    (
                        "pom.xml".to_owned(),
                        self.editor.sample_document_bytes("pom.xml"),
                    ),
                ],
            }
        };

        let downloads = match explorer_ops::downloads_dir() {
            Ok(dir) => dir,
            Err(error) => {
                self.failure(error);
                return;
            }
        };
        match explorer_ops::export_to_archive(&source, format, &downloads) {
            Ok(archive_path) => {
                let archive_name = archive_path
                    .file_name()
                    .unwrap_or(archive_path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                self.explorer.export_toast = Some(ExportToast {
                    title: "Exportação concluída".to_owned(),
                    detail: format!("{archive_name} ({}) salvo em Downloads", format.label()),
                    expires_at: Instant::now() + Duration::from_secs(5),
                });
                self.ui.notification = Some((
                    format!("Exportação concluída: {archive_name} em Downloads"),
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn remove_from_workspace(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            return;
        };
        if let Some(path) = &item.disk_path {
            if matches!(
                item.kind,
                ExplorerNodeKind::Project | ExplorerNodeKind::MissingProject
            ) {
                let removed = if let Some(manifest) = self.workspace.active.as_mut() {
                    let removed = workspace::remove_project(manifest, path);
                    if removed {
                        self.persist_active_workspace();
                        self.remount_active_workspace();
                    }
                    removed
                } else {
                    let before = self.explorer.projects.len();
                    self.explorer
                        .projects
                        .retain(|p| !same_file_path(&p.path, path));
                    self.explorer.projects.len() < before
                };
                if removed {
                    if self
                        .explorer
                        .selected
                        .as_ref()
                        .and_then(|s| s.disk_path.as_ref())
                        .is_some_and(|p| explorer_ops::is_same_or_descendant(path, p))
                    {
                        self.explorer.selected = None;
                    }
                    self.ui.notification = Some((
                        format!(
                            "Projeto '{}' removido do workspace (arquivos mantidos no disco)",
                            item.name
                        ),
                        false,
                    ));
                }
                return;
            }
            if item.kind == ExplorerNodeKind::File {
                if let Some(doc_id) = self
                    .editor
                    .documents
                    .iter()
                    .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, path)))
                    .map(|d| d.id)
                {
                    self.request_tab_close(doc_id);
                    self.ui.notification = Some((
                        format!(
                            "'{}' removido das abas abertas (mantido no disco)",
                            item.name
                        ),
                        false,
                    ));
                } else {
                    self.ui.notification = Some((
                        "Este arquivo não está aberto em abas; use 'Apagar do disco' para removê-lo permanentemente".into(),
                        false,
                    ));
                }
                return;
            }
            self.ui.notification = Some((
                "Para remover do workspace sem apagar do disco, selecione o projeto raiz".into(),
                false,
            ));
        } else if item.kind == ExplorerNodeKind::Project || item.key == "sample://orbit-demo" {
            self.remove_sample_demo_from_workspace();
        } else if let Some(sample_name) = item.sample_file {
            if let Some(doc_id) = self
                .editor
                .documents
                .iter()
                .find(|d| d.path.is_none() && d.name == sample_name)
                .map(|d| d.id)
            {
                self.request_tab_close(doc_id);
            }
        } else {
            self.ui.notification = Some((
                "Para remover o exemplo 'orbit-demo', selecione o projeto raiz no explorador"
                    .into(),
                false,
            ));
        }
    }

    pub(in crate::app) fn request_delete_from_disk(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            return;
        };
        if item.kind == ExplorerNodeKind::MissingProject {
            self.ui.notification = Some((
                "Projeto ausente não pode ser apagado do disco; use 'Remover projeto do workspace'"
                    .into(),
                false,
            ));
            return;
        }
        let Some(path) = item.disk_path else {
            if item.kind == ExplorerNodeKind::Project || item.key == "sample://orbit-demo" {
                self.remove_sample_demo_from_workspace();
            } else {
                self.ui.notification = Some((
                    "Exemplo em memória: não existe arquivo em disco para apagar".into(),
                    false,
                ));
            }
            return;
        };
        self.explorer.pending_delete = Some(PendingDelete {
            name: item.name,
            kind: item.kind,
            path,
        });
    }

    pub(in crate::app) fn confirm_delete_from_disk(&mut self) {
        let Some(pending) = self.explorer.pending_delete.take() else {
            return;
        };
        match explorer_ops::delete_path_permanently(&pending.path) {
            Ok(()) => {
                // Fecha abas cujos arquivos estavam no caminho apagado
                let to_close: Vec<u64> = self
                    .editor
                    .documents
                    .iter()
                    .filter(|d| {
                        d.path
                            .as_ref()
                            .is_some_and(|p| explorer_ops::is_same_or_descendant(&pending.path, p))
                    })
                    .map(|d| d.id)
                    .collect();
                for id in to_close {
                    self.editor.close_tab(id);
                }

                // Remove do workspace se era projeto raiz; senão recarrega árvores
                if let Some(manifest) = self.workspace.active.as_mut() {
                    let affected_paths: Vec<PathBuf> = manifest
                        .projects
                        .iter()
                        .filter(|p| explorer_ops::is_same_or_descendant(&pending.path, &p.path))
                        .map(|p| p.path.clone())
                        .collect();
                    for affected in affected_paths {
                        workspace::remove_project(manifest, &affected);
                    }
                    self.persist_active_workspace();
                    self.remount_active_workspace();
                } else {
                    let before = self.explorer.projects.len();
                    self.explorer
                        .projects
                        .retain(|p| !explorer_ops::is_same_or_descendant(&pending.path, &p.path));
                    if self.explorer.projects.len() == before {
                        self.refresh_projects();
                    }
                }

                // Limpa clipboard/seleção se apontavam para o caminho apagado
                if self
                    .explorer
                    .clipboard
                    .as_ref()
                    .is_some_and(|c| explorer_ops::is_same_or_descendant(&pending.path, &c.path))
                {
                    self.explorer.clipboard = None;
                }
                if self
                    .explorer
                    .selected
                    .as_ref()
                    .and_then(|s| s.disk_path.as_ref())
                    .is_some_and(|p| explorer_ops::is_same_or_descendant(&pending.path, p))
                {
                    self.explorer.selected = None;
                }

                self.ui.notification = Some((format!("Apagado do disco: {}", pending.name), false));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn trigger_new_item_mock(
        &mut self,
        kind: NewItemMockKind,
        target: Option<ExplorerSelection>,
    ) {
        let base = match kind {
            NewItemMockKind::JavaProject => "Novo Projeto Java",
            NewItemMockKind::MavenProject => "Novo Projeto Maven",
            NewItemMockKind::EmptyProject => "Novo Projeto (pasta vazia)",
            NewItemMockKind::Package => "Novo Pacote Java",
            NewItemMockKind::Class => "Nova Classe Java",
            NewItemMockKind::Interface => "Nova Interface Java",
            NewItemMockKind::Record => "Novo Record Java",
            NewItemMockKind::Enum => "Novo Enum Java",
            NewItemMockKind::FileWithExtension => "Novo Arquivo (solicitará extensão)",
        };
        let msg = match target {
            Some(sel) => format!(
                "[Mock] {base} em '{}' — em breve na criação de projetos",
                sel.name
            ),
            None => format!("[Mock] {base} — em breve na criação de projetos"),
        };
        self.ui.notification = Some((msg, false));
    }
}
