const NAMED: [&str; 8] = ["fn", "struct", "enum", "type", "trait", "union", "const", "static"];
const MODIFIERS: [&str; 4] = ["async", "unsafe", "mut", "extern"];
const USE: &str = "use";
const MODULE: &str = "mod";
const IMPLEMENTATION: &str = "impl";
const MACRO: &str = "macro_rules!";
const PATH_ATTRIBUTE: &str = "#[path";
const INCLUDES: [&str; 2] = ["include_str!(\"", "include_bytes!(\""];
pub const SEPARATOR: &str = "::";
pub const GLOB: &str = "*";
pub const OWN: &str = "self";

pub enum Kind {
    Use(Vec<Import>),
    Module(Option<String>),
    Implementation,
    Plain,
}

pub struct Import {
    pub path: Vec<String>,
    pub alias: Option<String>,
}

pub struct Item {
    pub kind: Kind,
    pub names: Vec<String>,
    pub text: String,
}

pub fn items(source: &str) -> Vec<Item> {
    split(source).into_iter().map(item).collect()
}

pub fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

pub fn paths(text: &str) -> Vec<Vec<&str>> {
    let bytes = text.as_bytes();
    let mut found: Vec<Vec<&str>> = Vec::new();
    let (mut at, mut joined) = (0, false);
    while at < bytes.len() {
        if !is_word(bytes[at]) {
            joined = false;
            at += 1;
            continue;
        }
        let end = at + word(&text[at..]).len();
        if !bytes[at].is_ascii_digit() {
            match found.last_mut() {
                Some(path) if joined => path.push(&text[at..end]),
                _ => found.push(vec![&text[at..end]]),
            }
        }
        joined = text[end..].starts_with(SEPARATOR);
        at = if joined { end + SEPARATOR.len() } else { end };
    }
    found
}

pub fn first_literal(text: &str) -> Option<&str> {
    text.split('"').nth(1)
}

pub fn included(text: &str) -> Vec<&str> {
    INCLUDES.iter().flat_map(|call| text.split(call).skip(1).filter_map(|rest| rest.split('"').next())).collect()
}

fn split(source: &str) -> Vec<&str> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let (mut at, mut depth, mut start) = (0, 0_usize, 0);
    while at < bytes.len() {
        if let Some(end) = literal_end(source, at) {
            at = end;
            continue;
        }
        let ends = match bytes[at] {
            b'(' | b'[' | b'{' => {
                depth += 1;
                false
            }
            b')' | b']' => {
                depth = depth.saturating_sub(1);
                false
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                depth == 0 && !source[at + 1..].trim_start().starts_with(';')
            }
            b';' => depth == 0,
            _ => false,
        };
        at += 1;
        if ends {
            found.push(&source[start..at]);
            start = at;
        }
    }
    if !source[start..].trim().is_empty() {
        found.push(&source[start..]);
    }
    found
}

fn literal_end(source: &str, at: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let rest = &source[at..];
    let after_word = |at: usize| at > 0 && is_word(bytes[at - 1]);
    match bytes[at] {
        b'/' if rest.starts_with("//") => Some(at + rest.find('\n').unwrap_or(rest.len())),
        b'"' => {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            Some((end + 1).min(bytes.len()))
        }
        b'r' if !after_word(at) || (bytes[at - 1] == b'b' && !after_word(at - 1)) => {
            let hashes = rest[1..].bytes().take_while(|byte| *byte == b'#').count();
            if !rest[1 + hashes..].starts_with('"') {
                return None;
            }
            let closing = format!("\"{}", "#".repeat(hashes));
            let body = at + 2 + hashes;
            Some(source[body..].find(&closing).map_or(bytes.len(), |end| body + end + closing.len()))
        }
        b'\'' => {
            let mut letters = rest[1..].chars();
            let letter = letters.next()?;
            if letter == '\\' {
                return Some(source[at + 3..].find('\'').map_or(bytes.len(), |end| at + 3 + end + 1));
            }
            (letters.next() == Some('\'')).then(|| at + 2 + letter.len_utf8())
        }
        _ => None,
    }
}

fn item(text: &str) -> Item {
    let (attributes, head) = head(text);
    let (kind, names) = if let Some(tree) = keyword(head, USE) {
        let mut imports = Vec::new();
        use_tree(&[], tree.trim_end().trim_end_matches(';'), &mut imports);
        (Kind::Use(imports), Vec::new())
    } else if let Some(rest) = keyword(head, MODULE).filter(|rest| rest[word(rest).len()..].trim_start().starts_with(';')) {
        (Kind::Module(attributes.iter().find(|attribute| attribute.starts_with(PATH_ATTRIBUTE)).and_then(|attribute| first_literal(attribute)).map(str::to_owned)), vec![word(rest).to_owned()])
    } else if let Some(rest) = keyword(head, IMPLEMENTATION) {
        (Kind::Implementation, implemented(rest))
    } else if let Some(rest) = head.strip_prefix(MACRO) {
        (Kind::Plain, vec![word(rest.trim_start()).to_owned()])
    } else {
        (Kind::Plain, named(head).map(str::to_owned).into_iter().collect())
    };
    Item { kind, names, text: text.to_owned() }
}

fn head(text: &str) -> (Vec<&str>, &str) {
    let mut rest = text.trim_start();
    let mut attributes = Vec::new();
    while rest.starts_with('#') {
        let Some(end) = closing(rest, b'[', b']') else {
            break;
        };
        attributes.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    if let Some(visible) = keyword(rest, "pub") {
        rest = if visible.starts_with('(') { closing(visible, b'(', b')').map_or(visible, |end| visible[end..].trim_start()) } else { visible };
    }
    (attributes, rest)
}

fn closing(text: &str, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, byte) in text.bytes().enumerate() {
        if byte == open {
            depth += 1;
        } else if byte == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(at + 1);
            }
        }
    }
    None
}

fn keyword<'a>(text: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(keyword)?;
    (!rest.as_bytes().first().is_some_and(|byte| is_word(*byte))).then(|| rest.trim_start())
}

fn word(text: &str) -> &str {
    &text[..text.bytes().position(|byte| !is_word(byte)).unwrap_or(text.len())]
}

fn named(head: &str) -> Option<&str> {
    let mut rest = head;
    let mut declared = false;
    loop {
        let next = word(rest);
        if next.is_empty() {
            return None;
        }
        let after = rest[next.len()..].trim_start();
        if NAMED.contains(&next) {
            declared = true;
        } else if MODIFIERS.contains(&next) {
            if let Some(quoted) = after.strip_prefix('"') {
                rest = quoted.split_once('"')?.1.trim_start();
                continue;
            }
        } else {
            return declared.then_some(next);
        }
        rest = after;
    }
}

fn implemented(rest: &str) -> Vec<String> {
    let rest = if rest.starts_with('<') { closing(rest, b'<', b'>').map_or(rest, |end| &rest[end..]) } else { rest };
    let signature = rest.split('{').next().unwrap_or_default();
    let signature = signature.split(" where ").next().unwrap_or_default();
    signature
        .split(" for ")
        .map(|side| side.split('<').next().unwrap_or_default().trim().trim_start_matches('&').trim())
        .filter(|side| !side.is_empty() && side.bytes().all(|byte| is_word(byte) || byte == b':'))
        .map(str::to_owned)
        .collect()
}

fn use_tree(prefix: &[String], tree: &str, found: &mut Vec<Import>) {
    let tree = tree.trim();
    if tree.is_empty() {
        return;
    }
    if let Some(open) = tree.find('{')
        && tree.ends_with('}')
    {
        let mut prefix = prefix.to_vec();
        prefix.extend(segments(&tree[..open]));
        let inner = &tree[open + 1..tree.len() - 1];
        let (mut depth, mut start) = (0_usize, 0);
        for (at, byte) in inner.bytes().enumerate() {
            match byte {
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    use_tree(&prefix, &inner[start..at], found);
                    start = at + 1;
                }
                _ => {}
            }
        }
        use_tree(&prefix, &inner[start..], found);
        return;
    }
    let (path, alias) = match tree.rsplit_once(" as ") {
        Some((path, alias)) => (path, Some(alias.trim().to_owned())),
        None => (tree, None),
    };
    let mut whole = prefix.to_vec();
    whole.extend(segments(path));
    found.push(Import { path: whole, alias });
}

fn segments(path: &str) -> impl Iterator<Item = String> {
    path.split(SEPARATOR).map(str::trim).filter(|segment| !segment.is_empty()).map(str::to_owned)
}
