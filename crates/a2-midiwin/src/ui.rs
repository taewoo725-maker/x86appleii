// made in Kim.T.W. 수정일 : 2026-12-27
//! 조작부 종류와 안내 글 가르기 (X86MSX `ui`)

/// 값의 모양 (9.0.23 `UV_*`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Choice,
    /// 켜짐/꺼짐
    Toggle(bool),
    /// 막대 0~1000
    Slider(u32),
    Action,
    Text,
    /// 값 ▾ (누르면 풀다운)
    Drop,
}

/// 도움말 글(", " 또는 "、" 로 나뉜 "키 설명" 조각들)을 키 칩 조각들로 나눈다. 키 이름이 아닌 조각(안내 문장)은 `notes` 로 모은다.
/// 돌려줌 = (칩 수). `keys`·`notes` 에 조각 슬라이스를 채운다.
pub fn split_hints<'a>(
    lines: &[&'a str],
    keys: &mut [(&'a str, &'a str)],
    notes: &mut [&'a str],
) -> (usize, usize) {
    let (mut nk, mut nn) = (0, 0);
    for line in lines {
        let mut rest = *line;
        while !rest.is_empty() {
            // 다음 조각의 첫 낱말이 키 이름인 쉼표에서 가름 (설명 안의 쉼표는 그대로)
            let mut cut = None;
            for (p, ch) in rest.char_indices() {
                let sep = ch == ',' || ch == '、' || (ch == ' ' && rest[p + 1..].starts_with(' '));
                if sep && is_key_start(rest[p..].trim_start_matches([',', '、', ' '])) {
                    cut = Some(p);
                    break;
                }
            }
            let (seg, tail) = match cut {
                Some(p) => (&rest[..p], rest[p..].trim_start_matches([',', '、', ' '])),
                None => (rest, ""),
            };
            rest = tail;
            let seg = seg.trim();
            if seg.is_empty() {
                continue;
            }
            let (k, d) = seg.split_once(' ').unwrap_or((seg, ""));
            if is_key(k) && nk < keys.len() {
                keys[nk] = (key_label(k), d.trim());
                nk += 1;
            } else if nn < notes.len() {
                notes[nn] = seg;
                nn += 1;
            }
        }
    }
    (nk, nn)
}

fn is_key_start(s: &str) -> bool {
    is_key(s.split(' ').next().unwrap_or(""))
}

/// 키 이름 낱말인가 (`Up/Down`·`Enter`·`Esc`·`F5`·`Ctrl+A` …)
fn is_key(k: &str) -> bool {
    const NAMES: [&str; 22] = [
        "Up/Down",
        "Left/Right",
        "Up",
        "Down",
        "Left",
        "Right",
        "Enter",
        "Esc",
        "Tab",
        "Space",
        "Ins",
        "Del",
        "Backspace",
        "PgUp/PgDn",
        "Home/End",
        "Home",
        "End",
        "PgUp",
        "PgDn",
        "Shift",
        "Ctrl",
        "Alt",
    ];
    let base = k.split('+').next().unwrap_or(k);
    NAMES.contains(&k)
        || NAMES.contains(&base) && k.contains('+')
        || (base.len() <= 3
            && base.starts_with('F')
            && base[1..].chars().all(|ch| ch.is_ascii_digit())
            && base.len() > 1)
        || k.starts_with("F1") && k.len() <= 3
        || (k.contains('+') && k.split('+').all(|p| !p.is_empty() && p.len() <= 8))
}

/// 칩에 쓸 키 글 (`Up/Down` → `↑/↓` — 9.0.23 명령 줄과 같은 화살표)
fn key_label(k: &str) -> &str {
    match k {
        "Up/Down" => "↑/↓",
        "Left/Right" => "←/→",
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        _ => k,
    }
}
