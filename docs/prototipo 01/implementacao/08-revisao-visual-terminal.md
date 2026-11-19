# Revisão Visual da 2ª Fatia — Execução Java e Terminal Nativo

Data: 2026-11-18. Responsável: Da vinci, perfil `da-vinci-visual-review`, instância `REV-VISUAL-02`.

Vínculo: `epico-001`, 2ª fatia (Compilação/Execução Java com JDK 21 e Terminal Nativo multi-instância), tarefa `REV-VISUAL-02` solicitada por Nexus. Skill condutora: `visual-identity`; apoio: `delivery-validation`.

## Parecer

A segunda fatia está **aprovada visualmente nas capturas nativas reais de `1440 × 900` e `960 × 640` identificadas neste registro**. A integração do botão primário `Executar`, da telemetria de JDK na barra de status e do painel inferior do Terminal Nativo preserva a direção visual `Obsidian / Glacier` ([01-direcao-visual.md](01-direcao-visual.md)), cumpre a especificação de experiência e layout ([06-terminal-nativo-ux.md](06-terminal-nativo-ux.md)) e mantém a correção de contraste `RV-01` ([05-revisao-visual.md](05-revisao-visual.md)).

Não foram encontrados glifos ausentes (`□`), colisões de controles, truncamentos destrutivos ou estados simulados nas duas resoluções inspecionadas.

## Evidência e Snapshot

Capturas nativas reais geradas pela aplicação (`--run-on-start --stdin-line Vixus --screenshot ...`) e inspecionadas diretamente por esta instância:

| Artefato | Resolução | SHA-256 |
| --- | --- | --- |
| [interface-execucao-java-1440x900.png](interface-execucao-java-1440x900.png) | `1440 × 900` | `e3feba952341cec3544d5fc6c297747da7d29d1ccf6c2a132117b0df803f69d1` |
| [interface-execucao-java-960x640.png](interface-execucao-java-960x640.png) | `960 × 640` | `75c6e313da46a2018508ff6488f70958e1c277f751355504b23b90c60ced8418` |

Fontes de código e especificação confrontadas em modo somente leitura:

- [01-direcao-visual.md](01-direcao-visual.md) — tokens `Obsidian / Glacier`, tipografia, proporções e diretrizes de vidro/relevo.
- [05-revisao-visual.md](05-revisao-visual.md) — baseline visual da 1ª fatia e resolução do achado `RV-01`.
- [06-terminal-nativo-ux.md](06-terminal-nativo-ux.md) — anatomia do Terminal Nativo, estados de instância, canais de saída, barra `stdin`, aba `Problemas` e modal pré-Run (`INV-04`).
- `src/app.rs`, `src/theme.rs`, `src/icons.rs` e `src/documents.rs` — confirmação dos tokens aplicados, ícones vetoriais e ocultação de `.class`/`.black-hole`.

Independência: esta instância atuou exclusivamente em revisão visual somente leitura sobre as capturas reais produzidas pela implementação de Solaris.

## Avaliação por Dimensão

| Dimensão | Resultado observado em `1440 × 900` e `960 × 640` |
| --- | --- |
| **1. Composição e hierarquia (`1440 × 900`)** | O editor central mantém dominância visual com `Main.java` aberto, numeração de linhas alinhada e breadcrumb `orbit-demo / src / dev.blackhole.orbit / Main.java EXEMPLO`. Na toolbar, o botão `Executar` destaca-se como ação primária em `ACCENT` (`#66DDE8`) com ícone vetorial `Icon::Play`, texto escuro `CANVAS` (`#0D1118`) e sombra neumórfica discreta. O painel inferior do Terminal Nativo acomoda as 7 linhas completas da sessão (`[sistema]`, `stdout` e eco de `stdin`) sem necessidade de rolagem vertical nessa resolução. |
| **2. Adaptação no mínimo (`960 × 640`)** | Todas as regiões permanecem íntegras e funcionais: a busca na toolbar reduz sua largura preservando rótulo e atalho (`Ctrl P`); o botão `Executar` e os ícones de ação não sofrem corte; o Explorador exibe a árvore `orbit-demo` e o cartão `"Sua próxima órbita"` sem colidir com o rodapé; o editor mantém 11 linhas visíveis de código; o Terminal Nativo (`210 px` de altura padrão em janelas compactas) preserva cabeçalho de abas, faixa de metadados, área de saída rolada ao fim (`stick_to_bottom`) e barra `stdin` completa. |
| **3. Terminal Nativo e metadados** | A barra superior do painel organiza claramente a alternância `Terminal (1)` / `Problemas` à esquerda, a aba de instância `● #1 Main · Concluído (0) ×` ao centro (com borda e sublinhado de `1.5 px` em `ACCENT`) e os botões `■ Parar`, `Limpar` e `×` à direita. A faixa de metadados exibe `orbit-demo · dev.blackhole.orbit.Main · Build #1 · PID ...` à esquerda, com o badge `● Concluído (código 0)` alinhado à direita. |
| **4. Contraste e legibilidade (`RV-01` preservado)** | Paleta fiel a `src/theme.rs`: botão `Executar` ativo (`#0D1118` sobre `#66DDE8`, contraste `11,8:1`); saída `Stdout` em `TEXT` (`#E8F0F5` sobre `#101720`, `15,2:1`); eco de `StdinEcho` `> Vixus` em `ACCENT` (`#66DDE8` sobre `#101720`, `11,1:1`); linhas `[sistema]` em `SECONDARY` (`#A3B4C4` sobre `#101720`, `8,4:1`); badge `● Concluído (código 0)` em `SUCCESS` (`#94D7B0` sobre `#19232E`, `9,5:1`); controles secundários/desabilitados em `SECONDARY` (`#A3B4C4` sobre `#243240`, `5,7:1`, respeitando a vedação de `MUTED` sobre `RAISED`). Os comentários Java nas linhas 5–8 do editor mantêm o token `MUTED` (`#7D90A3` sobre `#101720`, `5,483:1`). |
| **5. Glifos e ícones vetoriais** | Zero ocorrências de glifos ausentes (`□` / tofu) nas duas capturas. Os ícones de ação (`Icon::Play` em `Executar`, `Icon::Stop` em `Parar`, `Icon::Close` nas abas) são desenhados vetorialmente pelo `egui::Painter` (`src/icons.rs`), e os marcadores tipográficos (`●`, `×`, `>`) pertencem ao repertório básico de `Segoe UI` e `Cascadia Code` / `Consolas`. |
| **6. Isolamento visual de artefatos** | Mesmo após a compilação e execução real do `Build #1`, o Explorador exibe exclusivamente os arquivos de trabalho (`Main.java`, `Greeter.java`, `pom.xml`), sem poluir a árvore com `.class` ou com o diretório de cache `.black-hole` (confirmado também no filtro de `src/documents.rs`). |
| **7. Honestidade visual dos estados** | Após o término do processo com código `0`, o botão `■ Parar`, o campo de texto `stdin` e o botão `Enviar` apresentam-se visualmente desabilitados, com a mensagem explícita `"Processo não está em execução — entrada (stdin) desabilitada"`. A barra de status reporta o JDK real detectado (`● JDK 21.0.10`) e o evento real da sessão (`Execução #1 iniciada (PID ...)`). Na aba `Problemas`, o cabeçalho em `src/app.rs` distingue explicitamente `"Diagnósticos da compilação Java (javac)"` e informa que a análise em tempo real (`JDT LS`) está prevista para a próxima fatia, sem fingir language server ativo. |

## Observações Não Bloqueantes (Refinamentos Opcionais)

- **Distinção cromática entre `Em execução` e `Concluído (0)`**: tanto o estado ativo (`Running`) quanto o encerramento com sucesso (`Exited { code: 0 }`) utilizam o marcador `●` em `SUCCESS` (`#94D7B0`), diferenciando-se pelo rótulo textual (`Rodando` / `Em execução` vs. `Concluído (0)` / `Concluído (código 0)`) e pela desabilitação imediata de `Parar` e `stdin`. A leitura nas capturas é clara e honesta; em fatias futuras com múltiplas abas simultâneas, um marcador em `ACCENT` ou `SECONDARY` para processos já encerrados pode acelerar a varredura periférica.
- **Alinhamento da 1ª linha visível ao rolar em `960 × 640`**: na captura menor, a rolagem automática (`stick_to_bottom`) prioriza exibir integralmente as últimas linhas da interação (`Como você se chama?`, `> Vixus`, `Bem-vindo à sua órbita, Vixus!` e `[sistema] Processo finalizado com código 0.`), deixando o topo da linha anterior (`Sua próxima ideia começa em Black Hole.`) parcialmente recortado pela borda superior do `ScrollArea`. Esse é o comportamento natural de áreas de rolagem contínua em `egui` e confirma que as linhas finais e o prompt permanecem sempre visíveis.

## Limites desta Revisão

Esta revisão aprova a aderência visual das capturas nativas reais em `1440 × 900` e `960 × 640` para o fluxo de execução Java e Terminal Nativo. A validação funcional interativa da matriz `INV-04`, múltiplos processos simultâneos, interrupção de processo (`Parar`), diagnóstico de erro do `javac` na aba `Problemas` e testes automatizados pertence ao parecer de QA funcional de Jacquin. Escalas de DPI alternativas continuam fora do escopo testado nesta sessão.
