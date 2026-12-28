use crate::languages::{self, Language};
use crate::lexical::evidence_lexical_tokens;
use anyhow::{Context, Result};
use std::collections::HashMap;
use tree_sitter::{Node, Parser};

#[derive(Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: &'static str,
    pub parent: Option<String>,
    pub start: usize,
    pub end: usize,
    pub terms: String,
}

fn child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).find(|n| n.kind() == kind)
}

fn text<'a>(node: Node<'_>, src: &'a str) -> &'a str {
    src.get(node.byte_range()).unwrap_or_default().trim()
}

fn comment_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("//")
        || line.starts_with("/*")
        || line.starts_with('*')
        || line.starts_with('#')
        || line.starts_with("--")
        || line.starts_with(";;")
        || line.starts_with("<!--")
}

fn pythonish_stub_statement(line: &str) -> bool {
    let line = line.split('#').next().unwrap_or_default().trim();
    matches!(
        line.trim_end_matches(';').trim(),
        "pass" | "..." | "raise NotImplementedError" | "raise NotImplementedError()"
    )
}

fn pythonish_stub(source: &str) -> bool {
    let mut lines = source.lines();
    let first = lines.next().unwrap_or_default().trim();
    if let Some((_, tail)) = first.split_once(':')
        && !tail.trim().is_empty()
    {
        return pythonish_stub_statement(tail) && lines.all(|line| line.trim().is_empty());
    }

    let mut in_docstring = None;
    let mut saw_stub = false;
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(mark) = in_docstring {
            if line.contains(mark) {
                in_docstring = None;
            }
            continue;
        }
        if let Some(mark) = ["\u{22}\u{22}\u{22}", "'''"]
            .into_iter()
            .find(|mark| line.starts_with(mark))
        {
            if !line[mark.len()..].contains(mark) {
                in_docstring = Some(mark);
            }
            continue;
        }
        if line.len() > 1
            && ((line.starts_with('"') && line.ends_with('"'))
                || (line.starts_with('\'') && line.ends_with('\'')))
        {
            continue;
        }
        if line == "end" {
            continue;
        }
        if pythonish_stub_statement(line) {
            saw_stub = true;
        } else {
            return false;
        }
    }
    saw_stub
}

fn ignorable_body_node(node: Node) -> bool {
    if matches!(
        node.kind(),
        "comment" | "line_comment" | "block_comment" | "documentation_comment"
    ) {
        return true;
    }
    if node.kind() != "expression_statement" {
        return false;
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .next()
        .is_some_and(|child| {
            matches!(
                child.kind(),
                "string" | "string_literal" | "concatenated_string" | "interpreted_string_literal"
            )
        })
}

fn bare_not_implemented_raise(node: Node, src: &str) -> bool {
    let mut cursor = node.walk();
    let Some(exception) = node.named_children(&mut cursor).next() else {
        return false;
    };
    match exception.kind() {
        "identifier" => text(exception, src) == "NotImplementedError",
        "call" | "call_expression" => exception
            .child_by_field_name("function")
            .is_some_and(|function| text(function, src) == "NotImplementedError"),
        _ => false,
    }
}

fn placeholder_statement(node: Node, src: &str) -> bool {
    let compact: String = text(node, src)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    match node.kind() {
        "pass_statement" | "ellipsis" => true,
        "return_statement" | "yield" => false,
        "raise_statement" => bare_not_implemented_raise(node, src),
        "throw_statement" | "throw_expression" => {
            compact.starts_with("thrownewnotimplementederror(")
                || compact.starts_with("thrownewnotimplementedexception(")
                || compact.starts_with("thrownewunsupportedoperationexception(")
        }
        "macro_invocation" => {
            compact.starts_with("todo!")
                || compact.starts_with("unimplemented!")
                || compact.starts_with("panic!(\"notimplemented\"")
        }
        _ => {
            let mut cursor = node.walk();
            let mut children = node
                .named_children(&mut cursor)
                .filter(|child| !ignorable_body_node(*child));
            if let (Some(child), None) = (children.next(), children.next()) {
                placeholder_statement(child, src)
            } else {
                false
            }
        }
    }
}

fn structural_stub(node: Node, src: &str) -> bool {
    let implementation = node
        .child_by_field_name("value")
        .filter(|value| {
            matches!(
                value.kind(),
                "arrow_function" | "function_expression" | "generator_function"
            )
        })
        .unwrap_or(node);
    let Some(body) = implementation
        .child_by_field_name("body")
        .or_else(|| implementation.child_by_field_name("block"))
    else {
        return false;
    };
    let mut cursor = body.walk();
    let mut children = body
        .named_children(&mut cursor)
        .filter(|child| !ignorable_body_node(*child));
    if let (Some(child), None) = (children.next(), children.next()) {
        placeholder_statement(child, src)
    } else {
        false
    }
}

fn callable_signature_kind(kind: &str) -> bool {
    matches!(
        kind,
        "function_signature_item"
            | "function_signature"
            | "function_declaration"
            | "method_declaration"
            | "method_signature"
            | "method_elem"
            | "declaration"
            | "field_declaration"
    )
}

fn stub_source(source: &str) -> bool {
    let trimmed = source.trim();
    pythonish_stub(trimmed)
}

fn stub_definition(node: Node, src: &str) -> bool {
    // Interface placeholders and deliberately empty definitions are useful
    // navigation targets, but they are not implementations. Keep the check
    // deliberately conservative: a false negative only loses a small ranking
    // hint, while a false positive hides working code behind real stubs.
    if node.end_byte().saturating_sub(node.start_byte()) > 600 {
        return false;
    }
    let source = text(node, src);
    stub_source(source)
        || structural_stub(node, src)
        || (callable_signature_kind(node.kind())
            && source.trim_end().ends_with(';')
            && !source.contains('{'))
}
fn evidence_terms(node: Node, src: &str) -> String {
    let mut comment_lines = Vec::new();
    // A tree-sitter node starts at its first non-whitespace byte. Scan from
    // the beginning of that line so indentation is not mistaken for a blank
    // line separating the declaration from its documentation.
    let before = &src[..node.start_byte()];
    let line_start = before.rfind('\n').map(|index| index + 1).unwrap_or(0);
    for line in before[..line_start].lines().rev() {
        if line.trim().is_empty() || !comment_line(line) {
            break;
        }
        comment_lines.push(line);
    }
    comment_lines.reverse();
    let comments = comment_lines.join("\n");

    let start = node.start_byte();
    let mut end = (start + 900).min(node.end_byte());
    while end > start && !src.is_char_boundary(end) {
        end -= 1;
    }
    let mut lead_end = (start + 320).min(end);
    while lead_end > start && !src.is_char_boundary(lead_end) {
        lead_end -= 1;
    }
    let leading = &src[start..lead_end];
    let rest = &src[lead_end..end];

    let mut weighted: HashMap<String, f64> = HashMap::new();
    for (text, weight) in [(comments.as_str(), 2.0), (leading, 1.2), (rest, 0.5)] {
        for token in evidence_lexical_tokens(text) {
            weighted
                .entry(token)
                .and_modify(|old: &mut f64| *old = (*old).max(weight))
                .or_insert(weight);
        }
    }
    let mut terms: Vec<(String, f64)> = weighted.into_iter().collect();
    terms.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    terms.truncate(48);
    let mut encoded: Vec<String> = terms
        .into_iter()
        .map(|(token, weight)| format!("{token}:{weight}"))
        .collect();
    if stub_definition(node, src) {
        // Internal ranking metadata. '@' cannot be produced by lexical tokenization.
        encoded.push("@stub:1".to_owned());
    }
    encoded.join(" ")
}

fn declarator(mut node: Node) -> Option<Node> {
    node = node.child_by_field_name("declarator")?;
    while let Some(next) = node.child_by_field_name("declarator") {
        node = next
    }
    Some(node)
}

fn is_vue_property(node: Node, src: &str) -> bool {
    let Some(container) = node.parent().and_then(|n| n.parent()) else {
        return false;
    };
    if container.kind() == "pair" {
        return container
            .child_by_field_name("key")
            .is_some_and(|key| text(key, src) == "props");
    }
    container
        .parent()
        .and_then(|n| n.child_by_field_name("function"))
        .is_some_and(|f| text(f, src) == "defineProps")
}

fn inside_function(mut node: Node) -> bool {
    while let Some(parent) = node.parent() {
        if matches!(
            parent.kind(),
            "function"
                | "function_declaration"
                | "function_definition"
                | "function_expression"
                | "generator_function"
                | "generator_function_declaration"
                | "arrow_function"
                | "method"
                | "method_definition"
                | "method_declaration"
                | "constructor_declaration"
        ) {
            return true;
        }
        node = parent;
    }
    false
}

// Return only declarations. Identifier uses and anonymous expressions are intentionally absent.
fn definition<'a>(
    id: &str,
    n: Node,
    src: &'a str,
    owner: Option<&str>,
) -> Option<(&'static str, &'a str)> {
    let k = n.kind();
    let field = |key: &str| n.child_by_field_name(key);
    let name = || field("name");
    let first = || n.named_child(0);
    let direct = |kind| child(n, kind);
    let label = |node| text(node, src);
    let method = if matches!(
        owner,
        Some("class" | "struct" | "trait" | "interface" | "contract" | "enum" | "impl" | "object")
    ) {
        "method"
    } else {
        "function"
    };
    let (kind, node) = match (id, k) {
        ("r", "function" | "function_definition") => return None,
        ("dart", "function_signature") if matches!(owner, Some("method" | "function")) => {
            return None;
        }
        ("javascript" | "typescript" | "tsx", "call_expression")
            if label(field("function")?) == "customElements.define" =>
        {
            let element = field("arguments")?.named_child(0)?;
            if element.kind() != "string" {
                return None;
            }
            ("component", element)
        }
        ("javascript" | "typescript" | "tsx", "pair" | "property_signature")
            if is_vue_property(n, src) =>
        {
            ("property", field("key").or_else(name)?)
        }
        ("javascript" | "typescript" | "tsx", "variable_declarator")
            if n.parent()?.parent()?.kind() == "export_statement"
                && n.parent()?.child(0)?.kind() == "let" =>
        {
            ("variable", name()?)
        }
        ("rust", "impl_item") => ("impl", field("type")?),
        ("rust", "mod_item") => ("module", name()?),
        ("rust", "const_item" | "static_item") => ("constant", name()?),
        ("rust", "macro_definition") => ("macro", name()?),
        ("javascript" | "typescript" | "tsx", "variable_declarator") => {
            let value = field("value")?;
            let kind = match value.kind() {
                "arrow_function" | "function_expression" | "generator_function" => "function",
                "class" => "class",
                // Local constants are implementation details, but local
                // callables and classes are navigable definitions.
                _ if inside_function(n) => return None,
                _ if owner.is_none() && n.parent()?.child(0)?.kind() == "const" => "constant",
                _ => return None,
            };
            let node = name()?;
            if node.kind() != "identifier" {
                return None;
            }
            (kind, node)
        }
        ("javascript" | "typescript" | "tsx", "public_field_definition" | "field_definition")
            if matches!(
                field("value")?.kind(),
                "arrow_function" | "function_expression"
            ) =>
        {
            ("method", name().or_else(|| field("property"))?)
        }
        ("go", "type_spec") => (
            match field("type")?.kind() {
                "struct_type" => "struct",
                "interface_type" => "interface",
                _ => "type_alias",
            },
            name()?,
        ),
        ("c" | "cpp" | "objc", "function_definition") => (method, declarator(n)?),
        ("c" | "cpp" | "objc", "declaration" | "field_declaration")
            if direct("function_declarator").is_some() =>
        {
            (method, declarator(n)?)
        }
        ("c" | "cpp" | "objc", "type_definition") => ("type_alias", declarator(n)?),
        (_, "preproc_def" | "preproc_function_def") => ("macro", name()?),
        ("swift", "class_declaration") => (
            match field("declaration_kind")
                .map(label)
                .or_else(|| n.child(0).map(label))
            {
                Some("struct") => "struct",
                Some("enum") => "enum",
                Some("extension") => "impl",
                _ => "class",
            },
            name()?,
        ),
        ("dart", "method_declaration" | "function_declaration") => {
            let sig = field("signature")?;
            (
                method,
                sig.child_by_field_name("name")
                    .or_else(|| child(sig, "function_signature")?.child_by_field_name("name"))?,
            )
        }
        ("zig", "variable_declaration") if owner != Some("function") && owner != Some("method") => {
            let kind = if direct("struct_declaration").is_some() {
                "struct"
            } else if direct("enum_declaration").is_some() {
                "enum"
            } else if direct("union_declaration").is_some() {
                "union"
            } else {
                "constant"
            };
            (kind, direct("identifier")?)
        }
        ("elixir", "call") => {
            let a = direct("arguments")?.named_child(0)?;
            match label(field("target")?) {
                "defmodule" | "defprotocol" => ("module", a),
                "def" | "defp" | "defmacro" | "defmacrop" => {
                    let a = if a.kind() == "binary_operator" {
                        a.named_child(0)?
                    } else {
                        a
                    };
                    ("function", a.child_by_field_name("target").unwrap_or(a))
                }
                _ => return None,
            }
        }
        ("haskell", "header") => ("module", field("module")?),
        ("haskell", "data_type" | "newtype") => ("type", name()?),
        ("ocaml" | "ocaml-interface", "module_binding") => ("module", direct("module_name")?),
        ("ocaml", "let_binding")
            if direct("parameter").is_some() || owner.is_none() || owner == Some("module") =>
        {
            (
                if direct("parameter").is_some() {
                    "function"
                } else {
                    "constant"
                },
                field("pattern")?,
            )
        }
        ("ocaml-interface", "value_specification") => ("function", direct("value_name")?),
        ("erlang", "module_attribute") => ("module", name()?),
        ("erlang", "fun_decl") => ("function", field("clause")?.child_by_field_name("name")?),
        ("julia", "struct_definition") => ("struct", direct("type_head")?.named_child(0)?),
        ("julia", "function_definition") => (
            "function",
            direct("signature")?.named_child(0)?.named_child(0)?,
        ),
        ("julia", "assignment") if first()?.kind() == "call_expression" => {
            ("function", first()?.named_child(0)?)
        }
        ("r", "binary_operator") if field("rhs")?.kind() == "function_definition" => {
            ("function", field("lhs")?)
        }
        ("objc", "class_interface" | "class_implementation") => ("class", direct("identifier")?),
        ("objc", "method_definition" | "method_declaration") => ("method", direct("identifier")?),
        ("powershell", "function_statement") => ("function", direct("function_name")?),
        ("solidity", "contract_declaration" | "library_declaration") => ("contract", name()?),
        ("clojure", "list_lit") => {
            let kind = match label(first()?) {
                "defn" | "defn-" => "function",
                "defmacro" => "macro",
                "def" => "constant",
                "ns" => "namespace",
                "defrecord" => "struct",
                _ => return None,
            };
            (kind, n.named_child(1)?)
        }
        ("fsharp", "function_or_value_defn") => (
            "function",
            direct("function_declaration_left")?.named_child(0)?,
        ),
        ("perl", "package_statement") => ("module", direct("package_name")?),
        ("gleam", "type_definition") => ("type", direct("type_name")?),
        ("css" | "scss", "rule_set") => ("selector", direct("selectors")?),
        ("css" | "scss", "declaration")
            if label(first()?).starts_with('$') || label(first()?).starts_with("--") =>
        {
            ("variable", first()?)
        }
        ("scss", "mixin_statement") => ("mixin", name()?),
        ("scss", "function_statement") => ("function", name()?),
        ("css" | "scss", "keyframes_statement") => ("keyframes", direct("keyframes_name")?),
        ("graphql", "operation_definition") => (
            match label(first()?) {
                "mutation" => "mutation",
                "subscription" => "subscription",
                _ => "query",
            },
            direct("name")?,
        ),
        ("graphql", "fragment_definition") => ("fragment", direct("fragment_name")?),
        ("graphql", kind) if kind.ends_with("_type_definition") => ("type", direct("name")?),
        (
            "sql",
            "create_table"
            | "create_view"
            | "create_function"
            | "create_procedure"
            | "create_materialized_view",
        ) => (
            match k {
                "create_table" => "table",
                "create_function" => "function",
                "create_procedure" => "procedure",
                _ => "view",
            },
            direct("object_reference")?,
        ),
        ("prisma", "model_declaration" | "enum_declaration" | "type_declaration") => (
            match k {
                "model_declaration" => "model",
                "enum_declaration" => "enum",
                _ => "type",
            },
            direct("identifier")?,
        ),
        ("protobuf", "message" | "enum" | "service" | "rpc") => (
            match k {
                "message" => "message",
                "enum" => "enum",
                "service" => "service",
                _ => "method",
            },
            first()?,
        ),
        ("hcl", "block") => {
            let kind = match label(first()?) {
                "resource" => "resource",
                "module" => "module",
                "variable" => "variable",
                "output" => "output",
                "data" => "data",
                "provider" => "provider",
                _ => return None,
            };
            (kind, child(n, "block_start")?.prev_named_sibling()?)
        }
        ("dockerfile", "from_instruction") => ("stage", field("as")?),
        ("dockerfile", "arg_pair") => ("variable", name()?),
        ("make", "rule") => ("target", direct("targets")?),
        ("yaml", "block_mapping_pair" | "flow_pair") if owner.is_none() => ("key", field("key")?),
        ("json", "pair") if n.parent()?.parent()?.kind() == "document" => ("key", field("key")?),
        ("toml", "table" | "table_array_element") => ("table", first()?),
        ("toml", "pair") if owner.is_none() => ("key", first()?),
        ("nix", "binding") if owner.is_none() => (
            if field("expression")?.kind() == "function_expression" {
                "function"
            } else {
                "key"
            },
            field("attrpath")?,
        ),
        ("cmake", "function_def" | "macro_def") => (
            if k == "function_def" {
                "function"
            } else {
                "macro"
            },
            child(first()?, "argument_list")?.named_child(0)?,
        ),
        ("markdown" | "mdx", "atx_heading" | "setext_heading") => (
            "heading",
            field("heading_content").or_else(|| direct("paragraph"))?,
        ),
        (
            _,
            "function_item"
            | "function_signature_item"
            | "function_declaration"
            | "function_definition"
            | "function"
            | "generator_function_declaration"
            | "function_signature",
        ) => (method, name()?),
        (
            _,
            "method_definition" | "method_declaration" | "method_signature" | "method"
            | "singleton_method" | "method_elem",
        ) => ("method", name()?),
        (_, "constructor_declaration") => ("constructor", name()?),
        (_, "property_declaration") => ("property", name()?),
        (
            _,
            "class" | "class_declaration" | "class_definition" | "class_specifier"
            | "record_declaration",
        ) => ("class", name()?),
        (_, "struct_item" | "struct_specifier" | "struct_declaration" | "struct_definition") => {
            ("struct", name()?)
        }
        (_, "union_item" | "union_specifier") => ("union", name()?),
        (_, "interface_declaration" | "protocol_declaration") => ("interface", name()?),
        (_, "trait_item" | "trait_declaration" | "trait_definition") => ("trait", name()?),
        (_, "enum_item" | "enum_specifier" | "enum_declaration" | "enum_definition") => {
            ("enum", name()?)
        }
        (_, "type_item" | "type_alias_declaration" | "type_alias" | "alias_declaration") => {
            ("type_alias", name()?)
        }
        (
            _,
            "namespace_definition"
            | "namespace_declaration"
            | "internal_module"
            | "file_scoped_namespace_declaration",
        ) => ("namespace", name()?),
        (_, "module" | "named_module" | "module_definition") => ("module", name()?),
        (_, "object_definition" | "object_declaration") => ("object", name()?),
        _ => return None,
    };
    let name = label(node).trim_matches(['\'', '"']);
    (!name.is_empty() && name.len() <= 512 && !name.contains('\n')).then_some((kind, name))
}

#[derive(Default)]
pub struct Parsers {
    languages: HashMap<&'static str, Parser>,
    pub imports: Vec<String>,
}

impl Parsers {
    pub fn extract(&mut self, lang: &'static Language, source: &str) -> Result<Vec<Symbol>> {
        self.imports.clear();
        let mut out = Vec::new();
        let mut body = source;
        let mut offset = 0;
        if lang.id == "astro" && source.lines().next() == Some("---") {
            let mut lines = source.split_inclusive('\n');
            let start = lines.next().unwrap().len();
            let mut pos = start;
            for line in lines {
                if line.trim() == "---" {
                    self.walk(
                        languages::get("typescript").unwrap(),
                        &source[start..pos],
                        1,
                        &mut out,
                    )?;
                    pos += line.len();
                    offset = source[..pos].lines().count();
                    body = &source[pos..];
                    break;
                }
                pos += line.len();
            }
        }
        self.walk(lang, body, offset, &mut out)?;
        Ok(out)
    }

    fn walk(
        &mut self,
        lang: &'static Language,
        src: &str,
        offset: usize,
        out: &mut Vec<Symbol>,
    ) -> Result<()> {
        if !self.languages.contains_key(lang.id) {
            let mut parser = Parser::default();
            parser.set_language(&lang.grammar.into())?;
            self.languages.insert(lang.id, parser);
        }
        let parser = self.languages.get_mut(lang.id).unwrap();
        let tree = parser.parse(src, None).context("Parse cancelled")?;
        let mut cursor = tree.walk();
        let mut scopes: Vec<(usize, &str, String)> = Vec::new();
        'walk: loop {
            let n = cursor.node();
            if matches!(lang.id, "typescript" | "tsx" | "javascript")
                && matches!(n.kind(), "import_statement" | "export_statement")
                && let Some(source) = n.child_by_field_name("source")
            {
                self.imports
                    .push(text(source, src).trim_matches(['\'', '"']).to_owned());
            }
            let depth = cursor.depth() as usize;
            while scopes.last().is_some_and(|(d, _, _)| *d >= depth) {
                scopes.pop();
            }
            if matches!(n.kind(), "script_element" | "style_element")
                && let Some(raw) = child(n, "raw_text")
            {
                let tag = text(n.named_child(0).unwrap(), src);
                let mode = if n.kind() == "style_element" {
                    if tag.contains("scss") { "scss" } else { "css" }
                } else if tag.contains("tsx") {
                    "tsx"
                } else if tag.contains("typescript")
                    || tag.contains("\"ts\"")
                    || tag.contains("'ts'")
                {
                    "typescript"
                } else if tag.contains("json") {
                    ""
                } else {
                    "javascript"
                };
                if let Some(embedded) = languages::get(mode) {
                    self.walk(
                        embedded,
                        &src[raw.byte_range()],
                        offset + raw.start_position().row,
                        out,
                    )?;
                }
            }
            if let Some((kind, name)) = definition(lang.id, n, src, scopes.last().map(|s| s.1)) {
                let mut parent = scopes.last().map(|s| s.2.clone());
                if lang.id == "go"
                    && let Some(receiver) = n.child_by_field_name("receiver")
                    && let Some(ty) = receiver
                        .named_child(0)
                        .and_then(|p| p.child_by_field_name("type"))
                {
                    parent = Some(text(ty, src).trim_start_matches('*').to_owned());
                }
                let qualified = parent
                    .as_ref()
                    .map_or_else(|| name.to_owned(), |p| format!("{p}.{name}"));
                if kind != "impl" {
                    out.push(Symbol {
                        name: name.to_owned(),
                        kind,
                        parent,
                        start: offset + n.start_position().row + 1,
                        end: offset + n.end_position().row + 1,
                        terms: evidence_terms(n, src),
                    });
                }
                if qualified.len() < 1024 && kind != "type_alias" {
                    scopes.push((depth, kind, qualified));
                }
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'walk;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Parsers, stub_source};
    use crate::languages;

    fn stubbed(language: &str, source: &str, name: &str) -> bool {
        let mut parsers = Parsers::default();
        let symbols = parsers
            .extract(languages::get(language).unwrap(), source)
            .unwrap();
        let symbol = symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .unwrap_or_else(|| panic!("missing {name}: {symbols:?}"));
        symbol.terms.contains("@stub:1")
    }

    #[test]
    fn text_stub_detection_is_conservative() {
        assert!(stub_source("def refresh(self):\n    pass\n"));
        assert!(stub_source(
            "def refresh(self):\n    \"\"\"Refresh credentials.\"\"\"\n    pass\n"
        ));
        assert!(stub_source("def refresh(self): pass\n"));
        assert!(stub_source(
            "def refresh(self):\n    raise NotImplementedError\n"
        ));

        assert!(!stub_source("def bypass_handler():\n    return bypass\n"));
        assert!(!stub_source(
            "def refresh(self):\n    message = 'not implemented'\n    return self.rotate()\n"
        ));
        assert!(!stub_source(
            "def refresh(self):\n    if self.expired:\n        pass\n    self.rotate()\n"
        ));
    }

    #[test]
    fn grammar_aware_stub_detection_uses_the_real_body() {
        assert!(stubbed(
            "rust",
            "fn refresh() {\n    todo!()\n}\n",
            "refresh"
        ));
        assert!(stubbed(
            "rust",
            "fn refresh() {\n    // Fill this in later.\n    unimplemented!(\"backend missing\")\n}\n",
            "refresh"
        ));
        assert!(stubbed(
            "rust",
            "trait Backend {\n    fn refresh(&self);\n}\n",
            "refresh"
        ));
        assert!(stubbed(
            "typescript",
            "type Options = { force: boolean }\nfunction refresh({ force }: Options) {\n  throw new NotImplementedError();\n}\n",
            "refresh"
        ));
        assert!(stubbed(
            "typescript",
            "const refresh = () => {\n  throw new NotImplementedError();\n};\n",
            "refresh"
        ));
        assert!(stubbed(
            "python",
            "def refresh(self):\n    ...\n",
            "refresh"
        ));
        assert!(stubbed(
            "php",
            "<?php\nfunction refresh() {\n    throw new NotImplementedError();\n}\n",
            "refresh"
        ));
        assert!(stubbed(
            "scala",
            "def refresh(): Unit = {\n  throw new NotImplementedError()\n}\n",
            "refresh"
        ));

        assert!(!stubbed(
            "python",
            "def default_index():\n    return ...\n",
            "default_index"
        ));
        assert!(!stubbed(
            "python",
            "def translate(response):\n    raise NotImplementedErrorMapper.from_response(response)\n",
            "translate"
        ));
        assert!(!stubbed(
            "rust",
            "const DEFAULT_TIMEOUT: u32 = 30;\n",
            "DEFAULT_TIMEOUT"
        ));
        assert!(!stubbed(
            "rust",
            "fn refresh() {\n    if expired() {\n        todo!()\n    }\n    rotate()\n}\n",
            "refresh"
        ));
        assert!(!stubbed(
            "typescript",
            "type Options = { force: boolean }\nfunction refresh({ force }: Options) {\n  return rotate(force);\n}\n",
            "refresh"
        ));
    }
}
