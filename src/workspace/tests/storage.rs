use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use super::*;

#[test]
fn default_root_resolution_prefers_localappdata_then_home_then_temp() {
    let with_local = resolve_default_root(
        Some(OsString::from(r"C:\Users\dev\AppData\Local")),
        Some(OsString::from(r"C:\Users\dev")),
        PathBuf::from(r"C:\Temp"),
    );
    assert_eq!(
        with_local,
        PathBuf::from(r"C:\Users\dev\AppData\Local\.blackhole")
    );

    let with_home = resolve_default_root(
        None,
        Some(OsString::from("/home/dev")),
        PathBuf::from("/tmp"),
    );
    assert_eq!(with_home, PathBuf::from("/home/dev/.blackhole"));

    let empty_env = resolve_default_root(
        Some(OsString::new()),
        Some(OsString::new()),
        PathBuf::from("/tmp/fallback"),
    );
    assert_eq!(empty_env, PathBuf::from("/tmp/fallback/.blackhole"));
}

#[test]
fn roundtrip_unicode_settings_open_files_and_multi_directory_projects() {
    let root = temp_fixture("roundtrip-unicode");
    let store = WorkspaceStore::new(root.join("store"));

    let proj_a = root.join("externo-alpha").join("Projeto Órbita");
    let proj_b = root.join("externo-beta").join("Serviço Café");
    let jdk_dir = root.join("jdk-21");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src")).unwrap();
    fs::create_dir_all(&jdk_dir).unwrap();
    let file_a = proj_a.join("src").join("Olá.java");
    let file_b = proj_b.join("src").join("Café.java");
    fs::write(&file_a, "public class Olá {}\n").unwrap();
    fs::write(&file_b, "public class Café {}\n").unwrap();

    let mut manifest = store
        .create_workspace("Estação Órbita — São Paulo\t(v1)")
        .unwrap();
    assert_eq!(manifest.schema_version, SCHEMA_VERSION);
    assert!(add_project(&mut manifest, &proj_a).unwrap());
    assert!(add_project(&mut manifest, &proj_b).unwrap());
    manifest.projects[0].label = Some("Núcleo\nPrincipal\\A".to_owned());
    manifest.projects[0].jdk_home = Some(jdk_dir.clone());

    manifest.settings = WorkspaceSettings {
        auto_save_run: true,
        jdk_home: Some(jdk_dir.clone()),
        font_size: 16.5,
        explorer_open: false,
        console_open: true,
        show_sample_demo: true,
        open_files: vec![file_a.clone(), file_b.clone()],
        active_file: Some(file_b.clone()),
        split_layout: Some("H:250:(C|E*:1:0,1)".to_owned()),
    };

    store.save_workspace(&manifest).unwrap();
    let reloaded = store.load_workspace(&manifest.id).unwrap();
    assert_eq!(reloaded, manifest);

    let renamed = store
        .rename_workspace(&manifest.id, "Estação Final 🚀")
        .unwrap();
    assert_eq!(renamed.id, manifest.id);
    assert_eq!(renamed.name, "Estação Final 🚀");
    assert_eq!(
        store.load_workspace(&manifest.id).unwrap().name,
        "Estação Final 🚀"
    );

    // Verifica escaping determinístico com caracteres especiais e Unicode.
    let sample = "linha 1\nlinha 2\r\tbarra\\fim 😀";
    assert_eq!(unescape_value(&escape_value(sample)).unwrap(), sample);
}

#[test]
fn last_workspace_tracking_recent_ordering_and_safe_deletion() {
    let root = temp_fixture("last-and-recents");
    let store = WorkspaceStore::new(root.join("store"));
    assert!(store.load_last_workspace().unwrap().is_none());
    assert!(store.list_workspaces().is_empty());

    let project_dir = root.join("meu-projeto-real");
    fs::create_dir_all(&project_dir).unwrap();
    let source_file = project_dir.join("Main.java");
    fs::write(&source_file, "public class Main {}").unwrap();

    let mut ws1 = store.create_workspace("Alpha").unwrap();
    add_project(&mut ws1, &project_dir).unwrap();
    store.save_workspace(&ws1).unwrap();

    let ws2 = store.create_workspace("Beta").unwrap();
    let ws3 = store.create_workspace("Gamma").unwrap();

    assert_eq!(store.load_last_workspace().unwrap().unwrap().id, ws3.id);
    let ordered_ids: Vec<String> = store
        .list_workspaces()
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    assert_eq!(
        ordered_ids,
        vec![ws3.id.clone(), ws2.id.clone(), ws1.id.clone()]
    );

    // Seleciona Alpha como último workspace e valida reordenação dos recentes.
    store.set_last_workspace(&ws1.id).unwrap();
    let state = store.load_state().unwrap();
    assert_eq!(state.last_workspace_id.as_deref(), Some(ws1.id.as_str()));
    assert_eq!(
        state.recent_workspace_ids,
        vec![ws1.id.clone(), ws3.id.clone(), ws2.id.clone()]
    );
    let ordered_ids: Vec<String> = store
        .list_workspaces()
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    assert_eq!(
        ordered_ids,
        vec![ws1.id.clone(), ws3.id.clone(), ws2.id.clone()]
    );

    // Excluir workspace remove apenas metadados e NUNCA toca no projeto em disco.
    store.delete_workspace(&ws1.id).unwrap();
    assert!(store.load_workspace(&ws1.id).is_err());
    assert!(project_dir.is_dir());
    assert_eq!(
        fs::read_to_string(&source_file).unwrap(),
        "public class Main {}"
    );

    let after_delete = store.load_last_workspace().unwrap().unwrap();
    assert_eq!(after_delete.id, ws3.id);

    store.delete_workspace(&ws3.id).unwrap();
    store.delete_workspace(&ws2.id).unwrap();
    assert!(store.load_last_workspace().unwrap().is_none());
    assert!(store.list_workspaces().is_empty());
}

#[test]
fn missing_project_mounts_gracefully_and_relocate_remove_preserve_disk() {
    let root = temp_fixture("missing-and-relocate");
    let store = WorkspaceStore::new(root.join("store"));

    let valid_dir = root.join("valid-service");
    let moved_orig = root.join("moved-original");
    let moved_dest = root.join("moved-new-home");
    fs::create_dir_all(valid_dir.join("src")).unwrap();
    fs::write(valid_dir.join("src/Valid.java"), "class Valid {}").unwrap();
    fs::create_dir_all(moved_orig.join("src")).unwrap();
    fs::write(moved_orig.join("src/Moved.java"), "class Moved {}").unwrap();

    let mut manifest = store.create_workspace("Multi Projeto").unwrap();
    assert!(add_project(&mut manifest, &valid_dir).unwrap());
    assert!(add_project(&mut manifest, &moved_orig).unwrap());
    manifest.projects[1].label = Some("Serviço Movido".to_owned());
    store.save_workspace(&manifest).unwrap();

    // Simula pasta movida fora da IDE (CA-EP-01 / CA-EP-10).
    fs::rename(&moved_orig, &moved_dest).unwrap();

    let mounted = mount_workspace(&manifest);
    assert_eq!(mounted.loaded_count(), 1);
    assert_eq!(mounted.missing_count(), 1);
    assert!(matches!(mounted.projects[0], MountedProject::Loaded { .. }));
    assert!(matches!(
        mounted.projects[1],
        MountedProject::Missing { .. }
    ));

    // Realoca o projeto ausente para o novo caminho e remonta com sucesso.
    let stored_missing_path = manifest.projects[1].path.clone();
    relocate_project(&mut manifest, &stored_missing_path, &moved_dest).unwrap();
    assert_eq!(
        manifest.projects[1].label.as_deref(),
        Some("Serviço Movido")
    );
    store.save_workspace(&manifest).unwrap();

    let remounted = mount_workspace(&manifest);
    assert_eq!(remounted.loaded_count(), 2);
    assert_eq!(remounted.missing_count(), 0);

    // Remover projeto do workspace remove apenas a referência, preservando os arquivos em disco.
    assert!(remove_project(&mut manifest, &moved_dest));
    assert_eq!(manifest.projects.len(), 1);
    assert!(moved_dest.join("src/Moved.java").is_file());

    // Realocar apontando para projeto já existente deduplica sem duplicar entrada.
    let extra = root.join("extra-temp");
    fs::create_dir_all(&extra).unwrap();
    assert!(add_project(&mut manifest, &extra).unwrap());
    assert_eq!(manifest.projects.len(), 2);
    relocate_project(&mut manifest, &extra, &valid_dir).unwrap();
    assert_eq!(manifest.projects.len(), 1);
    assert!(same_clean_path(&manifest.projects[0].path, &valid_dir));
}

#[test]
fn deduplication_and_security_validation_for_workspace_ids_and_libs() {
    let root = temp_fixture("dedup-and-security");
    let store = WorkspaceStore::new(root.join("store"));

    // Valida rejeição de path traversal, NUL e nomes reservados do Windows.
    for bad_id in [
        "",
        " ",
        ".",
        "..",
        "../escape",
        "..\\escape",
        "a/b",
        "a\\b",
        "foo..bar",
        "abc\0def",
        "CON",
        "con",
        "NUL",
        "AUX",
        "PRN",
        "COM1",
        "com9",
        "LPT1",
        "lpt9.dat",
        "trailing.",
        ".leading",
        "bad:name",
    ] {
        assert!(
            validate_workspace_id(bad_id).is_err(),
            "esperado erro para workspace id inválido: {bad_id:?}"
        );
        assert!(store.load_workspace(bad_id).is_err());
        assert!(store.delete_workspace(bad_id).is_err());
    }

    // Nomes reservados ao criar workspace geram IDs seguros prefixados e únicos.
    let ws_con1 = store.create_workspace("CON").unwrap();
    let ws_con2 = store.create_workspace("CON").unwrap();
    assert_eq!(ws_con1.id, "ws-con");
    assert_eq!(ws_con2.id, "ws-con-2");
    assert!(validate_workspace_id(&ws_con1.id).is_ok());

    // Deduplicação de projetos via same_file_path (incluindo segmentos `.` e caixa no Windows).
    let proj = root.join("OrbitApp");
    fs::create_dir_all(&proj).unwrap();
    let mut manifest = store.load_workspace(&ws_con1.id).unwrap();
    assert!(add_project(&mut manifest, &proj).unwrap());
    assert!(!add_project(&mut manifest, &proj.join(".")).unwrap());
    #[cfg(windows)]
    {
        let upper = PathBuf::from(proj.to_string_lossy().to_uppercase());
        assert!(!add_project(&mut manifest, &upper).unwrap());
    }
    assert_eq!(manifest.projects.len(), 1);

    // Rejeita adicionar arquivo (não diretório) ou pasta inexistente.
    let regular_file = root.join("not-a-dir.java");
    fs::write(&regular_file, "class X {}").unwrap();
    assert!(add_project(&mut manifest, &regular_file).is_err());
    assert!(add_project(&mut manifest, &root.join("does-not-exist")).is_err());

    // Rejeita path traversal em remove_lib_jar.
    assert!(
        store
            .remove_lib_jar(&ws_con1.id, "../workspace.dat")
            .is_err()
    );
    assert!(store.remove_lib_jar(&ws_con1.id, "sub/lib.jar").is_err());
    assert!(store.remove_lib_jar(&ws_con1.id, "notes.txt").is_err());
}

#[test]
fn workspace_libs_import_list_remove_and_workspace_zip_export() {
    let root = temp_fixture("libs-and-jar");
    let store = WorkspaceStore::new(root.join("store"));

    let proj_a = root.join("app-core");
    let proj_b = root.join("app-cli");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src")).unwrap();
    fs::write(proj_a.join("src/Core.java"), "public class Core {}").unwrap();
    fs::write(proj_b.join("src/Cli.java"), "public class Cli {}").unwrap();

    let mut manifest = store.create_workspace("Workspace Export").unwrap();
    add_project(&mut manifest, &proj_a).unwrap();
    add_project(&mut manifest, &proj_b).unwrap();
    store.save_workspace(&manifest).unwrap();

    // Importação e listagem em libs/.
    let external_libs = root.join("external-libs");
    fs::create_dir_all(&external_libs).unwrap();
    let jar1_src = external_libs.join("helper-lib.jar");
    let jar2_src = external_libs.join("AlphaLib.JAR");
    let not_jar = external_libs.join("readme.txt");
    fs::write(&jar1_src, b"PK\x03\x04helper-v1").unwrap();
    fs::write(&jar2_src, b"PK\x03\x04alpha-v1").unwrap();
    fs::write(&not_jar, b"text").unwrap();

    let imported1 = store.import_lib_jar(&manifest.id, &jar1_src).unwrap();
    let imported2 = store.import_lib_jar(&manifest.id, &jar2_src).unwrap();
    assert!(store.import_lib_jar(&manifest.id, &not_jar).is_err());

    // Cria um diretório falso com extensão .jar dentro de libs/ — deve ser ignorado.
    let fake_jar_dir = store
        .workspace_libs_dir(&manifest.id)
        .unwrap()
        .join("dir.jar");
    fs::create_dir_all(&fake_jar_dir).unwrap();

    let listed = store.list_workspace_lib_jars(&manifest.id);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].file_name().unwrap(), "AlphaLib.JAR");
    assert_eq!(listed[1].file_name().unwrap(), "helper-lib.jar");
    assert!(same_clean_path(&listed[0], &imported2));
    assert!(same_clean_path(&listed[1], &imported1));

    // Remoção limpa de uma biblioteca.
    store
        .remove_lib_jar(&manifest.id, "helper-lib.jar")
        .unwrap();
    let listed_after = store.list_workspace_lib_jars(&manifest.id);
    assert_eq!(listed_after.len(), 1);
    assert_eq!(listed_after[0].file_name().unwrap(), "AlphaLib.JAR");

    // Exportação do ZIP do workspace em workspaces/<id>/exports/<id>.zip.
    let mounted = mount_workspace(&manifest);
    let zip_path = store.export_workspace_zip(&manifest, &mounted).unwrap();
    assert_eq!(
        zip_path,
        store.workspace_artifact_zip_path(&manifest).unwrap()
    );
    assert_eq!(zip_path.file_name().unwrap(), "workspace-export.zip");

    let zip_bytes = fs::read(&zip_path).unwrap();
    assert_eq!(&zip_bytes[0..4], &0x0403_4b50u32.to_le_bytes());
    assert!(
        !zip_bytes
            .windows(b"META-INF/MANIFEST.MF".len())
            .any(|w| w == b"META-INF/MANIFEST.MF")
    );
    assert!(
        zip_bytes
            .windows(b"app-core/src/Core.java".len())
            .any(|w| w == b"app-core/src/Core.java")
    );
    assert!(
        zip_bytes
            .windows(b"app-cli/src/Cli.java".len())
            .any(|w| w == b"app-cli/src/Cli.java")
    );

    // Re-exportação sobrescreve o mesmo artefato de forma atômica, sem arquivos extras.
    fs::write(
        proj_a.join("src/Core.java"),
        "public class Core { int v = 2; }",
    )
    .unwrap();
    let zip_path_2 = store.export_workspace_zip(&manifest, &mounted).unwrap();
    assert_eq!(zip_path_2, zip_path);
    let zip_bytes_2 = fs::read(&zip_path_2).unwrap();
    assert!(
        zip_bytes_2
            .windows(b"int v = 2;".len())
            .any(|w| w == b"int v = 2;")
    );
    let exports_dir_entries: Vec<_> =
        fs::read_dir(store.workspace_exports_dir(&manifest.id).unwrap())
            .unwrap()
            .collect();
    assert_eq!(exports_dir_entries.len(), 1);

    // Exportar com um projeto ausente ainda empacota os carregados.
    fs::remove_dir_all(&proj_b).unwrap();
    let partial_mounted = mount_workspace(&manifest);
    assert_eq!(partial_mounted.loaded_count(), 1);
    assert_eq!(partial_mounted.missing_count(), 1);
    let partial_zip = store
        .export_workspace_zip(&manifest, &partial_mounted)
        .unwrap();
    assert_eq!(partial_zip, zip_path);

    // Se todos os projetos estiverem ausentes, export falha e preserva o ZIP anterior.
    fs::remove_dir_all(&proj_a).unwrap();
    let empty_mounted = mount_workspace(&manifest);
    assert_eq!(empty_mounted.loaded_count(), 0);
    assert!(
        store
            .export_workspace_zip(&manifest, &empty_mounted)
            .is_err()
    );
    assert!(zip_path.is_file());
}

#[test]
fn rejects_corrupt_or_unsupported_schema_versions() {
    let root = temp_fixture("schema-validation");
    let store = WorkspaceStore::new(root.join("store"));
    let ws = store.create_workspace("Schema Test").unwrap();

    let state_path = store.state_file_path();
    fs::write(&state_path, "schema_version=99\n").unwrap();
    assert!(store.load_state().is_err());

    let manifest_path = store.workspace_manifest_path(&ws.id).unwrap();
    fs::write(
        &manifest_path,
        format!("schema_version=99\nid={}\nname=Schema Test\n", ws.id),
    )
    .unwrap();
    assert!(store.load_workspace(&ws.id).is_err());
}

#[cfg(windows)]
#[test]
fn reparse_point_junction_is_rejected_for_projects_and_libs() {
    let root = temp_fixture("junction-guard");
    let store = WorkspaceStore::new(root.join("store"));
    let mut manifest = store.create_workspace("Junction Guard").unwrap();

    let real_dir = root.join("real-target");
    fs::create_dir_all(&real_dir).unwrap();
    fs::write(real_dir.join("secret.jar"), b"PK\x03\x04secret").unwrap();

    let junction_proj = root.join("junction-proj");
    let output = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &junction_proj.to_string_lossy(),
            &real_dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "mklink /J deve funcionar sem elevação"
    );

    assert!(add_project(&mut manifest, &junction_proj).is_err());

    // Testa também uma junção dentro de libs/ terminando com .jar.
    let libs_dir = store.workspace_libs_dir(&manifest.id).unwrap();
    let junction_jar = libs_dir.join("evil.jar");
    let output2 = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &junction_jar.to_string_lossy(),
            &real_dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(output2.status.success());

    assert!(store.list_workspace_lib_jars(&manifest.id).is_empty());
    assert!(store.remove_lib_jar(&manifest.id, "evil.jar").is_err());

    // Limpa as junções com remove_dir (remove apenas a junção, nunca o alvo).
    let _ = fs::remove_dir(&junction_proj);
    let _ = fs::remove_dir(&junction_jar);
    assert!(real_dir.join("secret.jar").is_file());
}
