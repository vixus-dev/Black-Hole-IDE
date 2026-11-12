# Decisões e pendências

## 1. Direções já estabelecidas

Estas são direções expressas durante a concepção do projeto:

- O produto será uma IDE/plataforma própria, não apenas um tema ou fork do Zed.
- A interface/HUD deverá ser altamente customizável.
- O projeto será desenvolvido para uso pessoal prolongado.
- A primeira entrega será focada em Java.
- A aplicação inicial será desktop, com interface nativa e Core em Rust; interface web fica para o futuro.
- O primeiro recorte Java inclui abertura de projetos Maven existentes e criação de novos projetos Maven. Java sem ferramenta de build e Gradle ficam para depois.
- O motor de linguagem Java escolhido como primeira opção é o Eclipse JDT Language Server.
- A plataforma deverá ter um Core separado da interface e dos módulos.
- O Universal Task Runner faz parte da visão desde o início: o botão Play deve disparar uma configuração/comando, e o usuário poderá configurar várias ações, executar individualmente ou iniciar stacks com múltiplas tarefas.
- O horizonte futuro inclui banco de dados, browser/preview web, API Client, Git, Docker, Project Intelligence, IA/agentes, segurança, sincronização e colaboração.
- A documentação será usada como contexto em um ambiente Obsidian com apoio de IA para aprofundar decisões e planejar o MVP.

## 2. Hipóteses técnicas atuais — precisam de validação

- Toolkit Rust e componente de edição nativo a selecionar.
- Contrato de comandos/eventos entre interface nativa e Core; mecanismo a definir.
- LSP para integração Java.
- Modular monolith para o Core inicial.
- Providers para linguagens, runtimes e integrações.

## 3. Decisões ainda abertas

### Plataforma e interface
- Sistema operacional alvo inicial.
- Toolkit de interface nativa Rust e componente de edição.
- Estratégia de layout/docking.
- Persistência de layouts e configurações.

### Java
- Versões de JDK suportadas.
- Como distribuir/descobrir o JDT LS.
- Limites do suporte Maven inicial, incluindo multimódulo e estrutura de novos projetos.
- Estratégia de build e execução.
- Como descobrir classe principal e classpath.
- Qual suporte de debug será necessário e quando.

### Core e extensões
- Contrato de providers.
- API de plugins e versionamento.
- Event bus: modelo, entrega e persistência.
- Formato de configuração de workspace.
- Limites entre plugin em processo e plugin isolado.

### Task Runner
- Formato das tarefas e run configurations.
- Configurações armazenadas no projeto ou globalmente.
- Como botões de tarefas são registrados na HUD.
- Modelo de dependências, grupos e execução paralela.
- Terminal interativo versus processo capturado.
- Política de confirmação de comandos.

### Distribuição e manutenção
- Atualização da aplicação.
- Distribuição do JDT LS e compatibilidade de licenças.
- Sistema de logs e diagnóstico.
- Estratégia de testes e releases.

## 4. Perguntas para a etapa de preparação

1. Qual sistema operacional será o primeiro alvo?
2. Qual projeto Maven real será a referência e qual estrutura deve ser criada para novos projetos?
3. Quais recursos de edição e customização são indispensáveis para escolher o toolkit/editor nativo Rust?
4. Qual é a experiência de layout desejada: painéis dockáveis, layouts salvos, múltiplas janelas?
5. O MVP precisa de debugger ou basta editar, compilar e executar?
6. O usuário quer que o JDT LS seja baixado/gerenciado pela IDE ou configurado externamente?
7. Como as configurações de execução devem ser compartilhadas/versionadas no repositório?
8. Qual hardware e tamanho de projeto serão usados como referência para testes de performance?

## 5. Registro de decisões futuras

Para cada decisão arquitetural importante, registrar:
- Contexto e problema.
- Opções consideradas.
- Decisão.
- Justificativa.
- Consequências positivas e negativas.
- Data e estado (proposta, aceita, substituída).

Esse formato pode evoluir para Architecture Decision Records (ADRs).

## 6. Registro de 2026-11-11 — planejamento do épico inicial

**Origem:** respostas explícitas do usuário na conversa de planejamento conduzida por Nexus. **Estado:** direções aceitas; implementação não iniciada.

- A interface inicial será nativa em Rust, junto ao Core Rust. Isso substitui a hipótese inicial Tauri + React/TypeScript; nenhuma biblioteca nativa foi escolhida.
- A interface web é uma possibilidade futura. A arquitetura deve preservar a separação interface/Core, sem antecipar infraestrutura web.
- Abrir projetos Maven existentes e criar novos são os dois fluxos iniciais confirmados. Java sem ferramenta de build e Gradle ficam para depois.
- Para novos projetos, o usuário confirmou uma aplicação Java com `main` e estrutura Maven padrão; não um criador Spring Boot. Os campos e o método de geração ainda serão detalhados.
- O usuário reafirmou Eclipse como motor Java. O JDT LS permanece a base de linguagem/modelo de projeto; a JVM da aplicação tem ciclo de vida separado. A integração exata de build/run com serviços/extensões Eclipse e Maven continua aberta.
- O planejamento está no [epico-0001](11-epico-0001-base-ide-java.md), em elaboração e sem publicação externa. Seus critérios e recortes adicionais são propostas, não aceite concluído.

As anotações de `10-REQUISITOS.md` foram preservadas. A expressão ali usada, “JDT Language Server para execução de java”, deverá ser aprofundada pela definição da ponte de build/run; a conexão LSP sozinha não especifica esse fluxo.
