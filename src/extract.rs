use crate::languages::{self, Language};
use crate::lexical::evidence_lexical_tokens;
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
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

/// A language-aware dependency, usage, or module-context fact extracted from a file.
///
/// Facts are deliberately small and syntactic. Resolution against repository layout is
/// performed later by the shared dependency resolver.
#[derive(Debug, Clone)]
pub struct Fact {
    pub kind: &'static str,
    pub specifier: String,
    pub leaf: String,
    pub alias: String,
    pub qualifier: String,
    pub flags: String,
    pub line: usize,
}

fn fact(
    kind: &'static str,
    specifier: impl Into<String>,
    leaf: impl Into<String>,
    alias: impl Into<String>,
    qualifier: impl Into<String>,
    flags: impl Into<String>,
    line: usize,
) -> Fact {
    Fact {
        kind,
        specifier: specifier.into(),
        leaf: leaf.into(),
        alias: alias.into(),
        qualifier: qualifier.into(),
        flags: flags.into(),
        line,
    }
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

fn rust_join(prefix: &str, segment: &str) -> String {
    if prefix.is_empty() {
        segment.to_owned()
    } else if segment.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix}::{segment}")
    }
}

fn rust_compact_path(node: Node<'_>, src: &str) -> String {
    text(node, src).split_whitespace().collect()
}

fn unquoted(text: &str) -> String {
    text.trim()
        .trim_matches(['\'', '"'])
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_owned()
}

fn compact_text(node: Node<'_>, src: &str) -> String {
    text(node, src).split_whitespace().collect()
}

fn dotted_text(node: Node<'_>, src: &str) -> String {
    compact_text(node, src).replace('\\', ".")
}

fn dotted_tail(name: &str) -> (&str, &str) {
    if let Some((prefix, leaf)) = name.rsplit_once('.') {
        (prefix, leaf)
    } else {
        ("", name)
    }
}

fn descendant<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    if node.kind() == kind {
        return Some(node);
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(found) = descendant(child, kind) {
            return Some(found);
        }
    }
    None
}

fn descendants<'a>(node: Node<'a>, kind: &str, out: &mut Vec<Node<'a>>) {
    if node.kind() == kind {
        out.push(node);
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        descendants(child, kind, out);
    }
}

fn has_ancestor(mut node: Node<'_>, kinds: &[&str]) -> bool {
    while let Some(parent) = node.parent() {
        if kinds.contains(&parent.kind()) {
            return true;
        }
        node = parent;
    }
    false
}

fn first_string_content(node: Node<'_>, src: &str) -> Option<String> {
    descendant(node, "string_content")
        .or_else(|| descendant(node, "string_fragment"))
        .or_else(|| descendant(node, "interpreted_string_literal_content"))
        .map(|node| text(node, src).to_owned())
}

fn rightmost_identifier(node: Node<'_>, src: &str) -> Option<String> {
    if matches!(
        node.kind(),
        "identifier" | "type_identifier" | "property_identifier" | "field_identifier"
    ) {
        return Some(text(node, src).to_owned());
    }
    // In a C# generic name the rightmost identifiers are type arguments, not
    // the generic type itself: `JsonConverter<T>` is a use of JsonConverter.
    if node.kind() == "generic_name" {
        return node
            .named_child(0)
            .and_then(|name| rightmost_identifier(name, src));
    }
    if let Some(name) = node.child_by_field_name("name") {
        return rightmost_identifier(name, src);
    }
    let mut cursor = node.walk();
    let children: Vec<_> = node.named_children(&mut cursor).collect();
    for child in children.into_iter().rev() {
        if let Some(found) = rightmost_identifier(child, src) {
            return Some(found);
        }
    }
    None
}

fn ancestor<'a>(mut node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    while let Some(parent) = node.parent() {
        if parent.kind() == kind {
            return Some(parent);
        }
        node = parent;
    }
    None
}

#[derive(Default)]
struct FactState {
    python_prefixes: Vec<String>,
    typescript_aliases: HashSet<String>,
    go_qualifiers: HashSet<String>,
    go_dot_import: bool,
    java_imported_types: HashSet<String>,
    java_static_wildcard: bool,
    csharp_aliases: HashSet<String>,
    csharp_static: bool,
}

impl FactState {
    fn observe(&mut self, fact: &Fact) {
        if fact.kind != "import" {
            return;
        }
        if !fact.alias.is_empty() {
            self.typescript_aliases.insert(fact.alias.clone());
            self.csharp_aliases.insert(fact.alias.clone());
            push_unique(&mut self.python_prefixes, fact.alias.clone());
        }
        if !fact.specifier.is_empty() {
            push_unique(&mut self.python_prefixes, fact.specifier.clone());
        }
        if !fact.leaf.is_empty() {
            push_unique(&mut self.python_prefixes, fact.leaf.clone());
            self.java_imported_types.insert(fact.leaf.clone());
        }
        if fact.specifier.contains('/') {
            let mut parts: Vec<_> = fact.specifier.split('/').collect();
            if let Some(mut last) = parts.pop() {
                if last.len() > 1
                    && last.starts_with('v')
                    && last[1..].chars().all(|ch| ch.is_ascii_digit())
                    && let Some(previous) = parts.pop()
                {
                    last = previous;
                }
                if !last.is_empty() {
                    self.go_qualifiers.insert(last.replace('-', "_"));
                }
            }
        }
        if !fact.alias.is_empty() && fact.alias != "." && fact.alias != "_" {
            self.go_qualifiers.insert(fact.alias.clone());
        }
        self.go_dot_import |= fact.flags.contains("dot");
        self.java_static_wildcard |=
            fact.flags.contains("static") && fact.flags.contains("wildcard");
        self.csharp_static |= fact.flags.contains("static");
    }

    fn python_allows(&self, qualifier: &str) -> bool {
        self.python_prefixes
            .iter()
            .any(|prefix| usage_matches_prefix(qualifier, prefix))
    }

    fn typescript_allows(&self, qualifier: &str) -> bool {
        self.typescript_aliases
            .iter()
            .any(|alias| usage_matches_prefix(qualifier, alias))
    }

    fn java_type_allows(&self, qualifier: &str) -> bool {
        first_component_uppercase(qualifier) || self.java_imported_types.contains(qualifier)
    }

    fn csharp_member_allows(&self, qualifier: &str) -> bool {
        first_component_uppercase(qualifier) || self.csharp_aliases.contains(qualifier)
    }
}

fn definition_start_line(language: &str, node: Node<'_>) -> usize {
    if matches!(language, "java" | "csharp")
        && let Some(name) = node.child_by_field_name("name")
    {
        return name.start_position().row + 1;
    }
    node.start_position().row + 1
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !value.is_empty() && !values.contains(&value) {
        values.push(value);
    }
}

fn collect_typescript_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>, state: &FactState) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "import_statement" => {
            let require_clause = child(node, "import_require_clause");
            let source = node.child_by_field_name("source").or_else(|| {
                require_clause.and_then(|require| require.child_by_field_name("source"))
            });
            let Some(source) = source else {
                return;
            };
            let module = unquoted(text(source, src));
            if module.is_empty() {
                return;
            }
            let type_only = text(node, src).trim_start().starts_with("import type");
            let type_flags = if type_only { "type" } else { "" };
            out.push(fact("import", &module, "", "", "", type_flags, line));
            if let Some(clause) = child(node, "import_clause") {
                let mut cursor = clause.walk();
                for part in clause.named_children(&mut cursor) {
                    match part.kind() {
                        "identifier" => {
                            let alias = text(part, src);
                            out.push(fact(
                                "import",
                                &module,
                                "default",
                                alias,
                                "",
                                if type_only { "default,type" } else { "default" },
                                line,
                            ));
                        }
                        "namespace_import" => {
                            if let Some(alias) = descendant(part, "identifier") {
                                out.push(fact(
                                    "import",
                                    &module,
                                    "*",
                                    text(alias, src),
                                    "",
                                    if type_only {
                                        "namespace,type"
                                    } else {
                                        "namespace"
                                    },
                                    line,
                                ));
                            }
                        }
                        "named_imports" => {
                            let mut import_cursor = part.walk();
                            for specifier in part.named_children(&mut import_cursor) {
                                if specifier.kind() != "import_specifier" {
                                    continue;
                                }
                                let Some(name) = specifier.child_by_field_name("name") else {
                                    continue;
                                };
                                let alias = specifier
                                    .child_by_field_name("alias")
                                    .map(|node| text(node, src))
                                    .unwrap_or_default();
                                out.push(fact(
                                    "import",
                                    &module,
                                    text(name, src),
                                    alias,
                                    "",
                                    type_flags,
                                    line,
                                ));
                            }
                        }
                        _ => (),
                    }
                }
            }
            if let Some(require) = child(node, "import_require_clause")
                && let Some(alias) = descendant(require, "identifier")
            {
                out.push(fact(
                    "import",
                    &module,
                    "*",
                    text(alias, src),
                    "",
                    "namespace,require",
                    line,
                ));
            }
        }
        "export_statement" => {
            let module = node
                .child_by_field_name("source")
                .map(|source| unquoted(text(source, src)))
                .unwrap_or_default();
            if !module.is_empty() {
                out.push(fact("export", &module, "", "", "", "", line));
            }
            if let Some(clause) = child(node, "export_clause") {
                let mut cursor = clause.walk();
                for specifier in clause.named_children(&mut cursor) {
                    if specifier.kind() != "export_specifier" {
                        continue;
                    }
                    let Some(name) = specifier.child_by_field_name("name") else {
                        continue;
                    };
                    let alias = specifier
                        .child_by_field_name("alias")
                        .map(|node| text(node, src))
                        .unwrap_or_default();
                    out.push(fact(
                        "export",
                        &module,
                        text(name, src),
                        alias,
                        "",
                        "",
                        line,
                    ));
                }
            } else if !module.is_empty() {
                out.push(fact("export", &module, "*", "", "", "wildcard", line));
            }
            if module.is_empty() && text(node, src).starts_with("export default") {
                let actual = node
                    .child_by_field_name("declaration")
                    .and_then(|declaration| declaration.child_by_field_name("name"))
                    .map(|name| text(name, src))
                    .unwrap_or_default();
                out.push(fact("export", "", "default", actual, "", "default", line));
            }
        }
        "call_expression" => {
            let Some(function) = node.child_by_field_name("function") else {
                return;
            };
            let mechanism = match function.kind() {
                "import" => "dynamic",
                "identifier" if text(function, src) == "require" => "require",
                _ => return,
            };
            if let Some(module) = node
                .child_by_field_name("arguments")
                .and_then(|arguments| first_string_content(arguments, src))
            {
                out.push(fact("import", &module, "", "", "", mechanism, line));
                if let Some(declarator) = ancestor(node, "variable_declarator")
                    && let Some(name) = declarator.child_by_field_name("name")
                {
                    match name.kind() {
                        "identifier" => {
                            out.push(fact(
                                "import",
                                &module,
                                "*",
                                text(name, src),
                                "",
                                if mechanism == "require" {
                                    "namespace,require"
                                } else {
                                    "namespace,dynamic"
                                },
                                line,
                            ));
                        }
                        "object_pattern" => {
                            let mut cursor = name.walk();
                            for part in name.named_children(&mut cursor) {
                                match part.kind() {
                                    "shorthand_property_identifier_pattern" => {
                                        let leaf = text(part, src);
                                        out.push(fact(
                                            "import", &module, leaf, "", "", mechanism, line,
                                        ));
                                    }
                                    "pair_pattern" => {
                                        if let Some(property) =
                                            descendant(part, "property_identifier")
                                        {
                                            let alias = part
                                                .named_child(1)
                                                .map(|node| text(node, src))
                                                .unwrap_or_default();
                                            out.push(fact(
                                                "import",
                                                &module,
                                                text(property, src),
                                                alias,
                                                "",
                                                mechanism,
                                                line,
                                            ));
                                        }
                                    }
                                    _ => (),
                                }
                            }
                        }
                        _ => (),
                    }
                }
            }
        }
        "member_expression" => {
            let Some(object) = node.child_by_field_name("object") else {
                return;
            };
            if object.kind() != "identifier" {
                return;
            }
            let Some(property) = node.child_by_field_name("property") else {
                return;
            };
            let qualifier = text(object, src);
            if !state.typescript_allows(qualifier) {
                return;
            }
            let leaf = text(property, src);
            out.push(fact(
                "usage",
                format!("{qualifier}.{leaf}"),
                leaf,
                "",
                qualifier,
                "member",
                line,
            ));
        }
        _ => (),
    }
}

fn collect_python_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>, state: &FactState) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "import_statement" => {
            let mut cursor = node.walk();
            for imported in node.children_by_field_name("name", &mut cursor) {
                let (module, alias) = if imported.kind() == "aliased_import" {
                    (
                        imported.child_by_field_name("name"),
                        imported
                            .child_by_field_name("alias")
                            .map(|node| text(node, src))
                            .unwrap_or_default(),
                    )
                } else {
                    (Some(imported), "")
                };
                if let Some(module) = module {
                    out.push(fact("import", text(module, src), "", alias, "", "", line));
                }
            }
        }
        "import_from_statement" => {
            let Some(module_node) = node.child_by_field_name("module_name") else {
                return;
            };
            let module = text(module_node, src);
            out.push(fact("import", module, "", "", "", "", line));
            let mut cursor = node.walk();
            for imported in node.children_by_field_name("name", &mut cursor) {
                let (name, alias) = if imported.kind() == "aliased_import" {
                    (
                        imported.child_by_field_name("name"),
                        imported
                            .child_by_field_name("alias")
                            .map(|node| text(node, src))
                            .unwrap_or_default(),
                    )
                } else {
                    (Some(imported), "")
                };
                if let Some(name) = name {
                    out.push(fact("import", module, text(name, src), alias, "", "", line));
                }
            }
            if descendant(node, "wildcard_import").is_some() {
                out.push(fact("import", module, "*", "", "", "wildcard", line));
            }
        }
        "attribute" => {
            let Some(object) = node.child_by_field_name("object") else {
                return;
            };
            if !matches!(object.kind(), "identifier" | "attribute") {
                return;
            }
            let qualifier = text(object, src);
            if qualifier == "self"
                || qualifier == "cls"
                || qualifier.starts_with("self.")
                || qualifier.starts_with("cls.")
                || !state.python_allows(qualifier)
            {
                return;
            }
            let leaf = node
                .child_by_field_name("attribute")
                .map(|node| text(node, src))
                .unwrap_or_default();
            if !leaf.is_empty() {
                out.push(fact(
                    "usage",
                    format!("{qualifier}.{leaf}"),
                    leaf,
                    "",
                    qualifier,
                    "attribute",
                    line,
                ));
            }
        }
        _ => (),
    }
}

#[derive(Debug)]
struct RustUseFact {
    module: String,
    leaf: String,
    alias: String,
    flags: &'static str,
}

fn push_rust_use_path(
    prefix: &str,
    raw: String,
    leaf_allowed: bool,
    alias: &str,
    out: &mut Vec<RustUseFact>,
) {
    let full = rust_join(prefix, &raw);
    if full.is_empty() || full == "self" {
        return;
    }
    if leaf_allowed
        && let Some((module, leaf)) = full.rsplit_once("::")
        && !matches!(leaf, "self" | "super" | "crate")
    {
        if !module.is_empty() {
            out.push(RustUseFact {
                module: module.to_owned(),
                leaf: String::new(),
                alias: String::new(),
                flags: "",
            });
        }
        out.push(RustUseFact {
            module: module.to_owned(),
            leaf: leaf.to_owned(),
            alias: alias.to_owned(),
            flags: "",
        });
    } else {
        out.push(RustUseFact {
            module: full,
            leaf: String::new(),
            alias: alias.to_owned(),
            flags: "",
        });
    }
}

fn collect_rust_use_structured(
    node: Node<'_>,
    src: &str,
    prefix: &str,
    in_list: bool,
    out: &mut Vec<RustUseFact>,
) {
    match node.kind() {
        "use_as_clause" => {
            let mut cursor = node.walk();
            let children: Vec<_> = node.named_children(&mut cursor).collect();
            let Some(path) = children.first().copied() else {
                return;
            };
            let alias = children
                .last()
                .filter(|last| Some(*last) != children.first() && last.kind() == "identifier")
                .map(|node| text(*node, src))
                .unwrap_or_default();
            if matches!(path.kind(), "scoped_use_list" | "use_list") {
                collect_rust_use_structured(path, src, prefix, in_list, out);
            } else {
                push_rust_use_path(
                    prefix,
                    rust_compact_path(path, src),
                    in_list || path.kind() == "scoped_identifier",
                    alias,
                    out,
                );
            }
        }
        "scoped_use_list" => {
            let mut cursor = node.walk();
            let children: Vec<_> = node.named_children(&mut cursor).collect();
            let Some(path) = children
                .iter()
                .copied()
                .find(|child| child.kind() != "use_list")
            else {
                return;
            };
            let base = rust_join(prefix, &rust_compact_path(path, src));
            if !base.is_empty() && base != "self" {
                out.push(RustUseFact {
                    module: base.clone(),
                    leaf: String::new(),
                    alias: String::new(),
                    flags: "",
                });
            }
            if let Some(list) = children
                .iter()
                .copied()
                .find(|child| child.kind() == "use_list")
            {
                let mut list_cursor = list.walk();
                for child in list.named_children(&mut list_cursor) {
                    collect_rust_use_structured(child, src, &base, true, out);
                }
            }
        }
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_rust_use_structured(child, src, prefix, true, out);
            }
        }
        "use_wildcard" => {
            let raw = rust_compact_path(node, src);
            let raw = raw
                .strip_suffix("::*")
                .or_else(|| raw.strip_suffix('*'))
                .unwrap_or(&raw);
            let full = rust_join(prefix, raw);
            if !full.is_empty() {
                out.push(RustUseFact {
                    module: full,
                    leaf: "*".to_owned(),
                    alias: String::new(),
                    flags: "wildcard",
                });
            }
        }
        "scoped_identifier" | "identifier" | "crate" | "self" | "super" => {
            if node.kind() == "self" && !prefix.is_empty() {
                out.push(RustUseFact {
                    module: prefix.to_owned(),
                    leaf: String::new(),
                    alias: String::new(),
                    flags: "",
                });
            } else {
                push_rust_use_path(
                    prefix,
                    rust_compact_path(node, src),
                    in_list || node.kind() == "scoped_identifier",
                    "",
                    out,
                );
            }
        }
        _ => (),
    }
}

fn collect_rust_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "use_declaration" => {
            let Some(argument) = node.child_by_field_name("argument") else {
                return;
            };
            let kind = if text(node, src).starts_with("pub") {
                "export"
            } else {
                "import"
            };
            let mut uses = Vec::new();
            collect_rust_use_structured(argument, src, "", false, &mut uses);
            for row in uses {
                out.push(fact(
                    kind, row.module, row.leaf, row.alias, "", row.flags, line,
                ));
            }
        }
        "mod_item" if node.child_by_field_name("body").is_none() => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push(fact(
                    "import",
                    format!("self::{}", text(name, src)),
                    "",
                    "",
                    "",
                    "module",
                    line,
                ));
            }
        }
        "scoped_identifier" if !has_ancestor(node, &["use_declaration"]) => {
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == "scoped_identifier")
            {
                return;
            }
            let full = compact_text(node, src);
            if let Some((qualifier, leaf)) = full.rsplit_once("::") {
                out.push(fact("usage", &full, leaf, "", qualifier, "path", line));
            }
        }
        _ => (),
    }
}

fn collect_go_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>, state: &FactState) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "package_clause" => {
            if let Some(name) = descendant(node, "package_identifier") {
                out.push(fact(
                    "context",
                    text(name, src),
                    "",
                    "",
                    "",
                    "package",
                    line,
                ));
            }
        }
        "import_spec" => {
            let Some(path) = node.child_by_field_name("path") else {
                return;
            };
            let module = unquoted(text(path, src));
            let alias_node = node.child_by_field_name("name");
            let alias = alias_node.map(|node| text(node, src)).unwrap_or_default();
            let flags = match alias_node.map(|node| node.kind()).unwrap_or_default() {
                "dot" => "dot",
                "blank_identifier" => "blank",
                _ => "",
            };
            out.push(fact("import", module, "", alias, "", flags, line));
        }
        "call_expression" if state.go_dot_import => {
            if let Some(function) = node
                .child_by_field_name("function")
                .filter(|function| function.kind() == "identifier")
            {
                let leaf = text(function, src);
                if leaf.chars().next().is_some_and(char::is_uppercase) {
                    out.push(fact("usage", leaf, leaf, "", "", "dot", line));
                }
            }
        }
        "selector_expression" => {
            let Some(operand) = node.child_by_field_name("operand") else {
                return;
            };
            if operand.kind() != "identifier" {
                return;
            }
            let Some(field) = node.child_by_field_name("field") else {
                return;
            };
            let qualifier = text(operand, src);
            if !state.go_qualifiers.contains(qualifier) {
                return;
            }
            let leaf = text(field, src);
            out.push(fact(
                "usage",
                format!("{qualifier}.{leaf}"),
                leaf,
                "",
                qualifier,
                "selector",
                line,
            ));
        }
        _ => (),
    }
}

fn parse_java_import(node: Node<'_>, src: &str) -> Option<(String, String, String)> {
    let mut raw = text(node, src).trim().trim_end_matches(';').to_owned();
    for prefix in ["import", "static"] {
        raw = raw.trim_start().to_owned();
        if let Some(rest) = raw.strip_prefix(prefix) {
            raw = rest.trim_start().to_owned();
        }
    }
    let wildcard = raw.ends_with(".*");
    if wildcard {
        raw.truncate(raw.len().saturating_sub(2));
    }
    let (module, leaf) = if wildcard {
        (raw.as_str(), "")
    } else {
        dotted_tail(&raw)
    };
    let flags = match (wildcard, text(node, src).contains(" static ")) {
        (true, true) => "static,wildcard",
        (true, false) => "wildcard",
        (false, true) => "static",
        _ => "",
    };
    (!raw.is_empty()).then(|| (module.to_owned(), leaf.to_owned(), flags.to_owned()))
}

fn collect_java_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>, state: &FactState) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "package_declaration" => {
            if let Some(name) = node.named_child(0) {
                out.push(fact(
                    "context",
                    dotted_text(name, src),
                    "",
                    "",
                    "",
                    "package",
                    line,
                ));
            }
        }
        "import_declaration" => {
            if let Some((module, leaf, flags)) = parse_java_import(node, src) {
                out.push(fact("import", module, leaf, "", "", flags, line));
            }
        }
        "type_identifier"
            if !has_ancestor(node, &["import_declaration", "package_declaration"]) =>
        {
            let name = text(node, src);
            if name.chars().next().is_some_and(char::is_uppercase) {
                out.push(fact("usage", name, name, "", "", "type", line));
            }
        }
        "scoped_identifier"
            if !has_ancestor(node, &["import_declaration", "package_declaration"]) =>
        {
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == "scoped_identifier")
            {
                return;
            }
            let full = dotted_text(node, src);
            if let Some((qualifier, leaf)) = full.rsplit_once('.')
                && state.java_type_allows(qualifier)
            {
                out.push(fact("usage", &full, leaf, "", qualifier, "qualified", line));
            }
        }
        "method_invocation" => {
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            let leaf = text(name, src);
            let qualifier = node
                .child_by_field_name("object")
                .map(|object| dotted_text(object, src))
                .unwrap_or_default();
            let allowed = if qualifier.is_empty() {
                state.java_static_wildcard
            } else {
                state.java_type_allows(&qualifier)
            };
            if !allowed {
                return;
            }
            let specifier = if qualifier.is_empty() {
                leaf.to_owned()
            } else {
                format!("{qualifier}.{leaf}")
            };
            out.push(fact(
                "usage", specifier, leaf, "", qualifier, "method", line,
            ));
        }
        _ => (),
    }
}

fn php_use_clause(
    clause: Node<'_>,
    src: &str,
    prefix: &str,
    inherited_type: &str,
    out: &mut Vec<Fact>,
) {
    if clause.kind() != "namespace_use_clause" {
        return;
    }
    let name_node = descendant(clause, "qualified_name").or_else(|| descendant(clause, "name"));
    let Some(name_node) = name_node else {
        return;
    };
    let local = dotted_text(name_node, src);
    let full = if !prefix.is_empty() && !local.contains('.') {
        format!("{prefix}.{local}")
    } else {
        local
    };
    let alias = clause
        .child_by_field_name("alias")
        .map(|node| text(node, src))
        .unwrap_or_default();
    let type_flags = clause
        .child_by_field_name("type")
        .map(|node| text(node, src))
        .unwrap_or_else(|| inherited_type);
    let (module, leaf) = dotted_tail(&full);
    out.push(fact(
        "import",
        module,
        leaf,
        alias,
        "",
        type_flags,
        clause.start_position().row + 1,
    ));
}

fn collect_php_use(node: Node<'_>, src: &str, out: &mut Vec<Fact>) {
    let prefix = child(node, "namespace_name")
        .map(|name| dotted_text(name, src))
        .unwrap_or_default();
    let inherited_type = node
        .child_by_field_name("type")
        .map(|node| text(node, src))
        .unwrap_or_default();
    let mut clauses = Vec::new();
    descendants(node, "namespace_use_clause", &mut clauses);
    for clause in clauses {
        php_use_clause(clause, src, &prefix, inherited_type, out);
    }
}

fn collect_php_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "namespace_definition" => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push(fact(
                    "context",
                    dotted_text(name, src),
                    "",
                    "",
                    "",
                    "namespace",
                    line,
                ));
            }
        }
        "namespace_use_declaration" => collect_php_use(node, src, out),
        "include_expression"
        | "include_once_expression"
        | "require_expression"
        | "require_once_expression" => {
            if let Some(path) = first_string_content(node, src) {
                let flags = if node.kind().starts_with("include") {
                    "include"
                } else {
                    "require"
                };
                out.push(fact("import", path, "", "", "", flags, line));
            }
        }
        "object_creation_expression" => {
            let mut cursor = node.walk();
            let name = node
                .named_children(&mut cursor)
                .find(|child| matches!(child.kind(), "name" | "qualified_name" | "relative_name"));
            if let Some(name) = name {
                let full = dotted_text(name, src);
                let (_, leaf) = dotted_tail(&full);
                out.push(fact("usage", &full, leaf, "", "", "object", line));
            }
        }
        "scoped_call_expression" | "scoped_property_access_expression" => {
            let scope = node
                .child_by_field_name("scope")
                .map(|node| dotted_text(node, src));
            let name = node.child_by_field_name("name").map(|node| text(node, src));
            if let (Some(scope), Some(leaf)) = (scope, name) {
                out.push(fact(
                    "usage",
                    format!("{scope}.{leaf}"),
                    leaf,
                    "",
                    scope,
                    "scoped",
                    line,
                ));
            }
        }
        _ => (),
    }
}

fn without_type_arguments(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => (),
        }
    }
    out
}

fn parse_csharp_using(node: Node<'_>, src: &str) -> Option<(String, String, String, String)> {
    let mut raw = text(node, src)
        .trim()
        .trim_end_matches(';')
        .trim()
        .to_owned();
    if let Some(rest) = raw.strip_prefix("global") {
        raw = rest.trim_start().to_owned();
    }
    if let Some(rest) = raw.strip_prefix("using") {
        raw = rest.trim_start().to_owned();
    }
    let mut flags = String::new();
    if let Some(rest) = raw.strip_prefix("static") {
        raw = rest.trim_start().to_owned();
        flags = "static".to_owned();
    }
    let (alias, target) = if let Some((alias, target)) = raw.split_once('=') {
        (alias.trim().to_owned(), target.trim().to_owned())
    } else {
        (String::new(), raw)
    };
    if target.is_empty() {
        return None;
    }
    let leaf = if alias.is_empty() {
        String::new()
    } else {
        dotted_tail(&target).1.to_owned()
    };
    Some((target, leaf, alias, flags))
}

fn collect_csharp_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>, state: &FactState) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "namespace_declaration" | "file_scoped_namespace_declaration" => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push(fact(
                    "context",
                    dotted_text(name, src),
                    "",
                    "",
                    "",
                    "namespace",
                    line,
                ));
            }
        }
        "using_directive" => {
            if let Some((target, leaf, alias, flags)) = parse_csharp_using(node, src) {
                out.push(fact("import", target, leaf, alias, "", flags, line));
            }
        }
        "object_creation_expression" => {
            if let Some(ty) = node.child_by_field_name("type") {
                let full = without_type_arguments(&compact_text(ty, src).replace("::", "."));
                if let Some(leaf) = rightmost_identifier(ty, src) {
                    let qualifier = full
                        .rsplit_once('.')
                        .map(|(prefix, _)| prefix)
                        .unwrap_or_default();
                    out.push(fact("usage", &full, leaf, "", qualifier, "object", line));
                }
            }
        }
        "base_list" => {
            let mut cursor = node.walk();
            for ty in node.named_children(&mut cursor) {
                if !matches!(
                    ty.kind(),
                    "identifier" | "generic_name" | "qualified_name" | "alias_qualified_name"
                ) {
                    continue;
                }
                let full = without_type_arguments(&dotted_text(ty, src).replace("::", "."));
                if let Some(leaf) = rightmost_identifier(ty, src) {
                    let qualifier = full
                        .rsplit_once('.')
                        .map(|(prefix, _)| prefix)
                        .unwrap_or_default();
                    out.push(fact("usage", &full, leaf, "", qualifier, "type", line));
                }
            }
        }
        "invocation_expression" => {
            let mut cursor = node.walk();
            if let Some(name) = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == "identifier")
                && state.csharp_static
            {
                let leaf = text(name, src);
                out.push(fact("usage", leaf, leaf, "", "", "method", line));
            }
        }
        "member_access_expression" => {
            let Some(expression) = node.child_by_field_name("expression") else {
                return;
            };
            if !matches!(
                expression.kind(),
                "identifier" | "qualified_name" | "generic_name"
            ) {
                return;
            }
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            let qualifier = dotted_text(expression, src);
            if !state.csharp_member_allows(&qualifier) {
                return;
            }
            let leaf = text(name, src);
            out.push(fact(
                "usage",
                format!("{qualifier}.{leaf}"),
                leaf,
                "",
                qualifier,
                "member",
                line,
            ));
        }
        _ => (),
    }
}

fn collect_ruby_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "call" => {
            let method = node
                .child_by_field_name("method")
                .map(|node| text(node, src));
            if matches!(method, Some("require" | "require_relative"))
                && node.child_by_field_name("receiver").is_none()
                && let Some(path) = first_string_content(node, src)
            {
                let flags = if method == Some("require_relative") {
                    "relative"
                } else {
                    ""
                };
                out.push(fact("import", path, "", "", "", flags, line));
            }
            if let (Some(receiver), Some(leaf)) = (node.child_by_field_name("receiver"), method)
                && !matches!(leaf, "require" | "require_relative")
            {
                let qualifier = compact_text(receiver, src).replace("::", ".");
                if !first_component_uppercase(&qualifier) {
                    return;
                }
                out.push(fact(
                    "usage",
                    format!("{qualifier}.{leaf}"),
                    leaf,
                    "",
                    qualifier,
                    "method",
                    line,
                ));
            }
        }
        "scope_resolution" => {
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == "scope_resolution")
            {
                return;
            }
            let full = compact_text(node, src).replace("::", ".");
            if let Some((qualifier, leaf)) = full.rsplit_once('.') {
                out.push(fact("usage", &full, leaf, "", qualifier, "constant", line));
            }
        }
        "constant" => {
            if node.parent().is_some_and(|parent| {
                matches!(parent.kind(), "class" | "module")
                    && parent.child_by_field_name("name") == Some(node)
            }) {
                return;
            }
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == "scope_resolution")
            {
                return;
            }
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == "assignment")
            {
                return;
            }
            let name = text(node, src);
            out.push(fact("usage", name, name, "", "", "constant", line));
        }
        _ => (),
    }
}

fn collect_cpp_facts(node: Node<'_>, src: &str, out: &mut Vec<Fact>) {
    let line = node.start_position().row + 1;
    match node.kind() {
        "preproc_include" => {
            if let Some(path) = node.child_by_field_name("path") {
                let raw = text(path, src);
                let flags = if raw.trim_start().starts_with('<') {
                    "system"
                } else {
                    "quoted"
                };
                out.push(fact("import", unquoted(raw), "", "", "", flags, line));
            }
        }
        "namespace_definition" => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push(fact(
                    "context",
                    compact_text(name, src).replace("::", "."),
                    "",
                    "",
                    "",
                    "namespace",
                    line,
                ));
            }
        }
        "qualified_identifier"
            if !has_ancestor(node, &["preproc_include", "namespace_definition"]) =>
        {
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == "qualified_identifier")
                || has_ancestor(node, &["function_declarator"])
            {
                return;
            }
            let full = compact_text(node, src).replace("::", ".");
            if let Some((qualifier, leaf)) = full.rsplit_once('.') {
                let flags = if node
                    .child_by_field_name("name")
                    .is_some_and(|name| matches!(name.kind(), "type_identifier" | "template_type"))
                {
                    "type"
                } else {
                    "qualified"
                };
                out.push(fact("usage", &full, leaf, "", qualifier, flags, line));
            }
        }
        "call_expression" => {
            let Some(function) = node.child_by_field_name("function") else {
                return;
            };
            match function.kind() {
                "identifier" => {
                    let leaf = text(function, src);
                    out.push(fact("usage", leaf, leaf, "", "", "call", line));
                }
                "qualified_identifier" => {
                    let full = compact_text(function, src).replace("::", ".");
                    if let Some((qualifier, leaf)) = full.rsplit_once('.') {
                        out.push(fact("usage", &full, leaf, "", qualifier, "call", line));
                    }
                }
                _ => (),
            }
        }
        _ => (),
    }
}

fn ordered_evidence_tokens(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    evidence_lexical_tokens(text)
        .into_iter()
        .filter(|token| seen.insert(token.clone()))
        .collect()
}

fn add_ordered_tokens(
    weighted: &mut HashMap<String, f64>,
    tokens: &[String],
    weight: f64,
    limit: usize,
) {
    let mut added = 0;
    for token in tokens {
        if let Some(old) = weighted.get_mut(token) {
            *old = (*old).max(weight);
            continue;
        }
        if added == limit {
            break;
        }
        weighted.insert(token.clone(), weight);
        added += 1;
    }
}

fn add_round_robin_tokens(
    weighted: &mut HashMap<String, f64>,
    chunks: &[Vec<String>],
    weight: f64,
    limit: usize,
) {
    let mut positions = vec![0; chunks.len()];
    let mut added = 0;
    while added < limit {
        let mut progressed = false;
        for (index, chunk) in chunks.iter().enumerate() {
            while positions[index] < chunk.len() && weighted.contains_key(&chunk[positions[index]])
            {
                positions[index] += 1;
            }
            if positions[index] == chunk.len() {
                continue;
            }
            weighted.insert(chunk[positions[index]].clone(), weight);
            positions[index] += 1;
            added += 1;
            progressed = true;
            if added == limit {
                break;
            }
        }
        if !progressed {
            break;
        }
    }
}

fn evidence_node(node: Node<'_>) -> Node<'_> {
    node.parent()
        .filter(|parent| parent.kind() == "template_declaration")
        .unwrap_or(node)
}

fn evidence_terms(node: Node, src: &str, kind: &str) -> String {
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
    // The first few hundred bytes usually contain the signature and the most
    // important setup. Callable behavior can be split across a much larger
    // body, though, so sample bounded windows deeper into the implementation
    // instead of pretending the first 900 bytes describe the whole definition.
    // The fixed quotas below keep the index memory bounded at the same maximum
    // of 48 postings per definition while reserving space for those later
    // behavioral terms.
    let scan_limit = match kind {
        "function" | "method" | "macro" | "mixin" => 4096,
        "class" | "struct" | "trait" | "interface" | "enum" | "impl" | "module" | "component"
        | "contract" => 2048,
        _ => 1200,
    };
    let mut end = (start + scan_limit).min(node.end_byte());
    while end > start && !src.is_char_boundary(end) {
        end -= 1;
    }
    let mut lead_end = (start + 320).min(end);
    while lead_end > start && !src.is_char_boundary(lead_end) {
        lead_end -= 1;
    }
    let mut shallow_end = (start + 1200).min(end);
    while shallow_end > lead_end && !src.is_char_boundary(shallow_end) {
        shallow_end -= 1;
    }
    let leading = &src[start..lead_end];
    let shallow = &src[lead_end..shallow_end];
    let deep = &src[shallow_end..end];

    let scanned = &src[start..end];
    let inline_comment_chunks: Vec<Vec<String>> = scanned
        .lines()
        .filter(|line| comment_line(line))
        .map(ordered_evidence_tokens)
        .filter(|tokens| !tokens.is_empty())
        .collect();
    let comment_tokens = ordered_evidence_tokens(&comments);
    let leading_tokens = ordered_evidence_tokens(leading);
    let shallow_tokens = ordered_evidence_tokens(shallow);
    let mut deep_chunks = Vec::new();
    if !deep.is_empty() {
        let chunk_count = (deep.len() / 1024 + 1).clamp(1, 4);
        let mut chunk_start = 0;
        for index in 1..=chunk_count {
            let mut chunk_end = if index == chunk_count {
                deep.len()
            } else {
                deep.len() * index / chunk_count
            };
            while chunk_end > chunk_start && !deep.is_char_boundary(chunk_end) {
                chunk_end -= 1;
            }
            if chunk_end > chunk_start {
                deep_chunks.push(ordered_evidence_tokens(&deep[chunk_start..chunk_end]));
            }
            chunk_start = chunk_end;
        }
    }

    let mut weighted: HashMap<String, f64> = HashMap::new();
    // Reserve representation for each evidence layer first. Unused capacity is
    // then filled in priority order so small definitions still retain the same
    // maximum lexical detail they had before.
    add_ordered_tokens(&mut weighted, &comment_tokens, 2.0, 10);
    add_ordered_tokens(&mut weighted, &leading_tokens, 1.2, 14);
    add_round_robin_tokens(&mut weighted, &inline_comment_chunks, 1.4, 14);
    add_ordered_tokens(&mut weighted, &shallow_tokens, 0.6, 4);
    let deep_quota = 6usize;
    add_round_robin_tokens(&mut weighted, &deep_chunks, 0.45, deep_quota);
    if weighted.len() < 48 {
        let remaining = 48 - weighted.len();
        add_round_robin_tokens(&mut weighted, &deep_chunks, 0.45, remaining);
    }
    if weighted.len() < 48 {
        let remaining = 48 - weighted.len();
        add_round_robin_tokens(&mut weighted, &inline_comment_chunks, 1.4, remaining);
    }
    for (tokens, weight) in [
        (&comment_tokens, 2.0),
        (&leading_tokens, 1.2),
        (&shallow_tokens, 0.6),
    ] {
        if weighted.len() >= 48 {
            break;
        }
        let remaining = 48 - weighted.len();
        add_ordered_tokens(&mut weighted, tokens, weight, remaining);
    }

    let mut terms: Vec<(String, f64)> = weighted.into_iter().collect();
    terms.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    terms.truncate(48);
    let encoded: Vec<String> = terms
        .into_iter()
        .map(|(token, weight)| format!("{token}:{weight}"))
        .collect();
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

fn blank_preserving_lines(bytes: &mut [u8], start: usize, end: usize) {
    let limit = end.min(bytes.len());
    for byte in &mut bytes[start..limit] {
        if *byte != b'\n' && *byte != b'\r' {
            *byte = b' ';
        }
    }
}

fn cpp_macro_parse_source(src: &str) -> Option<String> {
    let bytes = src.as_bytes();
    let mut out = bytes.to_vec();
    let mut replacements = Vec::new();
    let mut index = 0;
    let mut line_comment = false;
    let mut block_comment = false;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut preprocessor_line = false;
    let mut line_start = true;
    while index < bytes.len() {
        let byte = bytes[index];
        if line_comment {
            if byte == b'\n' {
                line_comment = false;
                line_start = true;
            }
            index += 1;
            continue;
        }
        if block_comment {
            if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                block_comment = false;
                index += 2;
            } else {
                if byte == b'\n' {
                    line_start = true;
                }
                index += 1;
            }
            continue;
        }
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == active {
                quote = None;
            }
            if byte == b'\n' {
                line_start = true;
            }
            index += 1;
            continue;
        }
        if byte == b'\n' {
            preprocessor_line = false;
            line_start = true;
            index += 1;
            continue;
        }
        if line_start && byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        if line_start {
            preprocessor_line = byte == b'#';
            line_start = false;
        }
        if preprocessor_line {
            index += 1;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            line_comment = true;
            index += 2;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            block_comment = true;
            index += 2;
            continue;
        }
        if matches!(byte, b'"' | b'\'') {
            quote = Some(byte);
            index += 1;
            continue;
        }
        if byte.is_ascii_uppercase() {
            let start = index;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let end = index;
            let token = &src[start..end];
            let upper_macro = token.len() >= 3
                && token.chars().all(|ch| !ch.is_ascii_lowercase())
                && (token.ends_with("_API")
                    || token.ends_with("_EXPORT")
                    || token.ends_with("_EXPORTS")
                    || token.contains("CONSTEXPR")
                    || token.contains("_VISIBILITY")
                    || token.contains("PRAGMA")
                    || token.contains("NO_UNIQUE_ADDRESS")
                    || token.starts_with("FMT_END_")
                    || token.starts_with("FMT_BEGIN_"));
            let mut lookahead = end;
            while lookahead < bytes.len() && matches!(bytes[lookahead], b' ' | b'\t') {
                lookahead += 1;
            }
            if bytes.get(lookahead) == Some(&b'(')
                && token.len() >= 3
                && token.chars().all(|ch| !ch.is_ascii_lowercase())
            {
                let mut depth = 0usize;
                let mut cursor = lookahead;
                let mut inner_quote: Option<u8> = None;
                let mut inner_escaped = false;
                while cursor < bytes.len() {
                    let current = bytes[cursor];
                    if let Some(active) = inner_quote {
                        if inner_escaped {
                            inner_escaped = false;
                        } else if current == b'\\' {
                            inner_escaped = true;
                        } else if current == active {
                            inner_quote = None;
                        }
                    } else {
                        match current {
                            b'"' | b'\'' => inner_quote = Some(current),
                            b'(' => depth += 1,
                            b')' => {
                                depth = depth.saturating_sub(1);
                                if depth == 0 {
                                    cursor += 1;
                                    break;
                                }
                            }
                            _ => (),
                        }
                    }
                    cursor += 1;
                }
                replacements.push((start, cursor));
            } else if upper_macro {
                replacements.push((start, end));
            }
            continue;
        }
        index += 1;
    }
    if replacements.is_empty() {
        return None;
    }
    for (start, end) in replacements {
        blank_preserving_lines(&mut out, start, end);
    }
    String::from_utf8(out).ok()
}

fn direct_identifier_before_parameters(node: Node<'_>) -> Option<Node<'_>> {
    let mut result = None;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind().contains("parameter") {
            break;
        }
        if child.kind() == "identifier" || child.kind() == "simple_identifier" {
            result = Some(child);
        }
    }
    result
}

fn dart_signature_name(node: Node<'_>) -> Option<Node<'_>> {
    for kind in [
        "factory_constructor_signature",
        "constructor_signature",
        "getter_signature",
        "setter_signature",
        "function_signature",
    ] {
        if let Some(signature) = descendant(node, kind)
            && let Some(name) = direct_identifier_before_parameters(signature)
        {
            return Some(name);
        }
    }
    None
}

fn kotlin_class_kind(node: Node<'_>, src: &str) -> &'static str {
    let declaration = text(node, src).trim_start();
    let modifier = node
        .named_child(0)
        .filter(|child| child.kind() == "modifiers")
        .and_then(|modifiers| modifiers.named_child(0))
        .map(|modifier| text(modifier, src));
    if modifier == Some("enum") {
        "enum"
    } else if modifier == Some("annotation") || declaration.starts_with("interface") {
        "interface"
    } else {
        "class"
    }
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
    if matches!(id, "c" | "cpp" | "objc")
        && matches!(
            k,
            "class_specifier" | "struct_specifier" | "union_specifier" | "enum_specifier"
        )
        && n.child_by_field_name("body").is_none()
    {
        return None;
    }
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
        ("javascript" | "typescript" | "tsx", "function_signature") => (
            if method == "method" {
                "method_signature"
            } else {
                "function_signature"
            },
            name()?,
        ),
        ("javascript" | "typescript" | "tsx", "public_field_definition" | "field_definition")
            if matches!(
                field("value")?.kind(),
                "arrow_function" | "function_expression"
            ) =>
        {
            ("method", name().or_else(|| field("property"))?)
        }
        ("go", "const_spec") if owner.is_none() => ("constant", first()?),
        ("go", "var_spec") if owner.is_none() => ("variable", first()?),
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
            (
                if method == "method" {
                    "method_signature"
                } else {
                    "function_signature"
                },
                declarator(n)?,
            )
        }
        ("c" | "cpp" | "objc", "type_definition") => ("type_alias", declarator(n)?),
        (_, "preproc_def" | "preproc_function_def") => ("macro", name()?),
        ("kotlin", "class_declaration") => (kotlin_class_kind(n, src), first()?),
        ("kotlin", "type_alias") => ("type_alias", first()?),
        ("kotlin", "property_declaration") if owner.is_none() => {
            let declaration = text(n, src);
            let kind =
                if declaration.trim_start().starts_with("var ") || declaration.contains(" var ") {
                    "variable"
                } else {
                    "constant"
                };
            (kind, child(n, "variable_declaration")?.named_child(0)?)
        }
        ("swift", "class_declaration") => {
            let first_word = text(n, src).split_whitespace().next().unwrap_or_default();
            (
                match first_word {
                    "struct" => "struct",
                    "enum" => "enum",
                    "extension" => "impl",
                    "actor" => "class",
                    _ => "class",
                },
                child(n, "type_identifier").or_else(|| descendant(n, "type_identifier"))?,
            )
        }
        ("swift", "protocol_declaration") => ("interface", child(n, "type_identifier")?),
        ("swift", "function_declaration" | "protocol_function_declaration") => {
            (method, child(n, "simple_identifier")?)
        }
        ("swift", "protocol_property_declaration") => {
            ("property", descendant(n, "simple_identifier")?)
        }
        ("dart", "class_declaration" | "mixin_declaration") => (
            if k == "mixin_declaration" {
                "interface"
            } else {
                "class"
            },
            first()?,
        ),
        ("dart", "enum_declaration") => ("enum", first()?),
        ("dart", "extension_declaration") if first()?.kind() == "identifier" => ("impl", first()?),
        ("dart", "type_alias") => ("type_alias", first()?),
        ("dart", "method_declaration" | "function_declaration") => {
            (method, dart_signature_name(n)?)
        }
        ("dart", "declaration") if descendant(n, "constructor_signature").is_some() => {
            ("constructor", dart_signature_name(n)?)
        }
        ("dart", "static_final_declaration") if owner.is_none() => ("constant", first()?),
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
        (_, "interface_declaration" | "protocol_declaration" | "annotation_type_declaration") => {
            ("interface", name()?)
        }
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

fn ruby_attribute_accessors(node: Node<'_>, src: &str) -> Option<(&'static str, Vec<String>)> {
    if node.kind() != "call" || node.child_by_field_name("receiver").is_some() {
        return None;
    }
    let method = text(node.child_by_field_name("method")?, src);
    let attribute_kind = match method {
        "attr_reader" => "attr_reader",
        "attr_writer" => "attr_writer",
        "attr_accessor" => "attr_accessor",
        _ => return None,
    };
    let arguments = node.child_by_field_name("arguments")?;
    let mut names = Vec::new();
    let mut cursor = arguments.walk();
    for argument in arguments.named_children(&mut cursor) {
        if argument.kind() != "simple_symbol" {
            continue;
        }
        let name = text(argument, src).trim_start_matches(':').to_owned();
        if !name.is_empty() {
            names.push(name);
        }
    }
    (!names.is_empty()).then_some((attribute_kind, names))
}

fn normalize_scoped_definition(
    language: &str,
    raw_name: &str,
    parent: Option<String>,
) -> (String, Option<String>) {
    let separator = match language {
        "php" => "\\",
        "ruby" | "c" | "cpp" | "objc" => "::",
        _ => return (raw_name.to_owned(), parent),
    };
    let trimmed = raw_name.trim_start_matches(separator);
    let normalized = if language == "php" {
        trimmed.replace('\\', ".")
    } else {
        trimmed.replace("::", ".")
    };
    let Some((scope, leaf)) = normalized.rsplit_once('.') else {
        return (
            normalized,
            parent.map(|parent| parent.replace("::", ".").replace('\\', ".")),
        );
    };
    if leaf.is_empty() {
        return (normalized, parent);
    }
    let parent = parent.map(|parent| parent.replace("::", ".").replace('\\', "."));
    let qualified_scope = match parent {
        None => scope.to_owned(),
        Some(parent) if parent.is_empty() || scope == parent => scope.to_owned(),
        Some(parent) if scope.starts_with(&format!("{parent}.")) => scope.to_owned(),
        Some(parent) => format!("{parent}.{scope}"),
    };
    (leaf.to_owned(), Some(qualified_scope))
}

fn first_component_uppercase(value: &str) -> bool {
    value
        .split(['.', ':'])
        .next()
        .and_then(|part| part.chars().next())
        .is_some_and(char::is_uppercase)
}

fn usage_matches_prefix(value: &str, prefix: &str) -> bool {
    !prefix.is_empty()
        && value.len() >= prefix.len()
        && value.starts_with(prefix)
        && (value.len() == prefix.len() || value.as_bytes()[prefix.len()] == b'.')
}

fn finalize_facts(language: &str, facts: &mut Vec<Fact>) {
    let language = if matches!(language, "vue" | "svelte" | "astro" | "html") {
        "typescript"
    } else {
        language
    };
    let leaf_modules: HashSet<(&str, &str)> = facts
        .iter()
        .filter(|fact| matches!(fact.kind, "import" | "export") && !fact.leaf.is_empty())
        .map(|fact| (fact.kind, fact.specifier.as_str()))
        .collect();
    let keep_module_rows = facts
        .iter()
        .map(|fact| {
            !fact.leaf.is_empty()
                || !matches!(fact.kind, "import" | "export")
                || !leaf_modules.contains(&(fact.kind, fact.specifier.as_str()))
        })
        .collect::<Vec<_>>();
    let mut index = 0;
    facts.retain(|_| {
        let keep = keep_module_rows[index];
        index += 1;
        keep
    });
    let aliases: HashSet<String> = facts
        .iter()
        .filter(|fact| fact.kind == "import" && !fact.alias.is_empty())
        .map(|fact| fact.alias.clone())
        .collect();
    let python_prefixes: HashSet<String> = facts
        .iter()
        .filter(|fact| fact.kind == "import")
        .flat_map(|fact| {
            let mut values = Vec::new();
            if !fact.alias.is_empty() {
                values.push(fact.alias.clone());
            } else if !fact.leaf.is_empty() {
                values.push(fact.leaf.clone());
            }
            if !fact.specifier.is_empty() {
                values.push(fact.specifier.clone());
            }
            values
        })
        .collect();
    let go_qualifiers: HashSet<String> = facts
        .iter()
        .filter(|fact| fact.kind == "import")
        .filter_map(|fact| {
            if !fact.alias.is_empty() && fact.alias != "." && fact.alias != "_" {
                return Some(fact.alias.clone());
            }
            let mut parts: Vec<_> = fact.specifier.split('/').collect();
            let mut last = parts.pop()?;
            if last.len() > 1
                && last.starts_with('v')
                && last[1..].chars().all(|ch| ch.is_ascii_digit())
                && let Some(previous) = parts.pop()
            {
                last = previous;
            }
            (!last.is_empty()).then(|| last.replace('-', "_"))
        })
        .collect();
    let java_static_wildcard = facts.iter().any(|fact| {
        fact.kind == "import" && fact.flags.contains("static") && fact.flags.contains("wildcard")
    });
    let java_imported_types: HashSet<String> = facts
        .iter()
        .filter(|fact| fact.kind == "import" && !fact.leaf.is_empty() && fact.leaf != "*")
        .map(|fact| fact.leaf.clone())
        .collect();
    let csharp_static = facts
        .iter()
        .any(|fact| fact.kind == "import" && fact.flags.contains("static"));
    facts.retain(|fact| {
        if fact.kind != "usage" {
            return true;
        }
        match language {
            "typescript" | "tsx" | "javascript" => {
                usage_matches_prefix(&fact.qualifier, fact.qualifier.as_str())
                    && (aliases.contains(fact.qualifier.as_str())
                        || aliases
                            .iter()
                            .any(|alias| usage_matches_prefix(&fact.qualifier, alias)))
            }
            "python" => python_prefixes
                .iter()
                .any(|prefix| usage_matches_prefix(&fact.qualifier, prefix)),
            "rust" => fact.qualifier.starts_with("crate::"),
            "go" => go_qualifiers.contains(&fact.qualifier),
            "java" => match fact.flags.as_str() {
                "type" => true,
                "qualified" => {
                    first_component_uppercase(&fact.qualifier)
                        || java_imported_types.contains(fact.qualifier.as_str())
                }
                "method" => {
                    (!fact.qualifier.is_empty()
                        && (first_component_uppercase(&fact.qualifier)
                            || java_imported_types.contains(fact.qualifier.as_str())))
                        || (fact.qualifier.is_empty() && java_static_wildcard)
                }
                _ => false,
            },
            "csharp" => match fact.flags.as_str() {
                "object" | "type" => true,
                "member" => {
                    first_component_uppercase(&fact.qualifier)
                        || aliases.contains(fact.qualifier.as_str())
                }
                "method" => csharp_static,
                _ => false,
            },
            "ruby" => fact.flags == "constant" || first_component_uppercase(&fact.qualifier),
            // C/C++ includes do not name the symbols they make available, so
            // calls and qualified references are the only cross-file evidence.
            "c" | "cpp" | "objc" => true,
            // PHP usage extraction is already limited to object creation and
            // scoped references rather than every local method call.
            "php" => true,
            _ => true,
        }
    });
    // Repeated occurrences carry no additional dependency evidence: resolution
    // uses one fact per distinct lexical relationship and does not consume line
    // numbers. Keep the first occurrence for diagnostics while making storage
    // and insertion proportional to distinct evidence rather than file size.
    let keep = {
        let mut seen = HashSet::new();
        facts
            .iter()
            .map(|fact| {
                seen.insert((
                    fact.kind,
                    fact.specifier.as_str(),
                    fact.leaf.as_str(),
                    fact.alias.as_str(),
                    fact.qualifier.as_str(),
                    fact.flags.as_str(),
                ))
            })
            .collect::<Vec<_>>()
    };
    let mut index = 0;
    facts.retain(|_| {
        let keep = keep[index];
        index += 1;
        keep
    });
}

#[derive(Default)]
pub struct Parsers {
    languages: HashMap<&'static str, Parser>,
    pub facts: Vec<Fact>,
}

impl Parsers {
    pub fn extract(&mut self, lang: &'static Language, source: &str) -> Result<Vec<Symbol>> {
        self.facts.clear();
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
        if out
            .iter()
            .any(|symbol| matches!(symbol.kind, "function_signature" | "method_signature"))
        {
            let implementations: Vec<usize> = out
                .iter()
                .enumerate()
                .filter(|(_, symbol)| matches!(symbol.kind, "function" | "method"))
                .map(|(index, _)| index)
                .collect();
            let mut removed = HashSet::new();
            for (index, symbol) in out.iter().enumerate() {
                if !matches!(symbol.kind, "function_signature" | "method_signature") {
                    continue;
                }
                if implementations.iter().any(|implementation| {
                    let implementation = &out[*implementation];
                    implementation.parent == symbol.parent
                        && implementation.name == symbol.name
                        && implementation.start >= symbol.end
                }) {
                    removed.insert(index);
                }
            }
            let mut index = 0;
            out.retain(|_| {
                let keep = !removed.contains(&index);
                index += 1;
                keep
            });
        }
        for symbol in &mut out {
            symbol.kind = match symbol.kind {
                "function_signature" => "function",
                "method_signature" => "method",
                kind => kind,
            };
        }
        finalize_facts(lang.id, &mut self.facts);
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
        let parse_source;
        let parse_text = if matches!(lang.id, "c" | "cpp" | "objc") {
            parse_source = cpp_macro_parse_source(src);
            parse_source.as_deref().unwrap_or(src)
        } else {
            src
        };
        let tree = parser.parse(parse_text, None).context("Parse cancelled")?;
        let mut cursor = tree.walk();
        let mut scopes: Vec<(usize, &str, String)> = Vec::new();
        let mut type_names = HashSet::new();
        let mut php_file_namespace: Option<String> = None;
        let mut fact_state = FactState::default();
        'walk: loop {
            let n = cursor.node();
            let fact_start = self.facts.len();
            match lang.id {
                "typescript" | "tsx" | "javascript" => {
                    collect_typescript_facts(n, src, &mut self.facts, &fact_state)
                }
                "python" => collect_python_facts(n, src, &mut self.facts, &fact_state),
                "rust" => collect_rust_facts(n, src, &mut self.facts),
                "go" => collect_go_facts(n, src, &mut self.facts, &fact_state),
                "java" => collect_java_facts(n, src, &mut self.facts, &fact_state),
                "php" => collect_php_facts(n, src, &mut self.facts),
                "csharp" => collect_csharp_facts(n, src, &mut self.facts, &fact_state),
                "ruby" => collect_ruby_facts(n, src, &mut self.facts),
                "c" | "cpp" | "objc" => collect_cpp_facts(n, src, &mut self.facts),
                _ => (),
            }
            for fact in &self.facts[fact_start..] {
                fact_state.observe(fact);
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
            if lang.id == "ruby"
                && let Some((attribute_kind, names)) = ruby_attribute_accessors(n, src)
            {
                let parent = scopes.last().map(|s| s.2.clone());
                for name in names {
                    let mut generated = vec![name.clone()];
                    if matches!(attribute_kind, "attr_writer" | "attr_accessor") {
                        generated.push(format!("{name}="));
                    }
                    if attribute_kind == "attr_writer" {
                        generated.remove(0);
                    }
                    for method_name in generated {
                        out.push(Symbol {
                            name: method_name,
                            kind: "method",
                            parent: parent.clone(),
                            start: offset + n.start_position().row + 1,
                            end: offset + n.end_position().row + 1,
                            terms: evidence_terms(n, src, "method"),
                        });
                    }
                }
            }
            if let Some((kind, raw_name)) = definition(lang.id, n, src, scopes.last().map(|s| s.1))
            {
                let php_file_scoped_namespace = lang.id == "php"
                    && n.kind() == "namespace_definition"
                    && child(n, "compound_statement").is_none();
                let mut parent = if php_file_scoped_namespace {
                    None
                } else {
                    scopes.last().map(|s| s.2.clone())
                };
                if lang.id == "php"
                    && parent.is_none()
                    && !php_file_scoped_namespace
                    && let Some(namespace) = &php_file_namespace
                {
                    parent = Some(namespace.clone());
                }
                if lang.id == "go"
                    && let Some(receiver) = n.child_by_field_name("receiver")
                    && let Some(ty) = receiver
                        .named_child(0)
                        .and_then(|p| p.child_by_field_name("type"))
                {
                    parent = Some(text(ty, src).trim_start_matches('*').to_owned());
                }
                let (name, normalized_parent) =
                    normalize_scoped_definition(lang.id, raw_name, parent);
                parent = normalized_parent;
                let mut kind = kind;
                if matches!(kind, "class" | "struct" | "union" | "interface" | "enum") {
                    type_names.insert(name.clone());
                }
                if kind == "function"
                    && parent
                        .as_deref()
                        .and_then(|parent| parent.rsplit('.').next())
                        .is_some_and(|owner| type_names.contains(owner))
                {
                    kind = "method";
                }
                let qualified = parent
                    .as_ref()
                    .map_or_else(|| name.clone(), |p| format!("{p}.{name}"));
                if php_file_scoped_namespace {
                    php_file_namespace = Some(qualified.clone());
                }
                if matches!(lang.id, "java" | "php" | "csharp")
                    && matches!(kind, "class" | "interface" | "enum" | "struct")
                {
                    self.facts.push(fact(
                        "type",
                        "",
                        &name,
                        "",
                        "",
                        kind,
                        offset + definition_start_line(lang.id, n),
                    ));
                }
                if kind != "impl" {
                    out.push(Symbol {
                        name: name.to_owned(),
                        kind,
                        parent,
                        start: offset + definition_start_line(lang.id, n),
                        end: offset + n.end_position().row + 1,
                        terms: evidence_terms(evidence_node(n), src, kind),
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
