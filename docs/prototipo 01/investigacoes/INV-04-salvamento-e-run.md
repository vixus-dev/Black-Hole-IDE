# INV-04 — Arquivos modificados antes do Run

**Decisão de produto:** 2026-11-12, resposta explícita do usuário nesta conversa. **Estado:** decisão registrada; matriz técnica da IDE não executada, pois ainda não existe implementação. **Snapshot:** HEAD `5ee4621` mais os documentos da investigação.

## Decisão recebida

- Salvamento automático antes do Run: **desativado por padrão**.
- Quando ativado: abranger **arquivos modificados do projeto executado**.
- Quando desativado e houver arquivos modificados: oferecer **salvar e executar**, **última compilação válida disponível** ou **cancelar**.

O alcance não inclui por padrão arquivos de outros projetos do workspace. “Última compilação válida” depende de uma versão preservada e identificável; não se oferece essa ação quando tal versão não existe. Escolhê-la é uma ação explícita, sem fallback silencioso após erro de build.

## Matriz para validação futura

| Configuração / estado | Resultado esperado a testar | Observado na IDE |
| --- | --- | --- |
| Ligado, sem modificações | Preparar/Run da versão atual | Não executado |
| Ligado, modificações no projeto alvo e salvamento bem-sucedido | Salvar esses arquivos, preparar e lançar a versão correspondente | Não executado |
| Ligado, salvamento falha | Manter buffer modificado, comunicar falha e não lançar | Não executado |
| Desligado, sem modificações | Preparar/Run normal | Não executado |
| Desligado, modificações e compilação válida preservada | Mostrar as três ações; a opção da versão anterior identifica qual versão será executada | Não executado |
| Desligado, modificações e nenhuma compilação válida | Oferecer salvar e executar ou cancelar; não apresentar versão inexistente como executável | Não executado |
| Usuário escolhe salvar e executar, mas build falha | Mostrar erro e não lançar código antigo automaticamente | Não executado |
| Usuário cancela | Não salvar nem lançar por causa dessa ação | Não executado |

Esta matriz traduz a decisão e as restrições já registradas no [escopo do editor](../03-workspace-e-editor.md); não comprova implementação. Persistem detalhes de UI, conflitos externos, fechamento e recuperação após falha de escrita. CA-EP-03/06/15 seguem pendentes de teste integrado.
