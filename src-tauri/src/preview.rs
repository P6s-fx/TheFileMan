//! Richer previews (docs/02-FEATURES.md A13.6–A13.12): syntax colours,
//! Markdown as a tree, hex pages, mail, certificates, program version info,
//! font info and text compare. Everything here is read-only, bounded in size,
//! and returns plain data: the UI builds the DOM with text nodes only.

use crate::viewer;
use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Files larger than this are shown without colours.
const HIGHLIGHT_MAX: usize = 1024 * 1024;
const MARKDOWN_MAX: u64 = 4 * 1024 * 1024;
const MAIL_MAX: u64 = 32 * 1024 * 1024;
const CERT_MAX: u64 = 1024 * 1024;
const PE_MAX: u64 = 512 * 1024 * 1024;
const FONT_MAX: u64 = 64 * 1024 * 1024;
const DIFF_MAX: u64 = 20 * 1024 * 1024;
const DIFF_LINES: usize = 200_000;
const HEX_MAX_READ: u64 = 64 * 1024;

fn read_capped(path: &Path, max: u64, what: &str) -> Result<Vec<u8>, String> {
    let f = File::open(path).map_err(|e| crate::fsops::friendly(e, path))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > max {
        return Err(format!("This {what} is too large to preview ({} MB).", len / (1024 * 1024)));
    }
    let mut buf = Vec::with_capacity(len as usize);
    f.take(max).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

// ── Syntax colours (A13.6) ──────────────────────────────────────────────────

/// Token classes the UI maps to theme colours.
#[repr(u32)]
#[derive(Clone, Copy)]
enum Cls {
    Keyword = 1,
    Str = 2,
    Comment = 3,
    Number = 4,
    Type = 5,
    Meta = 6,
    Tag = 7,
    Attr = 8,
    Key = 9,
    Func = 10,
}

#[derive(Serialize)]
pub struct Code {
    pub text: String,
    /// Flat triples: start, length (both in UTF-16 units, as JS strings count), class.
    pub spans: Vec<u32>,
    pub lang: &'static str,
    pub truncated: bool,
    pub binary: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Code,
    Markup,
}

struct Lang {
    name: &'static str,
    mode: Mode,
    line: &'static [&'static str],
    block: &'static [(&'static str, &'static str)],
    quotes: &'static str,
    /// Python-style triple quotes.
    triple: bool,
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    nocase: bool,
    /// `#` starts a preprocessor line (C family).
    hash_meta: bool,
    /// A string followed by `:` is a key (JSON); for YAML/TOML/INI the bare word before `:`/`=`.
    keys: bool,
}

const C_KW: &[&str] = &[
    "auto",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "constexpr",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "final",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "namespace",
    "new",
    "noexcept",
    "nullptr",
    "operator",
    "override",
    "private",
    "protected",
    "public",
    "register",
    "return",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "throw",
    "true",
    "try",
    "typedef",
    "typename",
    "union",
    "using",
    "virtual",
    "volatile",
    "while",
    "NULL",
];
const C_TY: &[&str] = &[
    "void", "int", "char", "short", "long", "float", "double", "bool", "signed", "unsigned", "size_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t",
    "int32_t", "int64_t", "string", "std",
];
const RUST_KW: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
    "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
];
const RUST_TY: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64", "String", "Vec", "Option", "Result", "Box",
    "Some", "None", "Ok", "Err",
];
const GO_KW: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
    "true",
    "false",
    "nil",
];
const GO_TY: &[&str] =
    &["bool", "byte", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64", "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64", "any"];
const JS_KW: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
    "as",
    "enum",
    "implements",
    "interface",
    "keyof",
    "namespace",
    "private",
    "protected",
    "public",
    "readonly",
    "type",
    "declare",
    "abstract",
];
const JS_TY: &[&str] = &["string", "number", "boolean", "any", "unknown", "never", "object", "bigint", "symbol", "Array", "Promise", "Map", "Set", "Record", "Partial"];
const JAVA_KW: &[&str] = &[
    "abstract",
    "async",
    "await",
    "base",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "data",
    "default",
    "do",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "for",
    "foreach",
    "fun",
    "func",
    "get",
    "guard",
    "if",
    "implements",
    "import",
    "in",
    "init",
    "interface",
    "internal",
    "is",
    "let",
    "namespace",
    "new",
    "null",
    "nil",
    "object",
    "operator",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "sealed",
    "set",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "throws",
    "true",
    "try",
    "using",
    "val",
    "var",
    "virtual",
    "void",
    "when",
    "where",
    "while",
    "yield",
    "self",
];
const JAVA_TY: &[&str] = &[
    "boolean", "byte", "char", "double", "float", "int", "long", "short", "string", "String", "Int", "Long", "Double", "Boolean", "List", "Map", "Unit", "Any", "decimal", "object",
];
const PY_KW: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "True", "try", "while", "with", "yield", "self", "match", "case",
];
const PY_TY: &[&str] = &["int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object", "print", "len", "range"];
const SH_KW: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "local", "export", "readonly", "set", "unset", "echo",
    "exit", "source", "cd", "true", "false",
];
const PS_KW: &[&str] = &[
    "begin",
    "break",
    "catch",
    "class",
    "continue",
    "data",
    "do",
    "dynamicparam",
    "else",
    "elseif",
    "end",
    "enum",
    "exit",
    "filter",
    "finally",
    "for",
    "foreach",
    "from",
    "function",
    "if",
    "in",
    "param",
    "process",
    "return",
    "switch",
    "throw",
    "trap",
    "try",
    "until",
    "using",
    "while",
    "$true",
    "$false",
    "$null",
];
const SQL_KW: &[&str] = &[
    "add",
    "all",
    "alter",
    "and",
    "as",
    "asc",
    "between",
    "by",
    "case",
    "check",
    "column",
    "constraint",
    "create",
    "database",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "exists",
    "foreign",
    "from",
    "full",
    "group",
    "having",
    "if",
    "in",
    "index",
    "inner",
    "insert",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "limit",
    "not",
    "null",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "references",
    "right",
    "select",
    "set",
    "table",
    "then",
    "top",
    "union",
    "unique",
    "update",
    "values",
    "view",
    "when",
    "where",
    "with",
];
const SQL_TY: &[&str] = &[
    "int",
    "integer",
    "bigint",
    "smallint",
    "varchar",
    "nvarchar",
    "char",
    "text",
    "date",
    "datetime",
    "timestamp",
    "boolean",
    "bit",
    "decimal",
    "numeric",
    "float",
    "real",
    "blob",
    "uuid",
    "serial",
];
const LUA_KW: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until",
    "while",
];
const BAT_KW: &[&str] = &[
    "call",
    "cd",
    "choice",
    "cls",
    "copy",
    "del",
    "do",
    "echo",
    "else",
    "endlocal",
    "errorlevel",
    "exist",
    "exit",
    "for",
    "goto",
    "if",
    "in",
    "not",
    "pause",
    "set",
    "setlocal",
    "shift",
    "start",
];
const RB_KW: &[&str] = &[
    "begin", "break", "case", "class", "def", "do", "else", "elsif", "end", "ensure", "false", "for", "if", "in", "module", "next", "nil", "not", "or", "and", "redo", "require",
    "rescue", "retry", "return", "self", "super", "then", "true", "undef", "unless", "until", "when", "while", "yield",
];
const PHP_KW: &[&str] = &[
    "abstract",
    "array",
    "as",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "echo",
    "else",
    "elseif",
    "extends",
    "false",
    "final",
    "for",
    "foreach",
    "function",
    "global",
    "if",
    "implements",
    "include",
    "interface",
    "namespace",
    "new",
    "null",
    "private",
    "protected",
    "public",
    "require",
    "return",
    "static",
    "switch",
    "throw",
    "true",
    "try",
    "use",
    "while",
];
const CSS_KW: &[&str] = &["important", "media", "import", "keyframes", "font-face", "supports", "root", "hover", "focus", "active", "before", "after"];
const LIT_KW: &[&str] = &["true", "false", "null", "yes", "no", "on", "off"];

const fn code(name: &'static str, line: &'static [&'static str], keywords: &'static [&'static str], types: &'static [&'static str]) -> Lang {
    Lang { name, mode: Mode::Code, line, block: &[("/*", "*/")], quotes: "\"'", triple: false, keywords, types, nocase: false, hash_meta: false, keys: false }
}

fn lang_for(ext: &str, name: &str) -> Option<Lang> {
    let n = name.to_ascii_lowercase();
    if n == "dockerfile" || n == "makefile" || n == "cmakelists.txt" || n.ends_with(".gitignore") || n == ".env" {
        return Some(Lang { block: &[], ..code("config", &["#"], SH_KW, &[]) });
    }
    Some(match ext {
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "ino" => Lang { hash_meta: true, ..code("C/C++", &["//"], C_KW, C_TY) },
        "rs" => Lang { quotes: "\"", ..code("Rust", &["//"], RUST_KW, RUST_TY) },
        "go" => Lang { quotes: "\"'`", ..code("Go", &["//"], GO_KW, GO_TY) },
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" => Lang { quotes: "\"'`", ..code("JavaScript", &["//"], JS_KW, JS_TY) },
        "java" | "kt" | "kts" | "cs" | "swift" | "scala" | "dart" | "groovy" | "gradle" => Lang { hash_meta: ext == "cs", ..code("Java-family", &["//"], JAVA_KW, JAVA_TY) },
        "php" => Lang { quotes: "\"'", ..code("PHP", &["//", "#"], PHP_KW, &[]) },
        "py" | "pyw" | "pyi" => Lang { block: &[], triple: true, ..code("Python", &["#"], PY_KW, PY_TY) },
        "rb" => Lang { block: &[("=begin", "=end")], ..code("Ruby", &["#"], RB_KW, &[]) },
        "sh" | "bash" | "zsh" | "fish" | "ksh" => Lang { block: &[], ..code("Shell", &["#"], SH_KW, &[]) },
        "ps1" | "psm1" | "psd1" => Lang { block: &[("<#", "#>")], nocase: true, ..code("PowerShell", &["#"], PS_KW, &[]) },
        "bat" | "cmd" => Lang { block: &[], quotes: "\"", nocase: true, ..code("Batch", &["::", "rem ", "REM "], BAT_KW, &[]) },
        "sql" => Lang { nocase: true, quotes: "'\"", ..code("SQL", &["--"], SQL_KW, SQL_TY) },
        "lua" => Lang { block: &[("--[[", "]]")], ..code("Lua", &["--"], LUA_KW, &[]) },
        "r" => Lang { block: &[], ..code("R", &["#"], &["if", "else", "for", "while", "function", "return", "TRUE", "FALSE", "NULL", "library", "in"], &[]) },
        "css" | "scss" | "sass" | "less" => Lang { line: if ext == "css" { &[] } else { &["//"] }, ..code("CSS", &[], CSS_KW, &[]) },
        "json" | "jsonc" | "json5" | "geojson" | "webmanifest" => Lang { line: &["//"], keys: true, quotes: "\"", ..code("JSON", &[], LIT_KW, &[]) },
        "yaml" | "yml" => Lang { block: &[], keys: true, ..code("YAML", &["#"], LIT_KW, &[]) },
        "toml" | "ini" | "cfg" | "conf" | "properties" | "editorconfig" | "env" => Lang { block: &[], keys: true, ..code("Settings", &["#", ";"], LIT_KW, &[]) },
        "xml" | "html" | "htm" | "xhtml" | "svg" | "xaml" | "csproj" | "vbproj" | "props" | "targets" | "plist" | "vue" | "resx" | "config" | "manifest" => {
            Lang { mode: Mode::Markup, ..code("Markup", &[], &[], &[]) }
        }
        _ => return None,
    })
}

/// Text of a code file with colour spans. Unknown languages and large files come back without spans.
pub fn code_view(path: &Path) -> Result<Code, String> {
    let t = viewer::text(path)?;
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let lang = lang_for(&ext, &name);
    let spans = match (&lang, t.binary || t.text.len() > HIGHLIGHT_MAX) {
        (Some(l), false) => match l.mode {
            Mode::Code => scan_code(&t.text, l),
            Mode::Markup => scan_markup(&t.text),
        },
        _ => Vec::new(),
    };
    Ok(Code { lang: lang.map(|l| l.name).unwrap_or(""), text: t.text, spans, truncated: t.truncated, binary: t.binary })
}

/// Walks text by char while tracking the UTF-16 position.
struct Cur<'a> {
    s: &'a str,
    i: usize,
    u: u32,
    spans: Vec<u32>,
}

impl<'a> Cur<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }
    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }
    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        self.u += c.len_utf16() as u32;
        Some(c)
    }
    /// Advance over `n` bytes (which must end on a char boundary).
    fn skip_bytes(&mut self, n: usize) {
        let end = (self.i + n).min(self.s.len());
        while self.i < end {
            self.bump();
        }
    }
    fn emit(&mut self, from: u32, cls: Cls) {
        if self.u > from {
            self.spans.extend([from, self.u - from, cls as u32]);
        }
    }
    fn starts(&self, p: &str, nocase: bool) -> bool {
        let r = self.rest();
        if nocase { r.len() >= p.len() && r.is_char_boundary(p.len()) && r[..p.len()].eq_ignore_ascii_case(p) } else { r.starts_with(p) }
    }
    fn skip_line(&mut self) {
        let n = self.rest().find('\n').unwrap_or(self.rest().len());
        self.skip_bytes(n);
    }
}

fn scan_code(text: &str, l: &Lang) -> Vec<u32> {
    let mut c = Cur { s: text, i: 0, u: 0, spans: Vec::new() };
    let mut line_start = true;
    while let Some(ch) = c.peek() {
        let from = c.u;
        if ch == '\n' {
            c.bump();
            line_start = true;
            continue;
        }
        if ch == ' ' || ch == '\t' || ch == '\r' {
            c.bump();
            continue;
        }
        let was_line_start = line_start;
        line_start = false;
        if let Some((open, close)) = l.block.iter().find(|(o, _)| c.starts(o, l.nocase)) {
            c.skip_bytes(open.len());
            let n = c.rest().find(close).map(|n| n + close.len()).unwrap_or(c.rest().len());
            c.skip_bytes(n);
            c.emit(from, Cls::Comment);
            continue;
        }
        if l.line.iter().any(|p| c.starts(p, l.nocase)) && !(ch == '#' && l.hash_meta) {
            c.skip_line();
            c.emit(from, Cls::Comment);
            continue;
        }
        if ch == '#' && l.hash_meta && was_line_start {
            c.skip_line();
            c.emit(from, Cls::Meta);
            continue;
        }
        if l.quotes.contains(ch) {
            if l.triple && (c.starts("\"\"\"", false) || c.starts("'''", false)) {
                let q = &c.rest()[..3];
                c.skip_bytes(3);
                let n = c.rest().find(q).map(|n| n + 3).unwrap_or(c.rest().len());
                c.skip_bytes(n);
                c.emit(from, Cls::Str);
                continue;
            }
            c.bump();
            let multiline = ch == '`';
            while let Some(x) = c.peek() {
                if x == '\n' && !multiline {
                    break;
                }
                c.bump();
                if x == '\\' {
                    c.bump();
                } else if x == ch {
                    break;
                }
            }
            // JSON: a string followed by ':' is a key.
            let key = l.keys && c.rest().trim_start_matches([' ', '\t']).starts_with(':');
            c.emit(from, if key { Cls::Key } else { Cls::Str });
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && c.rest()[1..].starts_with(|d: char| d.is_ascii_digit())) {
            while c.peek().is_some_and(|d| d.is_ascii_alphanumeric() || d == '.' || d == '_') {
                c.bump();
            }
            c.emit(from, Cls::Number);
            continue;
        }
        if ch.is_alphabetic() || ch == '_' || ch == '$' || ch == '@' {
            let start = c.i;
            c.bump();
            while c.peek().is_some_and(|d| d.is_alphanumeric() || d == '_' || (d == '-' && l.name == "CSS")) {
                c.bump();
            }
            let word = &text[start..c.i];
            let is = |set: &[&str]| if l.nocase { set.iter().any(|k| k.eq_ignore_ascii_case(word)) } else { set.contains(&word) };
            let after = c.rest().trim_start_matches([' ', '\t']);
            if l.keys && was_line_start && (after.starts_with(':') || after.starts_with('=')) {
                c.emit(from, Cls::Key);
            } else if is(l.keywords) {
                c.emit(from, Cls::Keyword);
            } else if is(l.types) {
                c.emit(from, Cls::Type);
            } else if ch == '@' || ch == '$' {
                c.emit(from, Cls::Meta);
            } else if after.starts_with('(') {
                c.emit(from, Cls::Func);
            } else if l.keys && was_line_start && l.name == "YAML" && c.rest().starts_with('-') {
                // list item marker, nothing to colour
            }
            continue;
        }
        if ch == '[' && l.keys && was_line_start && l.name == "Settings" {
            c.skip_line();
            c.emit(from, Cls::Type); // [section]
            continue;
        }
        c.bump();
    }
    c.spans
}

fn scan_markup(text: &str) -> Vec<u32> {
    let mut c = Cur { s: text, i: 0, u: 0, spans: Vec::new() };
    while let Some(ch) = c.peek() {
        let from = c.u;
        if c.starts("<!--", false) {
            let n = c.rest().find("-->").map(|n| n + 3).unwrap_or(c.rest().len());
            c.skip_bytes(n);
            c.emit(from, Cls::Comment);
        } else if c.starts("<![CDATA[", false) {
            let n = c.rest().find("]]>").map(|n| n + 3).unwrap_or(c.rest().len());
            c.skip_bytes(n);
            c.emit(from, Cls::Str);
        } else if ch == '<' && c.rest()[1..].starts_with(|d: char| d.is_alphabetic() || d == '/' || d == '?' || d == '!') {
            c.bump();
            while c.peek().is_some_and(|d| !d.is_whitespace() && d != '>' && d != '/' || (d == '/' && c.u == from + 1)) {
                c.bump();
            }
            c.emit(from, Cls::Tag);
            // Attributes until '>'.
            while let Some(x) = c.peek() {
                let f = c.u;
                if x == '>' || c.starts("/>", false) || c.starts("?>", false) {
                    let n = if x == '>' { 1 } else { 2 };
                    c.skip_bytes(n);
                    c.emit(f, Cls::Tag);
                    break;
                } else if x == '"' || x == '\'' {
                    c.bump();
                    while let Some(y) = c.bump() {
                        if y == x {
                            break;
                        }
                    }
                    c.emit(f, Cls::Str);
                } else if x.is_alphabetic() || x == '_' || x == ':' {
                    while c.peek().is_some_and(|d| d.is_alphanumeric() || matches!(d, '_' | ':' | '-' | '.')) {
                        c.bump();
                    }
                    c.emit(f, Cls::Attr);
                } else {
                    c.bump();
                }
            }
        } else if ch == '&' {
            let n = c.rest().find(';').filter(|&n| n < 10).map(|n| n + 1).unwrap_or(1);
            c.skip_bytes(n);
            if n > 1 {
                c.emit(from, Cls::Meta);
            }
        } else {
            c.bump();
        }
    }
    c.spans
}

// ── Markdown (A13.7) ────────────────────────────────────────────────────────

#[derive(Serialize, Default)]
pub struct MdNode {
    pub t: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub c: Vec<MdNode>,
}

const MD_NODES_MAX: usize = 200_000;
/// Deeper nesting is flattened into its parent, so a hostile document can't
/// make the tree (or its serialisation) recurse without bound.
const MD_DEPTH_MAX: usize = 48;

pub fn markdown(path: &Path) -> Result<MdNode, String> {
    use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
    let bytes = read_capped(path, MARKDOWN_MAX, "document")?;
    let text = String::from_utf8_lossy(&bytes);
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
    let mut stack: Vec<MdNode> = vec![MdNode { t: "doc", ..Default::default() }];
    let mut count = 0usize;
    let mut in_head = false;
    let mut flattened = 0usize;
    let leaf = |t: &'static str, text: String| MdNode { t, text: Some(text), ..Default::default() };
    for ev in Parser::new_ext(&text, opts) {
        count += 1;
        if count > MD_NODES_MAX {
            stack[0].c.push(leaf("note", "The rest of this document is too long to show.".into()));
            break;
        }
        match ev {
            Event::Start(_) if stack.len() >= MD_DEPTH_MAX => flattened += 1,
            Event::End(_) if flattened > 0 => flattened -= 1,
            Event::Start(tag) => {
                let node = match tag {
                    Tag::Paragraph => MdNode { t: "p", ..Default::default() },
                    Tag::Heading { level, .. } => MdNode {
                        t: match level {
                            HeadingLevel::H1 => "h1",
                            HeadingLevel::H2 => "h2",
                            HeadingLevel::H3 => "h3",
                            HeadingLevel::H4 => "h4",
                            HeadingLevel::H5 => "h5",
                            HeadingLevel::H6 => "h6",
                        },
                        ..Default::default()
                    },
                    Tag::BlockQuote(_) => MdNode { t: "blockquote", ..Default::default() },
                    Tag::CodeBlock(kind) => {
                        let lang = match kind {
                            pulldown_cmark::CodeBlockKind::Fenced(l) if !l.is_empty() => Some(l.to_string()),
                            _ => None,
                        };
                        MdNode { t: "pre", href: lang, ..Default::default() }
                    }
                    Tag::List(start) => MdNode { t: if start.is_some() { "ol" } else { "ul" }, n: start, ..Default::default() },
                    Tag::Item => MdNode { t: "li", ..Default::default() },
                    Tag::Emphasis => MdNode { t: "em", ..Default::default() },
                    Tag::Strong => MdNode { t: "strong", ..Default::default() },
                    Tag::Strikethrough => MdNode { t: "del", ..Default::default() },
                    Tag::Link { dest_url, .. } => MdNode { t: "a", href: Some(dest_url.to_string()), ..Default::default() },
                    Tag::Image { dest_url, .. } => MdNode { t: "img", href: Some(dest_url.to_string()), ..Default::default() },
                    Tag::Table(_) => MdNode { t: "table", ..Default::default() },
                    Tag::TableHead => {
                        in_head = true;
                        MdNode { t: "tr", text: Some("head".into()), ..Default::default() }
                    }
                    Tag::TableRow => MdNode { t: "tr", ..Default::default() },
                    Tag::TableCell => MdNode { t: if in_head { "th" } else { "td" }, ..Default::default() },
                    Tag::FootnoteDefinition(label) => MdNode { t: "footnote", text: Some(label.to_string()), ..Default::default() },
                    _ => MdNode { t: "span", ..Default::default() },
                };
                stack.push(node);
            }
            Event::End(end) => {
                if matches!(end, TagEnd::TableHead) {
                    in_head = false;
                }
                if stack.len() > 1 {
                    let node = stack.pop().unwrap_or_default();
                    if let Some(parent) = stack.last_mut() {
                        parent.c.push(node);
                    }
                }
            }
            Event::Text(t) => stack.last_mut().map(|p| p.c.push(leaf("text", t.to_string()))).unwrap_or(()),
            Event::Code(t) => stack.last_mut().map(|p| p.c.push(leaf("code", t.to_string()))).unwrap_or(()),
            Event::Html(t) | Event::InlineHtml(t) => stack.last_mut().map(|p| p.c.push(leaf("text", t.to_string()))).unwrap_or(()),
            Event::SoftBreak => stack.last_mut().map(|p| p.c.push(leaf("text", " ".into()))).unwrap_or(()),
            Event::HardBreak => stack.last_mut().map(|p| p.c.push(MdNode { t: "br", ..Default::default() })).unwrap_or(()),
            Event::Rule => stack.last_mut().map(|p| p.c.push(MdNode { t: "hr", ..Default::default() })).unwrap_or(()),
            Event::TaskListMarker(done) => stack.last_mut().map(|p| p.c.push(MdNode { t: "task", n: Some(done as u64), ..Default::default() })).unwrap_or(()),
            Event::FootnoteReference(l) => stack.last_mut().map(|p| p.c.push(leaf("sup", l.to_string()))).unwrap_or(()),
            _ => {}
        }
    }
    while stack.len() > 1 {
        let node = stack.pop().unwrap_or_default();
        if let Some(parent) = stack.last_mut() {
            parent.c.push(node);
        }
    }
    Ok(stack.pop().unwrap_or_default())
}

// ── Hex (A13.9) ─────────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct HexPage {
    pub size: u64,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

pub fn hex(path: &Path, offset: u64, len: u64) -> Result<HexPage, String> {
    let mut f = File::open(path).map_err(|e| crate::fsops::friendly(e, path))?;
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let offset = offset.min(size);
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.take(len.min(HEX_MAX_READ)).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(HexPage { size, offset, bytes })
}

// ── Mail (A13.10) ───────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct Attachment {
    pub name: String,
    pub size: u64,
    pub mime: String,
}

#[derive(Serialize)]
pub struct Mail {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub date: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
}

fn addrs(a: Option<mail_parser::AddressList>) -> String {
    let Some(a) = a else { return String::new() };
    a.mailboxes()
        .map(|x| match (x.name(), x.address()) {
            (Some(n), Some(e)) => format!("{n} <{e}>"),
            (None, Some(e)) => e.to_string(),
            (Some(n), None) => n.to_string(),
            _ => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn mail(path: &Path) -> Result<Mail, String> {
    use mail_parser::MessageParser;
    let raw = read_capped(path, MAIL_MAX, "message")?;
    let m = MessageParser::default().parse(&raw).ok_or("This file is not a mail message P6 can read.")?;
    let text = match m.body_text(0) {
        Some(t) => t.to_string(),
        // HTML-only mail: its text (mail-parser converts it; nothing is loaded).
        None => m.body_html(0).map(|h| mail_parser::decoders::html::html_to_text(&h)).unwrap_or_default(),
    };
    let attachments = m
        .attachments()
        .map(|a| Attachment {
            name: a.attachment_name().unwrap_or("(no name)").to_string(),
            size: a.decoded_len() as u64,
            mime: a.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or(""))).unwrap_or_default(),
        })
        .collect();
    Ok(Mail {
        subject: m.subject().unwrap_or("").to_string(),
        from: addrs(m.from()),
        to: addrs(m.to()),
        cc: addrs(m.cc()),
        date: m.date().map(|d| d.to_rfc822()).unwrap_or_default(),
        text: text.chars().take(2_000_000).collect(),
        attachments,
    })
}

// ── Details: certificates, programs, fonts (A13.8, A13.11) ──────────────────

/// A titled list of (label, value) rows; certificates bundles give several.
#[derive(Serialize)]
pub struct Section {
    pub title: String,
    pub rows: Vec<(String, String)>,
    /// A warning shown with the section (e.g. "Expired").
    pub warn: Option<String>,
}

fn hexs(b: &[u8], sep: &str) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(sep)
}

pub fn certificate(path: &Path) -> Result<Vec<Section>, String> {
    use sha1::Digest;
    use x509_parser::prelude::*;
    let raw = read_capped(path, CERT_MAX, "certificate")?;
    let mut ders: Vec<Vec<u8>> = Vec::new();
    if raw.windows(11).any(|w| w == b"-----BEGIN ") {
        for pem in Pem::iter_from_buffer(&raw) {
            let pem = pem.map_err(|e| format!("Not a readable PEM file: {e}"))?;
            if pem.label.contains("CERTIFICATE") {
                ders.push(pem.contents);
            }
        }
        if ders.is_empty() {
            return Err("This PEM file has no certificate in it (it may hold a key).".into());
        }
    } else {
        ders.push(raw);
    }
    let now = chrono::Utc::now().timestamp();
    let mut out = Vec::new();
    for der in ders.iter().take(20) {
        let (_, cert) = X509Certificate::from_der(der).map_err(|e| format!("Not a certificate P6 can read: {e}"))?;
        let v = cert.validity();
        let (from, to) = (v.not_before.timestamp(), v.not_after.timestamp());
        let when = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string()).unwrap_or_default();
        let key = cert.public_key();
        let key_desc = match key.parsed() {
            Ok(x509_parser::public_key::PublicKey::RSA(r)) => format!("RSA {} bits", r.key_size()),
            Ok(x509_parser::public_key::PublicKey::EC(p)) => format!("Elliptic curve, {} bits", p.key_size()),
            _ => x509_parser::objects::oid2sn(&key.algorithm.algorithm, x509_parser::objects::oid_registry())
                .map(str::to_string)
                .unwrap_or_else(|_| key.algorithm.algorithm.to_id_string()),
        };
        let mut rows = vec![
            ("Issued to".to_string(), cert.subject().to_string()),
            ("Issued by".into(), cert.issuer().to_string()),
            ("Valid from".into(), when(from)),
            ("Valid to".into(), when(to)),
            ("Serial number".into(), hexs(cert.raw_serial(), ":")),
            ("Public key".into(), key_desc),
            ("Signature".into(), x509_parser::objects::oid2sn(&cert.signature_algorithm.algorithm, x509_parser::objects::oid_registry()).map(str::to_string).unwrap_or_default()),
        ];
        if let Ok(Some(san)) = cert.subject_alternative_name() {
            let names: Vec<String> = san.value.general_names.iter().map(|g| g.to_string()).take(50).collect();
            if !names.is_empty() {
                rows.push(("Other names".into(), names.join(", ")));
            }
        }
        if let Ok(Some(bc)) = cert.basic_constraints() {
            rows.push(("Certificate authority".into(), if bc.value.ca { "Yes".into() } else { "No".into() }));
        }
        rows.push(("SHA-256 fingerprint".into(), hexs(&sha2::Sha256::digest(der), ":")));
        rows.push(("SHA-1 fingerprint".into(), hexs(&sha1::Sha1::digest(der), ":")));
        let warn = if now > to {
            Some("Expired".to_string())
        } else if now < from {
            Some("Not valid yet".to_string())
        } else {
            None
        };
        let title = cert.subject().iter_common_name().next().and_then(|c| c.as_str().ok()).unwrap_or("Certificate").to_string();
        out.push(Section { title, rows, warn });
    }
    Ok(out)
}

pub fn program(path: &Path) -> Result<Vec<Section>, String> {
    use pelite::pe32::Pe as _;
    use pelite::pe64::Pe as _;
    let raw = read_capped(path, PE_MAX, "program")?;
    let (bits, machine, stamp, signed, version) = match pelite::PeFile::from_bytes(&raw).map_err(|e| format!("Not a Windows program P6 can read ({e}).", e = e))? {
        pelite::Wrap::T32(f) => {
            let sec = f.data_directory().get(pelite::image::IMAGE_DIRECTORY_ENTRY_SECURITY).map(|d| d.Size > 0).unwrap_or(false);
            (32, f.file_header().Machine, f.file_header().TimeDateStamp, sec, f.resources().ok().and_then(|r| r.version_info().ok()))
        }
        pelite::Wrap::T64(f) => {
            let sec = f.data_directory().get(pelite::image::IMAGE_DIRECTORY_ENTRY_SECURITY).map(|d| d.Size > 0).unwrap_or(false);
            (64, f.file_header().Machine, f.file_header().TimeDateStamp, sec, f.resources().ok().and_then(|r| r.version_info().ok()))
        }
    };
    let mut rows: Vec<(String, String)> = Vec::new();
    if let Some(v) = version {
        let lang = v.translation().first().copied();
        let mut get = |key: &str, label: &str| {
            let val = lang.and_then(|l| v.value(l, key)).map(|s| s.trim_end_matches('\0').trim().to_string()).filter(|s| !s.is_empty());
            if let Some(val) = val {
                rows.push((label.into(), val));
            }
        };
        get("FileDescription", "Description");
        get("CompanyName", "Company");
        get("ProductName", "Product");
        get("FileVersion", "File version");
        get("ProductVersion", "Product version");
        get("LegalCopyright", "Copyright");
        get("OriginalFilename", "Original name");
        get("InternalName", "Internal name");
        if !rows.iter().any(|(k, _)| k == "File version")
            && let Some(f) = v.fixed()
        {
            rows.push(("File version".into(), format!("{}", f.dwFileVersion)));
        }
    }
    let arch = match machine {
        0x14c => "x86 (32-bit)",
        0x8664 => "x64 (64-bit)",
        0xAA64 => "ARM64",
        0x1c4 => "ARM (32-bit)",
        _ => {
            if bits == 64 {
                "64-bit"
            } else {
                "32-bit"
            }
        }
    };
    rows.push(("Architecture".into(), arch.into()));
    // Reproducible builds put a hash here instead of a time: only show plausible dates.
    if (946_684_800..4_102_444_800).contains(&(stamp as i64))
        && let Some(d) = chrono::DateTime::from_timestamp(stamp as i64, 0)
    {
        rows.push(("Built".into(), d.format("%Y-%m-%d %H:%M UTC").to_string()));
    }
    rows.push(("Digital signature".into(), if signed { "Present (not checked by P6)".into() } else { "None".into() }));
    Ok(vec![Section { title: "Program".into(), rows, warn: None }])
}

pub fn font(path: &Path) -> Result<Vec<Section>, String> {
    let raw = read_capped(path, FONT_MAX, "font")?;
    let face = ttf_parser::Face::parse(&raw, 0).map_err(|_| "No details for this font file (WOFF fonts show only the sample).".to_string())?;
    let name = |id: u16| face.names().into_iter().find(|n| n.name_id == id && n.is_unicode()).and_then(|n| n.to_string());
    let mut rows = Vec::new();
    for (id, label) in [(1u16, "Family"), (2, "Style"), (4, "Full name"), (5, "Version"), (0, "Copyright"), (8, "Maker"), (9, "Designer"), (13, "Licence")] {
        if let Some(v) = name(id) {
            rows.push((label.to_string(), v.chars().take(400).collect()));
        }
    }
    rows.push(("Glyphs".into(), face.number_of_glyphs().to_string()));
    if face.is_variable() {
        rows.push(("Variable".into(), "Yes".into()));
    }
    rows.push(("Weight".into(), face.weight().to_number().to_string()));
    if face.is_monospaced() {
        rows.push(("Monospaced".into(), "Yes".into()));
    }
    Ok(vec![Section { title: name(4).or(name(1)).unwrap_or_else(|| "Font".into()), rows, warn: None }])
}

// ── Compare (A13.12) ────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct DiffRow {
    /// 0 same, 1 removed (left only), 2 added (right only), 3 changed (both).
    pub k: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ln: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rn: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub l: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r: Option<String>,
    /// Changed parts as (start, length) in UTF-16 units, flat.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lw: Vec<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rw: Vec<u32>,
}

#[derive(Serialize)]
pub struct Diff {
    pub rows: Vec<DiffRow>,
    pub added: u32,
    pub removed: u32,
    /// Both files are byte-for-byte the same.
    pub same: bool,
    /// One or both are not text: only `same` is meaningful.
    pub binary: bool,
}

fn whole_text(path: &Path) -> Result<(Vec<u8>, viewer::TextView), String> {
    let len = std::fs::metadata(path).map_err(|e| crate::fsops::friendly(e, path))?.len();
    if len > DIFF_MAX {
        return Err(format!("{} is too large to compare (over 20 MB).", path.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()));
    }
    let raw = std::fs::read(path).map_err(|e| crate::fsops::friendly(e, path))?;
    Ok((raw, viewer::text(path)?))
}

fn word_ranges(a: &str, b: &str) -> (Vec<u32>, Vec<u32>) {
    let d = similar::TextDiff::configure().timeout(std::time::Duration::from_millis(50)).diff_words(a, b);
    let (mut lw, mut rw) = (Vec::new(), Vec::new());
    let (mut lu, mut ru) = (0u32, 0u32);
    for ch in d.iter_all_changes() {
        let n = ch.value().encode_utf16().count() as u32;
        match ch.tag() {
            similar::ChangeTag::Equal => {
                lu += n;
                ru += n;
            }
            similar::ChangeTag::Delete => {
                lw.extend([lu, n]);
                lu += n;
            }
            similar::ChangeTag::Insert => {
                rw.extend([ru, n]);
                ru += n;
            }
        }
    }
    (lw, rw)
}

pub fn compare(a: &Path, b: &Path) -> Result<Diff, String> {
    let (ra, ta) = whole_text(a)?;
    let (rb, tb) = whole_text(b)?;
    let same = ra == rb;
    if ta.binary || tb.binary {
        return Ok(Diff { rows: vec![], added: 0, removed: 0, same, binary: true });
    }
    let (la, lb) = (ta.text.lines().count(), tb.text.lines().count());
    if la > DIFF_LINES || lb > DIFF_LINES {
        return Err("These files have too many lines to compare (over 200,000).".into());
    }
    let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_secs(5)).diff_lines(&ta.text, &tb.text);
    let mut rows: Vec<DiffRow> = Vec::new();
    let (mut added, mut removed) = (0u32, 0u32);
    let strip = |s: &str| s.trim_end_matches(['\n', '\r']).to_string();
    for op in diff.ops() {
        let changes: Vec<_> = diff.iter_changes(op).collect();
        let dels: Vec<_> = changes.iter().filter(|c| c.tag() == similar::ChangeTag::Delete).collect();
        let ins: Vec<_> = changes.iter().filter(|c| c.tag() == similar::ChangeTag::Insert).collect();
        if dels.is_empty() && ins.is_empty() {
            for c in &changes {
                rows.push(DiffRow {
                    k: 0,
                    ln: c.old_index().map(|i| i as u32 + 1),
                    rn: c.new_index().map(|i| i as u32 + 1),
                    l: Some(strip(c.value())),
                    r: None,
                    lw: vec![],
                    rw: vec![],
                });
            }
            continue;
        }
        removed += dels.len() as u32;
        added += ins.len() as u32;
        // Pair removed and added lines side by side; the rest stand alone.
        for i in 0..dels.len().max(ins.len()) {
            match (dels.get(i), ins.get(i)) {
                (Some(d), Some(n)) => {
                    let (l, r) = (strip(d.value()), strip(n.value()));
                    let (lw, rw) = if l.len() + r.len() < 4000 { word_ranges(&l, &r) } else { (vec![], vec![]) };
                    rows.push(DiffRow { k: 3, ln: d.old_index().map(|i| i as u32 + 1), rn: n.new_index().map(|i| i as u32 + 1), l: Some(l), r: Some(r), lw, rw });
                }
                (Some(d), None) => rows.push(DiffRow { k: 1, ln: d.old_index().map(|i| i as u32 + 1), rn: None, l: Some(strip(d.value())), r: None, lw: vec![], rw: vec![] }),
                (None, Some(n)) => rows.push(DiffRow { k: 2, ln: None, rn: n.new_index().map(|i| i as u32 + 1), l: None, r: Some(strip(n.value())), lw: vec![], rw: vec![] }),
                (None, None) => {}
            }
        }
    }
    Ok(Diff { rows, added, removed, same, binary: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str, body: &[u8]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("p6-preview-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, body).unwrap();
        p
    }

    /// The spans of `text` as (piece, class) pairs.
    fn pieces(text: &str, spans: &[u32]) -> Vec<(String, u32)> {
        let u: Vec<u16> = text.encode_utf16().collect();
        spans.chunks(3).map(|s| (String::from_utf16_lossy(&u[s[0] as usize..(s[0] + s[1]) as usize]), s[2])).collect()
    }

    #[test]
    fn colours_code_and_markup() {
        let p = tmp("a.rs", "// héllo\nfn main() { let s = \"x\\\"y\"; 42 }\n".as_bytes());
        let c = code_view(&p).unwrap();
        assert_eq!(c.lang, "Rust");
        let got = pieces(&c.text, &c.spans);
        assert!(got.contains(&("// héllo".into(), Cls::Comment as u32)), "{got:?}");
        assert!(got.contains(&("fn".into(), Cls::Keyword as u32)));
        assert!(got.contains(&("main".into(), Cls::Func as u32)));
        assert!(got.contains(&("\"x\\\"y\"".into(), Cls::Str as u32)));
        assert!(got.contains(&("42".into(), Cls::Number as u32)));
        let j = tmp("a.json", br#"{"name": "p6", "n": 1, "ok": true}"#);
        let got = pieces(&code_view(&j).unwrap().text, &code_view(&j).unwrap().spans);
        assert!(got.contains(&("\"name\"".into(), Cls::Key as u32)) && got.contains(&("\"p6\"".into(), Cls::Str as u32)) && got.contains(&("true".into(), Cls::Keyword as u32)));
        let x = tmp("a.xml", br#"<a href="x"><!-- c --></a>"#);
        let v = code_view(&x).unwrap();
        let got = pieces(&v.text, &v.spans);
        assert!(
            got.contains(&("<a".into(), Cls::Tag as u32)) && got.contains(&("href".into(), Cls::Attr as u32)) && got.contains(&("<!-- c -->".into(), Cls::Comment as u32)),
            "{got:?}"
        );
    }

    #[test]
    fn markdown_tree() {
        let p = tmp("r.md", b"# Title\n\nSome *em* and [link](https://x.org).\n\n- [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        let d = markdown(&p).unwrap();
        let kinds: Vec<&str> = d.c.iter().map(|n| n.t).collect();
        assert_eq!(kinds, vec!["h1", "p", "ul", "table"]);
        let link = d.c[1].c.iter().find(|n| n.t == "a").unwrap();
        assert_eq!(link.href.as_deref(), Some("https://x.org"));
    }

    #[test]
    fn markdown_nesting_is_bounded() {
        let deep = format!("{}deep\n", "> ".repeat(5000));
        let d = markdown(&tmp("deep.md", deep.as_bytes())).unwrap();
        let mut depth = 0;
        let mut n = &d;
        while let Some(c) = n.c.first() {
            depth += 1;
            n = c;
        }
        assert!(depth <= MD_DEPTH_MAX + 2, "{depth}");
    }

    #[test]
    fn mail_and_hex() {
        let eml = b"From: Ann <ann@example.com>\r\nTo: bob@example.com\r\nSubject: Hello\r\nDate: Tue, 1 Dec 2026 10:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=XX\r\n\r\n--XX\r\nContent-Type: text/plain\r\n\r\nHi Bob\r\n--XX\r\nContent-Type: application/pdf; name=a.pdf\r\nContent-Disposition: attachment; filename=a.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERg==\r\n--XX--\r\n";
        let m = mail(&tmp("m.eml", eml)).unwrap();
        assert_eq!(m.subject, "Hello");
        assert_eq!(m.from, "Ann <ann@example.com>");
        assert!(m.text.contains("Hi Bob"));
        assert_eq!(m.attachments.len(), 1);
        assert_eq!(m.attachments[0].name, "a.pdf");
        let h = hex(&tmp("h.bin", &[1, 2, 3, 4, 5]), 2, 100).unwrap();
        assert_eq!((h.size, h.offset, h.bytes), (5, 2, vec![3, 4, 5]));
    }

    #[test]
    fn compare_pairs_changed_lines() {
        let a = tmp("l.txt", b"one\ntwo\nthree\n");
        let b = tmp("r.txt", b"one\ntoo\nthree\nfour\n");
        let d = compare(&a, &b).unwrap();
        assert!(!d.same && !d.binary);
        assert_eq!((d.added, d.removed), (2, 1));
        let kinds: Vec<u8> = d.rows.iter().map(|r| r.k).collect();
        assert_eq!(kinds, vec![0, 3, 0, 2]);
        assert!(!d.rows[1].lw.is_empty() && !d.rows[1].rw.is_empty());
        assert!(compare(&a, &a).unwrap().same);
    }

    #[test]
    fn certificate_details() {
        let p = tmp("c.pem", include_bytes!("../testdata/p6-test-cert.pem"));
        let s = certificate(&p).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].title, "P6 Test");
        let row = |k: &str| s[0].rows.iter().find(|(l, _)| l == k).map(|(_, v)| v.clone()).unwrap_or_default();
        assert_eq!(row("Public key"), "RSA 2048 bits");
        assert!(row("Other names").contains("p6.test"), "{:?}", s[0].rows);
        assert_eq!(row("SHA-256 fingerprint").len(), 32 * 3 - 1);
    }

    #[cfg(windows)]
    #[test]
    fn program_details_of_a_system_exe() {
        let s = program(Path::new(r"C:\Windows\System32\notepad.exe")).unwrap();
        let rows = &s[0].rows;
        assert!(rows.iter().any(|(k, v)| k == "Company" && v.contains("Microsoft")), "{rows:?}");
        assert!(rows.iter().any(|(k, _)| k == "File version"));
        assert!(rows.iter().any(|(k, v)| k == "Architecture" && v.contains("64")));
    }

    #[test]
    fn hostile_inputs_are_refused_not_panicked() {
        assert!(certificate(&tmp("x.cer", b"not a cert")).is_err());
        assert!(program(&tmp("x.exe", b"MZ but not really")).is_err());
        assert!(font(&tmp("x.ttf", &[0u8; 64])).is_err());
        // An unterminated comment and string still finish.
        let p = tmp("u.c", b"/* never ends \"abc");
        assert!(code_view(&p).is_ok());
    }
}
