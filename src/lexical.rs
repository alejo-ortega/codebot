pub(crate) fn stem(token: &str) -> String {
    let mut token = token.to_string();
    if token.len() > 5 && token.ends_with("ies") {
        token.truncate(token.len() - 3);
        token.push('y');
    } else if token.len() >= 5 && token.ends_with("ing") {
        token.truncate(token.len() - 3);
        let mut chars = token.chars().rev();
        if chars.next() == chars.next() {
            token.pop();
        }
    } else if token.len() > 4 && token.ends_with("ed") {
        token.truncate(token.len() - 2);
    } else if token.len() > 3 && token.ends_with('s') && !token.ends_with("ss") {
        token.truncate(token.len() - 1);
    }
    if token.len() > 4 && token.ends_with('e') && !token.ends_with("ee") {
        token.truncate(token.len() - 1);
    }
    match token.as_str() {
        "sent" => "send".into(),
        "built" => "build".into(),
        "made" => "make".into(),
        _ => token,
    }
}

pub(crate) fn split_lexical(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut piece = String::new();
    let mut whole = String::new();
    let flush_piece = |piece: &mut String, tokens: &mut Vec<String>| {
        if !piece.is_empty() {
            tokens.push(std::mem::take(piece));
        }
    };
    for (i, ch) in chars.iter().enumerate() {
        if ch.is_alphanumeric() {
            let boundary = ch.is_uppercase()
                && !piece.is_empty()
                && (chars[i - 1].is_lowercase()
                    || chars[i - 1].is_numeric()
                    || (chars[i - 1].is_uppercase()
                        && chars.get(i + 1).is_some_and(|next| next.is_lowercase())));
            if boundary {
                flush_piece(&mut piece, &mut tokens);
            }
            piece.extend(ch.to_lowercase());
            whole.extend(ch.to_lowercase());
        } else {
            flush_piece(&mut piece, &mut tokens);
            if !whole.is_empty() {
                tokens.push(std::mem::take(&mut whole));
            }
        }
    }
    flush_piece(&mut piece, &mut tokens);
    if !whole.is_empty() {
        tokens.push(whole);
    }
    tokens.dedup();
    tokens
}

pub(crate) fn lexical_tokens(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = split_lexical(text)
        .iter()
        .map(|token| stem(token))
        .collect();
    tokens.retain(|token| token.chars().any(|c| c.is_alphabetic()) && token.len() > 1);
    tokens.dedup();
    tokens
}

pub(crate) const NATURAL_STOPWORDS: &[&str] = &[
    "a",
    "across",
    "an",
    "and",
    "are",
    "as",
    "at",
    "base",
    "based",
    "before",
    "by",
    "can",
    "class",
    "code",
    "codebase",
    "correct",
    "do",
    "does",
    "file",
    "files",
    "find",
    "for",
    "framework",
    "from",
    "function",
    "how",
    "implement",
    "implementation",
    "implemented",
    "in",
    "into",
    "is",
    "it",
    "method",
    "of",
    "on",
    "or",
    "re",
    "right",
    "show",
    "the",
    "their",
    "there",
    "to",
    "what",
    "when",
    "where",
    "which",
    "who",
    "why",
    "with",
    "without",
    "during",
];

const PROGRAM_STOPWORDS: &[&str] = &[
    "arg",
    "args",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "const",
    "continue",
    "def",
    "delete",
    "do",
    "elif",
    "else",
    "enum",
    "export",
    "extends",
    "extern",
    "false",
    "finally",
    "fn",
    "for",
    "foreach",
    "func",
    "function",
    "if",
    "impl",
    "implements",
    "import",
    "inline",
    "interface",
    "kwargs",
    "let",
    "loop",
    "mut",
    "new",
    "nil",
    "none",
    "null",
    "package",
    "param",
    "params",
    "private",
    "protected",
    "pub",
    "public",
    "ref",
    "return",
    "returns",
    "rtype",
    "self",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "throws",
    "trait",
    "true",
    "try",
    "type",
    "unsafe",
    "use",
    "using",
    "var",
    "void",
    "while",
    "yield",
];

pub(crate) fn natural_stopword(token: &str) -> bool {
    NATURAL_STOPWORDS.contains(&token)
}

pub(crate) fn evidence_lexical_tokens(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = split_lexical(text)
        .iter()
        .filter(|token| !natural_stopword(token) && !PROGRAM_STOPWORDS.contains(&token.as_str()))
        .map(|token| stem(token))
        .collect();
    tokens.retain(|token| token.len() > 2 && token.chars().any(|c| c.is_alphabetic()));
    tokens.dedup();
    tokens
}
