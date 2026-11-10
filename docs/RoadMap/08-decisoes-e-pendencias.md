# Decisões e pendências

## 1. Direções já estabelecidas

Estas são direções expressas durante a concepção do projeto:

- O produto será uma IDE/plataforma própria, não apenas um tema ou fork do Zed.
- A interface/HUD deverá ser altamente customizável.
- O projeto será desenvolvido para uso pessoal prolongado.
- A primeira entrega será focada em Java.
- O motor de linguagem Java escolhido como primeira opção é o Eclipse JDT Language Server.
- A plataforma deverá ter um Core separado da interface e dos módulos.
- O Universal Task Runner faz parte da visão desde o início: o botão Play deve disparar uma configuração/comando, e o usuário poderá configurar várias ações, executar individualmente ou iniciar stacks com múltiplas tarefas.
- O horizonte futuro inclui banco de dados, browser/preview web, API Client, Git, Docker, Project Intelligence, IA/agentes, segurança, sincronização e colaboração.
- A documentação será usada como contexto em um ambiente Obsidian com apoio de IA para aprofundar decisões e planejar o MVP.

## 2. Hipóteses técnicas atuais — precisam de validação

- Rust como linguagem do Core.
- Tauri como shell desktop.
- React + TypeScript para HUD.
- Monaco ou CodeMirror como editor.
- IPC para frontend/Core.
- LSP para integração Java.
- Modular monolith para o Core inicial.
- Providers para linguagens, runtimes e integrações.

## 3. Decisões ainda abertas

### Plataforma e interface
- Sistema operacional alvo inicial.
- Monaco versus CodeMirror.
- Tauri versus alternativa nativa.
- Estratégia de layout/docking.
- Persistência de layouts e configurações.

### Java
- Versões de JDK suportadas.
- Como distribuir/descobrir o JDT LS.
- Projetos simples, Maven e Gradle: quais entram no MVP?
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
2. A primeira versão precisa suportar apenas projetos Java convencionais ou também Maven e Gradle?
3. O editor deve priorizar compatibilidade com extensões/recursos Monaco ou liberdade de customização?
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
