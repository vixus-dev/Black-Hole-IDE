use super::*;

#[test]
fn package_classification_and_explorer_tree_model() {
    let sample = build_sample_tree();
    assert_eq!(sample.kind, ExplorerNodeKind::Project);
    assert_eq!(sample.children[0].kind, ExplorerNodeKind::Folder);
    assert_eq!(
        sample.children[0].children[0].kind,
        ExplorerNodeKind::Package
    );
    assert_eq!(
        sample.children[0].children[0].children[0].kind,
        ExplorerNodeKind::File
    );
    assert!(sample.children[0].children[0].children[0].is_java_file);
    assert_eq!(sample.children[1].kind, ExplorerNodeKind::File);
    assert!(!sample.children[1].is_java_file);

    let expanded_defaults = default_expanded_nodes();
    assert!(
        expanded_defaults.is_empty(),
        "projetos devem iniciar fechados por padrão"
    );

    let proj_dir = temp_project_dir("explorer-tree");
    fs::write(proj_dir.join("pom.xml"), "<project/>").unwrap();
    fs::create_dir_all(proj_dir.join("src/main/java/local/blackhole")).unwrap();
    fs::create_dir_all(proj_dir.join("src/main/resources")).unwrap();
    fs::create_dir_all(proj_dir.join("src/test/java/local/blackhole")).unwrap();
    fs::create_dir_all(proj_dir.join("custompkg")).unwrap();
    fs::create_dir_all(proj_dir.join("docs")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/local/blackhole/Eco.java"),
        "package local.blackhole; public class Eco {}",
    )
    .unwrap();
    fs::write(proj_dir.join("src/main/resources/app.txt"), "cfg").unwrap();
    fs::write(
        proj_dir.join("src/test/java/local/blackhole/EcoTest.java"),
        "package local.blackhole; public class EcoTest {}",
    )
    .unwrap();
    fs::write(proj_dir.join("custompkg/Helper.java"), "class Helper {}").unwrap();
    fs::write(proj_dir.join("docs/notes.md"), "# Notes").unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    let disk_tree = build_disk_tree(&root_node, 0, false);
    assert_eq!(disk_tree.kind, ExplorerNodeKind::Project);

    fn find_child<'a>(parent: &'a ExplorerNode, name: &str) -> &'a ExplorerNode {
        parent
            .children
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    let docs_node = find_child(&disk_tree, "docs");
    assert_eq!(docs_node.kind, ExplorerNodeKind::Folder);

    let custom_pkg = find_child(&disk_tree, "custompkg");
    assert_eq!(custom_pkg.kind, ExplorerNodeKind::Package);

    let src_node = find_child(&disk_tree, "src");
    assert_eq!(src_node.kind, ExplorerNodeKind::Folder);
    let main_node = find_child(src_node, "main");
    assert_eq!(main_node.kind, ExplorerNodeKind::Folder);
    let resources_node = find_child(main_node, "resources");
    assert_eq!(resources_node.kind, ExplorerNodeKind::Folder);
    let java_node = find_child(main_node, "java");
    assert_eq!(java_node.kind, ExplorerNodeKind::Folder);
    let compacted_pkg = find_child(java_node, "local.blackhole");
    assert_eq!(compacted_pkg.kind, ExplorerNodeKind::Package);
    assert!(
        compacted_pkg
            .disk_path
            .as_ref()
            .is_some_and(|p| same_file_path(p, &proj_dir.join("src/main/java/local/blackhole")))
    );
    let eco_file = find_child(compacted_pkg, "Eco.java");
    assert_eq!(eco_file.kind, ExplorerNodeKind::File);
    assert!(eco_file.is_java_file);

    let test_node = find_child(src_node, "test");
    let test_java = find_child(test_node, "java");
    let test_compacted = find_child(test_java, "local.blackhole");
    assert_eq!(test_java.kind, ExplorerNodeKind::Folder);
    assert_eq!(test_compacted.kind, ExplorerNodeKind::Package);

    // Garante que ao adicionar/carregar projeto ele permaneça fechado por padrão
    let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
    let mut app = BlackHoleApp::new_with_runtime(runtime);
    app.add_project_path(&proj_dir);
    assert!(
        !app.explorer.expanded_nodes.contains(&disk_tree.key),
        "projeto recém-adicionado deve iniciar fechado por padrão"
    );
    assert!(
        app.explorer.expanded_nodes.is_empty(),
        "nenhum projeto deve ser expandido automaticamente por padrão"
    );
}

#[test]
fn empty_middle_packages_compact_and_respect_branches_and_files() {
    let proj_dir = temp_project_dir("compact-packages");
    fs::write(proj_dir.join("pom.xml"), "<project/>").unwrap();
    // Cadeia simples: sptech -> school (vazio no meio) => sptech.school
    fs::create_dir_all(proj_dir.join("src/main/java/sptech/school")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/sptech/school/App.java"),
        "package sptech.school; public class App {}",
    )
    .unwrap();
    // Cadeia longa com ramificação no fim: br -> com -> demo -> (api, core -> impl)
    fs::create_dir_all(proj_dir.join("src/main/java/br/com/demo/api")).unwrap();
    fs::create_dir_all(proj_dir.join("src/main/java/br/com/demo/core/impl")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/br/com/demo/api/Api.java"),
        "package br.com.demo.api; public class Api {}",
    )
    .unwrap();
    fs::write(
        proj_dir.join("src/main/java/br/com/demo/core/impl/CoreImpl.java"),
        "package br.com.demo.core.impl; public class CoreImpl {}",
    )
    .unwrap();
    // Pacote pai NÃO vazio (tem arquivo próprio + subpacote) => não deve compactar
    fs::create_dir_all(proj_dir.join("src/main/java/mixed/sub")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/mixed/Root.java"),
        "package mixed; public class Root {}",
    )
    .unwrap();
    fs::write(
        proj_dir.join("src/main/java/mixed/sub/Leaf.java"),
        "package mixed.sub; public class Leaf {}",
    )
    .unwrap();
    // Pacotes vazios sem arquivos => ainda compactam entre si
    fs::create_dir_all(proj_dir.join("src/main/java/vazio/interno")).unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    let disk_tree = build_disk_tree(&root_node, 0, false);

    fn find_child<'a>(parent: &'a ExplorerNode, name: &str) -> &'a ExplorerNode {
        parent
            .children
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| {
                let names: Vec<&str> = parent.children.iter().map(|c| c.name.as_str()).collect();
                panic!("missing child '{name}' in {names:?}")
            })
    }

    let java_node = find_child(find_child(find_child(&disk_tree, "src"), "main"), "java");

    let sptech_school = find_child(java_node, "sptech.school");
    assert_eq!(sptech_school.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(sptech_school, "App.java").kind,
        ExplorerNodeKind::File
    );

    let br_com_demo = find_child(java_node, "br.com.demo");
    assert_eq!(br_com_demo.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(br_com_demo, "api").kind,
        ExplorerNodeKind::Package
    );
    let core_impl = find_child(br_com_demo, "core.impl");
    assert_eq!(core_impl.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(core_impl, "CoreImpl.java").kind,
        ExplorerNodeKind::File
    );

    let mixed = find_child(java_node, "mixed");
    assert_eq!(mixed.kind, ExplorerNodeKind::Package);
    assert_eq!(find_child(mixed, "Root.java").kind, ExplorerNodeKind::File);
    assert_eq!(find_child(mixed, "sub").kind, ExplorerNodeKind::Package);

    let vazio_interno = find_child(java_node, "vazio.interno");
    assert_eq!(vazio_interno.kind, ExplorerNodeKind::Package);
    assert!(vazio_interno.children.is_empty());

    // Projeto Java simples sem Maven (src/sptech/school/Main.java)
    let plain_proj = temp_project_dir("compact-packages-plain");
    fs::create_dir_all(plain_proj.join("src/sptech/school")).unwrap();
    fs::write(
        plain_proj.join("src/sptech/school/Main.java"),
        "package sptech.school; public class Main {}",
    )
    .unwrap();
    let plain_root = read_project_tree(&plain_proj).unwrap();
    let plain_tree = build_disk_tree(&plain_root, 0, false);
    let plain_src = find_child(&plain_tree, "src");
    assert_eq!(plain_src.kind, ExplorerNodeKind::Folder);
    let plain_pkg = find_child(plain_src, "sptech.school");
    assert_eq!(plain_pkg.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(plain_pkg, "Main.java").kind,
        ExplorerNodeKind::File
    );
}

#[test]
fn async_tree_scan_large_gradle_intellij_workspace_does_not_block_ui_and_hides_build_dirs() {
    let store = temp_workspace_store("issue05-large-gradle-store");
    let proj_dir = temp_project_dir("issue05-large-gradle-proj");

    // Cria pastas Gradle/IntelliJ/build/out/dist pesadas (2.500 arquivos) + fontes reais sob src/
    for (dir, count) in [
        (".gradle/caches/modules-2", 600),
        (".idea/libraries", 400),
        ("build/classes/java/main", 600),
        ("out/production/app", 500),
        ("dist/assets", 400),
    ] {
        let full = proj_dir.join(dir);
        fs::create_dir_all(&full).unwrap();
        for idx in 0..count {
            fs::write(full.join(format!("gen_{idx:04}.txt")), "x").unwrap();
        }
    }
    fs::create_dir_all(proj_dir.join("src/main/java/com/acme/build")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/com/acme/build/Builder.java"),
        "package com.acme.build; public class Builder {}\n",
    )
    .unwrap();
    fs::write(proj_dir.join("build.gradle"), "plugins { id 'java' }\n").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.add_project_path(&proj_dir);
    app.wait_for_tree_scan();
    assert_eq!(app.explorer.projects.len(), 1);

    // Refresh assíncrono retorna imediatamente na UI thread (não bloqueante) e conclui no worker.
    let start = Instant::now();
    app.refresh_workspace_and_prune_missing();
    let dispatch_elapsed = start.elapsed();
    assert!(
        app.explorer.tree_scan_in_progress,
        "refresh deve agendar leitura em background em vez de bloquear a UI"
    );
    assert!(
        dispatch_elapsed < Duration::from_millis(50),
        "disparo do refresh na UI deve ser instantâneo, levou {dispatch_elapsed:?}"
    );
    app.wait_for_tree_scan();

    let root = &app.explorer.projects[0];
    let root_names: Vec<&str> = root.children.iter().map(|c| c.name.as_str()).collect();
    for hidden in [".gradle", ".idea", "build", "out", "dist"] {
        assert!(
            !root_names.contains(&hidden),
            "pasta '{hidden}' deve ficar oculta por padrão: {root_names:?}"
        );
    }
    assert!(root_names.contains(&"src"));
    assert!(root_names.contains(&"build.gradle"));

    // Desligar hide_build_and_ide_dirs nas Configurações passa a exibir as pastas de build/IDE.
    app.open_settings();
    app.ui
        .settings_draft
        .as_mut()
        .unwrap()
        .preferences
        .hide_build_and_ide_dirs = false;
    let draft = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft, false);
    app.wait_for_tree_scan();

    let visible_names: Vec<&str> = app.explorer.projects[0]
        .children
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    for shown in [".gradle", ".idea", "build", "out", "dist"] {
        assert!(
            visible_names.contains(&shown),
            "pasta '{shown}' deve aparecer quando hide_build_and_ide_dirs=false: {visible_names:?}"
        );
    }
}

#[test]
fn expand_ancestors_for_file_skips_unrelated_subtrees_by_prefix() {
    use super::super::explorer::tree::expand_ancestors_for_file_counted;
    use crate::documents::FileNode;

    fn make_large_project(
        root_name: &str,
        folder_count: usize,
        files_per_folder: usize,
    ) -> FileNode {
        let root_path = PathBuf::from(format!(r"C:\workspace\{root_name}"));
        let mut children = Vec::with_capacity(folder_count);
        for f_idx in 0..folder_count {
            let dir_path = root_path.join(format!("mod_{f_idx:03}"));
            let mut dir_children = Vec::with_capacity(files_per_folder);
            for file_idx in 0..files_per_folder {
                let file_path = dir_path.join(format!("Class_{file_idx:03}.java"));
                dir_children.push(FileNode {
                    name: format!("Class_{file_idx:03}.java"),
                    path: file_path,
                    is_dir: false,
                    children: Vec::new(),
                    truncated: false,
                });
            }
            children.push(FileNode {
                name: format!("mod_{f_idx:03}"),
                path: dir_path,
                is_dir: true,
                children: dir_children,
                truncated: false,
            });
        }
        FileNode {
            name: root_name.to_owned(),
            path: root_path,
            is_dir: true,
            children,
            truncated: false,
        }
    }

    // 3 projetos * 20 pastas * 30 arquivos = 1.863 nós no total.
    let proj_a = make_large_project("alpha", 20, 30);
    let proj_b = make_large_project("beta", 20, 30);
    let proj_c = make_large_project("gamma", 20, 30);
    let projects = vec![proj_a, proj_b, proj_c];

    let target = PathBuf::from(r"C:\workspace\gamma\mod_017\Class_025.java");
    let mut expanded = std::collections::HashSet::new();
    let (found, visited) = expand_ancestors_for_file_counted(&projects, &target, &mut expanded);

    assert!(found, "arquivo alvo deve ser encontrado na árvore");
    assert!(expanded.contains(&disk_node_key(std::path::Path::new(r"C:\workspace\gamma"))));
    assert!(expanded.contains(&disk_node_key(std::path::Path::new(
        r"C:\workspace\gamma\mod_017"
    ))));
    assert_eq!(expanded.len(), 2);
    // Sem pruning seriam visitados >1.700 nós; com checagem por prefixo visitamos apenas:
    // 2 raízes ignoradas (alpha, beta) + raiz gamma + 18 pastas irmãs até mod_017 + 26 arquivos até Class_025 = 47 nós.
    assert!(
        visited < 80,
        "expand_ancestors_for_file não deve descer em subárvores fora do prefixo (visited={visited})"
    );
}
