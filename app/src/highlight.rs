//! Dependency-free syntax highlighting for fenced code blocks.
//!
//! The output is the code as HTML-escaped text with `<span class="..">` runs.
//! Class names are theme-neutral token kinds; the QML side maps them onto the
//! live Omarchy palette through a `<style>` block, so a theme switch recolors
//! code without re-rendering any message.
//!
//! Classes: `k` keyword, `t` type, `f` function, `s` string, `c` comment,
//! `n` number or constant, `a` attribute/annotation/macro, `p` property or key,
//! `v` variable, `g` tag or selector, and `da`/`dd`/`dh` for diff additions,
//! deletions and hunk headers.
//!
//! This is a lexer, not a parser: it recognises comments, strings, numbers,
//! keywords and a few per-language shapes (calls, macros, sigils, keys). That
//! is what makes a block readable, and it never fails: unterminated strings
//! and comments simply run to the end of the line or input.

/// Longer blocks are shown unhighlighted so a pasted log cannot stall the UI.
const MAX_HIGHLIGHT_BYTES: usize = 200_000;

pub fn highlight(language: &str, code: &str) -> String {
    let name = normalize(language);
    let mut out = Html::default();
    match lexer_for(&name) {
        Some(_) if code.len() > MAX_HIGHLIGHT_BYTES => out.plain(code),
        Some(Kind::Generic(lang)) => lex(lang, code, &mut out),
        Some(Kind::Html) => lex_html(code, &mut out),
        Some(Kind::Css { nested }) => lex_css(code, nested, &mut out),
        Some(Kind::Diff) => lex_diff(code, &mut out),
        Some(Kind::Yaml) => lex_yaml(code, &mut out),
        Some(Kind::Kv(values)) => lex_kv(code, values, &mut out),
        None => out.plain(code),
    }
    out.finish()
}

/// First word of a fence info string: `rust,ignore`, `python title="x"`,
/// `{.js}` all name their language first.
pub fn language_name(info: &str) -> String {
    normalize(info)
}

fn normalize(info: &str) -> String {
    info.trim()
        .trim_start_matches(['{', '.'])
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{' || c == '}' || c == ':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Keyword,
    Type,
    Function,
    String,
    Comment,
    Number,
    Attribute,
    Property,
    Variable,
    Tag,
    DiffAdd,
    DiffDel,
    DiffHunk,
}

impl Class {
    fn css(self) -> &'static str {
        match self {
            Class::Keyword => "k",
            Class::Type => "t",
            Class::Function => "f",
            Class::String => "s",
            Class::Comment => "c",
            Class::Number => "n",
            Class::Attribute => "a",
            Class::Property => "p",
            Class::Variable => "v",
            Class::Tag => "g",
            Class::DiffAdd => "da",
            Class::DiffDel => "dd",
            Class::DiffHunk => "dh",
        }
    }
}

#[derive(Default)]
struct Html {
    buffer: String,
}

impl Html {
    fn plain(&mut self, text: &str) {
        escape_into(&mut self.buffer, text);
    }

    fn plain_char(&mut self, c: char) {
        match c {
            '&' => self.buffer.push_str("&amp;"),
            '<' => self.buffer.push_str("&lt;"),
            '>' => self.buffer.push_str("&gt;"),
            _ => self.buffer.push(c),
        }
    }

    fn token(&mut self, class: Class, text: &str) {
        if text.is_empty() {
            return;
        }
        self.buffer.push_str("<span class=\"");
        self.buffer.push_str(class.css());
        self.buffer.push_str("\">");
        escape_into(&mut self.buffer, text);
        self.buffer.push_str("</span>");
    }

    fn finish(self) -> String {
        self.buffer
    }
}

fn escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

// ---------------------------------------------------------------------------
// Language descriptions
// ---------------------------------------------------------------------------

enum Kind {
    Generic(&'static Lang),
    Html,
    Css {
        nested: bool,
    },
    Diff,
    Yaml,
    /// Key/value files (TOML, INI, .env); carries the value grammar.
    Kv(&'static Lang),
}

struct Lang {
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    constants: &'static [&'static str],
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Open/close delimiter pairs, longest opener first.
    strings: &'static [(&'static str, &'static str)],
    case_insensitive: bool,
    /// `name(` is a function.
    calls: bool,
    /// `name!(` is a macro (Rust).
    macros: bool,
    /// `CamelCase` identifiers are types.
    camel_types: bool,
    /// `@name` is an annotation or decorator.
    at_attrs: bool,
    /// `#[..]` and `#![..]` attributes, char literals and lifetimes (Rust).
    rust_syntax: bool,
    /// `$name` and `${..}` variables.
    dollar_vars: bool,
    /// `$(..)` is a variable reference (make) rather than a subshell.
    make_parens: bool,
    /// `#` starts a comment only after whitespace (shell: `$#`, `${#x}`).
    hash_needs_space: bool,
    /// Shell command words: the first word of a command is a function.
    command_words: bool,
    /// A string followed by `:` is a key (JSON).
    string_keys: bool,
    /// `\command` is a keyword (LaTeX).
    backslash_cmds: bool,
    /// `:name` is a keyword/symbol (Lisp, Clojure, Ruby).
    colon_symbols: bool,
    /// `#include`-style preprocessor lines (C family).
    preproc: bool,
    /// Letters allowed in string prefixes such as `f"`, `r"`, `b"`.
    string_prefixes: &'static str,
    /// Extra identifier characters besides letters, digits and `_`.
    extra_ident: &'static str,
}

impl Lang {
    const EMPTY: Lang = Lang {
        keywords: &[],
        types: &[],
        constants: &[],
        line_comments: &[],
        block_comment: None,
        strings: &[],
        case_insensitive: false,
        calls: false,
        macros: false,
        camel_types: false,
        at_attrs: false,
        rust_syntax: false,
        dollar_vars: false,
        make_parens: false,
        hash_needs_space: false,
        command_words: false,
        string_keys: false,
        backslash_cmds: false,
        colon_symbols: false,
        preproc: false,
        string_prefixes: "",
        extra_ident: "",
    };
}

const DQ: (&str, &str) = ("\"", "\"");
const SQ: (&str, &str) = ("'", "'");
const BT: (&str, &str) = ("`", "`");
const TDQ: (&str, &str) = ("\"\"\"", "\"\"\"");
const TSQ: (&str, &str) = ("'''", "'''");

/// Words after which the next identifier names a function.
const FN_DECL: &[&str] = &[
    "fn", "def", "function", "func", "fun", "sub", "proc", "defn", "defun", "defp", "method",
];
/// Words after which the next identifier names a type.
const TYPE_DECL: &[&str] = &[
    "class",
    "struct",
    "enum",
    "trait",
    "interface",
    "type",
    "module",
    "namespace",
    "object",
    "record",
    "protocol",
    "union",
    "impl",
    "extension",
    "defmodule",
    "message",
    "service",
];

static RUST: Lang = Lang {
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
        "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "type",
        "unsafe", "use", "where", "while", "union", "yield",
    ],
    types: &[
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64", "bool", "char", "str",
    ],
    constants: &["true", "false", "None", "Some", "Ok", "Err"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ],
    calls: true,
    macros: true,
    camel_types: true,
    rust_syntax: true,
    ..Lang::EMPTY
};

const JS_KEYWORDS: &[&str] = &[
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
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "async",
    "await",
    "from",
    "as",
    "get",
    "set",
];

static JAVASCRIPT: Lang = Lang {
    keywords: JS_KEYWORDS,
    types: &[],
    constants: &["true", "false", "null", "undefined", "NaN", "Infinity"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, SQ, BT],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static TYPESCRIPT: Lang = Lang {
    keywords: &[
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
        "finally",
        "for",
        "function",
        "if",
        "import",
        "in",
        "instanceof",
        "let",
        "new",
        "of",
        "return",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
        "async",
        "await",
        "from",
        "as",
        "get",
        "set",
        "interface",
        "type",
        "enum",
        "implements",
        "namespace",
        "declare",
        "abstract",
        "readonly",
        "public",
        "private",
        "protected",
        "keyof",
        "infer",
        "is",
        "satisfies",
        "module",
        "override",
    ],
    types: &[
        "string", "number", "boolean", "any", "unknown", "never", "object", "symbol", "bigint",
    ],
    constants: &["true", "false", "null", "undefined", "NaN", "Infinity"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, SQ, BT],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static PYTHON: Lang = Lang {
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
        "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
        "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
        "yield", "match", "case", "self", "cls",
    ],
    types: &[
        "int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object", "type",
    ],
    constants: &["True", "False", "None"],
    line_comments: &["#"],
    strings: &[TDQ, TSQ, DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    string_prefixes: "frbuFRBU",
    ..Lang::EMPTY
};

static C: Lang = Lang {
    keywords: &[
        "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern",
        "for", "goto", "if", "inline", "register", "restrict", "return", "sizeof", "static",
        "struct", "switch", "typedef", "union", "volatile", "while",
    ],
    types: &[
        "char",
        "double",
        "float",
        "int",
        "long",
        "short",
        "signed",
        "unsigned",
        "void",
        "_Bool",
        "size_t",
        "ssize_t",
        "int8_t",
        "int16_t",
        "int32_t",
        "int64_t",
        "uint8_t",
        "uint16_t",
        "uint32_t",
        "uint64_t",
        "uintptr_t",
        "ptrdiff_t",
        "FILE",
        "bool",
    ],
    constants: &["NULL", "true", "false"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, SQ],
    calls: true,
    preproc: true,
    ..Lang::EMPTY
};

static CPP: Lang = Lang {
    keywords: &[
        "alignas",
        "alignof",
        "auto",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "constexpr",
        "consteval",
        "constinit",
        "const_cast",
        "continue",
        "co_await",
        "co_return",
        "co_yield",
        "decltype",
        "default",
        "delete",
        "do",
        "dynamic_cast",
        "else",
        "enum",
        "explicit",
        "export",
        "extern",
        "final",
        "for",
        "friend",
        "goto",
        "if",
        "inline",
        "mutable",
        "namespace",
        "new",
        "noexcept",
        "operator",
        "override",
        "private",
        "protected",
        "public",
        "reinterpret_cast",
        "requires",
        "return",
        "sizeof",
        "static",
        "static_assert",
        "static_cast",
        "struct",
        "switch",
        "template",
        "this",
        "throw",
        "try",
        "typedef",
        "typeid",
        "typename",
        "union",
        "using",
        "virtual",
        "volatile",
        "while",
        "concept",
    ],
    types: &[
        "bool", "char", "double", "float", "int", "long", "short", "signed", "unsigned", "void",
        "wchar_t", "char8_t", "char16_t", "char32_t", "size_t", "int8_t", "int16_t", "int32_t",
        "int64_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "string", "vector", "map",
    ],
    constants: &["nullptr", "NULL", "true", "false"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, SQ],
    calls: true,
    camel_types: true,
    preproc: true,
    ..Lang::EMPTY
};

static JAVA: Lang = Lang {
    keywords: &[
        "abstract",
        "assert",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "else",
        "enum",
        "extends",
        "final",
        "finally",
        "for",
        "goto",
        "if",
        "implements",
        "import",
        "instanceof",
        "interface",
        "native",
        "new",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "try",
        "volatile",
        "while",
        "var",
        "record",
        "sealed",
        "permits",
        "yield",
    ],
    types: &[
        "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[TDQ, DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static CSHARP: Lang = Lang {
    keywords: &[
        "abstract",
        "as",
        "base",
        "break",
        "case",
        "catch",
        "checked",
        "class",
        "const",
        "continue",
        "default",
        "delegate",
        "do",
        "else",
        "enum",
        "event",
        "explicit",
        "extern",
        "finally",
        "fixed",
        "for",
        "foreach",
        "goto",
        "if",
        "implicit",
        "in",
        "interface",
        "internal",
        "is",
        "lock",
        "namespace",
        "new",
        "operator",
        "out",
        "override",
        "params",
        "private",
        "protected",
        "public",
        "readonly",
        "ref",
        "return",
        "sealed",
        "sizeof",
        "stackalloc",
        "static",
        "struct",
        "switch",
        "this",
        "throw",
        "try",
        "typeof",
        "unchecked",
        "unsafe",
        "using",
        "virtual",
        "volatile",
        "while",
        "var",
        "async",
        "await",
        "record",
        "init",
        "required",
        "get",
        "set",
    ],
    types: &[
        "bool", "byte", "char", "decimal", "double", "float", "int", "long", "object", "sbyte",
        "short", "string", "uint", "ulong", "ushort", "void", "dynamic",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[TDQ, DQ, SQ],
    calls: true,
    camel_types: true,
    preproc: true,
    ..Lang::EMPTY
};

static GO: Lang = Lang {
    keywords: &[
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
    ],
    types: &[
        "bool",
        "byte",
        "complex64",
        "complex128",
        "error",
        "float32",
        "float64",
        "int",
        "int8",
        "int16",
        "int32",
        "int64",
        "rune",
        "string",
        "uint",
        "uint8",
        "uint16",
        "uint32",
        "uint64",
        "uintptr",
        "any",
    ],
    constants: &["true", "false", "nil", "iota"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, BT, SQ],
    calls: true,
    camel_types: true,
    ..Lang::EMPTY
};

static KOTLIN: Lang = Lang {
    keywords: &[
        "as",
        "break",
        "class",
        "continue",
        "do",
        "else",
        "for",
        "fun",
        "if",
        "in",
        "interface",
        "is",
        "object",
        "package",
        "return",
        "super",
        "this",
        "throw",
        "try",
        "typealias",
        "val",
        "var",
        "when",
        "while",
        "by",
        "catch",
        "constructor",
        "finally",
        "import",
        "init",
        "abstract",
        "annotation",
        "companion",
        "const",
        "data",
        "enum",
        "final",
        "infix",
        "inline",
        "inner",
        "internal",
        "lateinit",
        "open",
        "operator",
        "override",
        "private",
        "protected",
        "public",
        "reified",
        "sealed",
        "suspend",
        "tailrec",
        "vararg",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[TDQ, DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static SWIFT: Lang = Lang {
    keywords: &[
        "associatedtype",
        "class",
        "deinit",
        "enum",
        "extension",
        "fileprivate",
        "func",
        "import",
        "init",
        "inout",
        "internal",
        "let",
        "open",
        "operator",
        "private",
        "protocol",
        "public",
        "static",
        "struct",
        "subscript",
        "typealias",
        "var",
        "break",
        "case",
        "catch",
        "continue",
        "default",
        "defer",
        "do",
        "else",
        "fallthrough",
        "for",
        "guard",
        "if",
        "in",
        "repeat",
        "return",
        "throw",
        "switch",
        "where",
        "while",
        "as",
        "is",
        "self",
        "Self",
        "super",
        "throws",
        "try",
        "async",
        "await",
        "actor",
        "some",
        "any",
        "mutating",
        "lazy",
        "final",
        "override",
        "required",
        "weak",
    ],
    constants: &["true", "false", "nil"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[TDQ, DQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static RUBY: Lang = Lang {
    keywords: &[
        "alias",
        "and",
        "begin",
        "break",
        "case",
        "class",
        "def",
        "do",
        "else",
        "elsif",
        "end",
        "ensure",
        "for",
        "if",
        "in",
        "module",
        "next",
        "not",
        "or",
        "redo",
        "rescue",
        "retry",
        "return",
        "self",
        "super",
        "then",
        "undef",
        "unless",
        "until",
        "when",
        "while",
        "yield",
        "require",
        "include",
        "extend",
        "attr_accessor",
        "attr_reader",
        "attr_writer",
    ],
    constants: &["true", "false", "nil"],
    line_comments: &["#"],
    block_comment: Some(("=begin", "=end")),
    strings: &[DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    colon_symbols: true,
    extra_ident: "?!",
    ..Lang::EMPTY
};

static PHP: Lang = Lang {
    keywords: &[
        "abstract",
        "and",
        "array",
        "as",
        "break",
        "callable",
        "case",
        "catch",
        "class",
        "clone",
        "const",
        "continue",
        "declare",
        "default",
        "do",
        "echo",
        "else",
        "elseif",
        "empty",
        "extends",
        "final",
        "finally",
        "fn",
        "for",
        "foreach",
        "function",
        "global",
        "if",
        "implements",
        "include",
        "include_once",
        "instanceof",
        "interface",
        "isset",
        "list",
        "match",
        "namespace",
        "new",
        "or",
        "print",
        "private",
        "protected",
        "public",
        "readonly",
        "require",
        "require_once",
        "return",
        "static",
        "switch",
        "throw",
        "trait",
        "try",
        "unset",
        "use",
        "var",
        "while",
        "xor",
        "yield",
    ],
    constants: &["true", "false", "null", "TRUE", "FALSE", "NULL"],
    line_comments: &["//", "#"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, SQ],
    calls: true,
    camel_types: true,
    dollar_vars: true,
    ..Lang::EMPTY
};

static LUA: Lang = Lang {
    keywords: &[
        "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in",
        "local", "not", "or", "repeat", "return", "then", "until", "while",
    ],
    constants: &["true", "false", "nil"],
    line_comments: &["--"],
    block_comment: Some(("--[[", "]]")),
    strings: &[("[[", "]]"), DQ, SQ],
    calls: true,
    ..Lang::EMPTY
};

static SHELL: Lang = Lang {
    keywords: &[
        "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
        "in", "function", "select", "time", "coproc", "local", "export", "readonly", "declare",
        "typeset", "unset", "return", "exit", "break", "continue", "source", "alias",
    ],
    constants: &["true", "false"],
    line_comments: &["#"],
    strings: &[DQ, SQ],
    dollar_vars: true,
    hash_needs_space: true,
    command_words: true,
    extra_ident: "-",
    ..Lang::EMPTY
};

static POWERSHELL: Lang = Lang {
    keywords: &[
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
        "workflow",
    ],
    constants: &["$true", "$false", "$null"],
    line_comments: &["#"],
    block_comment: Some(("<#", "#>")),
    strings: &[DQ, SQ],
    case_insensitive: true,
    calls: true,
    dollar_vars: true,
    extra_ident: "-",
    ..Lang::EMPTY
};

static SQL: Lang = Lang {
    keywords: &[
        "select",
        "from",
        "where",
        "and",
        "or",
        "not",
        "in",
        "is",
        "like",
        "ilike",
        "between",
        "exists",
        "union",
        "all",
        "distinct",
        "insert",
        "into",
        "values",
        "update",
        "set",
        "delete",
        "create",
        "alter",
        "drop",
        "table",
        "index",
        "view",
        "database",
        "schema",
        "primary",
        "key",
        "foreign",
        "references",
        "unique",
        "default",
        "constraint",
        "check",
        "join",
        "inner",
        "left",
        "right",
        "full",
        "outer",
        "cross",
        "on",
        "group",
        "by",
        "order",
        "having",
        "limit",
        "offset",
        "as",
        "case",
        "when",
        "then",
        "else",
        "end",
        "with",
        "recursive",
        "returning",
        "begin",
        "commit",
        "rollback",
        "transaction",
        "grant",
        "revoke",
        "truncate",
        "if",
        "asc",
        "desc",
        "add",
        "column",
        "cascade",
        "using",
        "over",
        "partition",
        "window",
        "explain",
        "analyze",
        "pragma",
        "trigger",
        "function",
        "procedure",
        "returns",
        "language",
        "replace",
    ],
    types: &[
        "int",
        "integer",
        "bigint",
        "smallint",
        "serial",
        "bigserial",
        "text",
        "varchar",
        "char",
        "boolean",
        "bool",
        "date",
        "time",
        "timestamp",
        "timestamptz",
        "numeric",
        "decimal",
        "float",
        "double",
        "real",
        "json",
        "jsonb",
        "uuid",
        "blob",
        "bytea",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["--"],
    block_comment: Some(("/*", "*/")),
    strings: &[SQ, DQ, BT],
    case_insensitive: true,
    calls: true,
    ..Lang::EMPTY
};

static JSON: Lang = Lang {
    constants: &["true", "false", "null"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, SQ],
    string_keys: true,
    ..Lang::EMPTY
};

static HASKELL: Lang = Lang {
    keywords: &[
        "case",
        "class",
        "data",
        "default",
        "deriving",
        "do",
        "else",
        "foreign",
        "if",
        "import",
        "in",
        "infix",
        "infixl",
        "infixr",
        "instance",
        "let",
        "module",
        "newtype",
        "of",
        "then",
        "type",
        "where",
        "forall",
        "qualified",
        "as",
        "hiding",
    ],
    constants: &["True", "False", "Nothing", "Just", "Left", "Right"],
    line_comments: &["--"],
    block_comment: Some(("{-", "-}")),
    strings: &[DQ],
    camel_types: true,
    extra_ident: "'",
    ..Lang::EMPTY
};

static ELIXIR: Lang = Lang {
    keywords: &[
        "def",
        "defp",
        "defmodule",
        "defmacro",
        "defstruct",
        "defprotocol",
        "defimpl",
        "do",
        "end",
        "fn",
        "if",
        "else",
        "unless",
        "case",
        "cond",
        "when",
        "with",
        "for",
        "import",
        "require",
        "alias",
        "use",
        "quote",
        "unquote",
        "try",
        "catch",
        "rescue",
        "raise",
        "after",
        "receive",
        "in",
        "and",
        "or",
        "not",
    ],
    constants: &["true", "false", "nil"],
    line_comments: &["#"],
    strings: &[TDQ, DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    colon_symbols: true,
    extra_ident: "?!",
    ..Lang::EMPTY
};

static OCAML: Lang = Lang {
    keywords: &[
        "let",
        "rec",
        "in",
        "and",
        "fun",
        "function",
        "match",
        "with",
        "if",
        "then",
        "else",
        "begin",
        "end",
        "type",
        "module",
        "open",
        "struct",
        "sig",
        "val",
        "mutable",
        "of",
        "try",
        "exception",
        "when",
        "while",
        "for",
        "to",
        "do",
        "done",
        "lazy",
        "as",
        "include",
        "functor",
        "external",
    ],
    constants: &["true", "false"],
    block_comment: Some(("(*", "*)")),
    strings: &[DQ],
    camel_types: true,
    extra_ident: "'",
    ..Lang::EMPTY
};

static SCALA: Lang = Lang {
    keywords: &[
        "abstract",
        "case",
        "catch",
        "class",
        "def",
        "do",
        "else",
        "extends",
        "final",
        "finally",
        "for",
        "if",
        "implicit",
        "import",
        "lazy",
        "match",
        "new",
        "object",
        "override",
        "package",
        "private",
        "protected",
        "return",
        "sealed",
        "super",
        "this",
        "throw",
        "trait",
        "try",
        "type",
        "val",
        "var",
        "while",
        "with",
        "yield",
        "given",
        "using",
        "enum",
        "then",
        "export",
        "extension",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[TDQ, DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static DART: Lang = Lang {
    keywords: &[
        "abstract",
        "as",
        "assert",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "covariant",
        "default",
        "deferred",
        "do",
        "dynamic",
        "else",
        "enum",
        "export",
        "extends",
        "extension",
        "external",
        "factory",
        "final",
        "finally",
        "for",
        "get",
        "hide",
        "if",
        "implements",
        "import",
        "in",
        "interface",
        "is",
        "late",
        "library",
        "mixin",
        "new",
        "on",
        "operator",
        "part",
        "required",
        "rethrow",
        "return",
        "set",
        "show",
        "static",
        "super",
        "switch",
        "sync",
        "this",
        "throw",
        "try",
        "typedef",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ],
    types: &["int", "double", "num", "bool", "String"],
    constants: &["true", "false", "null"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[TDQ, TSQ, DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static ZIG: Lang = Lang {
    keywords: &[
        "addrspace",
        "align",
        "allowzero",
        "and",
        "anyframe",
        "anytype",
        "asm",
        "async",
        "await",
        "break",
        "callconv",
        "catch",
        "comptime",
        "const",
        "continue",
        "defer",
        "else",
        "enum",
        "errdefer",
        "error",
        "export",
        "extern",
        "fn",
        "for",
        "if",
        "inline",
        "linksection",
        "noalias",
        "noinline",
        "nosuspend",
        "opaque",
        "or",
        "orelse",
        "packed",
        "pub",
        "resume",
        "return",
        "struct",
        "suspend",
        "switch",
        "test",
        "threadlocal",
        "try",
        "union",
        "unreachable",
        "usingnamespace",
        "var",
        "volatile",
        "while",
    ],
    types: &[
        "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "usize", "isize", "f32", "f64",
        "bool", "void", "type", "anyerror",
    ],
    constants: &["true", "false", "null", "undefined"],
    line_comments: &["//"],
    strings: &[DQ, SQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    ..Lang::EMPTY
};

static R_LANG: Lang = Lang {
    keywords: &[
        "if", "else", "repeat", "while", "function", "for", "next", "break", "in", "library",
        "require",
    ],
    constants: &["TRUE", "FALSE", "NULL", "NA", "Inf", "NaN"],
    line_comments: &["#"],
    strings: &[DQ, SQ],
    calls: true,
    extra_ident: ".",
    ..Lang::EMPTY
};

static JULIA: Lang = Lang {
    keywords: &[
        "abstract",
        "baremodule",
        "begin",
        "break",
        "catch",
        "const",
        "continue",
        "do",
        "else",
        "elseif",
        "end",
        "export",
        "finally",
        "for",
        "function",
        "global",
        "if",
        "import",
        "let",
        "local",
        "macro",
        "module",
        "mutable",
        "primitive",
        "quote",
        "return",
        "struct",
        "try",
        "using",
        "where",
        "while",
    ],
    constants: &["true", "false", "nothing", "missing"],
    line_comments: &["#"],
    block_comment: Some(("#=", "=#")),
    strings: &[TDQ, DQ],
    calls: true,
    camel_types: true,
    at_attrs: true,
    extra_ident: "!",
    ..Lang::EMPTY
};

static HCL: Lang = Lang {
    keywords: &[
        "resource",
        "variable",
        "output",
        "data",
        "provider",
        "module",
        "locals",
        "terraform",
        "dynamic",
        "for",
        "in",
        "if",
        "else",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["#", "//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ],
    calls: true,
    ..Lang::EMPTY
};

static GRAPHQL: Lang = Lang {
    keywords: &[
        "query",
        "mutation",
        "subscription",
        "fragment",
        "on",
        "type",
        "interface",
        "union",
        "enum",
        "input",
        "extend",
        "schema",
        "scalar",
        "directive",
        "implements",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["#"],
    strings: &[TDQ, DQ],
    camel_types: true,
    at_attrs: true,
    dollar_vars: true,
    ..Lang::EMPTY
};

static PROTOBUF: Lang = Lang {
    keywords: &[
        "syntax",
        "package",
        "import",
        "option",
        "message",
        "enum",
        "service",
        "rpc",
        "returns",
        "stream",
        "oneof",
        "map",
        "repeated",
        "optional",
        "required",
        "reserved",
        "extend",
        "extensions",
        "to",
        "max",
    ],
    types: &[
        "double", "float", "int32", "int64", "uint32", "uint64", "sint32", "sint64", "fixed32",
        "fixed64", "sfixed32", "sfixed64", "bool", "string", "bytes",
    ],
    constants: &["true", "false"],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: &[DQ, SQ],
    camel_types: true,
    ..Lang::EMPTY
};

static NIX: Lang = Lang {
    keywords: &[
        "let", "in", "if", "then", "else", "with", "inherit", "rec", "assert", "import", "or",
    ],
    constants: &["true", "false", "null"],
    line_comments: &["#"],
    block_comment: Some(("/*", "*/")),
    strings: &[("''", "''"), DQ],
    dollar_vars: true,
    extra_ident: "-'",
    ..Lang::EMPTY
};

static DOCKERFILE: Lang = Lang {
    keywords: &[
        "from",
        "run",
        "cmd",
        "label",
        "maintainer",
        "expose",
        "env",
        "add",
        "copy",
        "entrypoint",
        "volume",
        "user",
        "workdir",
        "arg",
        "onbuild",
        "stopsignal",
        "healthcheck",
        "shell",
        "as",
    ],
    line_comments: &["#"],
    strings: &[DQ, SQ],
    case_insensitive: true,
    dollar_vars: true,
    hash_needs_space: true,
    ..Lang::EMPTY
};

static MAKEFILE: Lang = Lang {
    keywords: &[
        "ifeq", "ifneq", "ifdef", "ifndef", "else", "endif", "define", "endef", "export",
        "unexport", "override", "vpath", "include", "sinclude", "-include",
    ],
    line_comments: &["#"],
    strings: &[DQ, SQ],
    dollar_vars: true,
    make_parens: true,
    ..Lang::EMPTY
};

static LISP: Lang = Lang {
    keywords: &[
        "defun",
        "defmacro",
        "defvar",
        "defparameter",
        "defn",
        "def",
        "let",
        "let*",
        "lambda",
        "fn",
        "if",
        "cond",
        "when",
        "unless",
        "case",
        "do",
        "loop",
        "progn",
        "setq",
        "setf",
        "define",
        "quote",
        "ns",
        "require",
        "use",
        "import",
        "and",
        "or",
        "not",
    ],
    constants: &["nil", "t", "true", "false"],
    line_comments: &[";"],
    strings: &[DQ],
    colon_symbols: true,
    extra_ident: "-?!*+/<>=.",
    ..Lang::EMPTY
};

static PERL: Lang = Lang {
    keywords: &[
        "my", "our", "local", "sub", "if", "elsif", "else", "unless", "while", "until", "for",
        "foreach", "last", "next", "redo", "return", "use", "no", "package", "require", "do",
        "eval", "die", "print", "qw", "q", "qq",
    ],
    line_comments: &["#"],
    strings: &[DQ, SQ],
    dollar_vars: true,
    at_attrs: true,
    calls: true,
    ..Lang::EMPTY
};

static LATEX: Lang = Lang {
    line_comments: &["%"],
    backslash_cmds: true,
    ..Lang::EMPTY
};

static NGINX: Lang = Lang {
    keywords: &[
        "server",
        "location",
        "listen",
        "server_name",
        "root",
        "index",
        "proxy_pass",
        "return",
        "rewrite",
        "upstream",
        "http",
        "events",
        "if",
        "set",
        "include",
        "error_page",
        "try_files",
    ],
    constants: &["on", "off"],
    line_comments: &["#"],
    strings: &[DQ, SQ],
    dollar_vars: true,
    hash_needs_space: true,
    ..Lang::EMPTY
};

static YAML_VALUES: Lang = Lang {
    constants: &["true", "false", "null", "yes", "no", "on", "off"],
    line_comments: &["#"],
    strings: &[DQ, SQ],
    hash_needs_space: true,
    ..Lang::EMPTY
};

static TOML_VALUES: Lang = Lang {
    constants: &["true", "false", "inf", "nan"],
    line_comments: &["#"],
    strings: &[TDQ, TSQ, DQ, SQ],
    ..Lang::EMPTY
};

static INI_VALUES: Lang = Lang {
    constants: &["true", "false", "yes", "no", "on", "off"],
    line_comments: &["#", ";"],
    strings: &[DQ, SQ],
    hash_needs_space: true,
    ..Lang::EMPTY
};

fn lexer_for(name: &str) -> Option<Kind> {
    let lang: &'static Lang = match name {
        "rust" | "rs" => &RUST,
        "javascript" | "js" | "jsx" | "mjs" | "cjs" | "node" => &JAVASCRIPT,
        "typescript" | "ts" | "tsx" | "mts" | "cts" => &TYPESCRIPT,
        "python" | "py" | "python3" | "py3" | "pyi" => &PYTHON,
        "c" | "h" => &C,
        "cpp" | "c++" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "cuda" | "cu" | "objc"
        | "objective-c" => &CPP,
        "java" => &JAVA,
        "csharp" | "cs" | "c#" => &CSHARP,
        "go" | "golang" => &GO,
        "kotlin" | "kt" | "kts" => &KOTLIN,
        "swift" => &SWIFT,
        "ruby" | "rb" => &RUBY,
        "php" => &PHP,
        "lua" => &LUA,
        "bash" | "sh" | "shell" | "zsh" | "fish" | "ksh" | "console" | "terminal"
        | "shell-session" | "sh-session" | "shellscript" => &SHELL,
        "powershell" | "ps1" | "pwsh" => &POWERSHELL,
        "sql" | "psql" | "mysql" | "sqlite" | "postgres" | "postgresql" | "plsql" => &SQL,
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" | "geojson" => &JSON,
        "haskell" | "hs" => &HASKELL,
        "elixir" | "ex" | "exs" => &ELIXIR,
        "ocaml" | "ml" | "fsharp" | "fs" => &OCAML,
        "scala" | "sc" => &SCALA,
        "dart" => &DART,
        "zig" => &ZIG,
        "r" => &R_LANG,
        "julia" | "jl" => &JULIA,
        "hcl" | "terraform" | "tf" | "tfvars" => &HCL,
        "graphql" | "gql" => &GRAPHQL,
        "proto" | "protobuf" | "proto3" => &PROTOBUF,
        "nix" => &NIX,
        "dockerfile" | "docker" | "containerfile" => &DOCKERFILE,
        "makefile" | "make" | "mk" | "gnumake" => &MAKEFILE,
        "lisp" | "clojure" | "clj" | "scheme" | "elisp" | "emacs-lisp" | "racket" | "cljs" => &LISP,
        "perl" | "pl" => &PERL,
        "latex" | "tex" => &LATEX,
        "nginx" => &NGINX,
        "html" | "xml" | "svg" | "xhtml" | "vue" | "svelte" | "xaml" | "plist" | "rss" | "atom" => {
            return Some(Kind::Html)
        }
        "css" => return Some(Kind::Css { nested: false }),
        "scss" | "sass" | "less" | "stylus" => return Some(Kind::Css { nested: true }),
        "diff" | "patch" | "udiff" => return Some(Kind::Diff),
        "yaml" | "yml" => return Some(Kind::Yaml),
        "toml" => return Some(Kind::Kv(&TOML_VALUES)),
        "ini" | "cfg" | "conf" | "properties" | "env" | "dotenv" | "editorconfig" | "gitconfig"
        | "systemd" | "service" | "desktop" => return Some(Kind::Kv(&INI_VALUES)),
        _ => return None,
    };
    Some(Kind::Generic(lang))
}

// ---------------------------------------------------------------------------
// Generic lexer
// ---------------------------------------------------------------------------

fn starts_with(chars: &[char], at: usize, pattern: &str) -> bool {
    pattern
        .chars()
        .enumerate()
        .all(|(offset, expected)| chars.get(at + offset) == Some(&expected))
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_char(c: char, extra: &str) -> bool {
    c == '_' || c.is_alphanumeric() || extra.contains(c)
}

fn slice(chars: &[char], from: usize, to: usize) -> String {
    chars[from..to.min(chars.len())].iter().collect()
}

fn index_of(chars: &[char], from: usize, pattern: &str) -> Option<usize> {
    (from..chars.len()).find(|&index| starts_with(chars, index, pattern))
}

/// End (exclusive) of the line containing `from`, not counting the newline.
fn line_end(chars: &[char], from: usize) -> usize {
    (from..chars.len())
        .find(|&index| chars[index] == '\n')
        .unwrap_or(chars.len())
}

fn lex(lang: &Lang, src: &str, out: &mut Html) {
    let chars: Vec<char> = src.chars().collect();
    lex_chars(lang, &chars, out);
}

fn lex_chars(lang: &Lang, chars: &[char], out: &mut Html) {
    let n = chars.len();
    let mut i = 0;
    // The previous significant token was a declaration keyword.
    let mut after_fn_kw = false;
    let mut after_type_kw = false;
    // Shell: the next word is a command.
    let mut command_start = lang.command_words;
    let mut line_blank_so_far = true;

    while i < n {
        let c = chars[i];

        if c == '\n' {
            out.plain_char('\n');
            i += 1;
            command_start = lang.command_words;
            line_blank_so_far = true;
            after_fn_kw = false;
            after_type_kw = false;
            continue;
        }
        if c.is_whitespace() {
            out.plain_char(c);
            i += 1;
            continue;
        }

        // Block comments.
        if let Some((open, close)) = lang.block_comment {
            if starts_with(chars, i, open) {
                let end = index_of(chars, i + open.chars().count(), close)
                    .map(|at| at + close.chars().count())
                    .unwrap_or(n);
                out.token(Class::Comment, &slice(chars, i, end));
                i = end;
                line_blank_so_far = false;
                continue;
            }
        }

        // Line comments.
        let previous_is_space = i == 0 || chars[i - 1].is_whitespace();
        if lang.line_comments.iter().any(|marker| {
            starts_with(chars, i, marker) && (!lang.hash_needs_space || previous_is_space)
        }) {
            let end = line_end(chars, i);
            out.token(Class::Comment, &slice(chars, i, end));
            i = end;
            continue;
        }

        // C-family preprocessor lines.
        if lang.preproc && c == '#' && line_blank_so_far {
            let mut j = i + 1;
            while j < n && chars[j] == ' ' {
                j += 1;
            }
            let word_start = j;
            while j < n && chars[j].is_alphabetic() {
                j += 1;
            }
            out.token(Class::Attribute, &slice(chars, i, j));
            i = j;
            let directive = slice(chars, word_start, j);
            if directive == "include" || directive == "import" {
                while i < n && chars[i] == ' ' {
                    out.plain_char(' ');
                    i += 1;
                }
                if i < n && chars[i] == '<' {
                    let end = (i..line_end(chars, i))
                        .find(|&k| chars[k] == '>')
                        .map(|k| k + 1)
                        .unwrap_or_else(|| line_end(chars, i));
                    out.token(Class::String, &slice(chars, i, end));
                    i = end;
                }
            }
            line_blank_so_far = false;
            continue;
        }
        line_blank_so_far = false;

        // Rust attributes, lifetimes, char literals, raw strings.
        if lang.rust_syntax {
            if c == '#' && (starts_with(chars, i, "#[") || starts_with(chars, i, "#![")) {
                let mut depth = 0_i32;
                let mut j = i;
                while j < n {
                    match chars[j] {
                        '[' => depth += 1,
                        ']' => {
                            depth -= 1;
                            if depth == 0 {
                                j += 1;
                                break;
                            }
                        }
                        '\n' if depth <= 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                out.token(Class::Attribute, &slice(chars, i, j));
                i = j;
                continue;
            }
            if c == '\'' {
                if let Some(end) = rust_quote(chars, i) {
                    // `'a'` and `'\n'` are char literals; a bare `'a` is a lifetime.
                    let text = slice(chars, i, end);
                    let class = if text.len() > 1 && text.ends_with('\'') {
                        Class::String
                    } else {
                        Class::Variable
                    };
                    out.token(class, &text);
                    i = end;
                    continue;
                }
            }
            if (c == 'r' || c == 'b') && i + 1 < n {
                if let Some(end) = rust_raw_string(chars, i) {
                    out.token(Class::String, &slice(chars, i, end));
                    i = end;
                    continue;
                }
            }
        }

        // Strings, including prefixed ones (f"..", r"..", b"..").
        if let Some((end, is_key)) = scan_string(lang, chars, i) {
            let class = if is_key {
                Class::Property
            } else {
                Class::String
            };
            out.token(class, &slice(chars, i, end));
            i = end;
            after_fn_kw = false;
            after_type_kw = false;
            command_start = false;
            continue;
        }
        if !lang.string_prefixes.is_empty() && is_ident_start(c) {
            let mut j = i;
            while j < n && j - i < 3 && lang.string_prefixes.contains(chars[j]) {
                j += 1;
            }
            if j > i && j < n && j - i <= 2 {
                if let Some((end, _)) = scan_string(lang, chars, j) {
                    out.token(Class::String, &slice(chars, i, end));
                    i = end;
                    continue;
                }
            }
        }

        // Numbers.
        if c.is_ascii_digit()
            || (c == '.'
                && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit())
                && (i == 0 || !is_ident_char(chars[i - 1], "")))
        {
            let end = scan_number(chars, i);
            out.token(Class::Number, &slice(chars, i, end));
            i = end;
            command_start = false;
            continue;
        }

        // Variables: $name, ${..}, $1, $@.
        if lang.dollar_vars && c == '$' {
            if let Some(end) = scan_dollar(lang, chars, i) {
                out.token(Class::Variable, &slice(chars, i, end));
                i = end;
                command_start = false;
                continue;
            }
            if lang.command_words && chars.get(i + 1) == Some(&'(') {
                out.plain("$(");
                i += 2;
                command_start = true;
                continue;
            }
        }

        // Annotations and decorators: @name, @a.b.c.
        if lang.at_attrs && c == '@' && chars.get(i + 1).is_some_and(|&next| is_ident_start(next)) {
            let mut j = i + 1;
            while j < n && (is_ident_char(chars[j], "") || chars[j] == '.') {
                j += 1;
            }
            out.token(Class::Attribute, &slice(chars, i, j));
            i = j;
            continue;
        }

        // LaTeX commands.
        if lang.backslash_cmds && c == '\\' {
            let mut j = i + 1;
            while j < n && (chars[j].is_alphabetic() || chars[j] == '@') {
                j += 1;
            }
            if j > i + 1 {
                out.token(Class::Keyword, &slice(chars, i, j));
                i = j;
                continue;
            }
            out.plain_char('\\');
            if i + 1 < n && chars[i + 1] != '\n' {
                out.plain_char(chars[i + 1]);
                i += 1;
            }
            i += 1;
            continue;
        }

        // :symbol (Lisp keywords, Ruby and Elixir atoms).
        if lang.colon_symbols
            && c == ':'
            && chars.get(i + 1).is_some_and(|&next| is_ident_start(next))
            && (i == 0 || !is_ident_char(chars[i - 1], lang.extra_ident) && chars[i - 1] != ':')
        {
            let mut j = i + 1;
            while j < n && is_ident_char(chars[j], lang.extra_ident) {
                j += 1;
            }
            out.token(Class::Property, &slice(chars, i, j));
            i = j;
            continue;
        }

        // Shell: command words and options.
        if lang.command_words
            && (is_ident_start(c) || c == '.' || c == '/' || c == '~')
            && command_start
        {
            let mut j = i;
            while j < n && !chars[j].is_whitespace() && !"|&;()<>\"'`$=".contains(chars[j]) {
                j += 1;
            }
            let word = slice(chars, i, j);
            // VAR=value assignment.
            if chars.get(j) == Some(&'=')
                && !word.is_empty()
                && word.chars().all(|w| w.is_alphanumeric() || w == '_')
            {
                out.token(Class::Variable, &word);
                i = j;
                continue;
            }
            if word.is_empty() {
                out.plain_char(c);
                i += 1;
                continue;
            }
            if lang.keywords.contains(&word.as_str()) {
                out.token(Class::Keyword, &word);
                // After these the next word starts a command again.
                command_start = matches!(
                    word.as_str(),
                    "if" | "then" | "else" | "elif" | "do" | "while" | "until" | "time"
                );
            } else {
                out.token(Class::Function, &word);
                command_start = false;
            }
            i = j;
            continue;
        }
        if lang.command_words
            && c == '-'
            && previous_is_space
            && chars
                .get(i + 1)
                .is_some_and(|&next| next == '-' || next.is_alphabetic())
        {
            let mut j = i + 1;
            while j < n && !chars[j].is_whitespace() && !"|&;()<>\"'`=".contains(chars[j]) {
                j += 1;
            }
            out.token(Class::Attribute, &slice(chars, i, j));
            i = j;
            continue;
        }

        // Identifiers and keywords.
        if is_ident_start(c) {
            let mut j = i;
            while j < n && is_ident_char(chars[j], lang.extra_ident) {
                j += 1;
            }
            // A trailing separator character is not part of the word.
            let mut word = slice(chars, i, j);
            while word.ends_with(['-', '.', '/', '\'']) && word.len() > 1 {
                word.pop();
                j -= 1;
            }
            let next = chars.get(j).copied();
            let lookup = if lang.case_insensitive {
                word.to_ascii_lowercase()
            } else {
                word.clone()
            };
            let is_keyword = lang.keywords.contains(&lookup.as_str());
            let class = if is_keyword {
                Some(Class::Keyword)
            } else if lang.types.contains(&lookup.as_str()) {
                Some(Class::Type)
            } else if lang.constants.contains(&lookup.as_str()) {
                Some(Class::Number)
            } else if after_fn_kw {
                Some(Class::Function)
            } else if after_type_kw {
                Some(Class::Type)
            } else if lang.macros && next == Some('!') && chars.get(j + 1) != Some(&'=') {
                j += 1;
                word.push('!');
                Some(Class::Attribute)
            } else if lang.calls && next == Some('(') {
                Some(Class::Function)
            } else if lang.camel_types
                && word.chars().next().is_some_and(char::is_uppercase)
                && word.chars().any(char::is_lowercase)
            {
                Some(Class::Type)
            } else {
                None
            };
            after_fn_kw = is_keyword && FN_DECL.contains(&lookup.as_str());
            after_type_kw = is_keyword && TYPE_DECL.contains(&lookup.as_str());
            match class {
                Some(class) => out.token(class, &word),
                None => out.plain(&word),
            }
            i = j;
            command_start = false;
            continue;
        }

        // Anything else is punctuation.
        if lang.command_words && matches!(c, '|' | '&' | ';' | '(' | '{' | '`') {
            command_start = true;
        }
        after_fn_kw = false;
        after_type_kw = false;
        out.plain_char(c);
        i += 1;
    }
}

/// Rust `'..'`: a char literal or a lifetime. Returns the exclusive end.
fn rust_quote(chars: &[char], at: usize) -> Option<usize> {
    let next = *chars.get(at + 1)?;
    if next == '\\' {
        // Escaped char literal: '\n', '\'', '\u{1f600}'.
        let end = (at + 2..chars.len().min(at + 12)).find(|&k| chars[k] == '\'')?;
        return Some(end + 1);
    }
    if chars.get(at + 2) == Some(&'\'') {
        return Some(at + 3);
    }
    if is_ident_start(next) {
        let mut end = at + 1;
        while end < chars.len() && is_ident_char(chars[end], "") {
            end += 1;
        }
        return Some(end);
    }
    None
}

/// Rust raw strings: `r"..."`, `r#"..."#`, `br##"..."##`.
fn rust_raw_string(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at;
    if chars[i] == 'b' {
        i += 1;
    }
    if chars.get(i) != Some(&'r') {
        return None;
    }
    i += 1;
    let mut hashes = 0;
    while chars.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    if chars.get(i) != Some(&'"') {
        return None;
    }
    i += 1;
    let closing: String = std::iter::once('"')
        .chain(std::iter::repeat_n('#', hashes))
        .collect();
    let end = index_of(chars, i, &closing).map(|k| k + closing.chars().count());
    Some(end.unwrap_or(chars.len()))
}

/// Scans a string starting at `at`. Returns its exclusive end, and whether it
/// is a `"key":` (when the language marks those).
fn scan_string(lang: &Lang, chars: &[char], at: usize) -> Option<(usize, bool)> {
    let (open, close) = lang
        .strings
        .iter()
        .find(|(open, _)| starts_with(chars, at, open))?;
    let multiline = open.chars().count() > 1 || *open == "`";
    let open_len = open.chars().count();
    let close_len = close.chars().count();
    let n = chars.len();
    let mut i = at + open_len;
    while i < n {
        // Shell single quotes have no escapes; everywhere else `\` skips a char.
        if chars[i] == '\\' && !(lang.command_words && *open == "'") {
            i += 2;
            continue;
        }
        if starts_with(chars, i, close) {
            i += close_len;
            let is_key = lang.string_keys && {
                let mut k = i;
                while k < n && (chars[k] == ' ' || chars[k] == '\t') {
                    k += 1;
                }
                chars.get(k) == Some(&':')
            };
            return Some((i.min(n), is_key));
        }
        if chars[i] == '\n' && !multiline {
            return Some((i, false));
        }
        i += 1;
    }
    Some((n, false))
}

fn scan_number(chars: &[char], at: usize) -> usize {
    let n = chars.len();
    let mut i = at;
    // 0x, 0b, 0o prefixes keep their letters.
    if chars[i] == '0' && matches!(chars.get(i + 1), Some('x' | 'X' | 'b' | 'B' | 'o' | 'O')) {
        i += 2;
        while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        return i;
    }
    while i < n {
        let c = chars[i];
        if c.is_ascii_digit()
            || c == '_'
            || (c == '.' && chars.get(i + 1).is_some_and(|next| next.is_ascii_digit()))
        {
            i += 1;
        } else if (c == 'e' || c == 'E')
            && (chars.get(i + 1).is_some_and(|next| next.is_ascii_digit())
                || (matches!(chars.get(i + 1), Some('+' | '-'))
                    && chars.get(i + 2).is_some_and(|next| next.is_ascii_digit())))
        {
            i += 2;
        } else if c.is_ascii_alphabetic() {
            // Suffixes and units: u32, f64, 10px, 5ms.
            i += 1;
        } else {
            break;
        }
    }
    i
}

fn scan_dollar(lang: &Lang, chars: &[char], at: usize) -> Option<usize> {
    let n = chars.len();
    let next = *chars.get(at + 1)?;
    if next == '{' {
        let close = (at + 2..n).find(|&k| chars[k] == '}' || chars[k] == '\n')?;
        return Some(if chars[close] == '}' {
            close + 1
        } else {
            close
        });
    }
    if next == '(' && lang.make_parens {
        let close = (at + 2..n).find(|&k| chars[k] == ')' || chars[k] == '\n')?;
        return Some(if chars[close] == ')' {
            close + 1
        } else {
            close
        });
    }
    if is_ident_start(next) {
        let mut j = at + 1;
        while j < n && is_ident_char(chars[j], "") {
            j += 1;
        }
        return Some(j);
    }
    if next.is_ascii_digit() || "@?!#$*<^%".contains(next) {
        return Some(at + 2);
    }
    None
}

// ---------------------------------------------------------------------------
// Diff
// ---------------------------------------------------------------------------

fn lex_diff(src: &str, out: &mut Html) {
    for line in src.split_inclusive('\n') {
        let (text, newline) = match line.strip_suffix('\n') {
            Some(text) => (text, "\n"),
            None => (line, ""),
        };
        let class = if text.starts_with("+++") || text.starts_with("---") {
            Some(Class::Property)
        } else if text.starts_with("@@") {
            Some(Class::DiffHunk)
        } else if text.starts_with('+') {
            Some(Class::DiffAdd)
        } else if text.starts_with('-') {
            Some(Class::DiffDel)
        } else if text.starts_with("diff ")
            || text.starts_with("index ")
            || text.starts_with("new file")
            || text.starts_with("deleted file")
            || text.starts_with("similarity ")
            || text.starts_with("rename ")
        {
            Some(Class::Comment)
        } else {
            None
        };
        match class {
            Some(class) => out.token(class, text),
            None => out.plain(text),
        }
        out.plain(newline);
    }
}

// ---------------------------------------------------------------------------
// YAML and key/value formats
// ---------------------------------------------------------------------------

fn lex_yaml(src: &str, out: &mut Html) {
    for line in src.split_inclusive('\n') {
        let (text, newline) = match line.strip_suffix('\n') {
            Some(text) => (text, "\n"),
            None => (line, ""),
        };
        lex_yaml_line(text, out);
        out.plain(newline);
    }
}

fn lex_yaml_line(text: &str, out: &mut Html) {
    let trimmed = text.trim_start();
    out.plain(&text[..text.len() - trimmed.len()]);
    if trimmed == "---" || trimmed == "..." {
        out.token(Class::Keyword, trimmed);
        return;
    }
    // Sequence markers: "- ", "- - ".
    let mut rest = trimmed;
    while let Some(after) = rest.strip_prefix("- ") {
        out.plain("- ");
        rest = after.trim_start();
    }
    if rest == "-" {
        out.plain("-");
        return;
    }
    if rest.starts_with('#') {
        out.token(Class::Comment, rest);
        return;
    }
    if let Some(split) = yaml_key_end(rest) {
        out.token(Class::Property, &rest[..split]);
        out.plain(":");
        lex(&YAML_VALUES, &rest[split + 1..], out);
        return;
    }
    lex(&YAML_VALUES, rest, out);
}

/// Byte index of the `:` that ends a mapping key at the start of `rest`.
fn yaml_key_end(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;
    if matches!(
        first,
        b'[' | b'{' | b'|' | b'>' | b'&' | b'*' | b'!' | b'%' | b'@'
    ) {
        return None;
    }
    if first == b'"' || first == b'\'' {
        let close = rest[1..].find(first as char)? + 1;
        return (rest[close + 1..].starts_with(':')).then_some(close + 1);
    }
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'#' if index > 0 && bytes[index - 1] == b' ' => return None,
            b':' if bytes.get(index + 1).is_none_or(|next| *next == b' ') => {
                return (index > 0).then_some(index)
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn lex_kv(src: &str, values: &Lang, out: &mut Html) {
    for line in src.split_inclusive('\n') {
        let (text, newline) = match line.strip_suffix('\n') {
            Some(text) => (text, "\n"),
            None => (line, ""),
        };
        let trimmed = text.trim_start();
        out.plain(&text[..text.len() - trimmed.len()]);
        if trimmed.starts_with('#') || trimmed.starts_with(';') {
            out.token(Class::Comment, trimmed);
        } else if trimmed.starts_with('[') {
            let close = trimmed.rfind(']').map(|at| at + 1).unwrap_or(trimmed.len());
            out.token(Class::Tag, &trimmed[..close]);
            lex(values, &trimmed[close..], out);
        } else if let Some(at) = trimmed.find('=') {
            let key = &trimmed[..at];
            if key.contains('"') || key.contains('\'') {
                lex(values, trimmed, out);
            } else {
                out.token(Class::Property, key.trim_end());
                out.plain(&key[key.trim_end().len()..]);
                out.plain("=");
                lex(values, &trimmed[at + 1..], out);
            }
        } else {
            lex(values, trimmed, out);
        }
        out.plain(newline);
    }
}

// ---------------------------------------------------------------------------
// HTML / XML
// ---------------------------------------------------------------------------

fn lex_html(src: &str, out: &mut Html) {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if starts_with(&chars, i, "<!--") {
            let end = index_of(&chars, i + 4, "-->").map(|at| at + 3).unwrap_or(n);
            out.token(Class::Comment, &slice(&chars, i, end));
            i = end;
        } else if c == '<'
            && chars
                .get(i + 1)
                .is_some_and(|next| matches!(next, '!' | '?'))
        {
            let end = (i..n)
                .find(|&k| chars[k] == '>')
                .map(|k| k + 1)
                .unwrap_or(n);
            out.token(Class::Keyword, &slice(&chars, i, end));
            i = end;
        } else if c == '<'
            && chars
                .get(i + 1)
                .is_some_and(|&next| next == '/' || is_ident_start(next))
        {
            i = lex_html_tag(&chars, i, out);
        } else if c == '&' {
            let end = (i + 1..n.min(i + 10))
                .find(|&k| chars[k] == ';')
                .map(|k| k + 1);
            match end {
                Some(end)
                    if end > i + 2
                        && chars[i + 1..end - 1]
                            .iter()
                            .all(|e| e.is_alphanumeric() || *e == '#') =>
                {
                    out.token(Class::Number, &slice(&chars, i, end));
                    i = end;
                }
                _ => {
                    out.plain_char('&');
                    i += 1;
                }
            }
        } else {
            out.plain_char(c);
            i += 1;
        }
    }
}

/// Lexes one tag and, for `<script>`/`<style>`, the embedded code. Returns
/// the index just past everything consumed.
fn lex_html_tag(chars: &[char], start: usize, out: &mut Html) -> usize {
    let n = chars.len();
    let mut i = start + 1;
    out.plain_char('<');
    if chars[i] == '/' {
        out.plain_char('/');
        i += 1;
    }
    let name_start = i;
    while i < n && (is_ident_char(chars[i], "-:.")) {
        i += 1;
    }
    let name = slice(chars, name_start, i).to_ascii_lowercase();
    out.token(Class::Tag, &slice(chars, name_start, i));
    let closing = chars[start + 1] == '/';
    let mut self_closing = false;
    while i < n {
        let c = chars[i];
        if c == '>' {
            out.plain_char('>');
            i += 1;
            break;
        }
        if c == '/' {
            self_closing = chars.get(i + 1) == Some(&'>');
            out.plain_char('/');
            i += 1;
        } else if c == '"' || c == '\'' {
            let end = (i + 1..n)
                .find(|&k| chars[k] == c)
                .map(|k| k + 1)
                .unwrap_or(n);
            out.token(Class::String, &slice(chars, i, end));
            i = end;
        } else if is_ident_start(c) || c == '@' || c == ':' {
            let attr_start = i;
            while i < n && (is_ident_char(chars[i], "-:.@")) {
                i += 1;
            }
            if i == attr_start {
                out.plain_char(c);
                i += 1;
            } else {
                out.token(Class::Property, &slice(chars, attr_start, i));
            }
        } else if c == '=' {
            out.plain_char('=');
            i += 1;
            // Unquoted attribute value.
            let value_start = i;
            if i < n && chars[i] != '"' && chars[i] != '\'' {
                while i < n && !chars[i].is_whitespace() && chars[i] != '>' {
                    i += 1;
                }
                out.token(Class::String, &slice(chars, value_start, i));
            }
        } else {
            out.plain_char(c);
            i += 1;
        }
    }
    if !closing && !self_closing && (name == "script" || name == "style") {
        let close_tag = format!("</{name}");
        let lowered: Vec<char> = chars[i..].iter().map(|c| c.to_ascii_lowercase()).collect();
        let relative = index_of(&lowered, 0, &close_tag).unwrap_or(lowered.len());
        let body = &chars[i..i + relative];
        if name == "script" {
            lex_chars(&JAVASCRIPT, body, out);
        } else {
            let text: String = body.iter().collect();
            lex_css(&text, false, out);
        }
        i += relative;
    }
    i
}

// ---------------------------------------------------------------------------
// CSS / SCSS / Less
// ---------------------------------------------------------------------------

fn lex_css(src: &str, nested: bool, out: &mut Html) {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut depth = 0_i32;
    while i < n {
        let c = chars[i];
        if c.is_whitespace() {
            out.plain_char(c);
            i += 1;
        } else if starts_with(&chars, i, "/*") {
            let end = index_of(&chars, i + 2, "*/").map(|at| at + 2).unwrap_or(n);
            out.token(Class::Comment, &slice(&chars, i, end));
            i = end;
        } else if nested && starts_with(&chars, i, "//") {
            let end = line_end(&chars, i);
            out.token(Class::Comment, &slice(&chars, i, end));
            i = end;
        } else if c == '"' || c == '\'' {
            let end = (i + 1..n)
                .find(|&k| chars[k] == c || chars[k] == '\n')
                .map(|k| if chars[k] == c { k + 1 } else { k })
                .unwrap_or(n);
            out.token(Class::String, &slice(&chars, i, end));
            i = end;
        } else if c == '{' {
            depth += 1;
            out.plain_char(c);
            i += 1;
        } else if c == '}' {
            depth = (depth - 1).max(0);
            out.plain_char(c);
            i += 1;
        } else if c == '@' {
            let mut j = i + 1;
            while j < n && is_ident_char(chars[j], "-") {
                j += 1;
            }
            let class = if nested && depth > 0 {
                Class::Variable
            } else {
                Class::Keyword
            };
            out.token(class, &slice(&chars, i, j));
            i = j.max(i + 1);
        } else if c == '$' && nested {
            let mut j = i + 1;
            while j < n && is_ident_char(chars[j], "-") {
                j += 1;
            }
            out.token(Class::Variable, &slice(&chars, i, j));
            i = j.max(i + 1);
        } else if c == '#' {
            let mut j = i + 1;
            while j < n && is_ident_char(chars[j], "-") {
                j += 1;
            }
            let word = slice(&chars, i + 1, j);
            let is_color = depth > 0
                && matches!(word.len(), 3 | 4 | 6 | 8)
                && word.chars().all(|d| d.is_ascii_hexdigit());
            out.token(
                if is_color { Class::Number } else { Class::Tag },
                &slice(&chars, i, j),
            );
            i = j.max(i + 1);
        } else if c == '!' && starts_with(&chars, i, "!important") {
            out.token(Class::Keyword, "!important");
            i += "!important".len();
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let mut end = scan_number(&chars, i);
            if chars.get(end) == Some(&'%') {
                end += 1;
            }
            out.token(Class::Number, &slice(&chars, i, end));
            i = end;
        } else if (c == '.' || c == ':')
            && depth == 0
            && chars
                .get(i + 1)
                .is_some_and(|&next| is_ident_start(next) || next == ':')
        {
            let mut j = i + 1;
            while j < n && (is_ident_char(chars[j], "-:")) {
                j += 1;
            }
            out.token(Class::Tag, &slice(&chars, i, j));
            i = j;
        } else if is_ident_start(c)
            || (c == '-'
                && chars
                    .get(i + 1)
                    .is_some_and(|&next| is_ident_start(next) || next == '-'))
        {
            let mut j = i;
            while j < n && is_ident_char(chars[j], "-") {
                j += 1;
            }
            let word = slice(&chars, i, j);
            let mut k = j;
            while k < n && (chars[k] == ' ' || chars[k] == '\t') {
                k += 1;
            }
            let followed_by_colon = chars.get(k) == Some(&':') && chars.get(k + 1) != Some(&':');
            let class = if word.starts_with("--") {
                Some(Class::Variable)
            } else if chars.get(j) == Some(&'(') {
                Some(Class::Function)
            } else if depth > 0 && followed_by_colon && !is_pseudo_selector_context(&chars, k) {
                Some(Class::Property)
            } else if depth == 0 {
                Some(Class::Tag)
            } else {
                None
            };
            match class {
                Some(class) => out.token(class, &word),
                None => out.plain(&word),
            }
            i = j;
        } else {
            out.plain_char(c);
            i += 1;
        }
    }
}

/// In nested syntaxes `a:hover { .. }` inside a block is a selector, not a
/// property: look ahead on the same line for `{` before `;`.
fn is_pseudo_selector_context(chars: &[char], colon: usize) -> bool {
    for &c in &chars[colon..] {
        match c {
            ';' | '}' | '\n' => return false,
            '{' => return true,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::highlight;

    /// Class of the token whose text is exactly `text`, if any.
    fn class_of(html: &str, text: &str) -> Option<String> {
        let escaped = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let needle = format!(">{escaped}</span>");
        let at = html.find(&needle)?;
        let before = &html[..at];
        let start = before.rfind("class=\"")? + "class=\"".len();
        let end = before[start..].find('"')? + start;
        Some(before[start..end].to_owned())
    }

    fn assert_class(language: &str, code: &str, text: &str, class: &str) {
        let html = highlight(language, code);
        assert_eq!(
            class_of(&html, text).as_deref(),
            Some(class),
            "`{text}` in {language} should be `{class}`: {html}"
        );
    }

    #[test]
    fn rust_tokens() {
        let code = "#[derive(Debug)]\nfn main() { let x: u32 = 42; println!(\"hi\"); // note\n}";
        assert_class("rust", code, "fn", "k");
        assert_class("rust", code, "let", "k");
        assert_class("rust", code, "main", "f");
        assert_class("rust", code, "u32", "t");
        assert_class("rust", code, "42", "n");
        assert_class("rust", code, "println!", "a");
        assert_class("rust", code, "\"hi\"", "s");
        assert_class("rust", code, "// note", "c");
        assert_class("rust", code, "#[derive(Debug)]", "a");
    }

    #[test]
    fn rust_lifetimes_chars_and_raw_strings() {
        let code = "fn f<'a>(x: &'a str) -> char { let c = 'x'; let r = r#\"a \"b\" c\"#; c }";
        assert_class("rust", code, "'a", "v");
        assert_class("rust", code, "'x'", "s");
        assert_class("rust", code, "r#\"a \"b\" c\"#", "s");
    }

    #[test]
    fn python_tokens_and_prefixed_strings() {
        let code = "@cache\ndef greet(name: str) -> None:\n    \"\"\"doc\"\"\"\n    print(f\"hi {name}\")  # c\n";
        assert_class("python", code, "@cache", "a");
        assert_class("python", code, "def", "k");
        assert_class("python", code, "greet", "f");
        assert_class("python", code, "str", "t");
        assert_class("python", code, "None", "n");
        assert_class("python", code, "\"\"\"doc\"\"\"", "s");
        assert_class("python", code, "print", "f");
        assert_class("python", code, "f\"hi {name}\"", "s");
        assert_class("py", code, "# c", "c");
    }

    #[test]
    fn javascript_and_typescript() {
        let code = "const total = items.map((x) => x * 2.5); // sum\nclass Box extends Base {}";
        assert_class("js", code, "const", "k");
        assert_class("javascript", code, "map", "f");
        assert_class("js", code, "2.5", "n");
        assert_class("js", code, "Box", "t");
        assert_class("ts", "interface User { id: number }", "interface", "k");
        assert_class("ts", "interface User { id: number }", "number", "t");
    }

    #[test]
    fn json_marks_keys_and_values_differently() {
        let code = "{\"name\": \"owui\", \"n\": 3, \"ok\": true, \"x\": null}";
        assert_class("json", code, "\"name\"", "p");
        assert_class("json", code, "\"owui\"", "s");
        assert_class("json", code, "3", "n");
        assert_class("json", code, "true", "n");
        assert_class("json", code, "null", "n");
    }

    #[test]
    fn yaml_keys_values_and_comments() {
        let code = "name: owui\nitems:\n  - id: 1\n    on: true  # flag\nurl: \"http://x\"\n";
        assert_class("yaml", code, "name", "p");
        assert_class("yml", code, "id", "p");
        assert_class("yaml", code, "1", "n");
        assert_class("yaml", code, "true", "n");
        assert_class("yaml", code, "# flag", "c");
        assert_class("yaml", code, "\"http://x\"", "s");
    }

    #[test]
    fn toml_sections_keys_and_values() {
        let code = "[package]\nname = \"owui\" # n\nversion = 1\n";
        assert_class("toml", code, "[package]", "g");
        assert_class("toml", code, "name", "p");
        assert_class("toml", code, "\"owui\"", "s");
        assert_class("toml", code, "1", "n");
        assert_class("toml", code, "# n", "c");
    }

    #[test]
    fn shell_commands_options_variables_and_comments() {
        let code = "# setup\nsudo pacman -S --needed git && echo \"$HOME\" | grep x\nexport FOO=bar\nif true; then ls; fi\n";
        assert_class("bash", code, "# setup", "c");
        assert_class("sh", code, "sudo", "f");
        assert_class("sh", code, "-S", "a");
        assert_class("sh", code, "--needed", "a");
        assert_class("sh", code, "echo", "f");
        assert_class("sh", code, "grep", "f");
        assert_class("sh", code, "export", "k");
        assert_class("sh", code, "if", "k");
        assert_class("sh", code, "ls", "f");
        let html = highlight("sh", code);
        assert!(
            html.contains("<span class=\"s\">\"$HOME\"</span>"),
            "{html}"
        );
    }

    #[test]
    fn shell_hash_inside_words_is_not_a_comment() {
        let html = highlight("sh", "echo ${#arr[@]} $# a#b\n");
        assert!(!html.contains("class=\"c\""), "{html}");
    }

    #[test]
    fn sql_is_case_insensitive() {
        let code = "SELECT name, count(*) FROM users WHERE id = 7 -- c\n";
        assert_class("sql", code, "SELECT", "k");
        assert_class("sql", code, "FROM", "k");
        assert_class("sql", code, "count", "f");
        assert_class("sql", code, "7", "n");
        assert_class("sql", code, "-- c", "c");
    }

    #[test]
    fn html_tags_attributes_and_embedded_code() {
        let code = "<div class=\"a\" id=x><!-- c --><script>let y = 1;</script></div>";
        assert_class("html", code, "div", "g");
        assert_class("html", code, "class", "p");
        assert_class("html", code, "\"a\"", "s");
        assert_class("html", code, "<!-- c -->", "c");
        assert_class("html", code, "let", "k");
        assert_class("html", code, "1", "n");
    }

    #[test]
    fn css_selectors_properties_and_values() {
        let code = ".card:hover { color: #fff; margin: 4px 0; --x: 1; background: rgb(1, 2, 3) !important; }\n";
        assert_class("css", code, ".card:hover", "g");
        assert_class("css", code, "color", "p");
        assert_class("css", code, "#fff", "n");
        assert_class("css", code, "4px", "n");
        assert_class("css", code, "--x", "v");
        assert_class("css", code, "rgb", "f");
        assert_class("css", code, "!important", "k");
    }

    #[test]
    fn diff_lines() {
        let code = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n same\n";
        assert_class("diff", code, "+new", "da");
        assert_class("diff", code, "-old", "dd");
        assert_class("diff", code, "@@ -1 +1 @@", "dh");
        assert_class("patch", code, "--- a/x", "p");
    }

    #[test]
    fn c_preprocessor_and_includes() {
        let code = "#include <stdio.h>\nint main(void) { return 0; }\n";
        assert_class("c", code, "#include", "a");
        assert_class("c", code, "<stdio.h>", "s");
        assert_class("c", code, "int", "t");
        assert_class("c", code, "return", "k");
        assert_class("c", code, "main", "f");
    }

    #[test]
    fn declaration_keywords_name_what_follows() {
        assert_class("go", "func Run() {}", "Run", "f");
        assert_class("java", "public class Greeter {}", "Greeter", "t");
        assert_class("ruby", "def hello; end", "hello", "f");
    }

    #[test]
    fn language_names_are_normalized_from_fence_info() {
        for info in ["Rust", "rust,ignore", "{.rust}", "rust title=\"x\"", " rs "] {
            assert_class(info, "fn a() {}", "fn", "k");
        }
    }

    #[test]
    fn unknown_or_missing_languages_are_escaped_but_plain() {
        for language in ["", "text", "nonsense-lang"] {
            let html = highlight(language, "a < b && c > d");
            assert_eq!(html, "a &lt; b &amp;&amp; c &gt; d");
        }
    }

    #[test]
    fn code_cannot_inject_markup() {
        for language in [
            "html", "js", "rust", "python", "css", "yaml", "toml", "sh", "",
        ] {
            let html = highlight(language, "<script>alert(1)</script> & \"x\" <b>");
            assert!(!html.contains("<script>"), "{language}: {html}");
            assert!(!html.contains("<b>"), "{language}: {html}");
        }
    }

    #[test]
    fn unterminated_constructs_do_not_panic_or_swallow_the_rest() {
        for language in [
            "rust", "python", "js", "c", "html", "css", "yaml", "toml", "sh", "json", "lua", "sql",
        ] {
            for code in [
                "\"open string",
                "/* open comment",
                "<div class=\"x",
                "'a",
                "r#\"raw",
                "{",
                "$",
                "${",
                "#[",
                "\\",
            ] {
                let _ = highlight(language, code);
            }
        }
        // A broken string ends at the line break, so later lines still lex.
        assert_class("js", "let a = \"oops\nlet b = 1;", "1", "n");
    }

    #[test]
    fn special_characters_are_escaped_inside_and_outside_tokens() {
        let html = highlight("rust", "let s = \"a<b&c\"; // x > y\n");
        assert!(html.contains("a&lt;b&amp;c"), "{html}");
        assert!(html.contains("x &gt; y"), "{html}");
        assert!(!html.contains("a<b"), "{html}");
    }

    #[test]
    fn very_large_input_falls_back_to_plain_text() {
        let big = "let x = 1;\n".repeat(30_000);
        let html = highlight("rust", &big);
        assert!(!html.contains("<span"));
        assert_eq!(html.len(), big.len());
    }
}
