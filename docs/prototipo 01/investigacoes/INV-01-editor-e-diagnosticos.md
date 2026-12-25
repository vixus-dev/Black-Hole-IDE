# INV-01 — Editor nativo e diagnósticos

**Execução:** 2026-11-12. **Estado:** integração LSP parcial comprovada; comparação documental de dois candidatos; PoC de editor nativo pendente. **Snapshot:** HEAD `5ee4621` mais fixtures locais. Ambiente em [INV-05](INV-05-ambiente.md).

## Candidatos para PoC

| Candidato | O que a documentação confirma | Lacuna a testar |
| --- | --- | --- |
| egui `TextEdit` | Edição multilinha, modo `code_editor`, evento `changed()` e cursor em índices de caracteres; licença MIT ou Apache-2.0 ([API](https://docs.rs/egui/latest/egui/widgets/text_edit/struct.TextEdit.html), [repositório](https://github.com/emilk/egui)) | Árvore, indicadores de erro, salvamento, tradução de índices UTF-16 do LSP e resposta durante preparação Java |
| Slint `TextEdit` | Texto multilinha, propriedade `text`, callback `edited` e seleção por offsets UTF-8; licenças GPLv3, Royalty-free ou comercial ([API](https://docs.slint.dev/latest/docs/slint/reference/std-widgets/views/textedit/), [licença](https://github.com/slint-ui/slint/blob/master/LICENSE.md)) | Mesmos fluxos; verificar condições da licença escolhida e conversão UTF-8 ↔ UTF-16 |

São capacidades documentadas, não desempenho ou adequação demonstrados nesta máquina. Nenhum toolkit foi adotado. `rustc`/`cargo` não estavam disponíveis em `PATH`, e o repositório ainda não contém aplicação Rust; por isso não houve teste de árvore, edição visual, indicador de modificação, salvar, diagnóstico renderizado, responsividade ou completion.

## Teste realizado na fronteira do editor

Na raiz, `node 'docs/prototipo 01/investigacoes/fixtures/testar-jdtls.cjs'` (**exit 0** após mover a configuração do servidor para pasta gravável). O cliente LSP mínimo abriu uma cópia isolada de [`Eco.java`](fixtures/projeto-eco/src/main/java/local/blackhole/Eco.java), recebeu diagnóstico vazio, enviou `didChange` com `á😀` antes de `NAO_EXISTE` em buffer **não salvo**, e recebeu `NAO_EXISTE cannot be resolved to a variable` em linha 6, caracteres UTF-16 **35–45**, iguais aos índices calculados da linha alterada. O arquivo em disco permaneceu sem esse erro. Após salvar uma edição válida, o diagnóstico ficou vazio novamente.

Isso demonstra diagnóstico de buffer e posição correta na mensagem LSP para este arquivo. Uma UI Rust ainda precisará mapear os índices do seu editor ao UTF-16 do protocolo, indicar alterações e manter entrada responsiva durante importação/build.

**Conclusão:** há dois candidatos documentais e uma fronteira LSP funcional; faltam toolchain e PoC nativa para recomendar um deles. CA-EP-03/04/08 continuam não validados na IDE.
