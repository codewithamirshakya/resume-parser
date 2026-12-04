const HALF_WIDTH: &str = "｡｢｣､･ｦｧｨｩｪｫｬｭｮｯｰｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜﾝﾞﾟ";
const FULL_WIDTH: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン゛゜";

/// Full-width katakana, as PHP's `mb_convert_kana($value, 'KVC')`: half-width katakana is widened with its voiced
/// marks joined, and hiragana becomes katakana.
pub fn to_full_width_katakana(value: &str) -> String {
    let mut converted = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();

    while let Some(char) = chars.next() {
        let char = widen(char);

        match chars.peek().copied() {
            Some('ﾞ') if voiced(char).is_some() => {
                converted.push(voiced(char).unwrap_or(char));
                chars.next();
            }
            Some('ﾟ') if semi_voiced(char).is_some() => {
                converted.push(semi_voiced(char).unwrap_or(char));
                chars.next();
            }
            _ => converted.push(katakana(char)),
        }
    }

    converted
}

fn widen(char: char) -> char {
    HALF_WIDTH
        .chars()
        .position(|half| half == char)
        .and_then(|index| FULL_WIDTH.chars().nth(index))
        .unwrap_or(char)
}

fn katakana(char: char) -> char {
    match char {
        'ぁ'..='ゖ' | 'ゝ' | 'ゞ' => char::from_u32(char as u32 + 0x60).unwrap_or(char),
        _ => char,
    }
}

fn voiced(char: char) -> Option<char> {
    match char {
        'ウ' => Some('ヴ'),
        'カ' | 'キ' | 'ク' | 'ケ' | 'コ' | 'サ' | 'シ' | 'ス' | 'セ' | 'ソ' | 'タ' | 'チ' | 'ツ' | 'テ' | 'ト'
        | 'ハ' | 'ヒ' | 'フ' | 'ヘ' | 'ホ' => char::from_u32(char as u32 + 1),
        _ => None,
    }
}

fn semi_voiced(char: char) -> Option<char> {
    match char {
        'ハ' | 'ヒ' | 'フ' | 'ヘ' | 'ホ' => char::from_u32(char as u32 + 2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::to_full_width_katakana;

    #[test]
    fn widens_half_width_katakana_and_joins_voiced_marks() {
        assert_eq!(to_full_width_katakana("ﾀﾛｳ"), "タロウ");
        assert_eq!(to_full_width_katakana("ｶﾞｯｺｳ ﾊﾟﾝ ｳﾞｨ"), "ガッコウ パン ヴィ");
    }

    #[test]
    fn turns_hiragana_into_katakana() {
        assert_eq!(to_full_width_katakana("やまだ たろう"), "ヤマダ タロウ");
    }

    #[test]
    fn keeps_everything_else() {
        assert_eq!(to_full_width_katakana("Yamada 山田 ヤマダ"), "Yamada 山田 ヤマダ");
    }
}
