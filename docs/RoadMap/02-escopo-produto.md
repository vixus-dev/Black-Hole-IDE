# Escopo do produto

Este documento registra o horizonte funcional desejado. A presença de uma capacidade aqui **não significa** que ela fará parte do MVP.

## 1. Ambiente de desenvolvimento

### Editor e experiência visual
- HUD totalmente customizável: painéis, posições, tamanhos, abas, layouts e atalhos.
- Editor com múltiplas abas, divisão de tela, busca e navegação.
- Temas e personalização visual.
- Explorer de arquivos e projetos.
- Terminal integrado.
- Templates de prefixo, postfix, surround e snippets.
- Sugestões contextuais e documentação.
- Configurações por usuário e por workspace.

### Linguagens e runtimes
A primeira linguagem será Java. A visão futura contempla:
- Java.
- JavaScript e TypeScript via Node.js.
- HTML e CSS com preview local.
- Python.
- Outras linguagens conforme necessidade.

Cada linguagem deverá integrar-se por um adaptador ou provedor, em vez de exigir que o Core conheça suas particularidades.

### Browser e desenvolvimento web
- Preview/browser integrado.
- Servidor HTTP local.
- Live reload e, quando suportado, hot reload.
- Várias sessões e previews.
- Visualização responsiva.
- Console e ferramentas de inspeção.
- Integração com Node.js e ferramentas web.

O objetivo é oferecer uma experiência próxima ao Live Server, mas integrada ao workspace e ao sistema de tarefas. Não se pretende criar um motor de navegador próprio.

## 2. Universal Task Runner

O Universal Task Runner será uma capacidade central da plataforma, não apenas um botão fixo de executar.

O usuário poderá configurar ações de execução que chamam comandos específicos, scripts, runtimes ou integrações.

Exemplos:
- Um botão **Run Java** que executa uma configuração Java.
- Um botão **Frontend** que inicia `npm run dev`.
- Um botão **Backend** que inicia a aplicação Java.
- Um botão **Database** que executa uma tarefa de preparação.
- Um botão **Run Stack** que inicia frontend e backend simultaneamente.
- Ações individuais para iniciar, parar ou reiniciar cada processo.

O sistema deverá permitir:
- Definir comandos, argumentos, diretório de trabalho e variáveis de ambiente.
- Associar uma tarefa a um projeto ou workspace.
- Criar botões/ações visíveis para tarefas frequentes.
- Executar tarefas individualmente ou em grupos.
- Definir dependências e ordem de execução quando necessário.
- Executar tarefas paralelas quando forem independentes.
- Acompanhar saída padrão, erros, estado, PID e duração.
- Parar e reiniciar processos.
- Manter processos de longa duração ativos (servidores, watchers, aplicações).
- Definir tarefas de build, test, run, debug, deploy e comandos personalizados.
- Oferecer configurações por projeto, sem obrigar todos os projetos a usar a mesma convenção.

O Task Runner deverá distinguir:
- **Tarefa pontual:** termina após concluir, como compilar ou rodar testes.
- **Processo persistente:** continua ativo, como servidor de desenvolvimento.
- **Grupo de tarefas:** conjunto de tarefas executadas em sequência ou paralelo.
- **Configuração de execução:** parâmetros e contexto necessários para iniciar uma tarefa ou aplicação.

Não assumir que todas as linguagens possuem o mesmo ciclo de build/run. O Core orquestra; cada provider ou configuração fornece a execução apropriada.

## 3. Dados e APIs

### Database Manager
- Conexões múltiplas.
- Perfis/ambientes, por exemplo desenvolvimento, teste e produção.
- Explorador de schemas, tabelas, views e outros objetos.
- Editor SQL com realce e assistência contextual.
- Execução de consultas e visualização de resultados.
- Histórico, exportação e gerenciamento de transações.
- Suporte inicial futuro via JDBC, com possibilidade de outros providers.

### API Client
- Editor de requisições HTTP.
- Métodos, headers, query parameters e body.
- Ambientes e variáveis.
- Autenticação.
- Coleções e histórico.
- Visualização de resposta, status, headers e tempo.
- Requisições encadeadas e scripts, se justificados.
- Integração com o workspace e com o Task Runner.

## 4. Git e controle de versão
- Status e alterações.
- Stage/unstage.
- Diff visual.
- Commits.
- Branches e histórico gráfico.
- Merge, rebase e resolução de conflitos.
- Remotes.
- Blame e histórico por arquivo.
- Integração com provedores como GitHub e GitLab, sem tornar um deles obrigatório.

## 5. Containers e infraestrutura
- Integração com Docker Engine/API.
- Containers, imagens, volumes, redes e logs.
- Start, stop, restart e inspeção.
- Docker Compose.
- Execução de comandos dentro de containers.
- Associação contextual de recursos ao projeto.
- Possível suporte futuro a Podman por provider.

## 6. Inteligência de projeto e qualidade

### Project Intelligence
- Mapa de módulos, pacotes e dependências.
- Relações entre classes e componentes.
- Navegação por símbolos e referências.
- Visualização de estrutura e arquitetura.
- Identificação de pontos de entrada, fluxos e dependências.
- Contexto estruturado para ferramentas e agentes de IA.
- Atualização incremental do índice quando arquivos mudarem.

### Qualidade e segurança
- Integração com ferramentas de análise estática.
- Code coverage.
- Resultados de testes.
- Análise de dependências vulneráveis.
- SAST e, quando adequado, análise dinâmica.
- Consolidação e priorização dos achados.
- IA para explicar achados, sugerir correções e propor testes.
- Verificação de correções por ferramentas e testes, não apenas pela resposta da IA.

Cobertura de testes não deve ser tratada como sinônimo de segurança ou qualidade.

## 7. Inteligência artificial e agentes
- Assistente contextual do projeto.
- Provedores de modelos locais e remotos.
- Tool calling.
- Agentes especializados.
- Planejamento e execução de tarefas.
- Acesso controlado a arquivos, terminal, Git e Docker.
- Memória de projeto e histórico de decisões.
- Avaliação de resultados.
- Mecanismos de melhoria de prompts, ferramentas e procedimentos com validação.
- Integração futura com MCP.

A ideia de “autoaperfeiçoamento” deverá começar por memória, avaliação e melhoria controlada do comportamento. Alterações autônomas no próprio modelo ou no Core não são pressupostas.

## 8. Sincronização e colaboração
- Sincronização de configurações, temas, atalhos e extensões entre computadores.
- Sincronização ou recuperação de arquivos por mecanismos apropriados, preferencialmente com Git quando aplicável.
- Workspaces remotos.
- Colaboração simultânea com cursores e edição compartilhada.
- Compartilhamento de terminal e sessões, com permissões explícitas.

Sincronização de arquivos/configurações e edição colaborativa em tempo real são capacidades diferentes e deverão ser projetadas separadamente.

## 9. Extensibilidade
- Plugin API versionada.
- Registro de comandos, painéis, menus, providers e tarefas.
- Eventos do Core.
- Permissões por extensão.
- Documentação/SDK para extensões.
- Compatibilidade e ciclo de vida de plugins.

## 10. Fora do compromisso atual
Não há compromisso com:
- Marketplace público.
- Distribuição comercial.
- Compatibilidade com todos os sistemas operacionais.
- Suporte a todas as linguagens.
- Infraestrutura cloud própria.
- Execução remota universal.
