# Base nativa da primeira fatia — proposta

Registro de Vorcaro (`/root/base_nativa`, perfil `vorcaro-main`), em 2026-11-14, sob coordenação de Nexus. Pertence a `epico-001`, marco M1. Não substitui o escopo canônico nem aprova toolkit, formato de workspace ou integração Java. No momento deste registro, a resposta do usuário à proposta egui/eframe estava pendente.

## Recomendação proporcional

Uma aplicação Rust nativa, em um único crate inicialmente, com módulos por responsabilidade. Sem servidor HTTP, webview ou infraestrutura de rede. A primeira fatia pode provar árvore, abas, edição e salvamento explícito de arquivos locais. Persistência de workspace, criação Maven, JDT LS, build e processos permanecem fora desta primeira integração até seus contratos estarem definidos.

| Fronteira | Estado e responsabilidade propostos |
| --- | --- |
| `app` / `ui` | Seleção, comandos, painéis, renderização, foco e mensagens; estado efêmero da apresentação |
| `document` | Identidade estável, caminho opcional, texto atual, conteúdo salvo, modificação e posição do cursor; independente de egui |
| `files` | Leitura UTF-8 e salvamento explícito com erro observável; não atribuir sucesso antes do resultado da escrita |
| Java futura | Diagnósticos/versionamento de documentos e processos fora da thread gráfica; manter runtime JDT LS separado do JDK do projeto |

O documento deve conservar seu buffer quando seleção, filtro ou painel mudar. Fechamento com modificações e conflitos externos precisam de política explícita antes de implementação afetada; esta proposta não escolhe descarte automático. Números de linha devem compartilhar scroll e altura de linha com o texto. Para simplificar a primeira demonstração, usar código sem quebra visual automática; suportar quebras exige derivar a margem dos `Galley` reais.

## Dependências e APIs verificadas documentalmente

Proposta: Rust edition 2024, `rust-version = "1.95"`; `eframe = "=0.37.0"` com `default-features = false` e features `glow`, `default_fonts`, `clipboard`, `accesskit`. `Renderer::Glow` reduz o conjunto inicial de dependências gráficas. Isso não comprova o driver OpenGL da máquina; a abertura real é um gate. A distribuição oficial 0.37.0 foi publicada em 2026-10-15 e exige Rust 1.95. [Manifesto eframe](https://docs.rs/crate/eframe/latest/source/Cargo.toml), [NativeOptions](https://docs.rs/eframe/latest/eframe/struct.NativeOptions.html).

| Necessidade | API da série 0.37 / risco de exemplos antigos |
| --- | --- |
| Entrada da aplicação | `eframe::run_native` com `NativeOptions`; implementar `fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame)`; `logic` é opcional. `App::update` de tutoriais antigos não serve. [App](https://docs.rs/eframe/latest/eframe/trait.App.html) |
| Painéis | `egui::Panel::left/top/bottom(...).show(ui, ...)`; dimensionar com `default_size`, `min_size`, `exact_size`; criar `CentralPanel` por último. Não usar os antigos `SidePanel`/`TopBottomPanel`. [Panel](https://docs.rs/egui/latest/egui/containers/panel/struct.Panel.html) |
| Editor | `TextEdit::multiline(...).code_editor()`; `layouter` recebe `(&Ui, &dyn TextBuffer, f32) -> Arc<Galley>`; `.frame(...)` recebe um `Frame`, não o booleano dos exemplos antigos. [TextEdit](https://docs.rs/egui/latest/egui/widgets/text_edit/struct.TextEdit.html) |
| Realce Java/XML | `egui_extras = { version = "=0.37.0", default-features = false, features = ["syntect"] }`; `CodeTheme::dark(font_size)` e realce memoizado. Esta crate usa syntect `default-fancy`, sem o Oniguruma nativo do default padrão de syntect. [Manifesto extras](https://docs.rs/crate/egui_extras/latest/source/Cargo.toml), [CodeTheme](https://docs.rs/egui_extras/latest/egui_extras/syntax_highlighting/struct.CodeTheme.html) |
| Abrir/salvar | `rfd = { version = "=0.18.0", default-features = false }` para Windows; `FileDialog::new().pick_file()` / `.save_file()` retornam `Option<PathBuf>`; cancelar não é erro. A crate exige Rust 1.92. [API](https://docs.rs/rfd/latest/rfd/struct.FileDialog.html), [manifesto](https://docs.rs/crate/rfd/latest/source/Cargo.toml) |
| Captura | `ViewportCommand::Screenshot(ScreenshotCallback::new(...))`; callback recebe `Arc<ColorImage>`, uma vez. O antigo fluxo `UserData`/`Event::Screenshot` não serve para 0.37. Salvar PNG exige codificador, por exemplo `image` com somente feature `png`. [ScreenshotCallback](https://docs.rs/egui/latest/egui/struct.ScreenshotCallback.html), [ViewportCommand](https://docs.rs/egui/latest/egui/viewport/enum.ViewportCommand.html) |

Não habilitar `persistence` de eframe antes de definir o local e o contrato de persistência. Captura do framebuffer comprova renderização do conteúdo; uso de teclado, diálogos, foco, resize e abertura da janela precisam de validação funcional própria. Vidro por camadas desenhadas não deve ser descrito como blur do desktop do Windows sem integração nativa específica.

## Ambiente e bootstrap portátil

Inventário somente leitura nesta sessão: `rustc`, `cargo`, `rustup`, `cl`, `link`, `gcc`, `clang`, `lld` e `rust-lld` não foram encontrados no PATH. Não existem `.cargo`/`.rustup` do usuário, diretórios padrão Visual Studio/MSVC, Windows SDK, LLVM, `C:/BuildTools` ou pacote WinGet correspondente nos locais consultados. Não é uma varredura de todos os discos. `tar.exe` e `curl.exe` existem em `C:/Windows/system32`.

A consulta HTTPS pelo shell no sandbox falhou por DNS. A mesma leitura de `https://static.rust-lang.org/dist/channel-rust-stable.toml` com a permissão de rede apropriada retornou **exit 0**: data `2026-11-12`, Rust `1.100.0 (0ef1bc386 2026-11-09)`. Nenhum binário foi baixado ou instalado por Vorcaro. Avaritia recebeu a execução do bootstrap, com escrita exclusiva em seus scripts e `.tools`.

Proposta de instalação portátil sem instalador: baixar os quatro arquivos oficiais abaixo, verificar SHA-256, inspecionar entradas antes de extrair com `tar.exe`, ler o arquivo `components` de cada pacote e copiar somente seu payload para um prefixo comum `.tools/rust/1.100.0-gnu`. Rejeitar caminhos absolutos, travessia `..` e links que escapem do prefixo. Não executar `install.sh`, rustup, MSI ou modificar PATH/registro persistentes. Usar ambiente do processo (`CARGO_HOME`, `CARGO_TARGET_DIR`, PATH temporário) e invocação explícita da toolchain. O link e a execução de um pequeno programa devem preceder o build da GUI. O pacote GNU inclui suporte mingw; a disponibilidade concreta do linker continua condicionada à inspeção e ao smoke test de Avaritia.

Base de todos os URLs: `https://static.rust-lang.org/dist/2026-11-12/`. Hashes do [manifesto oficial versionado](https://static.rust-lang.org/dist/2026-11-12/channel-rust-stable.toml), consultado nesta sessão:

| Arquivo `.tar.xz` | SHA-256 |
| --- | --- |
| `rustc-1.100.0-x86_64-pc-windows-gnu.tar.xz` | `5eead574f663a8800490d1fd28d2a304117e9268af998f5ff7cc45c4c3cedfcb` |
| `cargo-1.100.0-x86_64-pc-windows-gnu.tar.xz` | `383f167aceeb6726c7cf022e08e0e1aa37cd55620ad50f1f9518d4d067a40c32` |
| `rust-std-1.100.0-x86_64-pc-windows-gnu.tar.xz` | `f96259e34f86f270d75944cfd870b40003c9601678269a2751708e5a0000ab06` |
| `rust-mingw-1.100.0-x86_64-pc-windows-gnu.tar.xz` | `5491d2ad03b0f124307c8b2c4ac840b65e738a348f4381975f0e638b012e4ae9` |

Não escolher rustup apenas porque aceita `--no-modify-path`: essa opção não prova ausência de outras alterações do instalador no Windows. A alternativa MSVC exige linker, bibliotecas e Windows SDK; esses componentes não foram encontrados e sua instalação global não é parte desta proposta. [Pré-requisitos MSVC oficiais](https://rust-lang.github.io/rustup/installation/windows-msvc.html).

## Verificação necessária e riscos

Antes de concluir esta fatia: toolchain/linker executáveis; `cargo check`, testes de documento/I/O relevantes e build; abrir GUI real; editar Unicode incluindo `á😀`; selecionar abas sem perder buffers; salvar em fixture e comprovar conteúdo; cancelar diálogos sem efeitos; exibir falha de escrita sem limpar modificação; verificar foco e atalhos; resize em tamanho mínimo e captura PNG revisada visualmente. Checks ainda não executados por este registro.

A primeira fatia não valida diagnósticos JDT LS, Maven, execuções, isolamento A/B ou consoles reais. A conversão de índices do editor para UTF-16 do LSP deve ser testada quando houver integração. Realce sintático local não é diagnóstico Java. Limitar o carregamento de arquivos grandes e manter I/O demorado fora da thread gráfica são riscos a tratar conforme o fluxo efetivamente implementado.

O formato de workspace segue pendente. Uma proposta futura simples é JSON versionado com lista de referências a projetos e configurações; caminhos relativos versus absolutos, duplicatas e ausência de referências exigem decisão antes da persistência. Nenhum arquivo de workspace é criado nesta etapa.
