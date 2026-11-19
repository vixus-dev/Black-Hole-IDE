# Black-Hole-IDE

Protótipo de uma IDE desktop nativa em Rust, com interface egui/eframe e direção visual em neumorphism e glassmorphism. Implementa navegação e edição de arquivos locais no Windows, compilação e execução Java direta com JDK 21 (mantendo artefatos `.class` ocultos) e um **Terminal Nativo** multi-instância próprio da IDE.

Estado em 2026-11-18: a interface de edição local (1ª fatia) e o ciclo de compilação/execução Java com Terminal Nativo (2ª fatia) foram validados nos cenários reais de abrir, editar, salvar, compilar código Java em snapshots ocultos, interagir via `stdin`/`stdout`/`stderr` e gerenciar múltiplas instâncias. Build, 19 testes automatizados e checks estáticos (`rustfmt` e `clippy -D warnings`) passaram. A revisão visual foi aprovada em [1440 × 900](docs/prototipo%2001/implementacao/interface-execucao-java-1440x900.png) e no [tamanho mínimo de 960 × 640](docs/prototipo%2001/implementacao/interface-execucao-java-960x640.png).

![Interface nativa executando Java no Terminal Nativo da IDE](docs/prototipo%2001/implementacao/interface-execucao-java-1440x900.png)

O editor inicia com o exemplo `orbit-demo` (`Main.java`, `Greeter.java` e `pom.xml`), que já pode ser editado e executado imediatamente pelo botão **Executar** (`F5`). A integração com o servidor de linguagem Eclipse JDT LS, resolução de dependências externas Maven e o futuro terminal integrado com **PowerShell** permanecem nas próximas etapas do roadmap.

## Executar no Windows

Na raiz do repositório, use PowerShell de 64 bits e `tar.exe` disponível. O bootstrap baixa os componentes oficiais do Rust 1.100.0 para `.tools/`, verifica os SHA-256 fixados e prepara a toolchain GNU local. Para compilar e executar programas Java dentro da IDE, tenha o **JDK 21** instalado (por padrão em `C:\Program Files\Java\jdk-21.0.10`, via `JAVA_HOME`, ou configurável em `Ctrl+,`).

```powershell
.\scripts\bootstrap-rust.ps1
.\scripts\cargo-local.ps1 run --locked
```

O bootstrap e a primeira resolução das dependências precisam de rede. Com os componentes e dependências já disponíveis localmente, acrescente `--offline` aos comandos Cargo. O wrapper usa o ambiente local durante o comando e restaura as variáveis do processo ao terminar. A janela requer um ambiente gráfico compatível com o renderer Glow.

## Usar o editor e executar código Java

Abra um arquivo pelo botão da barra ou por `Ctrl+O`. Adicione uma pasta pelo explorador e selecione seus arquivos na árvore ou na paleta. Pressione **Executar** ou `F5` para compilar os arquivos `.java` do projeto/exemplo ativo com `javac` e iniciar a execução no **Terminal Nativo** inferior.

| Atalho | Ação |
| --- | --- |
| `F5` | Compilar e executar código Java no Terminal Nativo |
| `Ctrl+O` | Abrir arquivo |
| `Ctrl+P` | Buscar arquivo na paleta |
| `Ctrl+S` | Salvar; solicitar destino para um exemplo sem caminho |
| `Ctrl+Shift+S` | Salvar como |
| `Ctrl+W` | Fechar aba |
| `Ctrl+B` | Recolher ou reabrir o explorador |
| `Ctrl+J` | Recolher ou reabrir o painel de terminal/problemas |
| `Ctrl+,` | Abrir configurações (aparência, salvamento pré-Run e caminho do JDK 21) |
| `Esc` | Fechar paleta, modal pré-Run ou configurações |

- **Artefatos `.class` ocultos**: a compilação gera os arquivos `.class` em snapshots isolados dentro de `.black-hole/build/snapshots/` (com atributo `Hidden` no Windows e `.gitignore` automático) ou em cache oculto de sessão para o exemplo inicial. Arquivos `.class` e a pasta `.black-hole` permanecem ocultos no Explorador e na busca rápida `Ctrl+P`.
- **Salvamento antes do Run (`INV-04`)**: por padrão, o salvamento automático antes de executar vem desligado; quando houver alterações não salvas no projeto, a IDE oferece **Salvar e executar**, **Executar última compilação válida** (quando houver um snapshot anterior válido preservado) ou **Cancelar**.
- **Terminal Nativo e Problemas**: cada execução abre uma aba própria no Terminal Nativo com `stdout`/`stderr` em UTF-8 (incluindo prompts sem quebra de linha como `System.out.print` antes de `Scanner.nextLine()`), campo de entrada `stdin` enviado com `Enter`, botão **Parar** isolado por instância e botão **Limpar**. Erros de compilação do `javac` são listados na aba **Problemas**, permitindo clicar para ir ao arquivo e linha. Ao fechar a IDE, todas as execuções Java ativas são encerradas automaticamente sem deixar processos `java.exe` órfãos.

## Verificar

Execute na raiz do repositório:

```powershell
.\scripts\cargo-local.ps1 build --locked
.\scripts\cargo-local.ps1 test --locked '--' --test-threads=1
.\scripts\cargo-local.ps1 fmt --check
.\scripts\cargo-local.ps1 clippy --locked --all-targets '--' -D warnings
```

No PowerShell, mantenha as aspas em `'--'` para encaminhar os argumentos ao Cargo/Clippy. O teste de links simbólicos está ignorado neste executor Windows por falta do privilégio necessário; isso não representa aprovação desse cenário.

## Escopo, evidências e Roadmap

- **1ª fatia (Interface e edição local)**: [plano inicial](docs/prototipo%2001/implementacao/00-plano-inicial.md) e [registro de entrega da 1ª fatia](docs/prototipo%2001/implementacao/04-entrega.md).
- **2ª fatia (Execução Java com `.class` ocultos e Terminal Nativo)**: [especificação de UX do Terminal Nativo](docs/prototipo%2001/implementacao/06-terminal-nativo-ux.md), [matriz e validação funcional](docs/prototipo%2001/implementacao/07-validacao-execucao-java.md), [revisão visual](docs/prototipo%2001/implementacao/08-revisao-visual-terminal.md) e [registro de entrega da 2ª fatia](docs/prototipo%2001/implementacao/09-entrega-execucao-java.md).
- **Roadmap**: o ciclo completo Java Maven com Eclipse JDT LS do [epico-001](docs/prototipo%2001/05-epico-001.md) e o módulo futuro de **Terminal Integrado com PowerShell (ConPTY)** documentado em [06-modulos-futuros.md](docs/ideias%20IDE/06-modulos-futuros.md#11-terminal-integrado-e-powershell) permanecem nas próximas etapas de evolução. O [índice de conhecimento](docs/ai/knowledge/index.md) preserva o histórico completo do projeto.
