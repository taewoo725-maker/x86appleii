// made in Kim.T.W. 수정일 : 2026-12-27
//! 목록에 보일 이름 (X86MSX `gameinfo`)

use crate::toolwin::Txt;

/// `_` 를 빈칸으로 (msxsort 는 파일 이름의 빈칸을 `_` 로 씀)
fn spaced<const N: usize>(s: &str) -> Txt<N> {
    let mut t: Txt<N> = Txt::new();
    for (i, part) in s.split('_').filter(|p| !p.is_empty()).enumerate() {
        if i > 0 {
            t.push(" ");
        }
        t.push(part);
    }
    t
}

/// msxsort 이름표 `[세대,음원,매퍼,연도,회사,국가(,꼬리표)]` 를 떼어 `(제목, 이름표 속, 꼬리 "_b")`
fn split_tags(name: &str) -> Option<(&str, &str, &str)> {
    let stem = name.rfind('.').map_or(name, |d| &name[..d]);
    let open = stem.rfind('[')?;
    let close = open + stem[open..].find(']')?;
    let inner = &stem[open + 1..close];
    let first = inner.split(',').next()?;
    let known = first == "-" || first.starts_with("msx") || first.starts_with("TR");
    let commas = inner.bytes().filter(|&c| c == b',').count();
    (open > 0 && known && (5..=6).contains(&commas)).then(|| (&stem[..open], inner, &stem[close + 1..]))
}

/// 목록에 보일 이름: 이름표가 있으면 제목만 (같은 이름의 둘째 판은 뒤에 `(b)`), 없으면 파일 이름 그대로
pub fn clean_name(name: &str) -> Txt<240> {
    match split_tags(name) {
        Some((title, _, rest)) => {
            let mut t: Txt<240> = spaced(title);
            let rest = rest.trim_start_matches('_');
            if !rest.is_empty() {
                t.push(" (").push(rest).push(")");
            }
            t
        }
        None => Txt::from(name),
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    let first = *n.first()?;
    let mut i = 0;
    while i + n.len() <= h.len() {
        i += h[i..=h.len() - n.len()].iter().position(|&b| b == first)?;
        if &h[i..i + n.len()] == n {
            return Some(i);
        }
        i += 1;
    }
    None
}
