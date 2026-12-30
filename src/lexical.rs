pub(crate) fn token_match(query: &str, candidate: &str) -> f64 {
    if query == candidate {
        return 1.0;
    }
    let minimum = query.len().min(candidate.len());
    let difference = query.len().abs_diff(candidate.len());
    let prefixed = query.starts_with(candidate) || candidate.starts_with(query);
    if !prefixed {
        0.0
    } else if minimum >= 4 && difference <= 2 {
        0.85
    } else if minimum >= 6 && difference <= 4 {
        // Inflection often crosses parts of speech: migration/migrate,
        // watcher/watch, selection/select, authentication/authenticate.
        // Require a substantial shared stem so this does not become substring search.
        0.7
    } else {
        0.0
    }
}

pub(crate) fn stem(token: &str) -> String {
    let mut token = token.to_string();
    if (token.len() > 4 && token.ends_with("ied")) || (token.len() > 5 && token.ends_with("ies")) {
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
        "written" => "writ".into(),
        "built" => "build".into(),
        "made" => "make".into(),
        "configuration" | "configur" => "config".into(),
        "authentication" | "authenticat" | "authenticator" => "auth".into(),
        "initialization" | "initializ" => "init".into(),
        "registration" => "register".into(),
        "invocation" => "invok".into(),
        "application" => "apply".into(),
        "migration" => "migrat".into(),
        "compilation" => "compil".into(),
        "validation" => "validat".into(),
        "detection" => "detect".into(),
        "execution" => "execut".into(),
        "creation" => "creat".into(),
        "generation" => "generat".into(),
        "evaluation" => "evaluat".into(),
        "resolution" => "resolv".into(),
        "specification" | "specifications" => "spec".into(),
        "injection" => "inject".into(),
        "serialization" => "serializ".into(),
        "mutation" => "mutat".into(),
        "rotation" => "rotat".into(),
        "allocation" => "allocat".into(),
        "assignment" => "assign".into(),
        "parameter" => "param".into(),
        "argument" => "arg".into(),
        _ => token,
    }
}

fn cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{2a6df}'
    )
}

fn add_cjk_bigrams(tokens: &mut Vec<String>) {
    let mut additions = Vec::new();
    for token in tokens.iter() {
        let mut run = String::new();
        for ch in token.chars().chain(std::iter::once('\0')) {
            if cjk(ch) {
                run.push(ch);
            } else {
                let chars: Vec<char> = run.chars().collect();
                for pair in chars.windows(2) {
                    additions.push(pair.iter().collect());
                }
                run.clear();
            }
        }
    }
    tokens.extend(additions);
}

pub(crate) fn identifier_compounds(text: &str) -> Vec<String> {
    let mut compounds = Vec::new();
    for word in text.split_whitespace() {
        let word = word
            .trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '.' && ch != ':');
        if !word.chars().any(|ch| matches!(ch, '_' | '.' | ':'))
            || !word.chars().any(|ch| ch.is_alphabetic())
            || !word
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '.' | ':'))
        {
            continue;
        }
        let pieces: Vec<String> = word
            .split(['_', '.', ':'])
            .filter(|piece| !piece.is_empty())
            .map(|piece| piece.to_lowercase())
            .collect();
        if pieces.len() > 1 {
            compounds.push(pieces.concat());
        }
    }
    compounds.sort();
    compounds.dedup();
    compounds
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
    add_cjk_bigrams(&mut tokens);
    tokens.dedup();
    tokens
}

pub(crate) fn lexical_tokens(text: &str) -> Vec<String> {
    let mut raw = split_lexical(text);
    raw.extend(identifier_compounds(text));
    let mut tokens: Vec<String> = raw.iter().map(|token| stem(token)).collect();
    tokens.retain(|token| token.len() > 1);
    tokens.dedup();
    tokens
}

pub(crate) const NATURAL_STOPWORDS: &[&str] = &[
    "a",
    "across",
    "against",
    "an",
    "and",
    "anything",
    "are",
    "assume",
    "assumes",
    "as",
    "at",
    "base",
    "based",
    "before",
    "by",
    "can",
    "class",
    "currently",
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
    "just",
    "it",
    "its",
    "maybe",
    "method",
    "much",
    "not",
    "nothing",
    "of",
    "often",
    "only",
    "on",
    "or",
    "perhaps",
    "potentially",
    "re",
    "really",
    "right",
    "show",
    "since",
    "simply",
    "something",
    "the",
    "their",
    "them",
    "they",
    "there",
    "to",
    "what",
    "when",
    "where",
    "which",
    "who",
    "why",
    "with",
    "usually",
    "very",
    "without",
    "during",
];

const PROGRAM_STOPWORDS: &[&str] = &[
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
    tokens.retain(|token| token.len() > 2);
    tokens.dedup();
    tokens
}
