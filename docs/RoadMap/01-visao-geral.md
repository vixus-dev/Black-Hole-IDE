# Visão geral

## 1. Resumo

O projeto pretende criar uma **plataforma pessoal de desenvolvimento de software**, começando como uma IDE Java com interface própria e evoluindo, ao longo do tempo, para um ambiente extensível que reúna edição, execução, ferramentas de desenvolvimento, infraestrutura, colaboração e recursos de inteligência artificial.

A intenção não é reimplementar todos os compiladores, depuradores ou ferramentas existentes. A plataforma deverá aproveitar motores maduros — inicialmente o ecossistema Eclipse JDT para Java — e construir uma experiência de usuário e uma camada de orquestração próprias.

O produto será desenvolvido para uso pessoal prolongado, com prioridade para manutenção, extensibilidade, controle da experiência e independência de fornecedores.

## 2. Problema que motiva o projeto

As IDEs e editores existentes não atendem integralmente à experiência desejada:

- A interface e a HUD devem ser amplamente personalizáveis.
- A experiência Java deve aproveitar recursos maduros de IDE, e não se limitar a executar comandos no terminal.
- O usuário deseja templates de código, sugestões contextuais, navegação, análise e execução integradas.
- O ambiente deverá evoluir para reunir ferramentas que hoje ficam espalhadas entre IDE, navegador, cliente SQL, Git, Docker e ferramentas de IA.
- O produto deve permitir incorporar novas linguagens e stacks sem reconstruir a plataforma.

## 3. Visão de longo prazo

Uma aplicação desktop modular, local-first e multilíngue, com:

- Interface e layouts personalizáveis.
- Edição inteligente de código.
- Gerenciamento de projetos e workspaces.
- Execução configurável de uma ou várias tarefas.
- Integração com linguagens, runtimes e ferramentas externas.
- Ferramentas para bancos de dados, APIs, Git e containers.
- Inteligência de projeto e análise de qualidade/segurança.
- Agentes de IA com ferramentas, memória e permissões controladas.
- Sincronização entre dispositivos e colaboração em tempo real.

## 4. Objetivo do primeiro produto utilizável

Entregar uma IDE Java própria que:

1. Abra com uma interface moderna e personalizável.
2. Permita abrir e navegar em projetos Java.
3. Use o Eclipse JDT Language Server para recursos inteligentes de linguagem.
4. Reconheça o contexto de projeto e ofereça edição, diagnóstico e navegação.
5. Execute a aplicação por meio de configurações de execução, sem exigir que o usuário digite manualmente comandos no terminal.
6. Preserve uma arquitetura capaz de receber outros runtimes e módulos no futuro.

## 5. Público e contexto de uso

O usuário primário é o próprio criador do produto. Não há, neste estágio, compromisso com distribuição comercial, compatibilidade universal ou suporte a múltiplos usuários.

Essa condição permite priorizar:
- Fluxo de trabalho pessoal.
- Customização profunda.
- Integrações escolhidas conforme necessidade real.
- Evolução incremental.
- Decisões pragmáticas, desde que não criem limitações arquiteturais desnecessárias.

## 6. O que o produto não é (neste momento)

- Não é uma nova implementação de compilador Java.
- Não é um fork obrigatório do Eclipse.
- Não é uma distribuição do VS Code com tema diferente.
- Não é uma plataforma de cloud development desde a primeira versão.
- Não é um agente autônomo com permissão irrestrita para alterar o próprio código.
- Não precisa implementar todas as ferramentas do ecossistema JetBrains no MVP.
