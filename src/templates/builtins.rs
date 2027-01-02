use super::model::{CodeTemplate, PostfixContext, TemplateMode};

fn builtin_prefix(id: &str, shortcut: &str, description: &str, body: &str) -> CodeTemplate {
    CodeTemplate {
        id: id.to_owned(),
        shortcut: shortcut.to_owned(),
        description: description.to_owned(),
        mode: TemplateMode::Prefix,
        postfix_context: PostfixContext::Any,
        body: body.to_owned(),
        enabled: true,
        is_builtin: true,
    }
}

fn builtin_postfix(
    id: &str,
    shortcut: &str,
    description: &str,
    postfix_context: PostfixContext,
    body: &str,
) -> CodeTemplate {
    CodeTemplate {
        id: id.to_owned(),
        shortcut: shortcut.to_owned(),
        description: description.to_owned(),
        mode: TemplateMode::Postfix,
        postfix_context,
        body: body.to_owned(),
        enabled: true,
        is_builtin: true,
    }
}

/// Retorna o catálogo curado embutido da IDE (Prefix e Postfix) em ordem determinística.
pub fn builtin_templates() -> Vec<CodeTemplate> {
    vec![
        // --- Prefix ---
        builtin_prefix(
            "builtin-prefix-main",
            "main",
            "Método principal Java (public static void main)",
            "public static void main(String[] args) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-psvm",
            "psvm",
            "Atalho para método main (public static void main)",
            "public static void main(String[] args) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-sysout",
            "sysout",
            "Imprimir linha na saída padrão (System.out.println)",
            "System.out.println(${cursor});",
        ),
        builtin_prefix(
            "builtin-prefix-sout",
            "sout",
            "Atalho para System.out.println",
            "System.out.println(${cursor});",
        ),
        builtin_prefix(
            "builtin-prefix-syserr",
            "syserr",
            "Imprimir linha na saída de erro (System.err.println)",
            "System.err.println(${cursor});",
        ),
        builtin_prefix(
            "builtin-prefix-soutv",
            "soutv",
            "Imprimir nome e valor de variável do escopo",
            "System.out.println(\"${var:localVar} = \" + ${var:localVar});${cursor}",
        ),
        builtin_prefix(
            "builtin-prefix-fori",
            "fori",
            "Laço for indexado crescente (fori)",
            "for (int ${index} = 0; ${index} < ${limit:var(int,long)}; ${index}++) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-forr",
            "forr",
            "Laço for indexado inverso / decrescente (fori inverso)",
            "for (int ${index} = ${limit:var(int,long)} - 1; ${index} >= 0; ${index}--) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-foreach",
            "foreach",
            "Laço for-each sobre Iterable ou array do escopo",
            "for (${element_type} ${iterable_element} : ${iterable:var(Iterable,array)}) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-iter",
            "iter",
            "Atalho for-each sobre Iterable ou array do escopo",
            "for (${element_type} ${iterable_element} : ${iterable:var(Iterable,array)}) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-formap",
            "formap",
            "Iterar sobre entradas (Map.Entry) de um Map do escopo",
            "for (Map.Entry<${key_type}, ${value_type}> ${entry} : ${map:var(Map)}.entrySet()) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-while",
            "while",
            "Laço while com condição booleana",
            "while (${condition:var(boolean)}) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-if",
            "if",
            "Bloco condicional if",
            "if (${condition:var(boolean)}) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-ifelse",
            "ifelse",
            "Bloco condicional if / else",
            "if (${condition:var(boolean)}) {\n    ${cursor}\n} else {\n    \n}",
        ),
        builtin_prefix(
            "builtin-prefix-ifn",
            "ifn",
            "Verificar se variável do escopo é null",
            "if (${var:localVar} == null) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-inn",
            "inn",
            "Verificar se variável do escopo não é null",
            "if (${var:localVar} != null) {\n    ${cursor}\n}",
        ),
        builtin_prefix(
            "builtin-prefix-try",
            "try",
            "Bloco try / catch com tratamento de exceção",
            "try {\n    ${cursor}\n} catch (${exception:Exception} ${e}) {\n    ${e}.printStackTrace();\n}",
        ),
        builtin_prefix(
            "builtin-prefix-tryres",
            "tryres",
            "Bloco try-with-resources com fechamento automático",
            "try (${resource_type:AutoCloseable} ${resource} = ${init}) {\n    ${cursor}\n} catch (${exception:Exception} ${e}) {\n    ${e}.printStackTrace();\n}",
        ),
        builtin_prefix(
            "builtin-prefix-switch",
            "switch",
            "Bloco switch com case e default",
            "switch (${key:localVar}) {\n    case ${value}:\n        ${cursor}\n        break;\n    default:\n        break;\n}",
        ),
        builtin_prefix(
            "builtin-prefix-psf",
            "psf",
            "Constante pública estática final (public static final)",
            "public static final ${type} ${NAME} = ${value};${cursor}",
        ),
        builtin_prefix(
            "builtin-prefix-psfs",
            "psfs",
            "Constante String pública estática final",
            "public static final String ${NAME} = \"${value}\";${cursor}",
        ),
        // --- Postfix ---
        builtin_postfix(
            "builtin-postfix-for",
            "for",
            "Iterar com for-each sobre a expressão",
            PostfixContext::IterableOrArray,
            "for (${element_type} ${iterable_element} : ${expr}) {\n    ${cursor}\n}",
        ),
        builtin_postfix(
            "builtin-postfix-fori",
            "fori",
            "Gerar laço for indexado de 0 até a expressão",
            PostfixContext::Numeric,
            "for (int ${index} = 0; ${index} < ${expr}; ${index}++) {\n    ${cursor}\n}",
        ),
        builtin_postfix(
            "builtin-postfix-forr",
            "forr",
            "Gerar laço for indexado inverso a partir da expressão",
            PostfixContext::Numeric,
            "for (int ${index} = ${expr} - 1; ${index} >= 0; ${index}--) {\n    ${cursor}\n}",
        ),
        builtin_postfix(
            "builtin-postfix-sout",
            "sout",
            "Imprimir expressão com System.out.println",
            PostfixContext::Any,
            "System.out.println(${expr});${cursor}",
        ),
        builtin_postfix(
            "builtin-postfix-syserr",
            "syserr",
            "Imprimir expressão com System.err.println",
            PostfixContext::Any,
            "System.err.println(${expr});${cursor}",
        ),
        builtin_postfix(
            "builtin-postfix-if",
            "if",
            "Envolver expressão booleana em bloco if",
            PostfixContext::Boolean,
            "if (${expr}) {\n    ${cursor}\n}",
        ),
        builtin_postfix(
            "builtin-postfix-ifn",
            "ifn",
            "Verificar se a expressão é null (if == null)",
            PostfixContext::Reference,
            "if (${expr} == null) {\n    ${cursor}\n}",
        ),
        builtin_postfix(
            "builtin-postfix-inn",
            "inn",
            "Verificar se a expressão não é null (if != null)",
            PostfixContext::Reference,
            "if (${expr} != null) {\n    ${cursor}\n}",
        ),
        builtin_postfix(
            "builtin-postfix-var",
            "var",
            "Extrair expressão para variável local",
            PostfixContext::Any,
            "${type:var} ${name} = ${expr};${cursor}",
        ),
        builtin_postfix(
            "builtin-postfix-return",
            "return",
            "Retornar a expressão",
            PostfixContext::Any,
            "return ${expr};${cursor}",
        ),
        builtin_postfix(
            "builtin-postfix-try",
            "try",
            "Envolver expressão em bloco try / catch",
            PostfixContext::Any,
            "try {\n    ${expr};${cursor}\n} catch (${exception:Exception} ${e}) {\n    ${e}.printStackTrace();\n}",
        ),
        builtin_postfix(
            "builtin-postfix-cast",
            "cast",
            "Aplicar cast explícito na expressão",
            PostfixContext::Any,
            "((${type:Object}) ${expr})${cursor}",
        ),
        builtin_postfix(
            "builtin-postfix-par",
            "par",
            "Envolver expressão entre parênteses",
            PostfixContext::Any,
            "(${expr})${cursor}",
        ),
    ]
}

/// Procura um template embutido pelo identificador exato.
pub fn find_builtin_template(id: &str) -> Option<CodeTemplate> {
    builtin_templates()
        .into_iter()
        .find(|template| template.id == id)
}

/// Indica se `id` pertence a um template embutido oficial.
pub fn is_builtin_template_id(id: &str) -> bool {
    find_builtin_template(id).is_some()
}
