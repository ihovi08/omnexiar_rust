//! The inline syntax of Notes text (src/components/notes/inline.tsx): @[Name](u:id), #[Task](t:id), [text](url),
//! **bold**, ~~strike~~, `code` and *italic*. Shared by the server (search text) and the web build (rendering).
//! Nothing is ever rendered as HTML: text is split into these tokens and each becomes an element.

pub enum Tok { Text(String), Mention(String), Task(String, String), Link(String, String), Bold(String), Strike(String), Code(String), Italic(String) }

/// The inline syntax (inline.tsx): @[Name](u:id), #[Task](t:id), [text](url), **bold**, ~~strike~~, `code`, *italic*.
pub fn inline_tokens(text: &str) -> Vec<Tok> {
    let c: Vec<char> = text.chars().collect();
    let n = c.len();
    let idch = |x: char| x.is_ascii_alphanumeric() || x == '_' || x == '-';
    // [name](pfx:id) starting at i (the '['); returns (name, id, end)
    let bracket = |i: usize, max_name: usize, pfx: Option<&str>| -> Option<(String, String, usize)> {
        if i >= n || c[i] != '[' { return None; }
        let mut j = i + 1;
        while j < n && c[j] != ']' { j += 1; }
        let name_len = j - i - 1;
        if j >= n || name_len == 0 || name_len > max_name { return None; }
        if j + 1 >= n || c[j + 1] != '(' { return None; }
        let mut k = j + 2;
        if let Some(p) = pfx {
            let pc: Vec<char> = p.chars().collect();
            if k + pc.len() > n || c[k..k + pc.len()] != pc[..] { return None; }
            k += pc.len();
            let s = k;
            while k < n && idch(c[k]) { k += 1; }
            if k == s || k - s > 40 || k >= n || c[k] != ')' { return None; }
            Some((c[i + 1..j].iter().collect(), c[s..k].iter().collect(), k + 1))
        } else {
            let s = k;
            while k < n && c[k] != ')' && !c[k].is_whitespace() { k += 1; }
            if k == s || k - s > 500 || k >= n || c[k] != ')' { return None; }
            Some((c[i + 1..j].iter().collect(), c[s..k].iter().collect(), k + 1))
        }
    };
    // delim content delim, content without the delimiter char
    let wrapped = |i: usize, d: &[char], first_ok: &dyn Fn(char) -> bool| -> Option<(String, usize)> {
        let dl = d.len();
        if i + dl > n || c[i..i + dl] != d[..] { return None; }
        let s = i + dl;
        if s >= n || !first_ok(c[s]) { return None; }
        let mut k = s;
        while k < n && c[k] != d[0] { k += 1; }
        if k == s || k + dl > n || c[k..k + dl] != d[..] { return None; }
        Some((c[s..k].iter().collect(), k + dl))
    };
    let mut out = vec![];
    let mut buf = String::new();
    let mut i = 0;
    while i < n {
        let hit: Option<(Tok, usize)> = (|| {
            if c[i] == '@' { if let Some((nm, _, e)) = bracket(i + 1, 120, Some("u:")) { return Some((Tok::Mention(nm), e)); } }
            if c[i] == '#' { if let Some((nm, id, e)) = bracket(i + 1, 120, Some("t:")) { return Some((Tok::Task(nm, id), e)); } }
            if c[i] == '[' { if let Some((t, u, e)) = bracket(i, 200, None) { return Some((Tok::Link(t, u), e)); } }
            if let Some((t, e)) = wrapped(i, &['*', '*'], &|x| x != '*') { return Some((Tok::Bold(t), e)); }
            if let Some((t, e)) = wrapped(i, &['~', '~'], &|x| x != '~') { return Some((Tok::Strike(t), e)); }
            if let Some((t, e)) = wrapped(i, &['`'], &|x| x != '`') { return Some((Tok::Code(t), e)); }
            if let Some((t, e)) = wrapped(i, &['*'], &|x| x != '*' && !x.is_whitespace()) { return Some((Tok::Italic(t), e)); }
            None
        })();
        match hit {
            Some((t, e)) => { if !buf.is_empty() { out.push(Tok::Text(std::mem::take(&mut buf))); } out.push(t); i = e; }
            None => { buf.push(c[i]); i += 1; }
        }
    }
    if !buf.is_empty() { out.push(Tok::Text(buf)); }
    out
}

