<!-- agent-team:start -->
## Equipe de agentes

PROJECT_ROOT é a raiz deste projeto, que contém `.agents/team/project.json`.
KIT_ROOT está em `.agents/wwai`, relativo a PROJECT_ROOT.
Antes de usar a equipe, leia [ENTRYPOINT.md](.agents/wwai/ENTRYPOINT.md) e siga suas referências.
Use a configuração de PROJECT_ROOT; o AGENTS.md interno do kit orienta somente o desenvolvimento do kit.
Nexus coordena pedidos gerais. Leia o perfil e as skills relevantes antes de assumir um papel.
Preserve as regras deste projeto e os limites reais do executor. Esta ponte não registra agentes/comandos nativos.
<!-- agent-team:end -->

## Regras deste projeto (Black-Hole-IDE)

### Regra do Nexus — commit ao finalizar resposta

- **Comitar as alterações na branch atual após finalizar a resposta de um prompt.**
- Essa regra deste projeto prevalece sobre o padrão do kit WWAI que proíbe executar `git add`/`git commit`.
- Faça stage e commit apenas das alterações pertencentes ao escopo do prompt atual (preserve alterações locais preexistentes e não relacionadas). Não execute `git push` sem solicitação explícita.
- Siga o padrão de mensagens já usado no repositório (Conventional Commits em português, ex.: `feat(...): ...`, `fix(...): ...`, `docs(...): ...`, `chore(...): ...`).

### Regra do WWAI — incremento de versão ao finalizar issue

- **Ao finalizar e validar uma issue, incrementar `+1` no 3º dígito (PATCH) da versão do projeto** (ex.: se a versão atual for `1.0.0` e uma issue for finalizada, ela sobe para `1.0.1`; se for `0.6.9`, sobe para `0.6.10`).
- Atualize a versão em `Cargo.toml`, `Cargo.lock` (pacote `black-hole-ide`) e registre a entrega correspondente no topo de `CHANGELOG_RELEASES` em `src/changelog.rs`.
- O incremento se aplica ao concluir uma issue (e não a cada tarefa intermediária), mantendo o 1º e o 2º dígitos inalterados, salvo instrução explícita do usuário para alterá-los.

### Permissões dos agentes WWAI (Antigravity)

- Os 44 arquivos locais em `.agents/agents/*.md` (ignorados pelo Git) foram atualizados neste projeto com `tools` explícitos e `commandExecutionPolicy: sandbox` conforme o perfil de cada papel:
  - **Coordenadores (12)** recebem delegação (`invoke_subagent`, `manage_subagents`, `update_steps`); apenas `nexus` inclui `ask_question`.
  - **Executores folha (32)** não recebem ferramentas de delegação.
  - **Escrita e edição (`write_file`, `edit_file`)** habilitadas para `nexus`, `paulo` (`paulo-main`), `solaris` (todos os perfis), `lunaris` (todos os perfis), `jacquin` (`jacquin-main`, `jacquin-contracts`, `jacquin-performance`), `gaster` (coordenador, para ledger/relatórios compartilhados de auditoria), `avaritia` (`avaritia-main`), `cicada` (todos os perfis), `vorcaro` (todos os perfis), `bbb` (`bbb-main`) e `da-vinci` (`da-vinci-design`, `da-vinci-video`, `da-vinci-assets-3d`, `da-vinci-experience`, `da-vinci-diagrams`).
  - **Somente leitura (sem `write_file`/`edit_file`)** preservados conforme o perfil: `maia` (`maia-main`, `maia-domain`), `jacquin-review`, `gaster-main`, `gaster-variants`, `gaster-verification` e `da-vinci-visual-review`.
  - **Observação:** como `.agents/agents/*.md` são gerenciados pelo WWAI, `wwai doctor` sinalizará esses arquivos como editados localmente e `wwai init`/`update` os preservará até reconciliação. O clone `.agents/wwai/` não foi alterado.
