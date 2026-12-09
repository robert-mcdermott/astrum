//! Colors for code in the agent's replies.
//!
//! A block of code that names its language (```rust, ```sh, ```diff) is
//! not drawn in one color throughout: comments, strings, numbers and the
//! language's common words each have their own, and a diff's lines are
//! colored by their sign. This is a few rules a line, not a parser: what
//! it is not sure of is left as it was, and a block that names no language
//! it knows is drawn exactly as before. Only colors: every character
//! stays where it is.

/// What a character of code is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Plain,
    Comment,
    Text,
    Number,
    Keyword,
    /// In a diff: a line that is added, one that is removed, the header of
    /// a hunk or of a file, and a line that is the same on both sides.
    Added,
    Removed,
    Hunk,
    Context,
}

/// Where a line's names of settings are, in the files that are made of them.
#[derive(Clone, Copy, PartialEq)]
enum Keys {
    None,
    Json,
    Yaml,
    Toml,
}

pub struct Lang {
    /// What begins a comment that runs to the end of the line.
    line: &'static [&'static str],
    /// `/* ... */` comments.
    block: bool,
    /// Text in single quotes, and in backticks.
    single: bool,
    backtick: bool,
    /// A single quote may be a lifetime, not the start of text.
    lifetimes: bool,
    /// Its words are the same in capitals.
    nocase: bool,
    words: &'static [&'static str],
    keys: Keys,
    diff: bool,
}

const NONE: Lang = Lang { line: &[], block: false, single: true, backtick: false, lifetimes: false, nocase: false, words: &[], keys: Keys::None, diff: false };

const RUST: &[&str] = &[
    "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "for", "while", "loop", "if", "else", "match", "return", "break", "continue", "const", "static", "type", "where", "as", "in", "ref", "self", "Self", "super", "crate", "async", "await", "move", "dyn", "unsafe", "true", "false",
];
const PYTHON: &[&str] = &[
    "def", "class", "import", "from", "as", "if", "elif", "else", "for", "while", "return", "yield", "try", "except", "finally", "raise", "with", "lambda", "pass", "break", "continue", "and", "or", "not", "in", "is", "None", "True", "False", "async", "await", "global", "nonlocal", "assert", "del",
];
const SCRIPT: &[&str] = &[
    "function", "const", "let", "var", "if", "else", "for", "while", "do", "return", "class", "extends", "new", "import", "export", "from", "default", "async", "await", "try", "catch", "finally", "throw", "switch", "case", "break", "continue", "typeof", "instanceof", "in", "of", "this", "null", "undefined", "true", "false", "interface", "type", "enum", "implements", "public", "private", "protected", "readonly", "static", "void",
];
const GO: &[&str] = &[
    "func", "package", "import", "var", "const", "type", "struct", "interface", "map", "chan", "go", "defer", "if", "else", "for", "range", "return", "switch", "case", "default", "break", "continue", "select", "fallthrough", "nil", "true", "false",
];
const SHELL: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "export", "local", "readonly", "declare", "unset", "source", "exit",
];
const C_LIKE: &[&str] = &[
    "if", "else", "for", "while", "do", "return", "switch", "case", "default", "break", "continue", "struct", "class", "enum", "union", "typedef", "static", "const", "void", "int", "char", "float", "double", "long", "short", "unsigned", "signed", "bool", "true", "false", "null", "nullptr", "NULL", "public", "private", "protected", "new", "delete", "this", "try", "catch", "finally", "throw", "import", "package", "namespace", "using", "template", "typename", "virtual", "override", "final", "abstract", "interface", "extends", "implements", "var", "val", "let", "func", "fun", "nil", "self", "guard", "defer", "when", "object",
];
const SQL: &[&str] = &[
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "alter", "drop", "index", "view", "join", "left", "right", "inner", "outer", "full", "cross", "on", "group", "by", "order", "having", "limit", "offset", "as", "and", "or", "not", "null", "is", "in", "like", "between", "exists", "primary", "key", "foreign", "references", "distinct", "union", "all", "case", "when", "then", "else", "end", "with", "begin", "commit", "rollback", "default", "true", "false", "asc", "desc",
];
const LUA: &[&str] = &["and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while"];
const RUBY: &[&str] = &[
    "def", "class", "module", "end", "if", "elsif", "else", "unless", "while", "until", "for", "in", "do", "return", "yield", "begin", "rescue", "ensure", "raise", "require", "include", "self", "nil", "true", "false", "and", "or", "not", "then", "case", "when", "break", "next",
];
const DOCKER: &[&str] = &["FROM", "RUN", "CMD", "COPY", "ADD", "ENV", "ARG", "WORKDIR", "EXPOSE", "ENTRYPOINT", "USER", "VOLUME", "LABEL", "AS", "HEALTHCHECK", "SHELL", "ONBUILD", "STOPSIGNAL"];
const FACTS: &[&str] = &["true", "false", "null", "yes", "no", "on", "off"];

/// The language a block of code names after its fence, if it is one whose
/// colors are known.
pub fn lang(info: &str) -> Option<Lang> {
    let name = info.trim().split(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | ':')).next().unwrap_or("").trim_start_matches('.').to_ascii_lowercase();
    Some(match name.as_str() {
        "rust" | "rs" => Lang { line: &["//"], block: true, lifetimes: true, words: RUST, ..NONE },
        "python" | "py" | "python3" => Lang { line: &["#"], words: PYTHON, ..NONE },
        "javascript" | "js" | "jsx" | "mjs" | "typescript" | "ts" | "tsx" => Lang { line: &["//"], block: true, backtick: true, words: SCRIPT, ..NONE },
        "go" | "golang" => Lang { line: &["//"], block: true, backtick: true, words: GO, ..NONE },
        "sh" | "bash" | "zsh" | "shell" | "fish" | "ksh" => Lang { line: &["#"], backtick: true, words: SHELL, ..NONE },
        "c" | "h" | "cpp" | "c++" | "cc" | "cxx" | "hpp" | "java" | "kotlin" | "kt" | "swift" | "csharp" | "cs" | "c#" | "scala" | "dart" | "zig" | "objc" | "php" => Lang { line: &["//"], block: true, words: C_LIKE, ..NONE },
        "sql" | "psql" | "mysql" | "sqlite" | "postgres" | "postgresql" => Lang { line: &["--"], block: true, nocase: true, words: SQL, ..NONE },
        "lua" => Lang { line: &["--"], words: LUA, ..NONE },
        "ruby" | "rb" => Lang { line: &["#"], words: RUBY, ..NONE },
        "yaml" | "yml" => Lang { line: &["#"], words: FACTS, keys: Keys::Yaml, ..NONE },
        "toml" | "ini" | "cfg" | "conf" => Lang { line: &["#", ";"], words: FACTS, keys: Keys::Toml, ..NONE },
        "json" | "jsonc" | "json5" => Lang { line: &["//"], single: false, words: FACTS, keys: Keys::Json, ..NONE },
        "dockerfile" | "docker" | "containerfile" => Lang { line: &["#"], words: DOCKER, ..NONE },
        "makefile" | "make" | "mk" => Lang { line: &["#"], single: false, ..NONE },
        "css" | "scss" | "less" => Lang { block: true, ..NONE },
        "diff" | "patch" => Lang { diff: true, ..NONE },
        _ => return None,
    })
}

/// What carries over from one line of a block to the next.
#[derive(Default)]
pub struct State {
    /// Inside a `/* ... */` comment.
    comment: bool,
}

fn starts(chars: &[char], at: usize, what: &str) -> bool {
    what.chars().enumerate().all(|(i, c)| chars.get(at + i) == Some(&c))
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where the text that opens at `at` with `quote` closes, on this line.
fn closing(chars: &[char], at: usize, quote: char) -> Option<usize> {
    let mut i = at + 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            c if c == quote => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// What each character of a line of code is.
pub fn kinds(line: &str, lang: &Lang, state: &mut State) -> Vec<Kind> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = vec![Kind::Plain; chars.len()];
    if lang.diff {
        let kind = if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") || line.starts_with("diff ") || line.starts_with("index ") {
            Kind::Hunk
        } else if line.starts_with('+') {
            Kind::Added
        } else if line.starts_with('-') {
            Kind::Removed
        } else {
            Kind::Context
        };
        return vec![kind; chars.len()];
    }
    let mark = |out: &mut Vec<Kind>, from: usize, to: usize, kind: Kind| out[from..to.min(chars.len())].iter_mut().for_each(|k| *k = kind);
    let mut i = 0;
    // The name a line of settings begins with.
    let lead = chars.iter().take_while(|c| c.is_whitespace()).count();
    match lang.keys {
        Keys::Toml if !state.comment => {
            let name = chars[lead..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')).count();
            let after = chars[lead + name..].iter().position(|c| !c.is_whitespace()).map(|skip| chars[lead + name + skip]);
            if name > 0 && after == Some('=') {
                mark(&mut out, lead, lead + name, Kind::Keyword);
                i = lead + name;
            } else if chars.get(lead) == Some(&'[') && line.trim_end().ends_with(']') {
                mark(&mut out, lead, chars.len(), Kind::Keyword);
                return out;
            }
        }
        Keys::Yaml => {
            let mut start = lead;
            while starts(&chars, start, "- ") {
                start += 2;
            }
            let name = chars[start..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')).count();
            let ends = chars.get(start + name) == Some(&':') && chars.get(start + name + 1).is_none_or(|c| c.is_whitespace());
            if name > 0 && ends {
                mark(&mut out, start, start + name, Kind::Keyword);
                i = start + name;
            }
        }
        _ => {}
    }
    while i < chars.len() {
        if state.comment {
            let end = (i..chars.len()).find(|&j| starts(&chars, j, "*/"));
            mark(&mut out, i, end.map_or(chars.len(), |e| e + 2), Kind::Comment);
            state.comment = end.is_none();
            i = end.map_or(chars.len(), |e| e + 2);
            continue;
        }
        let c = chars[i];
        let after_word = i > 0 && word_char(chars[i - 1]);
        // A comment to the end of the line. (`#` only where a word could
        // begin, which `$#` and `a#b` are not; `//` not in `http://`.)
        let comment = lang.line.iter().any(|m| {
            starts(&chars, i, m)
                && match *m {
                    "#" | ";" => i == 0 || chars[i - 1].is_whitespace(),
                    "//" => i == 0 || chars[i - 1] != ':',
                    _ => true,
                }
        });
        if comment {
            mark(&mut out, i, chars.len(), Kind::Comment);
            break;
        }
        if lang.block && starts(&chars, i, "/*") {
            state.comment = true;
            mark(&mut out, i, i + 2, Kind::Comment);
            i += 2;
            continue;
        }
        if c == '"' || (c == '\'' && lang.single) || (c == '`' && lang.backtick) {
            // (Text that does not close on its line is left alone: it may
            // be an apostrophe, or a lifetime.)
            let end = closing(&chars, i, c).filter(|end| !(lang.lifetimes && c == '\'') || end - i <= 3);
            if let Some(end) = end {
                let names = lang.keys == Keys::Json && chars[end + 1..].iter().find(|c| !c.is_whitespace()) == Some(&':');
                mark(&mut out, i, end + 1, if names { Kind::Keyword } else { Kind::Text });
                i = end + 1;
                continue;
            }
        }
        if c.is_ascii_digit() && !after_word {
            let mut j = i;
            while j < chars.len() && (word_char(chars[j]) || (chars[j] == '.' && chars.get(j + 1).is_some_and(|d| d.is_ascii_digit()))) {
                j += 1;
            }
            mark(&mut out, i, j, Kind::Number);
            i = j;
            continue;
        }
        if (c.is_alphabetic() || c == '_') && !after_word {
            let mut j = i;
            while j < chars.len() && word_char(chars[j]) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            let known = if lang.nocase { lang.words.contains(&word.to_ascii_lowercase().as_str()) } else { lang.words.contains(&word.as_str()) };
            // (Not a word that is part of a longer name: `if-else`, `my.type`.)
            if known && chars.get(j) != Some(&'-') && (i == 0 || !matches!(chars[i - 1], '-' | '.' | '$')) {
                mark(&mut out, i, j, Kind::Keyword);
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line as its stretches of one kind: `k:let`, `n:42`, `c:// why`
    /// (what is plain has no letter before it).
    fn parts_in(line: &str, name: &str, state: &mut State) -> Vec<String> {
        let kinds = kinds(line, &lang(name).unwrap(), state);
        let mut out: Vec<(Kind, String)> = Vec::new();
        for (c, kind) in line.chars().zip(kinds) {
            match out.last_mut().filter(|(k, _)| *k == kind) {
                Some((_, text)) => text.push(c),
                None => out.push((kind, c.to_string())),
            }
        }
        out.into_iter()
            .map(|(kind, text)| match kind {
                Kind::Plain => text,
                Kind::Comment => format!("c:{text}"),
                Kind::Text => format!("s:{text}"),
                Kind::Number => format!("n:{text}"),
                Kind::Keyword => format!("k:{text}"),
                Kind::Added => format!("+:{text}"),
                Kind::Removed => format!("-:{text}"),
                Kind::Hunk => format!("@:{text}"),
                Kind::Context => format!("=:{text}"),
            })
            .collect()
    }

    fn parts(line: &str, name: &str) -> Vec<String> {
        parts_in(line, name, &mut State::default())
    }

    #[test]
    fn the_parts_of_a_line_of_code_are_told_apart() {
        assert_eq!(parts("let n = 42; // the answer", "rust"), ["k:let", " n = ", "n:42", "; ", "c:// the answer"]);
        // A lifetime is not the start of text; a character is text.
        assert_eq!(parts("fn f<'a>(s: &'a str) -> char { 'x' }", "rust"), ["k:fn", " f<'a>(s: &'a str) -> char { ", "s:'x'", " }"]);
        assert_eq!(parts("print(\"it's # fine\")  # done", "py"), ["print(", "s:\"it's # fine\"", ")  ", "c:# done"]);
        // `#` is a comment only where a word could begin.
        assert_eq!(parts("echo $# \"${a#b}\" 'x' # count", "sh"), ["echo $# ", "s:\"${a#b}\"", " ", "s:'x'", " ", "c:# count"]);
        assert_eq!(parts("url = \"http://host\" // not there", "js"), ["url = ", "s:\"http://host\"", " ", "c:// not there"]);
        assert_eq!(parts("SELECT id FROM t WHERE n > 1.5 -- all", "sql"), ["k:SELECT", " id ", "k:FROM", " t ", "k:WHERE", " n > ", "n:1.5", " ", "c:-- all"]);
        // Text that does not close on its line is not guessed at.
        assert_eq!(parts("echo don't", "sh"), ["echo don't"]);
        // A word inside a longer name is not the word.
        assert_eq!(parts("my_if = iffy.type", "js"), ["my_if = iffy.type"]);
        assert_eq!(parts("for i in 1..5 {", "rust"), ["k:for", " i ", "k:in", " ", "n:1", "..", "n:5", " {"]);
    }

    #[test]
    fn a_comment_of_several_lines_is_one_comment() {
        let mut state = State::default();
        assert_eq!(parts_in("int a; /* one", "c", &mut state), ["k:int", " a; ", "c:/* one"]);
        assert_eq!(parts_in("   two */ int b;", "c", &mut state), ["c:   two */", " ", "k:int", " b;"]);
        assert_eq!(parts_in("return 0;", "c", &mut state), ["k:return", " ", "n:0", ";"]);
    }

    #[test]
    fn settings_and_changes() {
        assert_eq!(parts("name = \"x\" # why", "toml"), ["k:name", " = ", "s:\"x\"", " ", "c:# why"]);
        assert_eq!(parts("[server.http]", "toml"), ["k:[server.http]"]);
        assert_eq!(parts("  - port: 8080", "yaml"), ["  - ", "k:port", ": ", "n:8080"]);
        assert_eq!(parts("  \"port\": 8080, \"on\": true", "json"), ["  ", "k:\"port\"", ": ", "n:8080", ", ", "k:\"on\"", ": ", "k:true"]);
        assert_eq!(parts("+added", "diff"), ["+:+added"]);
        assert_eq!(parts("-removed", "diff"), ["-:-removed"]);
        assert_eq!(parts("@@ -1,2 +1,3 @@", "diff"), ["@:@@ -1,2 +1,3 @@"]);
        assert_eq!(parts(" same", "diff"), ["=: same"]);
        // A block that names no language whose colors are known is left as it was.
        assert!(lang("text").is_none() && lang("").is_none() && lang("console").is_none());
        assert!(lang("rust,ignore").is_some() && lang("{.python}").is_none());
    }
}
