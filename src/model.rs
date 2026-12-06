use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ---------- TOML 条目模型（保留注释） ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Key,
    Section,
    ArraySection,
    Comment,
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: usize,
    pub kind: Kind,
    pub section: String,
    pub array_index: usize,
    pub key: String,
    pub value: String,
    pub inline: String,
    pub leading: Vec<String>,
    pub path: String,
    pub line: usize,
}

impl Entry {
    /// 左列显示的键值文本（不含注释）。
    pub fn display(&self) -> String {
        match self.kind {
            Kind::Key => format!("{} = {}", self.key, self.value),
            Kind::Section => format!("[{}]", self.section),
            Kind::ArraySection => format!("[[{}]]", self.section),
            Kind::Comment => self.leading.first().cloned().unwrap_or_default(),
            Kind::Blank => String::new(),
        }
    }
}

/// 找不在引号内的目标字符位置。
pub fn find_unquoted(line: &str, target: char) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escape = false;
    for (i, c) in line.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if c == '\\' && quote == Some('"') {
            escape = true;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            continue;
        }
        if c == target {
            return Some(i);
        }
    }
    None
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn parse_key(text: &str) -> Option<String> {
    let t = text.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return Some(unescape_basic(&t[1..t.len() - 1]));
    }
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return Some(t[1..t.len() - 1].to_string());
    }
    if !t.is_empty() && t.chars().all(is_key_char) {
        return Some(t.to_string());
    }
    None
}

fn triple_delim(v: &str) -> Option<&'static str> {
    let s = v.trim_start();
    if s.starts_with("\"\"\"") {
        Some("\"\"\"")
    } else if s.starts_with("'''") {
        Some("'''")
    } else {
        None
    }
}

/// 值是否跨行未闭合（数组/内联表/三引号字符串）。
fn value_needs_more(v: &str) -> bool {
    let t = v.trim_start();
    if let Some(delim) = triple_delim(t) {
        return t[3..].find(delim).is_none();
    }
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escape = false;
    for c in t.chars() {
        if escape {
            escape = false;
            continue;
        }
        if let Some(q) = quote {
            if c == '\\' && q == '"' {
                escape = true;
                continue;
            }
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    depth > 0 || quote.is_some()
}

/// 去掉引号外的行尾注释（引号内的 `#` 保留）。
fn strip_inline_comment(s: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escape = false;
    for (i, c) in s.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if let Some(q) = quote {
            if c == '\\' && q == '"' {
                escape = true;
                continue;
            }
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '#' => return &s[..i],
            _ => {}
        }
    }
    s
}

/// 把 TOML 解析为条目列表，保留每一行的注释。
/// 跨行值（数组、内联表、三引号字符串）折叠为同一条键的一行值。
pub fn parse(text: &str) -> Vec<Entry> {
    let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let lines: Vec<&str> = body.lines().collect();
    let mut out = Vec::new();
    let mut section = String::new();
    let mut array_counters: HashMap<String, usize> = HashMap::new();
    let mut array_index = 0usize;
    let mut leading: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line_no = i + 1;
        let raw = lines[i];
        i += 1;
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            out.push(Entry {
                id: out.len(),
                kind: Kind::Blank,
                section: section.clone(),
                array_index,
                key: String::new(),
                value: String::new(),
                inline: String::new(),
                leading: Vec::new(),
                path: format!("@line:{}", line_no),
                line: line_no,
            });
            continue;
        }

        if trimmed.starts_with('#') {
            leading.push(trimmed.to_string());
            out.push(Entry {
                id: out.len(),
                kind: Kind::Comment,
                section: section.clone(),
                array_index,
                key: String::new(),
                value: String::new(),
                inline: String::new(),
                leading: vec![trimmed.to_string()],
                path: format!("@line:{}", line_no),
                line: line_no,
            });
            continue;
        }

        if trimmed.starts_with("[[") && trimmed.ends_with("]]") {
            let name = trimmed[2..trimmed.len() - 2].trim().to_string();
            section = name.clone();
            let count = array_counters.entry(name.clone()).or_insert(0);
            *count += 1;
            array_index = *count;
            let path = format!("[[{}]]#{}", name, array_index);
            out.push(Entry {
                id: out.len(),
                kind: Kind::ArraySection,
                section: name,
                array_index,
                key: String::new(),
                value: String::new(),
                inline: String::new(),
                leading: std::mem::take(&mut leading),
                path,
                line: line_no,
            });
            continue;
        }

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let name = trimmed[1..trimmed.len() - 1].trim().to_string();
            section = name.clone();
            array_index = 0;
            let path = format!("[{}]", name);
            out.push(Entry {
                id: out.len(),
                kind: Kind::Section,
                section: name,
                array_index,
                key: String::new(),
                value: String::new(),
                inline: String::new(),
                leading: std::mem::take(&mut leading),
                path,
                line: line_no,
            });
            continue;
        }

        if let Some(eq) = find_unquoted(trimmed, '=') {
            let key_text = trimmed[..eq].trim();
            let key = parse_key(key_text).unwrap_or_else(|| key_text.to_string());
            let rest = &trimmed[eq + 1..];
            let (value_text, inline_comment) = match find_unquoted(rest, '#') {
                Some(hash) => (rest[..hash].trim().to_string(), rest[hash..].trim().to_string()),
                None => (rest.trim().to_string(), String::new()),
            };
            let mut value = value_text;
            // 跨行值折叠为一行：数组/内联表/三引号字符串的续行并入当前键。
            while value_needs_more(&value) && i < lines.len() {
                let next = lines[i].trim();
                i += 1;
                let in_triple = triple_delim(&value)
                    .map(|d| !value.trim_start()[3..].contains(d))
                    .unwrap_or(false);
                let piece = if in_triple {
                    next
                } else {
                    strip_inline_comment(next).trim()
                };
                if !piece.is_empty() {
                    if piece.starts_with(']') || piece.starts_with('}') {
                        while value.ends_with(' ') {
                            value.pop();
                        }
                        if value.ends_with(',') {
                            value.pop();
                        }
                    } else if !value.ends_with(' ')
                        && !value.ends_with('[')
                        && !value.ends_with('{')
                    {
                        value.push(' ');
                    }
                    value.push_str(piece);
                }
            }
            let base = if section.is_empty() {
                key.clone()
            } else if array_index > 0 {
                format!("{}#{}", section, array_index)
            } else {
                section.clone()
            };
            let full_path = if section.is_empty() {
                key.clone()
            } else if array_index > 0 {
                format!("{}#{}.{}", section, array_index, key)
            } else {
                format!("{}.{}", section, key)
            };
            let _ = base;
            out.push(Entry {
                id: out.len(),
                kind: Kind::Key,
                section: section.clone(),
                array_index,
                key,
                value,
                inline: inline_comment,
                leading: std::mem::take(&mut leading),
                path: full_path,
                line: line_no,
            });
            continue;
        }

        // 无 "=" 且非注释的行（如多行字符串续行）：作为孤立文本行保留。
        out.push(Entry {
            id: out.len(),
            kind: Kind::Comment,
            section: section.clone(),
            array_index,
            key: String::new(),
            value: String::new(),
            inline: String::new(),
            leading: vec![trimmed.to_string()],
            path: format!("@line:{}", line_no),
            line: line_no,
        });
    }
    out
}

fn unescape_basic(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn escape_basic(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

/// 值的规范化比较：统一空白、去掉字符串外层引号差异、布尔小写。
pub fn canonical_value(value: &str) -> String {
    let t = value.trim();
    if t.len() >= 2 {
        let bytes = t.as_bytes();
        if (bytes[0] == b'"' && bytes[t.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[t.len() - 1] == b'\'')
        {
            if bytes[0] == b'"' {
                return format!("s:{}", unescape_basic(&t[1..t.len() - 1]));
            }
            return format!("s:{}", &t[1..t.len() - 1]);
        }
    }
    match t.to_ascii_lowercase().as_str() {
        "true" => "b:true".to_string(),
        "false" => "b:false".to_string(),
        _ => t.to_string(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub overridden: bool,
    pub changed: bool,
}

/// 计算默认条目对应的标记：用户在右列存在该键路径 → 已覆盖；值不同 → 已改。
pub fn compute_marks(default: &[Entry], user: &[Entry]) -> HashMap<String, Mark> {
    let mut user_values: HashMap<String, String> = HashMap::new();
    for e in user {
        if e.kind == Kind::Key {
            user_values.insert(e.path.clone(), canonical_value(&e.value));
        }
    }
    let mut marks = HashMap::new();
    for e in default {
        if e.kind != Kind::Key {
            continue;
        }
        let mark = match user_values.get(&e.path) {
            None => Mark::default(),
            Some(uv) => Mark {
                overridden: true,
                changed: uv != &canonical_value(&e.value),
            },
        };
        marks.insert(e.path.clone(), mark);
    }
    marks
}

/// 从默认条目复制一个可编辑的用户条目（含注释与 section 归属）。
#[allow(dead_code)]
pub fn clone_for_user(default_entry: &Entry) -> Entry {
    let mut e = default_entry.clone();
    e.id = usize::MAX;
    e.leading = default_entry.leading.clone();
    e
}

enum SerializeItem<'a> {
    Key(&'a Entry),
    Line(&'a Entry),
}

fn ensure_group<'a>(
    groups: &mut Vec<(String, String, usize, Vec<SerializeItem<'a>>)>,
    index: &mut HashMap<String, usize>,
    seg: String,
    section: String,
    array_index: usize,
) -> usize {
    if let Some(&i) = index.get(&seg) {
        return i;
    }
    index.insert(seg.clone(), groups.len());
    groups.push((seg, section, array_index, Vec::new()));
    groups.len() - 1
}

/// 把用户条目序列化为 TOML 文本。
///
/// 支持完整条目（键、注释、空行、段头）：按段分组并保持首次出现顺序，
/// **同一普通 section 只输出一次段头**，避免重复定义导致 TOML 非法。
/// 数组表按 `(section, array_index)` 区分，每个实例单独输出 `[[]]` 段头。
pub fn serialize_user(entries: &[Entry]) -> String {
    // 段标识：普通段用 "T:section"，数组表用 "A:section#index"。
    fn seg_key(e: &Entry) -> String {
        if e.array_index > 0 {
            format!("A:{}#{}", e.section, e.array_index)
        } else {
            format!("T:{}", e.section)
        }
    }

    const ROOT: &str = "@root";
    let mut groups: Vec<(String, String, usize, Vec<SerializeItem>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let root = ensure_group(&mut groups, &mut index, ROOT.to_string(), String::new(), 0);
    let mut current = root;

    for e in entries {
        match e.kind {
            Kind::Section | Kind::ArraySection => {
                current = ensure_group(
                    &mut groups,
                    &mut index,
                    seg_key(e),
                    e.section.clone(),
                    e.array_index,
                );
            }
            Kind::Key => {
                let gi = ensure_group(
                    &mut groups,
                    &mut index,
                    seg_key(e),
                    e.section.clone(),
                    e.array_index,
                );
                groups[gi].3.push(SerializeItem::Key(e));
            }
            Kind::Comment | Kind::Blank => {
                groups[current].3.push(SerializeItem::Line(e));
            }
        }
    }

    let mut out = String::new();
    for (seg, section, array_index, items) in groups {
        if seg != ROOT {
            if !out.is_empty() && !out.ends_with("\n\n") {
                if out.ends_with('\n') {
                    out.push('\n');
                } else {
                    out.push_str("\n\n");
                }
            }
            if array_index > 0 {
                out.push_str(&format!("[[{}]]\n", section));
            } else if !section.is_empty() {
                out.push_str(&format!("[{}]\n", section));
            }
        }
        for item in items {
            match item {
                SerializeItem::Line(e) => {
                    if e.kind == Kind::Blank {
                        out.push('\n');
                    } else {
                        for c in &e.leading {
                            out.push_str(c);
                            out.push('\n');
                        }
                        if e.leading.is_empty() && !e.value.is_empty() {
                            out.push_str(&e.value);
                            out.push('\n');
                        }
                    }
                }
                SerializeItem::Key(e) => {
                    for c in &e.leading {
                        out.push_str(c);
                        out.push('\n');
                    }
                    let key_out = if is_key_char_path(&e.key) {
                        e.key.clone()
                    } else {
                        format!("\"{}\"", escape_basic(&e.key))
                    };
                    out.push_str(&format!("{} = {}", key_out, e.value));
                    if !e.inline.is_empty() {
                        out.push_str("  ");
                        out.push_str(&e.inline);
                    }
                    out.push('\n');
                }
            }
        }
    }
    out
}

fn is_key_char_path(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_key_char)
}

// ---------- 路径派生与便携配置 ----------

/// 由 wind_input.exe 路径派生默认配置与用户配置路径。
pub fn derive_paths(exe: &Path) -> (PathBuf, PathBuf) {
    let dir = exe.parent().unwrap_or_else(|| Path::new(""));
    (
        dir.join("data").join("config.toml"),
        dir.join("userdata").join("config.toml"),
    )
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub exe_path: String,
    pub default_path: String,
    pub user_path: String,
    pub window_w: i32,
    pub window_h: i32,
    pub dark: bool,
    /// 三列布局中「树形栏 : 其余两列」的比例。
    pub split_tree: f32,
    /// 三列布局中「默认配置 : 用户配置」的比例。
    pub split_left: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            exe_path: String::new(),
            default_path: String::new(),
            user_path: String::new(),
            window_w: 1260,
            window_h: 720,
            dark: true,
            split_tree: 0.20,
            split_left: 0.56,
        }
    }
}

/// 备份文件名：config_Back_YYYYMMDD_HHMMSS.toml
#[repr(C)]
#[derive(Default)]
struct WinSystemTime {
    w_year: u16,
    w_month: u16,
    w_day_of_week: u16,
    w_day: u16,
    w_hour: u16,
    w_minute: u16,
    w_second: u16,
    w_milliseconds: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(lp_system_time: *mut WinSystemTime);
}

/// 本地时间（通过 Win32 GetLocalTime，kernel32 由 MinGW 自带导入库提供）。
pub fn backup_name_local() -> String {
    let mut st = WinSystemTime::default();
    unsafe {
        GetLocalTime(&mut st as *mut WinSystemTime);
    }
    format!(
        "config_Back_{:04}{:02}{:02}_{:02}{:02}{:02}.toml",
        st.w_year, st.w_month, st.w_day, st.w_hour, st.w_minute, st.w_second
    )
}

// ---------- 单元测试 ----------

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: &str = "# 默认配置\n\
schema = 1\n\
\n\
[server]\n\
# 监听地址\n\
host = \"0.0.0.0\" # 全网卡\n\
port = 8080\n\
\n\
[logging]\n\
level = \"info\"\n\
file = 'logs/app.log'\n\
\n\
[[servers]]\n\
name = \"alpha\"\n\
port = 9001\n\
\n\
[[servers]]\n\
name = \"beta\"\n\
port = 9002\n";

    const USER: &str = "# 用户覆盖\n\
[server]\n\
host = \"127.0.0.1\"\n\
port = 8080\n";

    #[test]
    fn parse_preserves_comments_and_paths() {
        let entries = parse(DEFAULT);
        assert!(entries.iter().any(|e| e.kind == Kind::Comment));
        assert!(entries.iter().any(|e| e.path == "server.host"));
        let host = entries.iter().find(|e| e.path == "server.host").unwrap();
        assert_eq!(host.value, "\"0.0.0.0\"");
        assert_eq!(host.inline, "# 全网卡");
        assert_eq!(host.leading, vec!["# 监听地址"]);
        let s2 = entries.iter().find(|e| e.path == "servers#2.name").unwrap();
        assert_eq!(s2.value, "\"beta\"");
    }

    #[test]
    fn marks_overridden_and_changed() {
        let d = parse(DEFAULT);
        let u = parse(USER);
        let m = compute_marks(&d, &u);
        assert_eq!(m["server.host"], Mark { overridden: true, changed: true });
        assert_eq!(m["server.port"], Mark { overridden: true, changed: false });
        assert_eq!(m["logging.level"], Mark::default());
    }

    #[test]
    fn canonical_value_normalizes_quotes_and_bool() {
        assert_eq!(canonical_value("\"abc\""), canonical_value("'abc'"));
        assert_eq!(canonical_value(" TRUE "), "b:true");
        assert_eq!(canonical_value(" 8080 "), "8080");
    }

    #[test]
    fn serialize_user_roundtrip() {
        let u = parse(USER);
        let keys: Vec<Entry> = u.into_iter().filter(|e| e.kind == Kind::Key).collect();
        let text = serialize_user(&keys);
        let reparsed = parse(&text);
        assert!(reparsed.iter().any(|e| e.path == "server.host" && e.value == "\"127.0.0.1\""));
        assert!(reparsed.iter().any(|e| e.path == "server.port" && e.value == "8080"));
    }

    #[test]
    fn serialize_user_does_not_duplicate_section() {
        // 交错顺序：general → input → general，输出时必须合并为一个 [general]。
        let text = "[general]\nlanguage = \"en-US\"\n\n[input]\ncandidates = 5\n\n\
                    [general]\n# 托盘注释\nminimize_to_tray = false\n";
        let entries: Vec<Entry> = parse(text).into_iter().filter(|e| e.kind == Kind::Key).collect();
        let out = serialize_user(&entries);
        assert_eq!(out.matches("[general]").count(), 1, "section duplicated:\n{}", out);
        assert_eq!(out.matches("[input]").count(), 1);
        assert!(out.contains("# 托盘注释"));
        let reparsed = parse(&out);
        assert!(reparsed.iter().any(|e| e.path == "general.minimize_to_tray"));
    }

    #[test]
    fn serialize_user_keeps_full_toml_lines() {
        let text = "# 顶部注释\n\n[general]\n# 语言\nlanguage = \"zh-CN\"\n\n[input]\ncandidates = 9\n";
        let out = serialize_user(&parse(text));
        assert!(out.contains("# 顶部注释"));
        assert!(out.contains("# 语言"));
        assert_eq!(out.matches("[general]").count(), 1);
        assert_eq!(out.matches("[input]").count(), 1);
        let reparsed = parse(&out);
        assert!(reparsed.iter().any(|e| e.path == "general.language"));
        assert!(reparsed.iter().any(|e| e.path == "input.candidates"));
    }

    #[test]
    fn parse_folds_multiline_array_into_one_value() {
        let text = "[input.auto_pair]\n\
                    chinese_pairs = [\n\
                      \"0\",\n\
                      \"1\", # 备注\n\
                    ]\n\
                    english_pairs = [\"a\", \"b\"]\n";
        let entries = parse(text);
        let cn = entries
            .iter()
            .find(|e| e.path == "input.auto_pair.chinese_pairs")
            .unwrap();
        assert_eq!(cn.value, "[\"0\", \"1\"]");
        let en = entries
            .iter()
            .find(|e| e.path == "input.auto_pair.english_pairs")
            .unwrap();
        assert_eq!(en.value, "[\"a\", \"b\"]");
        assert!(!entries
            .iter()
            .any(|e| e.kind == Kind::Comment && e.leading.first().map_or(false, |s| s.contains("\"0\""))));
    }

    #[test]
    fn parse_folds_inline_table_with_braces() {
        let text = "[x]\nopts = {\n  a = 1,\n  b = 2,\n}\nnext = 3\n";
        let entries = parse(text);
        let opts = entries.iter().find(|e| e.path == "x.opts").unwrap();
        assert_eq!(opts.value, "{a = 1, b = 2}");
        assert!(opts.value.starts_with('{'));
        assert!(opts.value.ends_with('}'));
        assert!(entries.iter().any(|e| e.path == "x.next" && e.value == "3"));
    }

    #[test]
    fn parse_folds_triple_quoted_string() {
        let text = "[x]\ndesc = \"\"\"第一行\n第二行\"\"\"\nnext = 1\n";
        let entries = parse(text);
        let desc = entries.iter().find(|e| e.path == "x.desc").unwrap();
        assert_eq!(desc.value, "\"\"\"第一行 第二行\"\"\"");
        assert!(entries.iter().any(|e| e.path == "x.next" && e.value == "1"));
    }

    #[test]
    fn derive_paths_from_exe() {
        let exe = Path::new("X:/Program/WindInput/wind_input.exe");
        let (d, u) = derive_paths(exe);
        assert_eq!(d, Path::new("X:/Program/WindInput/data/config.toml"));
        assert_eq!(u, Path::new("X:/Program/WindInput/userdata/config.toml"));
    }
}
