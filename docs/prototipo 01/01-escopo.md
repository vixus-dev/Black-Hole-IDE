# Escopo do Protótipo 01

> Atualização de 2026-11-18 (2ª fatia): a compilação e execução Java direta via JDK 21 (`javac`/`java`), a geração de artefatos `.class` ocultos em `.black-hole/build/snapshots/` e o **Terminal Nativo** multi-instância da IDE foram implementados e validados conforme [registro da 2ª fatia](implementacao/09-entrega-execucao-java.md). A integração futura do terminal com **PowerShell (ConPTY)** foi adicionada ao roadmap em [06-modulos-futuros.md](../ideias%20IDE/06-modulos-futuros.md#11-terminal-integrado-e-powershell). O texto abaixo preserva o escopo de referência do protótipo.

## Resultado desejado

Abrir um workspace com projetos Maven independentes, editar Java, criar uma aplicação com `main`, executar aplicações e interagir com seus consoles sem perder o contexto de cada execução. O ciclo editar/executar deve buscar a agilidade do Eclipse, com compilação incremental automática e serviço persistente; a técnica e o desempenho ainda precisam ser demonstrados.

## Confirmado para o recorte inicial

| Capacidade | Recorte |
| --- | --- |
| Aplicação | Desktop, interface e Core nativos em Rust; Windows primeiro |
| Java | Eclipse/JDT LS como base de linguagem/projetos; ponte de execução a definir |
| Workspace | Arquivo lógico que guarda caminhos de vários projetos em pastas distintas |
| Projetos | Maven independentes, cada um com seu `pom.xml`; abertura de existentes e criação de novos |
| Novo projeto | Aplicação Java com `main` e estrutura Maven padrão |
| Editor | Árvore lateral, edição, salvamento e indicação de erros |
| Salvamento | Salvamento automático antes do Run configurável, desativado por padrão; quando ligado, salva arquivos modificados do projeto executado. Quando desligado com alterações não salvas, oferece salvar e executar, última compilação válida disponível ou cancelar |
| Execução | Várias JVMs coexistentes, inclusive instâncias do mesmo projeto com versões diferentes |
| Lançamento | Uma inicialização por vez; aplicações já iniciadas continuam executando |
| Console | Abas por execução, stdout/stderr e entrada de linhas enviadas por Enter |
| JDK | Java 21 como padrão dos projetos; outros JDKs instalados configuráveis por caminho |

Sugestões/autocomplete ao digitar ponto são **opcionais, condicionadas ao esforço**. Não constituem condição obrigatória para concluir este protótipo. Navegação avançada e demais capacidades do acervo inicial não são incorporadas automaticamente ao recorte.

## Fora deste recorte

Interface web, suporte validado a Linux, Java sem ferramenta de build, Gradle, Maven multimódulo, criador Spring Boot, IA, banco de dados, Docker, colaboração e marketplace. Linux é uma possibilidade posterior; uso de containers não comprova funcionamento ou compatibilidade da interface gráfica nesse sistema.

Debugger não está confirmado para este protótipo. Console por linhas não implica terminal completo, emulação de shell ou suporte geral a interfaces de terminal.

## Protótipo e MVP

O protótipo deverá provar os contratos e os cenários principais em ambiente de referência. A configuração manual de dependências é uma possibilidade ainda a decidir. O MVP exigirá repetibilidade e tratamento das falhas escolhidas para uso pessoal. Uma demonstração técnica não constitui, sozinha, aceite de uso diário.

Não há metas numéricas de inicialização, memória ou latência aprovadas. Elas dependerão do hardware, do projeto de referência e das medições. A abertura da janela, a preparação Java e a execução da aplicação são momentos distintos.
