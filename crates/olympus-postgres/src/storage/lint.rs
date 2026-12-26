//! The expand-only lint: a migration must keep the previous release working on the new schema.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintViolation {
    pub file: String,
    pub rule: &'static str,
    pub line: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum LintError {
    #[error("cannot read {}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("migration {0} has no numeric version prefix")]
    Version(String),
}

/// Lints the `.sql` files of `dir` whose version is above `above_version`, in version order.
pub fn lint_dir(dir: &Path, above_version: i64) -> Result<Vec<LintViolation>, LintError> {
    let io = |path: &Path| {
        let path = path.to_owned();
        move |source| LintError::Io { path, source }
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(io(dir))? {
        let path = entry.map_err(io(dir))?.path();
        if path.extension().is_none_or(|ext| ext != "sql") {
            continue;
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let version: i64 = name
            .split('_')
            .next()
            .and_then(|prefix| prefix.parse().ok())
            .ok_or_else(|| LintError::Version(name.clone()))?;
        if version > above_version {
            files.push((version, name, path));
        }
    }
    files.sort();
    let mut violations = Vec::new();
    for (_, name, path) in files {
        let sql = std::fs::read_to_string(&path).map_err(io(&path))?;
        violations.extend(lint_sql(&name, &sql));
    }
    Ok(violations)
}

/// The statements of `sql` that the previous release may not survive. Matching ignores case.
pub fn lint_sql(file_name: &str, sql: &str) -> Vec<LintViolation> {
    let mut violations = Vec::new();
    for statement in tokens(sql).split(|token| token.text == ";") {
        let alters_table =
            matches!(statement, [a, b, ..] if a.text == "ALTER" && b.text == "TABLE");
        for clause in clauses(statement) {
            for (rule, line) in broken_rules(clause, alters_table) {
                violations.push(LintViolation {
                    file: file_name.to_owned(),
                    rule,
                    line,
                });
            }
        }
    }
    violations
}

struct Token {
    text: String,
    line: usize,
}

/// Upper-cased words and punctuation, without comments and string literals. Dollar-quoted bodies
/// are read as SQL, so that a `DO` block cannot hide a statement.
fn tokens(sql: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = sql.chars().peekable();
    let mut line = 1;
    while let Some(c) = chars.next() {
        match c {
            '\n' => line += 1,
            '-' if chars.peek() == Some(&'-') => while chars.next_if(|&c| c != '\n').is_some() {},
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut previous = ' ';
                for c in chars.by_ref() {
                    line += usize::from(c == '\n');
                    if previous == '*' && c == '/' {
                        break;
                    }
                    previous = c;
                }
            }
            '\'' | '"' => {
                let start = line;
                let mut name = String::new();
                for next in chars.by_ref() {
                    if next == c {
                        break;
                    }
                    line += usize::from(next == '\n');
                    name.push(next);
                }
                if c == '"' {
                    // A quoted identifier is never a keyword.
                    tokens.push(Token {
                        text: format!("\"{name}"),
                        line: start,
                    });
                }
            }
            c if c.is_alphanumeric() || c == '_' => {
                let mut word = c.to_ascii_uppercase().to_string();
                while let Some(next) = chars.next_if(|&c| c.is_alphanumeric() || c == '_') {
                    word.push(next.to_ascii_uppercase());
                }
                tokens.push(Token { text: word, line });
            }
            '(' | ')' | ',' | ';' => tokens.push(Token {
                text: c.to_string(),
                line,
            }),
            _ => {}
        }
    }
    tokens
}

/// Splits a statement at the commas outside parentheses, one `ALTER TABLE` action each.
fn clauses(statement: &[Token]) -> impl Iterator<Item = &[Token]> {
    let mut depth = 0_i32;
    statement.split(move |token| {
        match token.text.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        depth == 0 && token.text == ","
    })
}

fn broken_rules(clause: &[Token], alters_table: bool) -> Vec<(&'static str, usize)> {
    let word = |i: usize| clause.get(i).map_or("", |token| token.text.as_str());
    let mut found = Vec::new();
    for (i, token) in clause.iter().enumerate() {
        let rule = match token.text.as_str() {
            "RENAME" => Some("rename"),
            "DROP" => match word(i + 1) {
                "TABLE" => Some("drop-table"),
                "COLUMN" => Some("drop-column"),
                "CONSTRAINT" => Some("drop-constraint"),
                "TYPE" => Some("drop-type"),
                "DEFAULT" | "NOT" | "IDENTITY" | "EXPRESSION" => None,
                // `COLUMN` is optional in `ALTER TABLE`.
                _ => alters_table.then_some("drop-column"),
            },
            "SET" if word(i + 1) == "NOT" && word(i + 2) == "NULL" => Some("set-not-null"),
            "ALTER" => {
                let name = i + 1 + usize::from(word(i + 1) == "COLUMN");
                let retyped = word(name + 1) == "TYPE"
                    || (word(name + 1) == "SET" && word(name + 2) == "DATA");
                retyped.then_some("alter-column-type")
            }
            "ADD" if adds_required_column(&clause[i + 1..]) => Some("add-column-not-null"),
            _ => None,
        };
        found.extend(rule.map(|rule| (rule, token.line)));
    }
    found
}

/// Whether the words after `ADD` declare a `NOT NULL` column that old inserts cannot fill.
fn adds_required_column(rest: &[Token]) -> bool {
    let constraint = rest.first().is_some_and(|token| {
        [
            "CONSTRAINT",
            "PRIMARY",
            "UNIQUE",
            "CHECK",
            "FOREIGN",
            "EXCLUDE",
            "VALUE",
        ]
        .contains(&token.text.as_str())
    });
    let mut depth = 0_i32;
    let mut required = false;
    let mut filled = false;
    for (i, token) in rest.iter().enumerate() {
        match token.text.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            "DEFAULT" | "GENERATED" if depth == 0 => filled = true,
            "NOT" if depth == 0 => required |= rest.get(i + 1).is_some_and(|t| t.text == "NULL"),
            _ => {}
        }
    }
    !constraint && required && !filled
}
